//! Development Tarex codespace and Developer window.
//!
//! The Developer menu copies the Tarex source tree into an isolated codespace
//! under the app data directory, opens a separate window titled
//! "Tarex-UI (Developer)", and lets the user edit the copy without touching the
//! installed app or the original checkout. Changes deploy back to the source
//! checkout only after a native confirmation dialog. Closing the Developer
//! window keeps the codespace for recovery. The user can preserve it as a
//! separate local copy or explicitly discard it.
//!
//! Directory names that hold build output, dependencies or secrets are never
//! copied, and symlinks are skipped instead of followed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

use crate::modules::audit;
use crate::modules::dev_workspace::{canonical_source, dev_root, saved_source};
use crate::modules::workspace::WorkspaceRegistry;

const CODESPACE_DIR: &str = "codespace";
const PRESERVED_DIR: &str = "preserved";
const METADATA_FILE: &str = "codespace.json";
const PID_FILE: &str = "developer.pid";
const WINDOW_LABEL: &str = "dev-codespace";
const WINDOW_TITLE: &str = "Tarex-UI (Developer)";
const DEV_WINDOW_ENV: &str = "TAREX_DEV_WINDOW";
const DEV_ROOT_ENV: &str = "TAREX_DEV_ROOT";
const DEV_DATA_ENV: &str = "TAREX_DATA_DIR";
const DEV_CONFIG_ENV: &str = "TAREX_CONFIG_DIR";
const DEV_SECRET_ENV: &str = "TAREX_SECRET_SERVICE";
const DEV_INSTANCE_ENV: &str = "TAREX_DEV_INSTANCE";

/// Never copied in either direction: VCS metadata, dependencies, build output,
/// local credentials and generated release artifacts.
const SKIP_NAMES: &[&str] = &[
    ".git",
    "node_modules",
    "dist",
    "target",
    "binaries",
    ".secrets",
    "release-assets",
    ".aider.tags.cache.v4",
];

fn skipped(name: &str) -> bool {
    SKIP_NAMES.contains(&name)
        || (name.starts_with(".aider") && name != ".aider.conf.yml")
        || name == "dev-release-out"
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DevCodespaceStatus {
    pub root: String,
    pub source: Option<String>,
    pub exists: bool,
    pub window_open: bool,
    pub generated_files: usize,
    pub changed_files: usize,
    pub has_undeployed_changes: bool,
    pub preserved: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub(crate) struct CodespaceMetadata {
    pub(crate) source: String,
    #[serde(default)]
    pub(crate) generated_files: usize,
    /// Branch that was pushed but still needs a pull request after an API
    /// failure. Retrying submission resumes this branch instead of creating a
    /// new one.
    #[serde(default)]
    pub(crate) pending_pr_branch: Option<String>,
    /// Content hashes of the source files when the codespace was created.
    /// Deployment compares source and codespace against this base so an edit
    /// made to the source after the codespace opened is reported as a
    /// conflict instead of being overwritten silently.
    #[serde(default)]
    pub(crate) baseline: BTreeMap<String, u64>,
}

#[derive(Default)]
pub struct DevCodespaceState {
    /// Serializes create/deploy/cleanup so a closing window cannot delete files
    /// while a deploy is still copying them.
    lock: Arc<Mutex<()>>,
    /// Handle to the separate Developer process spawned by the stable app.
    window_child: Arc<Mutex<Option<Child>>>,
}

impl DevCodespaceState {
    /// Cloneable handle for work that runs on a blocking thread, where the
    /// lock must be acquired inside the closure and not held across an await.
    pub(crate) fn lock_handle(&self) -> Arc<Mutex<()>> {
        self.lock.clone()
    }
}

/// True inside the process that was spawned to host only the Developer
/// window. That process has its own data directory, config directory, keychain
/// service and no updater channel.
fn is_dev_window_process() -> bool {
    std::env::var_os(DEV_WINDOW_ENV).is_some_and(|value| !value.is_empty() && value != "0")
}

fn pid_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(dev_root(app)?.join(PID_FILE))
}

/// PID recorded by the running Developer process, if that process is alive.
fn running_developer_pid(app: &AppHandle) -> Option<u32> {
    let path = pid_path(app).ok()?;
    let contents = fs::read_to_string(path).ok()?;
    let pid = contents.trim().parse::<u32>().ok()?;
    crate::modules::control::process_is_alive(pid).then_some(pid)
}

fn record_developer_pid(app: &AppHandle, pid: u32) {
    if let Ok(path) = pid_path(app) {
        let _ = fs::write(path, pid.to_string());
    }
}

fn clear_developer_pid(app: &AppHandle) {
    if let Ok(path) = pid_path(app) {
        let _ = fs::remove_file(path);
    }
}

fn child_is_alive(state: &DevCodespaceState) -> bool {
    let Ok(mut guard) = state.window_child.lock() else {
        return false;
    };
    if let Some(child) = guard.as_mut() {
        match child.try_wait() {
            Ok(None) => return true,
            _ => *guard = None,
        }
    }
    false
}

fn developer_window_open(app: &AppHandle, state: &DevCodespaceState) -> bool {
    app.get_webview_window(WINDOW_LABEL).is_some()
        || child_is_alive(state)
        || running_developer_pid(app).is_some()
}

fn codespace_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(dev_root(app)?.join(CODESPACE_DIR))
}

