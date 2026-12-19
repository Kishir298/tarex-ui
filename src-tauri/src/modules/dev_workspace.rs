//! Isolated development instance for building and launching Tarex itself.
//!
//! Everything the development workflow creates lives under one root inside the
//! app data directory: the build target, the run data, the log and the build
//! config. The dev build carries its own bundle identifier and its own keychain
//! service, so saving, building or launching it can never replace or reconfigure
//! the installed stable app. Save, build and publish stay separate actions:
//! there is deliberately no publish command here, and no git operation.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::modules::audit;

const DEV_IDENTIFIER: &str = "io.github.kishir298.tarex-ui.dev";
const DEV_PRODUCT_NAME: &str = "Tarex UI Development";
pub(crate) const DEV_SECRET_SERVICE: &str = "tarex-ai-dev";
const ROOT_DIR: &str = "development";
const CONFIG_FILE: &str = "tauri.dev.conf.json";
const WORKSPACE_FILE: &str = "workspace.json";
const LOG_FILE: &str = "build.log";
const TARGET_DIR: &str = "target";
const DATA_DIR: &str = "data";
const LOG_TAIL_LINES: usize = 40;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevWorkspaceStatus {
    pub root: String,
    pub source: Option<String>,
    pub target: String,
    pub config: String,
    pub log: String,
    pub building: bool,
    pub exit_code: Option<i32>,
    pub artifact: Option<String>,
    pub log_tail: Vec<String>,
}

#[derive(Default)]
struct Inner {
    source: Option<PathBuf>,
    building: bool,
    exit_code: Option<i32>,
}

#[derive(Default)]
pub struct DevWorkspaceState {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Serialize, Deserialize)]
struct SavedWorkspace {
    source: String,
}

pub(crate) fn dev_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    // The isolated Developer process runs with its own data directory, so the
    // dev root is passed through explicitly to keep pointing at the same
    // codespace and preserved environments.
    if let Some(configured) = std::env::var_os("TAREX_DEV_ROOT") {
        if !configured.is_empty() {
            return Ok(PathBuf::from(configured));
        }
    }
    let data = crate::modules::shared_storage::data_dir(app)?;
    Ok(data.join(ROOT_DIR))
}

fn root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    dev_root(app)
}

pub(crate) fn canonical_source(source: &str) -> Result<PathBuf, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("a source repository path is required".into());
    }
    let path = fs::canonicalize(trimmed).map_err(|error| format!("{trimmed}: {error}"))?;
    if !path.is_dir() {
        return Err(format!("{} is not a directory", path.display()));
    }
    if !path.join("package.json").is_file() || !path.join("src-tauri/tauri.conf.json").is_file() {
        return Err(format!(
            "{} is not a Tarex source tree (package.json and src-tauri/tauri.conf.json are required)",
            path.display()
        ));
    }
    Ok(path)
}

/// The dev config only overrides identity, update behaviour and log noise. It
/// inherits everything else from the repository's own `tauri.conf.json`.
fn dev_config() -> serde_json::Value {
    serde_json::json!({
        "$schema": "https://schema.tauri.app/config/2",
        "productName": DEV_PRODUCT_NAME,
        "identifier": DEV_IDENTIFIER,
        "bundle": {
            "createUpdaterArtifacts": false
        },
        "plugins": {
            // No channel until a development release is published on purpose.
            "updater": { "endpoints": [] }
        }
    })
}

/// Candidate launch paths, most specific first. The dev build is never the
/// stable bundle, so a miss is reported instead of falling back to it.
fn artifact_candidates(target: &Path) -> Vec<PathBuf> {
    let release = target.join("release");
    vec![
        release
            .join("bundle/macos")
            .join(format!("{DEV_PRODUCT_NAME}.app/Contents/MacOS"))
            .join(DEV_PRODUCT_NAME),
        release.join("bundle/macos/Tarex UI.app/Contents/MacOS/Tarex UI"),
        release.join("tarex-ui.exe"),
        release.join("tarex-ui"),
        release.join("tarex.exe"),
        release.join("tarex"),
    ]
}

fn resolve_artifact(target: &Path) -> Option<PathBuf> {
    artifact_candidates(target)
        .into_iter()
        .find(|candidate| candidate.is_file())
}

fn read_log(path: &Path) -> Vec<String> {
    let Ok(contents) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let lines: Vec<&str> = contents.lines().collect();
    let start = lines.len().saturating_sub(LOG_TAIL_LINES);
    lines[start..].iter().map(|line| line.to_string()).collect()
}

fn status_from(app: &tauri::AppHandle, inner: &Inner) -> Result<DevWorkspaceStatus, String> {
    let root = root(app)?;
    let target = root.join(TARGET_DIR);
    let log = root.join(LOG_FILE);
    Ok(DevWorkspaceStatus {
        root: root.to_string_lossy().into_owned(),
        source: inner
            .source
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned()),
        target: target.to_string_lossy().into_owned(),
        config: root.join(CONFIG_FILE).to_string_lossy().into_owned(),
        log: log.to_string_lossy().into_owned(),
        building: inner.building,
        exit_code: inner.exit_code,
        artifact: resolve_artifact(&target).map(|path| path.to_string_lossy().into_owned()),
        log_tail: read_log(&log),
    })
}

