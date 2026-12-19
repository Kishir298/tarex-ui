//! Tarex GitHub Manager: accounts, repository discovery, cloning and sync.
//!
//! Each connected GitHub account clones its repositories into
//! `<Documents>/GitHub/<login>/`. Repositories are tracked by GitHub identity
//! (`<login>/<name>`), not by filesystem path. A repository copied to another
//! folder stays a copy of the same identity; the original is never moved.
//! Pulls only fast-forward and never overwrite local changes silently.
//!
//! Tokens live in the OS keychain under `github-token:<login>` and are never
//! written to the repository registry or the audit log.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use tauri::State;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

use crate::modules::audit;
use crate::modules::github::{git_push_env, github_client, parse_github_remote, valid_segment};
use crate::modules::secrets::{self, SecretsState};
use crate::modules::workspace::WorkspaceRegistry;

const GITHUB_API: &str = "https://api.github.com";
const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const DEVICE_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const DEVICE_SCOPE: &str = "repo";
const REGISTRY_DIR: &str = "github";
const ACCOUNTS_FILE: &str = "accounts.json";
const REPOS_FILE: &str = "repos.json";
const MAX_PAGES: usize = 20;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AccountRecord {
    pub login: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct AccountsFile {
    #[serde(default)]
    accounts: Vec<AccountRecord>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RepoRecord {
    pub account: String,
    pub name: String,
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct ReposFile {
    #[serde(default)]
    identities: BTreeMap<String, RepoRecord>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLoginStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum DeviceLoginPoll {
    Pending,
    SlowDown,
    Expired,
    Denied,
    Authorized { token: String },
    Failed { message: String },
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GithubAccountDto {
    pub login: String,
    pub folder: String,
    pub repo_count: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GithubRepoDto {
    pub account: String,
    pub name: String,
    pub full_name: String,
    pub clone_url: String,
    pub default_branch: String,
    pub private: bool,
    pub local_path: String,
    pub cloned: bool,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct RepoSyncIssue {
    pub repo: String,
    pub path: String,
    pub message: String,
    pub local_changes: Vec<String>,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub account: String,
    pub cloned: Vec<String>,
    pub updated: Vec<String>,
    pub up_to_date: Vec<String>,
    pub conflicts: Vec<RepoSyncIssue>,
    pub errors: Vec<String>,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PullResult {
    pub path: String,
    pub identity: Option<String>,
    pub pulled: bool,
    pub updated: bool,
    pub local_changes: Vec<String>,
    pub conflict: bool,
    pub message: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RepoCopy {
    pub identity: String,
    pub source: String,
    pub path: String,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PathStatus {
    pub path: String,
    pub exists: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct IdentityDto {
    pub identity: String,
    pub account: String,
    pub name: String,
    pub paths: Vec<PathStatus>,
}

fn token_account(login: &str) -> String {
    format!("github-token:{login}")
}

fn valid_client_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn valid_device_code(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn parse_device_login_start(value: &serde_json::Value) -> Result<DeviceLoginStart, String> {
    let read = |key: &str| {
        value
            .get(key)
            .and_then(|item| item.as_str())
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let device_code = read("device_code");
    let user_code = read("user_code");
    let verification_uri = read("verification_uri");
    if device_code.is_empty() || user_code.is_empty() || verification_uri.is_empty() {
        let error = read("error");
        return Err(if error.is_empty() {
            "GitHub did not return a device sign-in code".to_string()
        } else {
            format!("GitHub device sign-in failed: {error}")
        });
    }
    Ok(DeviceLoginStart {
        device_code,
        user_code,
        verification_uri,
        expires_in: value
            .get("expires_in")
            .and_then(|item| item.as_u64())
            .unwrap_or(900),
        interval: value
            .get("interval")
            .and_then(|item| item.as_u64())
            .unwrap_or(5),
    })
}

fn parse_device_login_poll(value: &serde_json::Value) -> DeviceLoginPoll {
    if let Some(token) = value
        .get("access_token")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|token| !token.is_empty())
    {
        return DeviceLoginPoll::Authorized {
            token: token.to_string(),
        };
    }
    match value
        .get("error")
        .and_then(|item| item.as_str())
        .unwrap_or_default()
    {
        "authorization_pending" => DeviceLoginPoll::Pending,
        "slow_down" => DeviceLoginPoll::SlowDown,
        "expired_token" => DeviceLoginPoll::Expired,
        "access_denied" => DeviceLoginPoll::Denied,
        other => DeviceLoginPoll::Failed {
            message: if other.is_empty() {
                "GitHub device sign-in failed".to_string()
            } else {
                format!("GitHub device sign-in failed: {other}")
            },
        },
    }
}

fn valid_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 39
        && !login.starts_with('-')
        && !login.ends_with('-')
        && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn identity_key(account: &str, name: &str) -> String {
    format!("{account}/{name}")
}

fn registry_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let dir = crate::modules::shared_storage::data_dir(app)?.join(REGISTRY_DIR);
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir)
}

fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes).map_err(|error| error.to_string())?;
    fs::rename(&tmp, path).map_err(|error| error.to_string())
}

fn read_accounts(app: &tauri::AppHandle) -> Result<AccountsFile, String> {
    Ok(read_json(&registry_root(app)?.join(ACCOUNTS_FILE)))
}

fn write_accounts(app: &tauri::AppHandle, accounts: &AccountsFile) -> Result<(), String> {
    write_json(&registry_root(app)?.join(ACCOUNTS_FILE), accounts)
}

fn read_repos(app: &tauri::AppHandle) -> Result<ReposFile, String> {
    Ok(read_json(&registry_root(app)?.join(REPOS_FILE)))
}

fn write_repos(app: &tauri::AppHandle, repos: &ReposFile) -> Result<(), String> {
    write_json(&registry_root(app)?.join(REPOS_FILE), repos)
}

/// Documents/GitHub exists as soon as an account connects.
fn github_folder() -> Result<PathBuf, String> {
    let docs = dirs::document_dir()
        .or_else(|| dirs::home_dir().map(|home| home.join("Documents")))
        .ok_or_else(|| "the Documents folder is not available on this system".to_string())?;
    let root = docs.join("GitHub");
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    Ok(root)
}

fn account_folder(login: &str) -> Result<PathBuf, String> {
    if !valid_login(login) {
        return Err("invalid GitHub account name".into());
    }
    let folder = github_folder()?.join(login);
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    Ok(folder)
}

fn local_repo_path(login: &str, name: &str) -> Result<PathBuf, String> {
    if !valid_segment(name) {
        return Err("invalid GitHub repository name".into());
    }
    Ok(account_folder(login)?.join(name))
}

fn register_path(repos: &mut ReposFile, identity: &str, account: &str, name: &str, path: &Path) {
    let entry = repos
        .identities
        .entry(identity.to_string())
        .or_insert_with(|| RepoRecord {
            account: account.to_string(),
            name: name.to_string(),
            paths: Vec::new(),
        });
    let text = path.to_string_lossy().into_owned();
    if !entry.paths.iter().any(|existing| existing == &text) {
        entry.paths.push(text);
    }
}

fn find_identity_by_path<'a>(repos: &'a ReposFile, path: &Path) -> Option<&'a str> {
    let normalized = path.to_string_lossy().replace('\\', "/");
    repos
        .identities
        .iter()
        .find(|(_, record)| {
            record
                .paths
                .iter()
                .any(|candidate| candidate.replace('\\', "/") == normalized)
        })
        .map(|(key, _)| key.as_str())
}

fn run_git(dir: &Path, args: &[&str], token: Option<&str>) -> Result<String, String> {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(target_os = "windows")]
    command.env("PATH", crate::modules::windows_env::effective_path());
    if let Some(token) = token.filter(|value| !value.trim().is_empty()) {
        for (key, value) in git_push_env(token.trim()) {
            command.env(key, value);
        }
    }
    let output = command
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if stderr.is_empty() { stdout } else { stderr })
    }
}

fn status_changes(porcelain: &str) -> Vec<String> {
    porcelain
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Parses `git rev-list --left-right --count HEAD...origin/branch`.
fn parse_ahead_behind(text: &str) -> (u64, u64) {
    let mut parts = text.split_whitespace();
    let ahead = parts
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let behind = parts
        .next()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    (ahead, behind)
}

async fn api_get(
    client: &reqwest::Client,
    url: &str,
    token: &str,
) -> Result<serde_json::Value, String> {
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", "Tarex-UI")
        .bearer_auth(token)
        .send()
        .await
        .map_err(|error| format!("GitHub request failed: {error}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub API returned {} for {}",
            response.status().as_u16(),
            url.split('?').next().unwrap_or(url)
        ));
    }
    let text = response
        .text()
        .await
        .map_err(|error| format!("GitHub response failed: {error}"))?;
    serde_json::from_str::<serde_json::Value>(&text)
        .map_err(|error| format!("GitHub response was not valid JSON: {error}"))
}

fn login_from_user(value: &serde_json::Value) -> Result<String, String> {
    let login = value
        .get("login")
        .and_then(|item| item.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    if !valid_login(&login) {
        return Err("GitHub returned an invalid account name".into());
    }
    Ok(login)
}

fn repo_from_json(account: &str, value: &serde_json::Value) -> Option<GithubRepoDto> {
    let name = value.get("name")?.as_str()?.to_string();
    if !valid_segment(&name) {
        return None;
    }
    let full_name = value
        .get("full_name")
        .and_then(|item| item.as_str())
        .unwrap_or(&name)
        .to_string();
    let clone_url = value
        .get("clone_url")
        .and_then(|item| item.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://github.com/{full_name}.git"));
    let default_branch = value
        .get("default_branch")
        .and_then(|item| item.as_str())
        .unwrap_or("main")
        .to_string();
    let private = value
        .get("private")
        .and_then(|item| item.as_bool())
        .unwrap_or(false);
    let local_path = local_repo_path(account, &name)
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    let cloned = !local_path.is_empty() && Path::new(&local_path).join(".git").is_dir();
    Some(GithubRepoDto {
        account: account.to_string(),
        name,
        full_name,
        clone_url,
        default_branch,
        private,
        local_path,
        cloned,
    })
}

fn parse_repo_list(account: &str, value: &serde_json::Value) -> Vec<GithubRepoDto> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| repo_from_json(account, item))
        .collect()
}

async fn fetch_repos(
    client: &reqwest::Client,
    token: &str,
    login: &str,
) -> Result<Vec<GithubRepoDto>, String> {
    let mut repos = Vec::new();
    for page in 1..=MAX_PAGES {
        let url = format!(
            "{GITHUB_API}/user/repos?per_page=100&affiliation=owner,collaborator,organization_member&sort=full_name&page={page}"
        );
        let value = api_get(client, &url, token).await?;
        let items = value.as_array().cloned().unwrap_or_default();
        let count = items.len();
        repos.extend(parse_repo_list(login, &value));
        if count < 100 {
            break;
        }
    }
    Ok(repos)
}

fn token_for(
    app: &tauri::AppHandle,
    secrets: &SecretsState,
    login: &str,
) -> Result<String, String> {
    secrets::internal_get(app, secrets, &token_account(login))?
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("GitHub account {login} is not connected"))
}

fn repo_root_for(path: &Path) -> Option<PathBuf> {
    let mut current = fs::canonicalize(path).ok()?;
    while !current.join(".git").exists() {
        if !current.pop() {
            return None;
        }
    }
    Some(current)
}

fn origin_identity(path: &Path) -> Option<(String, String)> {
    let remote = run_git(path, &["remote", "get-url", "origin"], None).ok()?;
    parse_github_remote(&remote)
}

/// Fast-forward pull that reports conflicts instead of overwriting files.
fn pull_inner(path: &Path, token: Option<&str>) -> Result<PullResult, String> {
    let root =
        repo_root_for(path).ok_or_else(|| format!("{} is not a Git repository", path.display()))?;
    let identity = origin_identity(&root).map(|(owner, name)| identity_key(&owner, &name));
    let porcelain = run_git(&root, &["status", "--porcelain"], None).unwrap_or_default();
    let local_changes = status_changes(&porcelain);
    let apply = |pulled: bool, updated: bool, conflict: bool, message: String| PullResult {
        path: root.to_string_lossy().into_owned(),
        identity: identity.clone(),
        pulled,
        updated,
        local_changes: local_changes.clone(),
        conflict,
        message,
    };
    if identity.is_none() {
        return Ok(apply(
            false,
            false,
            false,
            "The repository has no GitHub origin remote.".into(),
        ));
    }
    if let Err(error) = run_git(&root, &["fetch", "--prune", "origin"], token) {
        return Ok(apply(
            false,
            false,
            true,
            format!("Fetch from GitHub failed: {error}"),
        ));
    }
    let branch = run_git(&root, &["rev-parse", "--abbrev-ref", "HEAD"], None)
        .unwrap_or_else(|_| "HEAD".into());
    if branch.is_empty() || branch == "HEAD" {
        return Ok(apply(
            false,
            false,
            true,
            "The repository is on a detached HEAD. Check out a branch before pulling.".into(),
        ));
    }
    let counts = run_git(
        &root,
        &[
            "rev-list",
            "--left-right",
            "--count",
            &format!("HEAD...origin/{branch}"),
        ],
        None,
    )
    .unwrap_or_else(|_| "0\t0".into());
    let (ahead, behind) = parse_ahead_behind(&counts);
    if behind == 0 {
        let message = if ahead > 0 {
            format!("Local branch is ahead of GitHub by {ahead} commit(s).")
        } else {
            "Already up to date with GitHub.".into()
        };
        return Ok(apply(false, false, false, message));
    }
    if !local_changes.is_empty() {
        return Ok(apply(
            false,
            false,
            true,
            format!(
                "Local changes block the update from GitHub ({behind} incoming commit(s)). Resolve the conflict before pulling."
            ),
        ));
    }
    if ahead > 0 {
        return Ok(apply(
            false,
            false,
            true,
            format!(
                "Local and GitHub history diverged ({ahead} local, {behind} remote commit(s)). Resolve the conflict to continue."
            ),
        ));
    }
    match run_git(&root, &["pull", "--ff-only", "origin", &branch], token) {
        Ok(_) => Ok(apply(
            true,
            true,
            false,
            format!("Updated from GitHub ({behind} new commit(s))."),
        )),
        Err(error) => Ok(apply(
            false,
            false,
            true,
            format!("Pull from GitHub could not fast-forward: {error}"),
        )),
    }
}

fn copy_directory_inner(src: &Path, dst: &Path) -> Result<usize, String> {
    fs::create_dir_all(dst).map_err(|error| error.to_string())?;
    let mut copied = 0;
    for entry in fs::read_dir(src).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&from).map_err(|error| error.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copied += copy_directory_inner(&from, &to)?;
        } else if meta.is_file() {
            fs::copy(&from, &to).map_err(|error| error.to_string())?;
            copied += 1;
        }
    }
    Ok(copied)
}