fn metadata_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(dev_root(app)?.join(METADATA_FILE))
}

pub(crate) fn read_metadata(app: &AppHandle) -> CodespaceMetadata {
    let Ok(path) = metadata_path(app) else {
        return CodespaceMetadata::default();
    };
    let Ok(bytes) = fs::read(path) else {
        return CodespaceMetadata::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub(crate) fn write_metadata(app: &AppHandle, metadata: &CodespaceMetadata) -> Result<(), String> {
    let path = metadata_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(metadata).map_err(|error| error.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes).map_err(|error| error.to_string())?;
    fs::rename(&tmp, &path).map_err(|error| error.to_string())
}

/// Recursively copies regular files and directories, skipping build output,
/// dependencies, secrets and symlinks. Returns the number of files copied.
fn copy_tree(src: &Path, dst: &Path) -> Result<usize, String> {
    fs::create_dir_all(dst).map_err(|error| error.to_string())?;
    let mut copied = 0;
    for entry in fs::read_dir(src).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if skipped(&name) {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&from).map_err(|error| error.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copied += copy_tree(&from, &to)?;
        } else if meta.is_file() {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            fs::copy(&from, &to).map_err(|error| error.to_string())?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn tree_hashes(root: &Path) -> Result<BTreeMap<String, u64>, String> {
    fn walk(base: &Path, current: &Path, out: &mut BTreeMap<String, u64>) -> Result<(), String> {
        let Ok(entries) = fs::read_dir(current) else {
            return Ok(());
        };
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if skipped(&name) {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                walk(base, &path, out)?;
            } else if meta.is_file() {
                let mut file = fs::File::open(&path).map_err(|error| error.to_string())?;
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)
                    .map_err(|error| error.to_string())?;
                let relative = path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(relative, fnv1a(&bytes));
            }
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

fn changed_paths(
    base: &BTreeMap<String, u64>,
    current: &BTreeMap<String, u64>,
) -> BTreeSet<String> {
    let mut changed = BTreeSet::new();
    for (path, hash) in current {
        if base.get(path) != Some(hash) {
            changed.insert(path.clone());
        }
    }
    for path in base.keys() {
        if !current.contains_key(path) {
            changed.insert(path.clone());
        }
    }
    changed
}

/// Paths changed in both the source checkout and the codespace since the
/// codespace started, with different content. These need an explicit choice.
pub(crate) fn deploy_conflicts(
    codespace: &Path,
    source: &Path,
    baseline: &BTreeMap<String, u64>,
) -> Result<Vec<String>, String> {
    if baseline.is_empty() {
        return Ok(Vec::new());
    }
    let source_now = tree_hashes(source)?;
    let codespace_now = tree_hashes(codespace)?;
    let source_changed = changed_paths(baseline, &source_now);
    let codespace_changed = changed_paths(baseline, &codespace_now);
    let mut conflicts = Vec::new();
    for path in source_changed.intersection(&codespace_changed) {
        if source_now.get(path) != codespace_now.get(path) {
            conflicts.push(path.clone());
        }
    }
    Ok(conflicts)
}

fn copy_tree_filtered(
    src: &Path,
    dst: &Path,
    base: &Path,
    skip_paths: &BTreeSet<String>,
) -> Result<usize, String> {
    fs::create_dir_all(dst).map_err(|error| error.to_string())?;
    let mut copied = 0;
    for entry in fs::read_dir(src).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if skipped(&name_str) {
            continue;
        }
        let from = entry.path();
        let relative = from
            .strip_prefix(base)
            .unwrap_or(&from)
            .to_string_lossy()
            .replace('\\', "/");
        if skip_paths.contains(&relative) {
            continue;
        }
        let to = dst.join(&name);
        let meta = fs::symlink_metadata(&from).map_err(|error| error.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copied += copy_tree_filtered(&from, &to, base, skip_paths)?;
        } else if meta.is_file() {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            fs::copy(&from, &to).map_err(|error| error.to_string())?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn preserved_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(dev_root(app)?.join(PRESERVED_DIR))
}

fn preserved_environments(app: &AppHandle) -> Vec<String> {
    let Ok(root) = preserved_root(app) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut paths: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.path().to_string_lossy().into_owned())
        .collect();
    paths.sort();
    paths.reverse();
    paths
}

fn remove_codespace(app: &AppHandle) -> Result<(), String> {
    let root = codespace_root(app)?;
    if root.exists() {
        fs::remove_dir_all(&root).map_err(|error| error.to_string())?;
    }
    let meta = metadata_path(app)?;
    if meta.exists() {
        let _ = fs::remove_file(meta);
    }
    Ok(())
}

/// Removes only the active codespace. Preserved copies stay in `preserved/`.
pub(crate) fn cleanup_active_codespace(app: &AppHandle) -> Result<(), String> {
    remove_codespace(app)
}

fn resolve_source(app: &AppHandle, source: Option<String>) -> Result<PathBuf, String> {
    let candidate = source
        .filter(|raw| !raw.trim().is_empty())
        .map(|raw| canonical_source(&raw));
    match candidate {
        Some(Ok(path)) => Ok(path),
        Some(Err(error)) => match saved_source(app).and_then(|path| canonical_source(&path.to_string_lossy()).ok()) {
            Some(saved) => Ok(saved),
            None => Err(format!(
                "{error}. Set a Tarex source repository in Settings > Development."
            )),
        },
        None => saved_source(app)
            .and_then(|path| canonical_source(&path.to_string_lossy()).ok())
            .ok_or_else(|| {
                "No Tarex source repository is configured. Set it in Settings > Development or open a Tarex checkout first.".to_string()
            }),
    }
}

fn status(app: &AppHandle, state: &DevCodespaceState) -> Result<DevCodespaceStatus, String> {
    let root = codespace_root(app)?;
    let metadata = read_metadata(app);
    let exists = root.is_dir();
    let changed_files = if exists && !metadata.source.is_empty() {
        if let Ok(source) = canonical_source(&metadata.source) {
            match (tree_hashes(&source), tree_hashes(&root)) {
                (Ok(source_now), Ok(codespace_now)) => {
                    changed_paths(&source_now, &codespace_now).len()
                }
                _ => 0,
            }
        } else {
            0
        }
    } else {
        0
    };
    Ok(DevCodespaceStatus {
        root: root.to_string_lossy().into_owned(),
        source: (!metadata.source.is_empty()).then_some(metadata.source),
        exists,
        window_open: developer_window_open(app, state),
        generated_files: metadata.generated_files,
        changed_files,
        has_undeployed_changes: changed_files > 0,
        preserved: preserved_environments(app),
    })
}

/// Creates a fresh codespace copy of the Tarex source tree and authorizes it
/// for the session so the Developer window can edit it with the normal `fs_*`
/// commands. The original checkout is only read.
#[tauri::command]
pub async fn dev_codespace_start(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
    registry: State<'_, WorkspaceRegistry>,
    source: Option<String>,
) -> Result<DevCodespaceStatus, String> {
    let source = resolve_source(&app, source)?;
    let root = codespace_root(&app)?;
    let _guard = state.lock.lock().map_err(|error| error.to_string())?;
    let existing = read_metadata(&app);
    if root.exists() {
        if !existing.source.is_empty() && existing.source != source.to_string_lossy() {
            return Err(
                "A development environment for another source checkout already exists. Preserve or discard it before starting a different source."
                    .into(),
            );
        }
        // Recover the existing environment instead of overwriting unfinished work.
        let _ = registry.authorize(&root);
        audit::record(
            "dev-codespace",
            "allowed",
            &format!(
                "recover source={} codespace={}",
                source.display(),
                root.display()
            ),
        );
        return status(&app, &state);
    }
    let baseline = tree_hashes(&source)?;
    let copied = copy_tree(&source, &root)?;
    write_metadata(
        &app,
        &CodespaceMetadata {
            source: source.to_string_lossy().into_owned(),
            generated_files: copied,
            pending_pr_branch: None,
            baseline,
        },
    )?;
    // The codespace lives outside any workspace root, so authorize it
    // explicitly. Stale roots from a previous codespace were removed with the
    // directory and are harmless because the path is the same.
    let _ = registry.authorize(&root);
    audit::record(
        "dev-codespace",
        "allowed",
        &format!(
            "create source={} codespace={} files={copied}",
            source.display(),
            root.display()
        ),
    );
    status(&app, &state)
}

#[tauri::command]
pub fn dev_codespace_status(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
) -> Result<DevCodespaceStatus, String> {
    status(&app, &state)
}

/// Spawns the Tarex UI executable as a separate Developer process. The process
/// receives its own data directory, configuration directory, keychain service,
/// instance marker (no updater) and an instruction to open only the Developer
/// window. It never edits the stable window state.
fn spawn_developer_process(app: &AppHandle) -> Result<Child, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("could not locate the Tarex UI executable: {error}"))?;
    let root = dev_root(app)?;
    let mut command = Command::new(&exe);
    command
        .env(DEV_WINDOW_ENV, "1")
        .env(DEV_ROOT_ENV, &root)
        .env(DEV_DATA_ENV, root.join("data"))
        .env(DEV_CONFIG_ENV, root.join("config"))
        .env(
            DEV_SECRET_ENV,
            crate::modules::dev_workspace::DEV_SECRET_SERVICE,
        )
        .env(DEV_INSTANCE_ENV, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
        .spawn()
        .map_err(|error| format!("could not start the Developer process: {error}"))
}

/// Creates the Developer window inside a process started with
/// `TAREX_DEV_WINDOW=1` and removes the hidden stable window. Called from app
/// setup.
pub(crate) fn start_developer_window_process(
    app: &AppHandle,
    registry: &WorkspaceRegistry,
) -> Result<(), String> {
    let root = codespace_root(app)?;
    if root.is_dir() {
        let _ = registry.authorize(&root);
    }
    let window = tauri::WebviewWindowBuilder::new(
        app,
        WINDOW_LABEL,
        tauri::WebviewUrl::App("index.html?dev=1".into()),
    )
    .title(WINDOW_TITLE)
    .inner_size(1400.0, 900.0)
    .min_inner_size(720.0, 480.0)
    .visible(true)
    .build()
    .map_err(|error| error.to_string())?;

    let handle = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            clear_developer_pid(&handle);
            audit::record(
                "dev-codespace",
                "allowed",
                "window closed; environment kept",
            );
        }
    });
    // The stable window from the shared config is never shown in this process.
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.destroy();
    }
    record_developer_pid(app, std::process::id());
    audit::record("dev-codespace", "allowed", "open separate developer window");
    Ok(())
}

