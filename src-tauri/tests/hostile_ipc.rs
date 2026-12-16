//! Hostile-renderer IPC harness.
//!
//! Builds a Tauri app on the mock runtime and sends raw invoke requests through
//! the real IPC dispatcher (`Webview::on_message`) as a compromised webview
//! would. No Rust guard functions are called directly here: every assertion
//! goes through command deserialization, state lookup and the native guards.
//!
//! This complements the direct guard tests in `ipc_security.rs`. It does not
//! execute JavaScript or load a real platform webview; capabilities are pinned
//! by `src/lib/tauriSecurityConfig.test.ts`.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};
use tarex_lib::modules::fs as app_fs;
use tarex_lib::modules::workspace::WorkspaceRegistry;
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, INVOKE_KEY};
use tauri::webview::InvokeRequest;
use tauri::{Manager, WebviewWindow, WebviewWindowBuilder};

fn invoke(window: &WebviewWindow<tauri::test::MockRuntime>, cmd: &str, args: Value) -> Result<Value, Value> {
    let url = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    let result = get_ipc_response(
        window,
        InvokeRequest {
            cmd: cmd.to_string(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body: InvokeBody::Json(args),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    );
    match result {
        Ok(body) => Ok(body.deserialize::<Value>().unwrap_or(Value::Null)),
        Err(error) => Err(error),
    }
}

fn harness(workspace: &Path) -> (tauri::App<tauri::test::MockRuntime>, WebviewWindow<tauri::test::MockRuntime>) {
    let registry = WorkspaceRegistry::default();
    registry.authorize(workspace).unwrap();
    let app = mock_builder()
        .manage(registry)
        .invoke_handler(tauri::generate_handler![
            app_fs::file::fs_read_file,
            app_fs::file::fs_stat,
            app_fs::file::fs_canonicalize,
            app_fs::tree::fs_read_dir,
            app_fs::mutate::fs_create_file,
            app_fs::mutate::fs_create_dir,
            app_fs::mutate::fs_rename,
            app_fs::mutate::fs_move,
            app_fs::mutate::fs_delete,
            app_fs::mutate::fs_delete_batch,
        ])
        .build(mock_context(noop_assets()))
        .unwrap();
    let window = WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    (app, window)
}

#[test]
fn hostile_invoke_cannot_escape_the_workspace_or_read_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = fs::canonicalize(dir.path()).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.txt");
    fs::write(&secret, b"outside").unwrap();
    fs::write(workspace.join("inside.txt"), b"inside").unwrap();
    fs::write(workspace.join(".env"), b"TOKEN=secret").unwrap();

    let (_app, window) = harness(&workspace);
    let outside_str = secret.to_string_lossy().into_owned();
    let env_path = workspace.join(".env").to_string_lossy().into_owned();
    let inside = workspace.join("inside.txt").to_string_lossy().into_owned();

    assert!(invoke(&window, "fs_read_file", json!({ "path": outside_str })).is_err());
    assert!(invoke(&window, "fs_read_file", json!({ "path": env_path })).is_err());
    assert!(invoke(&window, "fs_read_file", json!({ "path": inside })).is_ok());

    // Traversal through a workspace path is still refused.
    let traversal = workspace.join("../..").join("outside-escape.txt");
    assert!(invoke(
        &window,
        "fs_create_file",
        json!({ "path": traversal.to_string_lossy() })
    )
    .is_err());
    assert!(invoke(
        &window,
        "fs_create_dir",
        json!({ "path": outside.path().join("new-dir").to_string_lossy() })
    )
    .is_err());
    assert!(!outside.path().join("new-dir").exists());

    // Mutating sensitive names inside the workspace is refused.
    assert!(invoke(
        &window,
        "fs_delete",
        json!({ "path": env_path })
    )
    .is_err());
    assert!(workspace.join(".env").exists());

    // Rename/move outside the root is refused and leaves the source intact.
    assert!(invoke(
        &window,
        "fs_rename",
        json!({
            "from": inside,
            "to": outside.path().join("stolen.txt").to_string_lossy()
        })
    )
    .is_err());
    assert!(workspace.join("inside.txt").exists());

    // Batch delete with an unauthorized root reports failure.
    let batch = invoke(
        &window,
        "fs_delete_batch",
        json!({
            "paths": [inside],
            "root": outside.path().to_string_lossy()
        }),
    )
    .unwrap();
    assert_eq!(batch["failed"], 1);
    assert!(workspace.join("inside.txt").exists());
}

#[cfg(unix)]
#[test]
fn hostile_invoke_cannot_follow_a_symlink_out_of_the_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = fs::canonicalize(dir.path()).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.txt");
    fs::write(&secret, b"outside").unwrap();
    std::os::unix::fs::symlink(&secret, workspace.join("link.txt")).unwrap();

    let (_app, window) = harness(&workspace);
    let link = workspace.join("link.txt").to_string_lossy().into_owned();
    assert!(invoke(&window, "fs_read_file", json!({ "path": link })).is_err());
    assert!(invoke(&window, "fs_delete", json!({ "path": link })).is_err());
    assert!(secret.exists());
}

#[test]
fn hostile_invoke_rejects_malformed_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = fs::canonicalize(dir.path()).unwrap();
    let (_app, window) = harness(&workspace);
    // Missing required path argument fails at command deserialization.
    assert!(invoke(&window, "fs_read_file", json!({})).is_err());
    // Unknown command is rejected by the IPC dispatcher.
    assert!(invoke(&window, "fs_does_not_exist", json!({})).is_err());
}