#[tauri::command]
pub async fn github_manager_accounts(
    app: tauri::AppHandle,
) -> Result<Vec<GithubAccountDto>, String> {
    let accounts = read_accounts(&app)?;
    let repos = read_repos(&app)?;
    let mut out = Vec::new();
    for account in accounts.accounts {
        if !valid_login(&account.login) {
            continue;
        }
        let folder = match account_folder(&account.login) {
            Ok(folder) => folder,
            Err(_) => continue,
        };
        let repo_count = repos
            .identities
            .values()
            .filter(|record| record.account == account.login)
            .count();
        out.push(GithubAccountDto {
            login: account.login,
            folder: folder.to_string_lossy().into_owned(),
            repo_count,
        });
    }
    Ok(out)
}

/// Start the GitHub OAuth device flow. The caller supplies its OAuth app
/// client ID; the user visits the returned URL and enters `user_code`, while
/// the renderer polls `github_manager_device_poll` until a token is issued.
#[tauri::command]
pub async fn github_manager_device_start(client_id: String) -> Result<DeviceLoginStart, String> {
    let client_id = client_id.trim().to_string();
    if !valid_client_id(&client_id) {
        return Err(
            "Enter a valid GitHub OAuth app client ID (letters, digits, dot, - or _).".into(),
        );
    }
    let client = github_client()?;
    let body = format!("client_id={client_id}&scope={DEVICE_SCOPE}");
    let response = client
        .post(DEVICE_CODE_URL)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|error| format!("GitHub device sign-in request failed: {error}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "GitHub device sign-in returned {}",
            status.as_u16()
        ));
    }
    parse_device_login_start(&value)
}