/// Opens the Developer window. The stable app spawns the Tarex UI executable
/// as a separate, isolated Developer process that opens only the window titled
/// "Tarex-UI (Developer)". Inside that process this command just shows the
/// existing window. Closing the window keeps the codespace for recovery.
#[tauri::command]
pub async fn dev_codespace_open_window(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
    registry: State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let root = codespace_root(&app)?;
    if !root.is_dir() {
        return Err("Start the development environment first.".into());
    }
    let _ = registry.authorize(&root);
    if is_dev_window_process() {
        if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
            let _ = window.show();
            let _ = window.set_focus();
        }
        return Ok(());
    }
    if child_is_alive(&state) {
        return Ok(());
    }
    if let Ok(mut child) = state.window_child.lock() {
        if let Some(existing) = child.as_mut() {
            if existing.try_wait().ok().flatten().is_none() {
                return Ok(());
            }
            *child = None;
        }
        // A live PID written by an earlier Developer process means its window
        // is already open; a stale PID is simply replaced when we spawn.
        if running_developer_pid(&app).is_some() {
            return Ok(());
        }
        let spawned = spawn_developer_process(&app)?;
        *child = Some(spawned);
    }
    audit::record(
        "dev-codespace",
        "allowed",
        "spawn separate developer process",
    );
    Ok(())
}

