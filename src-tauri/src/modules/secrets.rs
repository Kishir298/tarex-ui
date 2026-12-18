//! Secret storage with platform-appropriate backends.
//!
//! - macOS: macOS Keychain (via `keyring` crate)
//! - Windows: Credential Manager (via `keyring` crate)
//! - Linux: a file in the app's local data dir, mode 0600. The default
//!   `keyring` backend on Linux is the Secret Service over D-Bus, which
//!   silently fails on systems without gnome-keyring/kwallet (and on the
//!   "login" collection not being created). For an open-source desktop
//!   app shipped via AppImage/deb/rpm, we cannot assume a keyring daemon
//!   exists. The file backend is the same approach Brave/Chromium fall
//!   back to in that scenario; user-only file permissions provide the
//!   isolation the secret-service collection would have otherwise.
//!
//! The frontend talks to `secrets_get`, `secrets_set`, `secrets_delete`,
//! and `secrets_get_all` — no platform branching in JS.
//!
//! All commands take `&AppHandle` so we can resolve the data directory
//! once via Tauri's path API.

use std::path::PathBuf;
use std::sync::Mutex;

use tauri::AppHandle;

const LEGACY_KEYRING_SERVICE: &str = "terax-ai";
/// Service the frontend addresses (`KEYRING_SERVICE` in `ai/config.ts`).
///
/// This is a hard allowlist: `keyring::Entry::new` will happily address any
/// service name, so without it a compromised webview could read other
/// applications' credential entries.
const KEYRING_SERVICE: &str = "tarex-ai";
/// A development instance keeps its own credential entries. It opts in through
/// the environment its launcher sets, so the renderer still addresses the same
/// `tarex-ai` name and the stable entries are never read or overwritten.
const DEV_KEYRING_SERVICE: &str = "tarex-ai-dev";
const ALLOWED_SERVICES: &[&str] = &[KEYRING_SERVICE, DEV_KEYRING_SERVICE];

fn in_dev_instance() -> bool {
    std::env::var("TAREX_SECRET_SERVICE").as_deref() == Ok(DEV_KEYRING_SERVICE)
}

fn resolve_service(service: String) -> String {
    if in_dev_instance() && service == KEYRING_SERVICE {
        DEV_KEYRING_SERVICE.to_owned()
    } else {
        service
    }
}
const KEYRING_ACCOUNTS: &[&str] = &[
    "openai-api-key",
    "anthropic-api-key",
    "google-api-key",
    "xai-api-key",
    "cerebras-api-key",
    "groq-api-key",
    "deepseek-api-key",
    "mistral-api-key",
    "openrouter-api-key",
    "openai-compatible-api-key",
    // GitHub integration: pull request creation and release listing.
    "github-token",
];

/// Rejects renderer-supplied credential addresses before they reach the
/// platform keyring.
///
/// The service is a closed list. Accounts are the fixed provider set plus the
/// `compat-<endpoint-id>-api-key` shape used for custom OpenAI-compatible
/// endpoints, bounded so a crafted id cannot smuggle the `::` key separator
/// the Linux store uses or grow without limit.
fn validate_credentials(service: &str, account: &str) -> Result<(), String> {
    validate_service(service)?;
    if !account_allowed(account) {
        return Err(format!("secrets account is not allowed: {account}"));
    }
    Ok(())
}

fn validate_service(service: &str) -> Result<(), String> {
    if !ALLOWED_SERVICES.contains(&service) {
        return Err(format!("secrets service is not allowed: {service}"));
    }
    Ok(())
}

fn github_account_allowed(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 39
        && !login.starts_with('-')
        && !login.ends_with('-')
        && login
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn account_allowed(account: &str) -> bool {
    if KEYRING_ACCOUNTS.contains(&account) {
        return true;
    }
    if let Some(login) = account.strip_prefix("github-token:") {
        return github_account_allowed(login);
    }
    let Some(rest) = account.strip_prefix("compat-") else {
        return false;
    };
    let Some(id) = rest.strip_suffix("-api-key") else {
        return false;
    };
    !id.is_empty()
        && id.len() <= 64
        && !id
            .chars()
            .any(|c| c == ':' || c == '/' || c == '\\' || c.is_control())
}

#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::fs;

#[derive(Default)]
pub struct SecretsState {
    #[cfg(target_os = "linux")]
    cache: Mutex<Option<HashMap<String, String>>>,
    #[cfg(not(target_os = "linux"))]
    _phantom: Mutex<()>,
}

#[cfg(target_os = "linux")]
pub(crate) fn key(service: &str, account: &str) -> String {
    format!("{}::{}", service, account)
}

#[cfg(target_os = "linux")]
fn store_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = crate::modules::shared_storage::storage_paths(app)?.local_data;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("secrets.json"))
}