/// Poll one step of the GitHub OAuth device flow.
#[tauri::command]
pub async fn github_manager_device_poll(
    client_id: String,
    device_code: String,
) -> Result<DeviceLoginPoll, String> {
    let client_id = client_id.trim().to_string();
    let device_code = device_code.trim().to_string();
    if !valid_client_id(&client_id) {
        return Err("invalid GitHub OAuth app client ID".into());
    }
    if !valid_device_code(&device_code) {
        return Err("invalid GitHub device code".into());
    }
    let client = github_client()?;
    let body = format!(
        "client_id={client_id}&device_code={device_code}&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
    );
    let response = client
        .post(DEVICE_TOKEN_URL)
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|error| format!("GitHub device sign-in request failed: {error}"))?;
    let text = response.text().await.unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    Ok(parse_device_login_poll(&value))
}

/// Connect a GitHub account: validate the token, store it in the OS keychain,
/// create `<Documents>/GitHub/<login>/` and remember the account.
#[tauri::command]
pub async fn github_manager_connect(
    app: tauri::AppHandle,
    secrets: State<'_, SecretsState>,
    token: String,
) -> Result<GithubAccountDto, String> {
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("a GitHub access token is required".into());
    }
    let client = github_client()?;
    let user = api_get(&client, &format!("{GITHUB_API}/user"), &token).await?;
    let login = login_from_user(&user)?;
    secrets::internal_set(&app, secrets.inner(), &token_account(&login), &token)?;
    let folder = account_folder(&login)?;
    let mut accounts = read_accounts(&app)?;
    if !accounts.accounts.iter().any(|item| item.login == login) {
        accounts.accounts.push(AccountRecord {
            login: login.clone(),
        });
        write_accounts(&app, &accounts)?;
    }
    audit::record(
        "github-manager",
        "allowed",
        &format!("connect account={login}"),
    );
    Ok(GithubAccountDto {
        login,
        folder: folder.to_string_lossy().into_owned(),
        repo_count: 0,
    })
}