/// Deletes the codespace without waiting for the window to close. The window,
/// if still open, keeps running but loses its editing surface on next reload.
#[tauri::command]
pub async fn dev_codespace_close(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
) -> Result<(), String> {
    let _guard = state.lock.lock().map_err(|error| error.to_string())?;
    remove_codespace(&app)?;
    audit::record("dev-codespace", "allowed", "close and delete codespace");
    Ok(())
}

/// Copies the codespace over the source checkout after a native confirmation.
/// Used for "Deploy to app" and before opening a pull request.
pub(crate) fn deploy_codespace_to_source(codespace: &Path, source: &Path) -> Result<usize, String> {
    if !codespace.is_dir() {
        return Err("The development codespace does not exist.".into());
    }
    copy_tree(codespace, source)
}

/// Report files changed both in the source checkout and the codespace since
/// the codespace started. The frontend uses this to offer a resolution choice.
#[tauri::command]
pub fn dev_codespace_conflicts(app: AppHandle) -> Result<Vec<String>, String> {
    let metadata = read_metadata(&app);
    if metadata.source.is_empty() {
        return Ok(Vec::new());
    }
    let source = canonical_source(&metadata.source)?;
    let codespace = codespace_root(&app)?;
    if !codespace.is_dir() {
        return Ok(Vec::new());
    }
    deploy_conflicts(&codespace, &source, &metadata.baseline)
}