#[cfg(target_os = "linux")]
fn read_store(app: &AppHandle) -> Result<HashMap<String, String>, String> {
    read_store_at(&store_path(app)?)
}

#[cfg(target_os = "linux")]
pub(crate) fn read_store_at(path: &std::path::Path) -> Result<HashMap<String, String>, String> {
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    serde_json::from_slice::<HashMap<String, String>>(&bytes).map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
fn write_store(app: &AppHandle, map: &HashMap<String, String>) -> Result<(), String> {
    write_store_at(&store_path(app)?, map)
}

#[cfg(target_os = "linux")]
pub(crate) fn write_store_at(
    path: &std::path::Path,
    map: &HashMap<String, String>,
) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(map).map_err(|e| e.to_string())?;

    // 0600: only the owning user can read or write the secrets file.
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn with_store<F, R>(app: &AppHandle, state: &SecretsState, f: F) -> Result<R, String>
where
    F: FnOnce(&mut HashMap<String, String>) -> R,
{
    let mut guard = state.cache.lock().map_err(|e| e.to_string())?;
    if guard.is_none() {
        *guard = Some(read_store(app)?);
    }
    let map = guard.as_mut().expect("cache initialized above");
    Ok(f(map))
}

#[cfg(not(target_os = "linux"))]
fn entry(service: &str, account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(service, account).map_err(|e| e.to_string())
}

pub fn legacy_credentials_available(legacy_local_dirs: &[PathBuf]) -> bool {
    #[cfg(target_os = "linux")]
    {
        legacy_local_dirs.iter().any(|dir| {
            read_store_at(&dir.join("secrets.json"))
                .map(|map| {
                    map.keys()
                        .any(|key| key.starts_with(&format!("{LEGACY_KEYRING_SERVICE}::")))
                })
                .unwrap_or(false)
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = legacy_local_dirs;
        KEYRING_ACCOUNTS.iter().any(|account| {
            keyring::Entry::new(LEGACY_KEYRING_SERVICE, account)
                .ok()
                .and_then(|entry| entry.get_password().ok())
                .is_some_and(|value| !value.is_empty())
        })
    }
}

fn custom_endpoint_accounts(data: &std::path::Path) -> Vec<String> {
    let path = data.join("tarex-settings.json");
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Vec::new();
    };
    value
        .get("customEndpoints")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
        .filter_map(|endpoint| endpoint.get("id").and_then(|value| value.as_str()))
        .map(|id| format!("compat-{id}-api-key"))
        .collect()
}

fn copy_legacy_credentials(
    app: &AppHandle,
    state: &tauri::State<'_, SecretsState>,
    skip: bool,
) -> Result<usize, String> {
    if skip {
        return Ok(0);
    }
    let paths = crate::modules::shared_storage::storage_paths(app)?;
    let mut accounts = KEYRING_ACCOUNTS
        .iter()
        .map(|account| (*account).to_string())
        .collect::<Vec<_>>();
    accounts.extend(custom_endpoint_accounts(&paths.data));

    #[cfg(target_os = "linux")]
    {
        let mut legacy = HashMap::new();
        for dir in crate::modules::shared_storage::legacy_local_data_dirs(app)? {
            if let Ok(map) = read_store_at(&dir.join("secrets.json")) {
                for (key, value) in map {
                    if let Some(account) = key.strip_prefix(&format!("{LEGACY_KEYRING_SERVICE}::"))
                    {
                        legacy.insert(account.to_string(), value);
                    }
                }
            }
        }
        if legacy.is_empty() {
            return Ok(0);
        }
        let mut imported = 0;
        with_store(app, state, |map| {
            for (account, value) in legacy {
                let destination = key("tarex-ai", &account);
                if !map.contains_key(&destination) && !value.is_empty() {
                    map.insert(destination, value);
                    imported += 1;
                }
            }
        })?;
        if imported > 0 {
            let snapshot = {
                let guard = state.cache.lock().map_err(|e| e.to_string())?;
                guard.as_ref().cloned().unwrap_or_default()
            };
            write_store(app, &snapshot)?;
        }
        Ok(imported)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        let mut imported = 0;
        for account in accounts {
            let Ok(old) = keyring::Entry::new(LEGACY_KEYRING_SERVICE, &account) else {
                continue;
            };
            let Ok(value) = old.get_password() else {
                continue;
            };
            if value.is_empty() {
                continue;
            }
            let Ok(destination) = keyring::Entry::new("tarex-ai", &account) else {
                continue;
            };
            if destination.get_password().is_ok() {
                continue;
            }
            if destination.set_password(&value).is_ok() {
                imported += 1;
            }
        }
        Ok(imported)
    }
}

#[tauri::command]
pub async fn legacy_import_credentials(
    app: AppHandle,
    state: tauri::State<'_, SecretsState>,
    skip: bool,
) -> Result<usize, String> {
    let result = copy_legacy_credentials(&app, &state, skip);
    if result.is_ok() {
        crate::modules::shared_storage::mark_credentials_handled(&app)?;
    }
    result
}

/// Internal credential helpers for native modules that need a secret without
/// routing it through the renderer. They use the same service resolution and
/// account allowlist as the commands.
pub(crate) fn internal_get(
    app: &AppHandle,
    state: &SecretsState,
    account: &str,
) -> Result<Option<String>, String> {
    let service = resolve_service(KEYRING_SERVICE.to_string());
    validate_credentials(&service, account)?;
    #[cfg(target_os = "linux")]
    {
        let key = key(&service, account);
        with_store(app, state, |m| m.get(&key).cloned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        let e = entry(&service, account)?;
        match e.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }
}

pub(crate) fn internal_set(
    app: &AppHandle,
    state: &SecretsState,
    account: &str,
    password: &str,
) -> Result<(), String> {
    let service = resolve_service(KEYRING_SERVICE.to_string());
    validate_credentials(&service, account)?;
    #[cfg(target_os = "linux")]
    {
        let key = key(&service, account);
        with_store(app, state, |m| {
            m.insert(key, password.to_string());
        })?;
        let snapshot = {
            let guard = state.cache.lock().map_err(|e| e.to_string())?;
            guard.as_ref().cloned().unwrap_or_default()
        };
        write_store(app, &snapshot)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        let e = entry(&service, account)?;
        e.set_password(password).map_err(|e| e.to_string())
    }
}

pub(crate) fn internal_delete(
    app: &AppHandle,
    state: &SecretsState,
    account: &str,
) -> Result<(), String> {
    let service = resolve_service(KEYRING_SERVICE.to_string());
    validate_credentials(&service, account)?;
    #[cfg(target_os = "linux")]
    {
        let key = key(&service, account);
        with_store(app, state, |m| {
            m.remove(&key);
        })?;
        let snapshot = {
            let guard = state.cache.lock().map_err(|e| e.to_string())?;
            guard.as_ref().cloned().unwrap_or_default()
        };
        write_store(app, &snapshot)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        let e = entry(&service, account)?;
        match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}

#[tauri::command]
pub async fn secrets_get(
    app: AppHandle,
    state: tauri::State<'_, SecretsState>,
    service: String,
    account: String,
) -> Result<Option<String>, String> {
    let service = resolve_service(service);
    validate_credentials(&service, &account)?;
    #[cfg(target_os = "linux")]
    {
        let _ = state; // capture
        let key = key(&service, &account);
        with_store(&app, &state, |m| m.get(&key).cloned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        let e = entry(&service, &account)?;
        match e.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }
}

#[tauri::command]
pub async fn secrets_set(
    app: AppHandle,
    state: tauri::State<'_, SecretsState>,
    service: String,
    account: String,
    password: String,
) -> Result<(), String> {
    let service = resolve_service(service);
    validate_credentials(&service, &account)?;
    #[cfg(target_os = "linux")]
    {
        let key = key(&service, &account);
        with_store(&app, &state, |m| {
            m.insert(key, password);
        })?;
        let snapshot = {
            let guard = state.cache.lock().map_err(|e| e.to_string())?;
            guard.as_ref().cloned().unwrap_or_default()
        };
        write_store(&app, &snapshot)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        let e = entry(&service, &account)?;
        e.set_password(&password).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn secrets_delete(
    app: AppHandle,
    state: tauri::State<'_, SecretsState>,
    service: String,
    account: String,
) -> Result<(), String> {
    let service = resolve_service(service);
    validate_credentials(&service, &account)?;
    #[cfg(target_os = "linux")]
    {
        let key = key(&service, &account);
        with_store(&app, &state, |m| {
            m.remove(&key);
        })?;
        let snapshot = {
            let guard = state.cache.lock().map_err(|e| e.to_string())?;
            guard.as_ref().cloned().unwrap_or_default()
        };
        write_store(&app, &snapshot)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        let e = entry(&service, &account)?;
        match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    use tempfile::TempDir;

    #[test]
    fn key_format_is_service_double_colon_account() {
        assert_eq!(key("openai", "alice"), "openai::alice");
        assert_eq!(key("", ""), "::");
    }

    #[test]
    fn read_store_at_missing_path_is_empty() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("nope.json");
        let map = read_store_at(&p).unwrap();
        assert!(map.is_empty());
    }

    #[test]
    fn write_then_read_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        let mut m = HashMap::new();
        m.insert(key("svc", "alice"), "p1".into());
        m.insert(key("svc", "bob"), "p2".into());

        write_store_at(&p, &m).unwrap();
        let loaded = read_store_at(&p).unwrap();
        assert_eq!(loaded, m);
    }

    #[test]
    fn write_uses_mode_0600() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        write_store_at(&p, &HashMap::new()).unwrap();

        let mode = fs::metadata(&p).unwrap().mode() & 0o777;
        assert_eq!(mode, 0o600, "secrets file must be user-only readable");
    }

    #[test]
    fn write_does_not_leave_tmp_file_on_success() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        write_store_at(&p, &HashMap::new()).unwrap();

        let tmp_path = p.with_extension("json.tmp");
        assert!(
            !tmp_path.exists(),
            "tmp file must be renamed away on success"
        );
    }

    #[test]
    fn write_overwrites_existing_atomically() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");

        let mut first = HashMap::new();
        first.insert("a".into(), "1".into());
        write_store_at(&p, &first).unwrap();

        let mut second = HashMap::new();
        second.insert("b".into(), "2".into());
        write_store_at(&p, &second).unwrap();

        let loaded = read_store_at(&p).unwrap();
        assert_eq!(loaded, second);
        assert!(!loaded.contains_key("a"));
    }

    #[test]
    fn read_store_at_garbage_file_errors() {
        let tmp = TempDir::new().unwrap();
        let p = tmp.path().join("secrets.json");
        fs::write(&p, b"not json").unwrap();
        assert!(read_store_at(&p).is_err());
    }
}

/// Batch read — single IPC roundtrip for the cold-boot fan-out.
#[tauri::command]
pub async fn secrets_get_all(
    app: AppHandle,
    state: tauri::State<'_, SecretsState>,
    service: String,
    accounts: Vec<String>,
) -> Result<Vec<Option<String>>, String> {
    validate_service(&service)?;
    for account in &accounts {
        validate_credentials(&service, account)?;
    }
    #[cfg(target_os = "linux")]
    {
        with_store(&app, &state, |m| {
            accounts
                .iter()
                .map(|a| m.get(&key(&service, a)).cloned())
                .collect()
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, state);
        Ok(accounts
            .into_iter()
            .map(|a| {
                keyring::Entry::new(&service, &a)
                    .ok()
                    .and_then(|e| e.get_password().ok())
            })
            .collect())
    }
}

#[cfg(test)]
mod credential_allowlist_tests {
    use super::*;

    #[test]
    fn accepts_every_fixed_provider_account() {
        for account in KEYRING_ACCOUNTS {
            validate_credentials(KEYRING_SERVICE, account)
                .unwrap_or_else(|e| panic!("{account} must be allowed: {e}"));
        }
    }

    #[test]
    fn accepts_custom_endpoint_accounts() {
        for id in ["a1b2c3d4", "my-endpoint_1", "x.y"] {
            let account = format!("compat-{id}-api-key");
            validate_credentials(KEYRING_SERVICE, &account)
                .unwrap_or_else(|e| panic!("{account} must be allowed: {e}"));
        }
    }

    #[test]
    fn rejects_other_services() {
        for service in ["terax-ai", "com.apple.safari", "", "tarex-ai "] {
            let error = validate_credentials(service, "openai-api-key").unwrap_err();
            assert!(error.contains("service is not allowed"), "got: {error}");
        }
    }

    #[test]
    fn rejects_accounts_outside_the_allowlist() {
        for account in ["", "openai", "admin", "compat-api-key", "compat--api-key"] {
            let error = validate_credentials(KEYRING_SERVICE, account).unwrap_err();
            assert!(
                error.contains("account is not allowed"),
                "{account:?} must be refused, got: {error}"
            );
        }
    }

    #[test]
    fn rejects_accounts_that_could_inject_the_key_separator() {
        for account in [
            "compat-a::b-api-key",
            "compat-a/b-api-key",
            "compat-a\\b-api-key",
            "compat-a\u{7}-api-key",
        ] {
            let error = validate_credentials(KEYRING_SERVICE, account).unwrap_err();
            assert!(
                error.contains("account is not allowed"),
                "{account:?} must be refused, got: {error}"
            );
        }
    }

    #[test]
    fn rejects_overlong_compat_ids() {
        let account = format!("compat-{}-api-key", "a".repeat(65));
        let error = validate_credentials(KEYRING_SERVICE, &account).unwrap_err();
        assert!(error.contains("account is not allowed"), "got: {error}");
    }
}