#[tauri::command]
pub async fn github_manager_remove_account(
    app: tauri::AppHandle,
    secrets: State<'_, SecretsState>,
    login: String,
) -> Result<(), String> {
    if !valid_login(&login) {
        return Err("invalid GitHub account name".into());
    }
    let _ = secrets::internal_delete(&app, secrets.inner(), &token_account(&login));
    let mut accounts = read_accounts(&app)?;
    accounts.accounts.retain(|item| item.login != login);
    write_accounts(&app, &accounts)?;
    audit::record(
        "github-manager",
        "allowed",
        &format!("remove account={login}"),
    );
    Ok(())
}

/// List every repository visible to a connected account, with the local clone
/// path under `<Documents>/GitHub/<login>/`.
#[tauri::command]
pub async fn github_manager_list_repos(
    app: tauri::AppHandle,
    secrets: State<'_, SecretsState>,
    login: String,
) -> Result<Vec<GithubRepoDto>, String> {
    if !valid_login(&login) {
        return Err("invalid GitHub account name".into());
    }
    let token = token_for(&app, secrets.inner(), &login)?;
    let client = github_client()?;
    fetch_repos(&client, &token, &login).await
}

/// Clone missing repositories for the account and fast-forward the rest.
/// Never overwrites local changes; conflicts are reported per repository.
#[tauri::command]
pub async fn github_manager_sync_account(
    app: tauri::AppHandle,
    secrets: State<'_, SecretsState>,
    login: String,
) -> Result<SyncReport, String> {
    if !valid_login(&login) {
        return Err("invalid GitHub account name".into());
    }
    let token = token_for(&app, secrets.inner(), &login)?;
    let client = github_client()?;
    let repos = fetch_repos(&client, &token, &login).await?;
    let folder = account_folder(&login)?;
    let mut report = SyncReport {
        account: login.clone(),
        ..Default::default()
    };
    let mut registry = read_repos(&app)?;
    for repo in repos {
        let destination = local_repo_path(&login, &repo.name)?;
        let identity = identity_key(&login, &repo.name);
        if destination.join(".git").is_dir() {
            register_path(&mut registry, &identity, &login, &repo.name, &destination);
            match pull_inner(&destination, Some(&token)) {
                Ok(result) if result.conflict => report.conflicts.push(RepoSyncIssue {
                    repo: identity.clone(),
                    path: result.path,
                    message: result.message,
                    local_changes: result.local_changes,
                }),
                Ok(result) if result.updated => report.updated.push(identity),
                Ok(_) => report.up_to_date.push(identity),
                Err(error) => report.errors.push(format!("{identity}: {error}")),
            }
            continue;
        }
        if destination.exists() {
            report.errors.push(format!(
                "{identity}: {} already exists and is not a Git clone",
                destination.display()
            ));
            continue;
        }
        let name = repo.name.clone();
        let clone = run_git(&folder, &["clone", &repo.clone_url, &name], Some(&token));
        match clone {
            Ok(_) => {
                register_path(&mut registry, &identity, &login, &repo.name, &destination);
                report.cloned.push(identity);
            }
            Err(error) => report.errors.push(format!("{identity}: {error}")),
        }
    }
    write_repos(&app, &registry)?;
    let _ = app;
    audit::record(
        "github-manager",
        "allowed",
        &format!(
            "sync account={login} cloned={} updated={} conflicts={} errors={}",
            report.cloned.len(),
            report.updated.len(),
            report.conflicts.len(),
            report.errors.len()
        ),
    );
    Ok(report)
}