/// Deploy the edited codespace onto the Tarex source checkout after explicit
/// confirmation. Conflicting source edits are never overwritten unless the
/// caller passes `take_codespace`; `keep_source` skips those paths.
#[tauri::command]
pub async fn dev_codespace_deploy(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
    resolution: Option<String>,
) -> Result<usize, String> {
    let metadata = read_metadata(&app);
    if metadata.source.is_empty() {
        return Err("Start the development environment first.".into());
    }
    let source = canonical_source(&metadata.source)?;
    let codespace = codespace_root(&app)?;
    if !codespace.is_dir() {
        return Err("The development codespace does not exist.".into());
    }
    let resolution = resolution.unwrap_or_default();
    let conflicts = deploy_conflicts(&codespace, &source, &metadata.baseline)?;
    if !conflicts.is_empty() && resolution != "take_codespace" && resolution != "keep_source" {
        return Err(format!(
            "Deployment conflicts with changes made to the source checkout since the codespace started: {}. Choose to keep the source files or take the codespace files.",
            conflicts.join(", ")
        ));
    }
    let overwrite_conflicts = !conflicts.is_empty() && resolution == "take_codespace";
    let answer = app
        .dialog()
        .message(format!(
            "Deploy the development codespace changes onto the Tarex source checkout?\n\nSource:\n{}\n\n{}\n\nThe installed app is not modified until you rebuild it. The active codespace is removed after a successful deploy.",
            source.display(),
            if overwrite_conflicts {
                format!("This overwrites conflicting source files: {}", conflicts.join(", "))
            } else if !conflicts.is_empty() {
                format!("Conflicting source files are kept: {}", conflicts.join(", "))
            } else {
                "This overwrites changed files in that checkout.".to_string()
            }
        ))
        .title("Deploy development changes")
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show_with_result();
    if answer != MessageDialogResult::Ok {
        audit::record("dev-codespace", "denied", "deploy declined");
        return Err("deploy was declined".into());
    }
    let _guard = state.lock.lock().map_err(|error| error.to_string())?;
    let copied = if conflicts.is_empty() || overwrite_conflicts {
        deploy_codespace_to_source(&codespace, &source)?
    } else {
        let skip: BTreeSet<String> = conflicts.iter().cloned().collect();
        copy_tree_filtered(&codespace, &source, &codespace, &skip)?
    };
    let _ = cleanup_active_codespace(&app);
    audit::record(
        "dev-codespace",
        "allowed",
        &format!(
            "deploy source={} files={copied} conflicts={} resolution={resolution}",
            source.display(),
            conflicts.len()
        ),
    );
    Ok(copied)
}