fn save_source(root: &Path, source: &Path) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let payload = serde_json::to_vec(&SavedWorkspace {
        source: source.to_string_lossy().into_owned(),
    })
    .map_err(|error| error.to_string())?;
    let mut file =
        fs::File::create(root.join(WORKSPACE_FILE)).map_err(|error| error.to_string())?;
    file.write_all(&payload).map_err(|error| error.to_string())
}

fn load_source(root: &Path) -> Option<PathBuf> {
    let contents = fs::read(root.join(WORKSPACE_FILE)).ok()?;
    let saved: SavedWorkspace = serde_json::from_slice(&contents).ok()?;
    let path = PathBuf::from(saved.source);
    path.is_dir().then_some(path)
}

/// Source repository saved by Settings > Development, if any.
pub(crate) fn saved_source(app: &tauri::AppHandle) -> Option<PathBuf> {
    dev_root(app).ok().and_then(|root| load_source(&root))
}

fn pnpm_program() -> &'static str {
    if cfg!(windows) {
        "pnpm.cmd"
    } else {
        "pnpm"
    }
}

fn drain<R: Read>(stream: Option<R>, mut log: fs::File) {
    let Some(mut stream) = stream else { return };
    let mut buffer = [0u8; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if log.write_all(&buffer[..read]).is_err() {
                    break;
                }
            }
        }
    }
}

fn configure_path(command: &mut Command) {
    if cfg!(windows) {
        command.env("PATH", crate::modules::windows_env::effective_path());
    }
}

#[tauri::command]
pub fn dev_workspace_status(
    app: tauri::AppHandle,
    state: tauri::State<'_, DevWorkspaceState>,
) -> Result<DevWorkspaceStatus, String> {
    let root = root(&app)?;
    let mut inner = state.inner.lock().map_err(|error| error.to_string())?;
    if inner.source.is_none() {
        inner.source = load_source(&root);
    }
    status_from(&app, &inner)
}

/// Creates the development root, writes the isolated dev config and records
/// the source path. It copies nothing out of the stable install.
#[tauri::command]
pub fn dev_workspace_prepare(
    app: tauri::AppHandle,
    state: tauri::State<'_, DevWorkspaceState>,
    source: String,
) -> Result<DevWorkspaceStatus, String> {
    let source = canonical_source(&source)?;
    let root = root(&app)?;
    fs::create_dir_all(root.join(DATA_DIR)).map_err(|error| error.to_string())?;
    fs::create_dir_all(root.join(TARGET_DIR)).map_err(|error| error.to_string())?;
    let config = serde_json::to_string_pretty(&dev_config()).map_err(|error| error.to_string())?;
    fs::write(root.join(CONFIG_FILE), config).map_err(|error| error.to_string())?;
    save_source(&root, &source)?;

    let mut inner = state.inner.lock().map_err(|error| error.to_string())?;
    inner.source = Some(source.clone());
    inner.exit_code = None;
    audit::record(
        "dev-workspace",
        "allowed",
        &format!("prepare source={}", source.display()),
    );
    status_from(&app, &inner)
}

/// Compiles the development build into the development target directory. The
/// stable bundle is never written to.
#[tauri::command]
pub fn dev_workspace_build(
    app: tauri::AppHandle,
    state: tauri::State<'_, DevWorkspaceState>,
) -> Result<DevWorkspaceStatus, String> {
    let root = root(&app)?;
    let config = root.join(CONFIG_FILE);
    if !config.is_file() {
        return Err("prepare the development workspace first".into());
    }
    let inner_state = state.inner.clone();
    let (source, log_path) = {
        let mut inner = inner_state.lock().map_err(|error| error.to_string())?;
        if inner.building {
            return Err("a development build is already running".into());
        }
        let source = inner
            .source
            .clone()
            .or_else(|| load_source(&root))
            .ok_or_else(|| "prepare the development workspace first".to_owned())?;
        inner.building = true;
        inner.exit_code = None;
        (source, root.join(LOG_FILE))
    };

    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let log = fs::File::create(&log_path).map_err(|error| error.to_string())?;
    let stdout_log = log.try_clone().map_err(|error| error.to_string())?;
    let stderr_log = log.try_clone().map_err(|error| error.to_string())?;
    drop(log);
    let target = root.join(TARGET_DIR);
    let mut command = Command::new(pnpm_program());
    command
        .current_dir(&source)
        .arg("tauri")
        .arg("build")
        .arg("--config")
        .arg(&config)
        .env("CARGO_TARGET_DIR", &target)
        .env("TAREX_DEV_INSTANCE", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_path(&mut command);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            let mut inner = inner_state.lock().map_err(|error| error.to_string())?;
            inner.building = false;
            return Err(format!("could not start pnpm: {error}"));
        }
    };

    audit::record(
        "dev-workspace",
        "allowed",
        &format!("build source={}", source.display()),
    );

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    // Both streams are drained on their own threads: a build that fills the
    // stderr pipe must not block while the exit code is awaited.
    let stdout_reader = std::thread::spawn(move || drain(stdout, stdout_log));
    let stderr_reader = std::thread::spawn(move || drain(stderr, stderr_log));
    let watcher_state = inner_state.clone();
    std::thread::spawn(move || {
        let _ = stdout_reader.join();
        let _ = stderr_reader.join();
        let code = child.wait().ok().and_then(|status| status.code());
        if let Ok(mut inner) = watcher_state.lock() {
            inner.building = false;
            inner.exit_code = code;
        }
    });

    let inner = inner_state.lock().map_err(|error| error.to_string())?;
    status_from(&app, &inner)
}