/// Pull one repository copy from GitHub. `path` can be the repository or a
/// folder inside it. Local changes and diverged history are reported as
/// conflicts, never overwritten.
#[tauri::command]
pub async fn github_manager_pull_path(
    app: tauri::AppHandle,
    secrets: State<'_, SecretsState>,
    path: String,
) -> Result<Option<PullResult>, String> {
    let candidate = PathBuf::from(&path);
    let Some(root) = repo_root_for(&candidate) else {
        return Ok(None);
    };
    if origin_identity(&root).is_none() {
        return Ok(None);
    }
    let accounts = read_accounts(&app)?;
    let token = origin_identity(&root)
        .map(|(owner, _)| owner)
        .filter(|owner| accounts.accounts.iter().any(|item| &item.login == owner))
        .and_then(|owner| {
            secrets::internal_get(&app, secrets.inner(), &token_account(&owner))
                .ok()
                .flatten()
        });
    let result = pull_inner(&root, token.as_deref())?;
    if result.conflict {
        audit::record(
            "github-manager",
            "denied",
            &format!("pull conflict path={}", result.path),
        );
    }
    Ok(Some(result))
}

/// Pull all tracked copies on app start. Skips copies whose folder is gone.
#[tauri::command]
pub async fn github_manager_sync_all(
    app: tauri::AppHandle,
    secrets: State<'_, SecretsState>,
) -> Result<Vec<PullResult>, String> {
    let registry = read_repos(&app)?;
    let mut results = Vec::new();
    for (identity, record) in &registry.identities {
        let token = secrets::internal_get(&app, secrets.inner(), &token_account(&record.account))
            .ok()
            .flatten();
        for path in &record.paths {
            let candidate = Path::new(path);
            if !candidate.is_dir() {
                continue;
            }
            let mut result = pull_inner(candidate, token.as_deref())?;
            if result.identity.is_none() {
                result.identity = Some(identity.clone());
            }
            results.push(result);
        }
    }
    Ok(results)
}