/// Copy the active codespace into `development/preserved/` and remove the
/// active copy. Preserved environments stay until the user deletes them.
#[tauri::command]
pub async fn dev_codespace_preserve(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
) -> Result<String, String> {
    let _guard = state.lock.lock().map_err(|error| error.to_string())?;
    let root = codespace_root(&app)?;
    if !root.is_dir() {
        return Err("The development codespace does not exist.".into());
    }
    let preserved = preserved_root(&app)?;
    fs::create_dir_all(&preserved).map_err(|error| error.to_string())?;
    let name = format!("codespace-{}", now_millis());
    let target = preserved.join(&name);
    copy_tree(&root, &target)?;
    let metadata = metadata_path(&app)?;
    if metadata.is_file() {
        let _ = fs::copy(&metadata, preserved.join(format!("{name}.json")));
    }
    remove_codespace(&app)?;
    audit::record(
        "dev-codespace",
        "allowed",
        &format!("preserve path={}", target.display()),
    );
    Ok(target.to_string_lossy().into_owned())
}

/// Restore a preserved environment into the active codespace slot.
#[tauri::command]
pub async fn dev_codespace_restore_preserved(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
    registry: State<'_, WorkspaceRegistry>,
    path: String,
) -> Result<DevCodespaceStatus, String> {
    let preserved = preserved_root(&app)?;
    let candidate = fs::canonicalize(&path).map_err(|error| error.to_string())?;
    let canonical_preserved = fs::canonicalize(&preserved).map_err(|error| error.to_string())?;
    if !candidate.starts_with(&canonical_preserved) || !candidate.is_dir() {
        return Err("not a preserved development environment".into());
    }
    let _guard = state.lock.lock().map_err(|error| error.to_string())?;
    let root = codespace_root(&app)?;
    if root.exists() {
        return Err("Preserve or discard the active development environment first.".into());
    }
    let saved: CodespaceMetadata = fs::read(candidate.with_extension("json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let source = saved.source;
    if source.is_empty() {
        return Err("Preserved environment has no source metadata.".into());
    }
    copy_tree(&candidate, &root)?;
    let baseline = if saved.baseline.is_empty() {
        canonical_source(&source)
            .ok()
            .and_then(|path| tree_hashes(&path).ok())
            .unwrap_or_default()
    } else {
        saved.baseline
    };
    write_metadata(
        &app,
        &CodespaceMetadata {
            source,
            generated_files: saved.generated_files,
            pending_pr_branch: saved.pending_pr_branch,
            baseline,
        },
    )?;
    let _ = registry.authorize(&root);
    audit::record(
        "dev-codespace",
        "allowed",
        &format!("restore preserved={}", candidate.display()),
    );
    status(&app, &state)
}

/// Delete a preserved environment after explicit confirmation.
#[tauri::command]
pub async fn dev_codespace_delete_preserved(app: AppHandle, path: String) -> Result<(), String> {
    let preserved = preserved_root(&app)?;
    let candidate = fs::canonicalize(&path).map_err(|error| error.to_string())?;
    let canonical_preserved = fs::canonicalize(&preserved).map_err(|error| error.to_string())?;
    if !candidate.starts_with(&canonical_preserved) || !candidate.is_dir() {
        return Err("not a preserved development environment".into());
    }
    let answer = app
        .dialog()
        .message(format!(
            "Delete this preserved development environment?\n\n{}",
            candidate.display()
        ))
        .title("Delete preserved environment")
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show_with_result();
    if answer != MessageDialogResult::Ok {
        audit::record("dev-codespace", "denied", "delete preserved declined");
        return Err("delete was declined".into());
    }
    fs::remove_dir_all(&candidate).map_err(|error| error.to_string())?;
    let sidecar = candidate.with_extension("json");
    if sidecar.is_file() {
        let _ = fs::remove_file(sidecar);
    }
    audit::record(
        "dev-codespace",
        "allowed",
        &format!("delete preserved={}", candidate.display()),
    );
    Ok(())
}

/// Notify open Developer windows that the source tree or a codespace file
/// changed. The frontend listens for `tarex:dev-changed` to refresh previews.
#[tauri::command]
pub fn dev_codespace_notify_change(app: AppHandle, path: Option<String>) -> Result<(), String> {
    let _ = app.emit("tarex:dev-changed", path);
    Ok(())
}

/// Milliseconds since the Unix epoch, used by the frontend to give each pull
/// request branch a unique suffix. Exposed so the renderer does not need a
/// clock value that a compromised webview could spoof into the branch name.
pub(crate) fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_tree_skips_build_output_dependencies_and_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src-tree");
        let dst = dir.path().join("codespace");
        fs::create_dir_all(src.join("src")).unwrap();
        fs::create_dir_all(src.join("node_modules/pkg")).unwrap();
        fs::create_dir_all(src.join("src-tauri/target/debug")).unwrap();
        fs::create_dir_all(src.join(".secrets")).unwrap();
        fs::create_dir_all(src.join(".git")).unwrap();
        fs::write(src.join("package.json"), b"{}").unwrap();
        fs::write(src.join("src/main.tsx"), b"hello").unwrap();
        fs::write(src.join("node_modules/pkg/index.js"), b"no").unwrap();
        fs::write(src.join("src-tauri/target/debug/out"), b"no").unwrap();
        fs::write(src.join(".secrets/token"), b"no").unwrap();
        fs::write(src.join(".git/config"), b"no").unwrap();

        let copied = copy_tree(&src, &dst).unwrap();
        assert_eq!(copied, 2);
        assert!(dst.join("package.json").is_file());
        assert!(dst.join("src/main.tsx").is_file());
        assert!(!dst.join("node_modules").exists());
        assert!(!dst.join("src-tauri/target").exists());
        assert!(!dst.join(".secrets").exists());
        assert!(!dst.join(".git").exists());
    }

    #[test]
    #[cfg(unix)]
    fn copy_tree_skips_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src-tree");
        let dst = dir.path().join("codespace");
        fs::create_dir_all(&src).unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"secret").unwrap();
        symlink(&outside, src.join("link.txt")).unwrap();
        let copied = copy_tree(&src, &dst).unwrap();
        assert_eq!(copied, 0);
        assert!(!dst.join("link.txt").exists());
    }

    #[test]
    fn metadata_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("codespace.json");
        let metadata = CodespaceMetadata {
            source: "/repo".into(),
            generated_files: 12,
            pending_pr_branch: Some("tarex-dev/fix-1".into()),
            baseline: BTreeMap::from([("src/main.tsx".to_string(), 42)]),
        };
        fs::write(&path, serde_json::to_vec(&metadata).unwrap()).unwrap();
        let loaded: CodespaceMetadata = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(loaded.source, "/repo");
        assert_eq!(loaded.generated_files, 12);
        assert_eq!(loaded.pending_pr_branch.as_deref(), Some("tarex-dev/fix-1"));
        assert_eq!(loaded.baseline.get("src/main.tsx"), Some(&42));
    }

    #[test]
    fn deploy_conflicts_reports_only_paths_changed_on_both_sides() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let codespace = dir.path().join("codespace");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&codespace).unwrap();
        fs::write(source.join("a.txt"), b"base-a").unwrap();
        fs::write(source.join("b.txt"), b"base-b").unwrap();
        fs::write(codespace.join("a.txt"), b"base-a").unwrap();
        fs::write(codespace.join("b.txt"), b"base-b").unwrap();
        let baseline = tree_hashes(&source).unwrap();
        fs::write(source.join("a.txt"), b"source-a").unwrap();
        fs::write(codespace.join("a.txt"), b"codespace-a").unwrap();
        fs::write(codespace.join("b.txt"), b"codespace-b").unwrap();
        fs::write(codespace.join("new.txt"), b"new").unwrap();

        let conflicts = deploy_conflicts(&codespace, &source, &baseline).unwrap();
        assert_eq!(conflicts, vec!["a.txt".to_string()]);
    }

    #[test]
    fn deploy_conflicts_ignores_identical_changes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let codespace = dir.path().join("codespace");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&codespace).unwrap();
        fs::write(source.join("a.txt"), b"base").unwrap();
        fs::write(codespace.join("a.txt"), b"base").unwrap();
        let baseline = tree_hashes(&source).unwrap();
        fs::write(source.join("a.txt"), b"same").unwrap();
        fs::write(codespace.join("a.txt"), b"same").unwrap();

        assert!(deploy_conflicts(&codespace, &source, &baseline)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn old_metadata_without_pending_branch_still_loads() {
        let loaded: CodespaceMetadata =
            serde_json::from_str(r#"{"source":"/repo","generated_files":2}"#).unwrap();
        assert_eq!(loaded.source, "/repo");
        assert!(loaded.pending_pr_branch.is_none());
    }

    #[test]
    fn skipped_names_match_build_and_secret_dirs() {
        assert!(skipped(".git"));
        assert!(skipped("node_modules"));
        assert!(skipped("target"));
        assert!(skipped(".secrets"));
        assert!(skipped("dev-release-out"));
        assert!(!skipped("src"));
        assert!(!skipped(".aider.conf.yml"));
    }
}
