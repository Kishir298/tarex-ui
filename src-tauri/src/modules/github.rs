//! In-app GitHub integration for Tarex UI.
//!
//! Remote actions (push + pull request) never run silently: the user confirms
//! in a native dialog, and the repository must be the authorized Tarex source
//! checkout. The renderer supplies a title and description for the pull
//! request; the token is stored in the OS keychain as the `github-token`
//! account and is never logged or written to the audit trail.

use std::process::Command;

use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

use crate::modules::audit;
use crate::modules::dev_codespace::{
    cleanup_active_codespace, deploy_conflicts, now_millis, read_metadata, write_metadata,
    DevCodespaceState,
};
use crate::modules::dev_workspace::canonical_source;
use crate::modules::workspace::WorkspaceRegistry;

const GITHUB_API: &str = "https://api.github.com";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubRepoInfo {
    pub owner: String,
    pub name: String,
    pub remote: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubRelease {
    pub tag_name: String,
    pub name: String,
    pub prerelease: bool,
    pub draft: bool,
    pub html_url: String,
    pub published_at: Option<String>,
    pub body: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubPrResult {
    pub number: u64,
    pub html_url: String,
    pub branch: String,
}

pub(crate) fn valid_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value != "."
        && value != ".."
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Parses the common GitHub remote spellings into `owner/name`.
pub(crate) fn parse_github_remote(remote: &str) -> Option<(String, String)> {
    let trimmed = remote.trim().trim_end_matches('/');
    let without_git = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    let rest = without_git
        .strip_prefix("https://github.com/")
        .or_else(|| without_git.strip_prefix("http://github.com/"))
        .or_else(|| without_git.strip_prefix("git@github.com:"))
        .or_else(|| without_git.strip_prefix("ssh://git@github.com/"))?;
    let mut parts = rest.split('/');
    let owner = parts.next()?;
    let name = parts.next()?;
    if parts.next().is_some() || !valid_segment(owner) || !valid_segment(name) {
        return None;
    }
    Some((owner.to_string(), name.to_string()))
}

pub(crate) fn git_command(repo_root: &std::path::Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.current_dir(repo_root).args(args);
    #[cfg(target_os = "windows")]
    command.env("PATH", crate::modules::windows_env::effective_path());
    command
}

pub(crate) fn git_output(repo_root: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let output = git_command(repo_root, args)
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

pub(crate) fn git_push_env(token: &str) -> Vec<(String, String)> {
    let credentials = base64_encode(format!("x-access-token:{token}").as_bytes());
    vec![
        ("GIT_CONFIG_COUNT".into(), "1".into()),
        (
            "GIT_CONFIG_KEY_0".into(),
            "http.https://github.com/.extraheader".into(),
        ),
        (
            "GIT_CONFIG_VALUE_0".into(),
            format!("AUTHORIZATION: basic {credentials}"),
        ),
    ]
}

pub(crate) fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub(crate) fn github_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("Tarex-UI")
        .build()
        .map_err(|error| error.to_string())
}

fn slugify(title: &str) -> String {
    let mut slug = String::new();
    let mut last_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !slug.is_empty() {
            slug.push('-');
            last_dash = true;
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "changes".to_string()
    } else {
        trimmed
    }
}

fn resolve_repo(repo_root: &std::path::Path) -> Result<GithubRepoInfo, String> {
    let remote = git_output(repo_root, &["remote", "get-url", "origin"])
        .map_err(|error| format!("the repository has no origin remote: {error}"))?;
    let (owner, name) = parse_github_remote(&remote)
        .ok_or_else(|| format!("origin is not a GitHub repository: {remote}"))?;
    Ok(GithubRepoInfo {
        owner,
        name,
        remote,
    })
}

/// Resolve the GitHub owner and name from the checkout's `origin` remote.
#[tauri::command]
pub async fn github_repo_info(
    repo_root: String,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<GithubRepoInfo, String> {
    let root = crate::modules::workspace::ensure_authorized_path(
        registry.inner(),
        std::path::Path::new(&repo_root),
    )?;
    tauri::async_runtime::spawn_blocking(move || resolve_repo(&root))
        .await
        .map_err(|error| error.to_string())?
}

/// List recent GitHub releases for a repository. Public releases work without
/// a token; a token raises the rate limit.
#[tauri::command]
pub async fn github_list_releases(
    owner: String,
    repo: String,
    token: Option<String>,
) -> Result<Vec<GithubRelease>, String> {
    if !valid_segment(&owner) || !valid_segment(&repo) {
        return Err("invalid GitHub repository name".into());
    }
    let client = github_client()?;
    let mut request = client
        .get(format!(
            "{GITHUB_API}/repos/{owner}/{repo}/releases?per_page=20"
        ))
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(token) = token.filter(|value| !value.trim().is_empty()) {
        request = request.bearer_auth(token.trim());
    }
    let response = request.send().await.map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub API returned {}",
            response.status().as_u16()
        ));
    }
    let text = response.text().await.map_err(|error| error.to_string())?;
    let values: Vec<serde_json::Value> =
        serde_json::from_str(&text).map_err(|error| error.to_string())?;
    Ok(values
        .into_iter()
        .map(|value| GithubRelease {
            tag_name: value
                .get("tag_name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            name: value
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            prerelease: value
                .get("prerelease")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            draft: value
                .get("draft")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            html_url: value
                .get("html_url")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            published_at: value
                .get("published_at")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            body: value
                .get("body")
                .and_then(|v| v.as_str())
                .map(str::to_string),
        })
        .collect())
}

struct PrInput {
    repo_root: std::path::PathBuf,
    codespace_root: std::path::PathBuf,
    title: String,
    description: String,
    token: String,
    branch: String,
    baseline: std::collections::BTreeMap<String, u64>,
}

fn branch_exists(root: &std::path::Path, branch: &str) -> Result<bool, String> {
    let status = git_command(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .status()
    .map_err(|error| error.to_string())?;
    Ok(status.success())
}

fn current_branch(root: &std::path::Path) -> Result<String, String> {
    git_output(root, &["rev-parse", "--abbrev-ref", "HEAD"])
}

/// Prepares the source checkout, commits the codespace changes and pushes the
/// branch. When `resumed_branch` is set, the existing branch from a failed
/// pull request attempt is reused instead of creating a new branch.
fn prepare_and_push(
    input: &PrInput,
    resumed_branch: Option<&str>,
    on_branch: impl FnOnce(&str) -> Result<(), String>,
) -> Result<String, String> {
    let root = &input.repo_root;
    let inside = git_output(root, &["rev-parse", "--is-inside-work-tree"])?;
    if inside != "true" {
        return Err("the source checkout is not a git repository".into());
    }
    let conflicts = deploy_conflicts(&input.codespace_root, root, &input.baseline)?;
    if !conflicts.is_empty() {
        return Err(format!(
            "the source checkout has conflicting changes since the codespace started: {}. Resolve them in the Developer window before submitting a pull request.",
            conflicts.join(", ")
        ));
    }
    // Fail before changing branch when the tree has unrelated edits: the PR
    // must contain only the codespace changes.
    let dirty = git_output(root, &["status", "--porcelain"])?;
    if !dirty.is_empty() {
        return Err(
            "the source checkout has uncommitted changes. Commit or stash them before submitting a pull request."
                .into(),
        );
    }
    let branch = match resumed_branch {
        Some(branch) => {
            if !branch_exists(root, branch)? {
                return Err(format!(
                    "the previous pull request branch {branch} no longer exists in the source checkout"
                ));
            }
            if current_branch(root)? != branch {
                git_output(root, &["checkout", branch])?;
            }
            branch.to_string()
        }
        None => {
            git_output(root, &["checkout", "-b", &input.branch])?;
            input.branch.clone()
        }
    };
    if let Err(error) =
        crate::modules::dev_codespace::deploy_codespace_to_source(&input.codespace_root, root)
    {
        if resumed_branch.is_none() {
            let _ = git_output(root, &["checkout", "-"]);
            let _ = git_output(root, &["branch", "-D", &branch]);
        }
        return Err(error);
    }
    git_output(root, &["add", "-A"])?;
    let staged = git_command(root, &["diff", "--cached", "--quiet"])
        .status()
        .map_err(|error| error.to_string())?;
    let has_changes = !staged.success();
    if !has_changes && resumed_branch.is_none() {
        let _ = git_output(root, &["checkout", "-"]);
        let _ = git_output(root, &["branch", "-D", &branch]);
        return Err("the codespace has no changes compared with the source checkout".into());
    }
    on_branch(&branch)?;
    if has_changes {
        let mut commit_args = vec!["commit", "-m", input.title.as_str()];
        if !input.description.trim().is_empty() {
            commit_args.push("-m");
            commit_args.push(input.description.as_str());
        }
        if let Err(error) = git_output(root, &commit_args) {
            return Err(format!("could not commit the changes: {error}"));
        }
    }
    let env = git_push_env(&input.token);
    let mut push = git_command(root, &["push", "--set-upstream", "origin", &branch]);
    for (key, value) in env {
        push.env(key, value);
    }
    let output = push.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!("could not push branch {branch}: {stderr}"));
    }
    Ok(branch)
}