/// Resolve a pull conflict. `keep_local` leaves the copy unchanged,
/// `take_remote` resets it to GitHub after a native confirmation.
#[tauri::command]
pub async fn github_manager_resolve_conflict(
    app: tauri::AppHandle,
    secrets: State<'_, SecretsState>,
    path: String,
    strategy: String,
) -> Result<PullResult, String> {
    let root = repo_root_for(Path::new(&path)).ok_or_else(|| "not a Git repository".to_string())?;
    let (owner, name) = origin_identity(&root)
        .ok_or_else(|| "the repository has no GitHub origin remote".to_string())?;
    let identity = identity_key(&owner, &name);
    let token = secrets::internal_get(&app, secrets.inner(), &token_account(&owner))
        .ok()
        .flatten();
    if strategy == "keep_local" {
        audit::record(
            "github-manager",
            "allowed",
            &format!("resolve conflict keep_local identity={identity}"),
        );
        return Ok(PullResult {
            path: root.to_string_lossy().into_owned(),
            identity: Some(identity),
            pulled: false,
            updated: false,
            local_changes: Vec::new(),
            conflict: false,
            message: "Kept local changes. Nothing was overwritten.".into(),
        });
    }
    if strategy != "take_remote" {
        return Err("unknown conflict resolution strategy".into());
    }
    let branch = run_git(&root, &["rev-parse", "--abbrev-ref", "HEAD"], None)
        .unwrap_or_else(|_| "HEAD".into());
    if branch.is_empty() || branch == "HEAD" {
        return Err("check out a branch before taking the GitHub version".into());
    }
    let answer = app
        .dialog()
        .message(format!(
            "Discard the local changes in this copy and take the GitHub version?\\n\\nRepository: {identity}\\nFolder:\\n{}\\n\\nThe other copies and the GitHub repository are not changed.",
            root.display()
        ))
        .title("Take GitHub version")
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show_with_result();
    if answer != MessageDialogResult::Ok {
        audit::record(
            "github-manager",
            "denied",
            &format!("resolve conflict take_remote declined identity={identity}"),
        );
        return Err("conflict resolution was declined".into());
    }
    run_git(&root, &["fetch", "--prune", "origin"], token.as_deref())?;
    run_git(
        &root,
        &["reset", "--hard", &format!("origin/{branch}")],
        token.as_deref(),
    )?;
    run_git(&root, &["clean", "-fd"], token.as_deref())?;
    audit::record(
        "github-manager",
        "allowed",
        &format!("resolve conflict take_remote identity={identity}"),
    );
    Ok(PullResult {
        path: root.to_string_lossy().into_owned(),
        identity: Some(identity),
        pulled: true,
        updated: true,
        local_changes: Vec::new(),
        conflict: false,
        message: "Took the GitHub version in this copy.".into(),
    })
}