/// Starts the built development instance with its own data root, keychain
/// service and instance marker. The stable app is not touched.
#[tauri::command]
pub fn dev_workspace_launch(
    app: tauri::AppHandle,
    _state: tauri::State<'_, DevWorkspaceState>,
) -> Result<String, String> {
    let root = root(&app)?;
    let target = root.join(TARGET_DIR);
    let artifact = resolve_artifact(&target).ok_or_else(|| {
        "no development build was found. Build the development instance first.".to_owned()
    })?;
    let mut command = Command::new(&artifact);
    command
        .env("TAREX_DEV_INSTANCE", "1")
        .env("TAREX_DATA_DIR", root.join(DATA_DIR))
        .env("TAREX_SECRET_SERVICE", DEV_SECRET_SERVICE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_path(&mut command);
    let child = command
        .spawn()
        .map_err(|error| format!("could not launch {}: {error}", artifact.display()))?;
    audit::record(
        "dev-workspace",
        "allowed",
        &format!("launch {} pid={}", artifact.display(), child.id()),
    );
    Ok(artifact.to_string_lossy().into_owned())
}

/// Removes only the development root. The installed stable app is never in it.
#[tauri::command]
pub fn dev_workspace_reset(
    app: tauri::AppHandle,
    state: tauri::State<'_, DevWorkspaceState>,
) -> Result<(), String> {
    let root = root(&app)?;
    let data = crate::modules::shared_storage::data_dir(&app)?;
    if !root.starts_with(&data) || root.file_name().and_then(|name| name.to_str()) != Some(ROOT_DIR)
    {
        return Err("refusing to remove a directory outside the development root".into());
    }
    {
        let mut inner = state.inner.lock().map_err(|error| error.to_string())?;
        if inner.building {
            return Err("stop or finish the running build before resetting".into());
        }
        inner.source = None;
        inner.exit_code = None;
    }
    if root.exists() {
        fs::remove_dir_all(&root).map_err(|error| error.to_string())?;
    }
    audit::record("dev-workspace", "allowed", "reset development root");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_config_has_its_own_identity_and_no_update_channel() {
        let config = dev_config();
        assert_eq!(config["identifier"], DEV_IDENTIFIER);
        assert_ne!(config["identifier"], "io.github.kishir298.tarex-ui");
        assert_eq!(config["productName"], DEV_PRODUCT_NAME);
        assert_eq!(config["bundle"]["createUpdaterArtifacts"], false);
        assert_eq!(
            config["plugins"]["updater"]["endpoints"],
            serde_json::json!([])
        );
    }

    #[test]
    fn rejects_a_directory_that_is_not_a_tarex_source_tree() {
        let dir = std::env::temp_dir().join(format!("tarex-dev-source-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let error = canonical_source(&dir.to_string_lossy()).unwrap_err();
        assert!(error.contains("not a Tarex source tree"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_empty_and_missing_sources() {
        assert!(canonical_source("   ").is_err());
        assert!(canonical_source("/definitely/not/a/tarex/tree").is_err());
    }

    #[test]
    fn artifact_candidates_never_name_the_stable_install_path() {
        let target = Path::new("/tmp/tarex-dev-target");
        let candidates = artifact_candidates(target);
        assert!(candidates
            .iter()
            .all(|path| path.starts_with(target.join("release"))));
        assert!(candidates
            .iter()
            .any(|path| path.to_string_lossy().contains(DEV_PRODUCT_NAME)));
    }

    #[test]
    fn saved_source_round_trips() {
        let root = std::env::temp_dir().join(format!("tarex-dev-root-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the crate lives inside the repository");
        let source = canonical_source(&repo.to_string_lossy()).unwrap();
        save_source(&root, &source).unwrap();
        assert_eq!(load_source(&root).as_deref(), Some(source.as_path()));
        let _ = fs::remove_dir_all(&root);
    }
}