/// Deploy the codespace changes onto a new branch, push it, and open a pull
/// request against the configured base branch. The user must provide a title
/// and description, and confirms the native prompt before anything is pushed.
#[tauri::command]
pub async fn github_submit_pr(
    app: AppHandle,
    state: tauri::State<'_, DevCodespaceState>,
    repo_root: String,
    title: String,
    description: String,
    base: Option<String>,
    token: String,
) -> Result<GithubPrResult, String> {
    let title = title.trim().to_string();
    let description = description.trim().to_string();
    if title.is_empty() {
        return Err("a pull request title is required".into());
    }
    if title.len() > 256 {
        return Err("the pull request title is too long".into());
    }
    if description.is_empty() {
        return Err("a pull request description is required".into());
    }
    if description.len() > 20_000 {
        return Err("the pull request description is too long".into());
    }
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("a GitHub token is required to open a pull request".into());
    }
    let base = base
        .unwrap_or_else(|| "main".to_string())
        .trim()
        .to_string();
    if base.is_empty()
        || base.starts_with('-')
        || base.len() > 100
        || !base
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
    {
        return Err("invalid base branch".into());
    }
    let source = canonical_source(&repo_root)?;
    let codespace = crate::modules::dev_workspace::dev_root(&app)?.join("codespace");
    if !codespace.is_dir() {
        return Err("Start the development environment first.".into());
    }
    let repo = {
        let root = source.clone();
        tauri::async_runtime::spawn_blocking(move || resolve_repo(&root))
            .await
            .map_err(|error| error.to_string())??
    };
    let metadata = read_metadata(&app);
    let baseline = metadata.baseline.clone();
    let pending_branch = metadata
        .pending_pr_branch
        .filter(|branch| !branch.is_empty());
    let branch = pending_branch
        .clone()
        .unwrap_or_else(|| format!("tarex-dev/{}-{}", slugify(&title), now_millis()));
    let resume_note = if pending_branch.is_some() {
        "A previous pull request attempt failed after this branch was pushed. This retry reuses that branch."
    } else {
        "This commits the codespace changes to the source checkout, pushes the branch to origin, and creates the pull request."
    };

    let answer = app
        .dialog()
        .message(format!(
            "Open a pull request in {}/{}?\n\nBranch:\n{branch}\n\nTitle:\n{title}\n\n{resume_note}",
            repo.owner, repo.name
        ))
        .title("Submit pull request")
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show_with_result();
    if answer != MessageDialogResult::Ok {
        audit::record(
            "github-pr",
            "denied",
            &format!("title={title} repo={}", repo.name),
        );
        return Err("pull request submission was declined".into());
    }
    let lock = state.lock_handle();
    let app_for_prepare = app.clone();
    let input = PrInput {
        repo_root: source,
        codespace_root: codespace,
        title: title.clone(),
        description: description.clone(),
        token: token.clone(),
        branch: branch.clone(),
        baseline,
    };
    let resumed_for_prepare = pending_branch.clone();
    let branch = tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock.lock().map_err(|error| error.to_string())?;
        prepare_and_push(&input, resumed_for_prepare.as_deref(), |branch| {
            let mut metadata = read_metadata(&app_for_prepare);
            metadata.pending_pr_branch = Some(branch.to_string());
            write_metadata(&app_for_prepare, &metadata)
        })
    })
    .await
    .map_err(|error| error.to_string())??;

    let client = github_client()?;
    let payload = serde_json::to_vec(&serde_json::json!({
        "title": title,
        "body": description,
        "head": branch,
        "base": base,
    }))
    .map_err(|error| error.to_string())?;
    let response = client
        .post(format!(
            "{GITHUB_API}/repos/{}/{}/pulls",
            repo.owner, repo.name
        ))
        .header("Accept", "application/vnd.github+json")
        .header("Content-Type", "application/json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .bearer_auth(&token)
        .body(payload)
        .send()
        .await
        .map_err(|error| {
            format!(
                "branch {branch} was pushed, but the pull request request failed: {error}. Press Submit pull request again to resume this branch."
            )
        })?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let body: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if !status.is_success() {
        let message = body
            .get("message")
            .and_then(|value| value.as_str())
            .unwrap_or("GitHub rejected the pull request");
        return Err(format!(
            "branch {branch} was pushed, but the pull request failed: {message}. Press Submit pull request again to resume this branch."
        ));
    }
    let clear_branch = branch.clone();
    let app_for_clear = app.clone();
    let clear_lock = state.lock_handle();
    if let Err(error) = tauri::async_runtime::spawn_blocking(move || {
        let _guard = clear_lock.lock().map_err(|error| error.to_string())?;
        let mut metadata = read_metadata(&app_for_clear);
        if metadata.pending_pr_branch.as_deref() == Some(clear_branch.as_str()) {
            metadata.pending_pr_branch = None;
            let _ = write_metadata(&app_for_clear, &metadata);
        }
        let _ = cleanup_active_codespace(&app_for_clear);
        Ok::<(), String>(())
    })
    .await
    {
        log::warn!("could not clean up the codespace after the pull request: {error}");
    }
    let number = body
        .get("number")
        .and_then(|value| value.as_u64())
        .unwrap_or_default();
    let html_url = body
        .get("html_url")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    audit::record(
        "github-pr",
        "allowed",
        &format!(
            "opened pr #{number} owner={} repo={} branch={branch}",
            repo.owner, repo.name
        ),
    );
    Ok(GithubPrResult {
        number,
        html_url,
        branch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_github_remote_urls() {
        for remote in [
            "https://github.com/Kishir298/tarex-ui.git",
            "https://github.com/Kishir298/tarex-ui",
            "https://github.com/Kishir298/tarex-ui/",
            "git@github.com:Kishir298/tarex-ui.git",
            "ssh://git@github.com/Kishir298/tarex-ui.git",
        ] {
            assert_eq!(
                parse_github_remote(remote),
                Some(("Kishir298".to_string(), "tarex-ui".to_string())),
                "failed for {remote}"
            );
        }
    }

    #[test]
    fn refuses_non_github_and_malformed_remotes() {
        for remote in [
            "",
            "https://gitlab.com/owner/repo.git",
            "https://github.com/owner",
            "https://github.com/owner/repo/extra",
            "https://github.com/../repo",
            "git@github.com:owner/repo",
        ] {
            if remote == "git@github.com:owner/repo" {
                assert_eq!(
                    parse_github_remote(remote),
                    Some(("owner".to_string(), "repo".to_string()))
                );
            } else {
                assert!(parse_github_remote(remote).is_none(), "accepted {remote}");
            }
        }
    }

    #[test]
    fn slugify_produces_safe_branch_segments() {
        assert_eq!(slugify("Fix Smart App Control!"), "fix-smart-app-control");
        assert_eq!(slugify("   "), "changes");
        assert!(slugify(&"a".repeat(200)).len() <= 40);
    }

    #[test]
    fn base64_encodes_github_basic_auth() {
        assert_eq!(
            base64_encode(b"x-access-token:abc"),
            "eC1hY2Nlc3MtdG9rZW46YWJj"
        );
        assert_eq!(base64_encode(b"a"), "YQ==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert_eq!(base64_encode(b"abc"), "YWJj");
    }

    #[test]
    fn valid_segments_reject_traversal() {
        assert!(valid_segment("Kishir298"));
        assert!(valid_segment("tarex-ui"));
        assert!(!valid_segment(".."));
        assert!(!valid_segment("a/b"));
        assert!(!valid_segment(""));
    }
}