/// Duplicate a repository copy into another folder. The original stays in
/// place; both copies keep the same GitHub identity.
#[tauri::command]
pub async fn github_manager_duplicate_repo(
    app: tauri::AppHandle,
    registry: State<'_, WorkspaceRegistry>,
    source_path: String,
    destination_parent: String,
) -> Result<RepoCopy, String> {
    let source =
        fs::canonicalize(&source_path).map_err(|error| format!("{source_path}: {error}"))?;
    if !source.join(".git").is_dir() {
        return Err("the source folder is not a Git repository".into());
    }
    let parent = PathBuf::from(&destination_parent);
    if !parent.is_dir() {
        return Err("the destination folder does not exist".into());
    }
    let parent = fs::canonicalize(&parent).map_err(|error| error.to_string())?;
    let name = source
        .file_name()
        .ok_or_else(|| "the source folder has no name".to_string())?
        .to_string_lossy()
        .into_owned();
    let destination = parent.join(&name);
    if destination.exists() {
        return Err(format!("{} already exists", destination.display()));
    }
    let mut repos = read_repos(&app)?;
    let identity = find_identity_by_path(&repos, &source)
        .map(str::to_string)
        .or_else(|| origin_identity(&source).map(|(owner, repo)| identity_key(&owner, &repo)))
        .ok_or_else(|| "the repository has no GitHub identity".to_string())?;
    let (account, repo_name) = identity
        .split_once('/')
        .ok_or_else(|| "invalid repository identity".to_string())?;
    copy_directory_inner(&source, &destination)?;
    register_path(&mut repos, &identity, account, repo_name, &destination);
    write_repos(&app, &repos)?;
    let _ = registry.authorize(&destination);
    audit::record(
        "github-manager",
        "allowed",
        &format!(
            "duplicate identity={identity} source={} destination={}",
            source.display(),
            destination.display()
        ),
    );
    Ok(RepoCopy {
        identity,
        source: source.to_string_lossy().into_owned(),
        path: destination.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
pub async fn github_manager_identities(app: tauri::AppHandle) -> Result<Vec<IdentityDto>, String> {
    let repos = read_repos(&app)?;
    let mut out: Vec<IdentityDto> = repos
        .identities
        .into_iter()
        .map(|(identity, record)| IdentityDto {
            paths: record
                .paths
                .into_iter()
                .map(|path| PathStatus {
                    exists: Path::new(&path).is_dir(),
                    path,
                })
                .collect(),
            identity,
            account: record.account,
            name: record.name,
        })
        .collect();
    out.sort_by(|a, b| a.identity.cmp(&b.identity));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_and_repo_names_are_validated() {
        assert!(valid_login("octocat"));
        assert!(valid_login("octo-cat"));
        assert!(!valid_login(""));
        assert!(!valid_login("-octo"));
        assert!(!valid_login("octo cat"));
        assert!(!valid_login("octo/cat"));
        assert!(!valid_segment("../escape"));
        assert!(!valid_segment(""));
        assert!(valid_segment("repo.name"));
    }

    #[test]
    fn identity_key_combines_account_and_repo() {
        assert_eq!(identity_key("alice", "repo"), "alice/repo");
        assert_ne!(identity_key("alice", "repo"), identity_key("bob", "repo"));
    }

    #[test]
    fn parses_repo_list_and_local_paths() {
        let value = serde_json::json!([
            {
                "name": "repo-a",
                "full_name": "alice/repo-a",
                "clone_url": "https://github.com/alice/repo-a.git",
                "default_branch": "main",
                "private": false
            },
            { "name": "../bad" },
            { "full_name": "missing-name" }
        ]);
        let repos = parse_repo_list("alice", &value);
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0].account, "alice");
        assert_eq!(repos[0].name, "repo-a");
        assert_eq!(repos[0].clone_url, "https://github.com/alice/repo-a.git");
        assert!(repos[0].local_path.ends_with("GitHub/alice/repo-a"));
        assert!(!repos[0].cloned);
    }

    #[test]
    fn registry_tracks_multiple_copies_by_identity() {
        let mut repos = ReposFile::default();
        register_path(
            &mut repos,
            "alice/repo",
            "alice",
            "repo",
            Path::new("/tmp/a/repo"),
        );
        register_path(
            &mut repos,
            "alice/repo",
            "alice",
            "repo",
            Path::new("/tmp/b/repo"),
        );
        register_path(
            &mut repos,
            "alice/repo",
            "alice",
            "repo",
            Path::new("/tmp/a/repo"),
        );
        let record = repos.identities.get("alice/repo").expect("identity");
        assert_eq!(record.paths.len(), 2);
        assert_eq!(
            find_identity_by_path(&repos, Path::new("/tmp/b/repo")),
            Some("alice/repo")
        );
    }

    #[test]
    fn status_and_counts_are_parsed() {
        assert_eq!(
            status_changes(" M src/a.ts\n?? new.txt\n\n"),
            vec!["M src/a.ts".to_string(), "?? new.txt".to_string()]
        );
        assert!(status_changes("").is_empty());
        assert_eq!(parse_ahead_behind("2\t3\n"), (2, 3));
        assert_eq!(parse_ahead_behind("garbage"), (0, 0));
    }

    #[test]
    fn device_login_start_parses_github_response() {
        let value = serde_json::json!({
            "device_code": "abc123",
            "user_code": "ABCD-1234",
            "verification_uri": "https://github.com/login/device",
            "expires_in": 900,
            "interval": 5
        });
        let start = parse_device_login_start(&value).unwrap();
        assert_eq!(start.device_code, "abc123");
        assert_eq!(start.user_code, "ABCD-1234");
        assert_eq!(start.interval, 5);
        assert!(parse_device_login_start(&serde_json::json!({ "error": "unauthorized" })).is_err());
    }

    #[test]
    fn device_login_poll_covers_all_states() {
        assert_eq!(
            parse_device_login_poll(&serde_json::json!({ "error": "authorization_pending" })),
            DeviceLoginPoll::Pending
        );
        assert_eq!(
            parse_device_login_poll(&serde_json::json!({ "error": "slow_down" })),
            DeviceLoginPoll::SlowDown
        );
        assert_eq!(
            parse_device_login_poll(&serde_json::json!({ "error": "expired_token" })),
            DeviceLoginPoll::Expired
        );
        assert_eq!(
            parse_device_login_poll(&serde_json::json!({ "error": "access_denied" })),
            DeviceLoginPoll::Denied
        );
        assert_eq!(
            parse_device_login_poll(&serde_json::json!({ "access_token": "gho_abc" })),
            DeviceLoginPoll::Authorized {
                token: "gho_abc".into()
            }
        );
        assert!(matches!(
            parse_device_login_poll(&serde_json::json!({ "error": "boom" })),
            DeviceLoginPoll::Failed { .. }
        ));
    }

    #[test]
    fn device_login_validates_client_id_and_code() {
        assert!(valid_client_id("Iv1.abc123_-"));
        assert!(!valid_client_id(""));
        assert!(!valid_client_id("bad id"));
        assert!(!valid_client_id("bad&scope=repo"));
        assert!(valid_device_code("abc123"));
        assert!(!valid_device_code("bad code"));
    }

    #[test]
    fn duplicate_copies_files_and_keeps_source() {
        let base = std::env::temp_dir().join(format!("tarex-gh-copy-{}", std::process::id()));
        let source = base.join("source");
        let destination = base.join("destination");
        fs::create_dir_all(source.join(".git")).unwrap();
        fs::write(source.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(source.join("README.md"), "hello").unwrap();
        let copied = copy_directory_inner(&source, &destination).unwrap();
        assert_eq!(copied, 2);
        assert!(destination.join(".git/HEAD").is_file());
        assert!(source.join("README.md").is_file());
        let _ = fs::remove_dir_all(&base);
    }
}
