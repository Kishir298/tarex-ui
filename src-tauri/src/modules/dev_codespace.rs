//! Development Tarex codespace and Developer window.
//!
//! The Developer menu copies the Tarex source tree into an isolated codespace
//! under the app data directory, opens a separate window titled
//! "Tarex-UI (Developer)", and lets the user edit the copy without touching the
//! installed app or the original checkout. Changes deploy back to the source
//! checkout only after a native confirmation dialog. Closing the Developer
//! window deletes the codespace, so the environment is temporary.
//!
//! Directory names that hold build output, dependencies or secrets are never
//! copied, and symlinks are skipped instead of followed.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogResult};

use crate::modules::audit;
use crate::modules::dev_workspace::{canonical_source, dev_root, saved_source};
use crate::modules::workspace::WorkspaceRegistry;

const CODESPACE_DIR: &str = "codespace";
const METADATA_FILE: &str = "codespace.json";
const WINDOW_LABEL: &str = "dev-codespace";
const WINDOW_TITLE: &str = "Tarex-UI (Developer)";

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
}

#[derive(Default)]
pub struct DevCodespaceState {
    /// Serializes create/deploy/cleanup so a closing window cannot delete files
    /// while a deploy is still copying them.
    lock: Arc<Mutex<()>>,
}

impl DevCodespaceState {
    /// Cloneable handle for work that runs on a blocking thread, where the
    /// lock must be acquired inside the closure and not held across an await.
    pub(crate) fn lock_handle(&self) -> Arc<Mutex<()>> {
        self.lock.clone()
    }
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

fn status(app: &AppHandle) -> Result<DevCodespaceStatus, String> {
    let root = codespace_root(app)?;
    let metadata = read_metadata(app);
    Ok(DevCodespaceStatus {
        root: root.to_string_lossy().into_owned(),
        source: (!metadata.source.is_empty()).then_some(metadata.source),
        exists: root.is_dir(),
        window_open: app.get_webview_window(WINDOW_LABEL).is_some(),
        generated_files: metadata.generated_files,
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
    if root.exists() {
        fs::remove_dir_all(&root).map_err(|error| error.to_string())?;
    }
    let copied = copy_tree(&source, &root)?;
    write_metadata(
        &app,
        &CodespaceMetadata {
            source: source.to_string_lossy().into_owned(),
            generated_files: copied,
            pending_pr_branch: None,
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
    status(&app)
}

#[tauri::command]
pub fn dev_codespace_status(
    app: AppHandle,
    _state: State<'_, DevCodespaceState>,
) -> Result<DevCodespaceStatus, String> {
    status(&app)
}

/// Opens the Developer window. The window loads the same frontend with
/// `?dev=1`, renders the graphical editor and codespace file view, and sets its
/// title to "Tarex-UI (Developer)". Closing it removes the codespace.
#[tauri::command]
pub async fn dev_codespace_open_window(
    app: AppHandle,
    _state: State<'_, DevCodespaceState>,
    registry: State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let root = codespace_root(&app)?;
    if !root.is_dir() {
        return Err("Start the development environment first.".into());
    }
    let _ = registry.authorize(&root);
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }
    let window = tauri::WebviewWindowBuilder::new(
        &app,
        WINDOW_LABEL,
        tauri::WebviewUrl::App("index.html?dev=1".into()),
    )
    .title(WINDOW_TITLE)
    .inner_size(1400.0, 900.0)
    .min_inner_size(720.0, 480.0)
    .visible(true)
    .build()
    .map_err(|error| error.to_string())?;

    // Temporary environment: closing the Developer window deletes the copy.
    let handle = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            let handle = handle.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Some(state) = handle.try_state::<DevCodespaceState>() {
                    if let Ok(_guard) = state.lock.lock() {
                        if let Ok(()) = remove_codespace(&handle) {
                            audit::record("dev-codespace", "allowed", "auto-delete on close");
                        }
                    }
                }
            });
        }
    });
    audit::record("dev-codespace", "allowed", "open developer window");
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

/// Deploy the edited codespace onto the actual Tarex source checkout. The user
/// confirms in a native dialog; the installed app bundle is never modified.
#[tauri::command]
pub async fn dev_codespace_deploy(
    app: AppHandle,
    state: State<'_, DevCodespaceState>,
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
    let answer = app
        .dialog()
        .message(format!(
            "Deploy the development codespace changes onto the Tarex source checkout?\n\nSource:\n{}\n\nThis overwrites changed files in that checkout. The installed app is not modified until you rebuild it.",
            source.display()
        ))
        .title("Deploy development changes")
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show_with_result();
    if answer != MessageDialogResult::Ok {
        audit::record("dev-codespace", "denied", "deploy declined");
        return Err("deploy was declined".into());
    }
    let _guard = state.lock.lock().map_err(|error| error.to_string())?;
    let copied = deploy_codespace_to_source(&codespace, &source)?;
    audit::record(
        "dev-codespace",
        "allowed",
        &format!("deploy source={} files={copied}", source.display()),
    );
    Ok(copied)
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
        };
        fs::write(&path, serde_json::to_vec(&metadata).unwrap()).unwrap();
        let loaded: CodespaceMetadata = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(loaded.source, "/repo");
        assert_eq!(loaded.generated_files, 12);
        assert_eq!(loaded.pending_pr_branch.as_deref(), Some("tarex-dev/fix-1"));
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
