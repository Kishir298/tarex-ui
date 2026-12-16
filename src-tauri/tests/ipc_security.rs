//! Native-boundary security tests for the IPC command surface.
//!
//! These tests exercise the guards every `fs_*`, `git_*` and dialog command
//! relies on, without starting a webview. They pin the invariants a direct
//! `invoke` call from a compromised renderer depends on:
//! - every filesystem path resolves through the workspace registry,
//! - sensitive paths stay refused even inside an authorized workspace,
//! - symlinks cannot escape the workspace,
//! - remote Git actions need a fresh, single-use, repo- and action-bound token,
//! - only read-only fetch is remembered for the session.

use std::fs;

use tarex_lib::modules::fs::protect::{readable_violation, writable_violation};
use tarex_lib::modules::git::approval::{GitApprovalState, APPROVAL_ERROR, REMOTE_ACTIONS};
use tarex_lib::modules::workspace::{
    ensure_authorized_path, ensure_writable_path, WorkspaceRegistry,
};

fn workspace() -> (tempfile::TempDir, WorkspaceRegistry) {
    let dir = tempfile::tempdir().unwrap();
    let registry = WorkspaceRegistry::default();
    registry.authorize(dir.path()).unwrap();
    (dir, registry)
}

#[test]
fn filesystem_commands_refuse_paths_outside_the_workspace() {
    let (dir, registry) = workspace();
    let inside = dir.path().join("notes.txt");
    fs::write(&inside, b"ok").unwrap();
    assert!(ensure_writable_path(&registry, &inside).is_ok());

    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("outside.txt");
    fs::write(&secret, b"no").unwrap();
    assert!(ensure_authorized_path(&registry, &secret).is_err());
    assert!(ensure_writable_path(&registry, &secret).is_err());
}

#[test]
fn sensitive_paths_stay_refused_inside_an_authorized_workspace() {
    let (dir, registry) = workspace();
    for name in [
        "secrets.json",
        ".env",
        "server.pem",
        "id_rsa",
        "credentials",
    ] {
        let path = dir.path().join(name);
        fs::write(&path, b"secret").unwrap();
        assert!(
            ensure_authorized_path(&registry, &path).is_err(),
            "{name} must stay unreadable"
        );
        assert!(
            ensure_writable_path(&registry, &path).is_err(),
            "{name} must stay unwritable"
        );
    }
    // The same names remain refused even when the workspace root itself is
    // checked through a not-yet-existing descendant.
    assert!(ensure_writable_path(&registry, &dir.path().join("nested/.env")).is_err());
}

#[test]
fn write_guard_blocks_system_locations() {
    assert!(writable_violation(std::path::Path::new("/etc/hosts")).is_some());
    assert!(writable_violation(std::path::Path::new("/usr/bin/tool")).is_some());
    assert!(readable_violation(std::path::Path::new("/usr/bin/tool")).is_none());
}

#[test]
fn rust_owned_files_cannot_be_written_from_the_workspace() {
    for name in [
        "lsp-allowed-servers.json",
        "private-network-hosts.json",
        "secrets.json",
    ] {
        let path = format!("/home/dev/.local/share/tarex/{name}");
        assert!(
            writable_violation(std::path::Path::new(&path)).is_some(),
            "{name} is Rust-owned"
        );
    }
}

#[test]
fn a_nonexistent_target_is_authorized_through_its_parent() {
    let (dir, registry) = workspace();
    let target = dir.path().join("new").join("file.txt");
    let resolved = ensure_writable_path(&registry, &target).unwrap();
    assert!(resolved.starts_with(fs::canonicalize(dir.path()).unwrap()));
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_escape_the_workspace() {
    use std::os::unix::fs::symlink;
    let (dir, registry) = workspace();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.txt");
    fs::write(&secret, b"no").unwrap();
    let link = dir.path().join("link.txt");
    symlink(&secret, &link).unwrap();
    assert!(ensure_authorized_path(&registry, &link).is_err());
    assert!(ensure_writable_path(&registry, &link).is_err());
}

#[test]
fn remote_actions_require_a_single_use_approval_bound_to_repo_and_action() {
    assert_eq!(REMOTE_ACTIONS, ["fetch", "pull", "push"]);
    let state = GitApprovalState::default();
    let token = state.grant("C:/repo", "push").unwrap();
    assert!(state.consume(&token, "C:/other", "push").is_err());
    // The failed attempt consumed the token.
    assert_eq!(
        state.consume(&token, "C:/repo", "push").unwrap_err(),
        APPROVAL_ERROR
    );

    let fetch = state.grant("C:/repo", "fetch").unwrap();
    assert!(state.consume(&fetch, "C:/repo", "push").is_err());
    let pull = state.grant("C:/repo", "pull").unwrap();
    assert!(state.consume(&pull, "C:/repo", "pull").is_ok());
    assert!(state.consume(&pull, "C:/repo", "pull").is_err());
}

#[test]
fn unknown_remote_actions_are_refused_before_token_minting() {
    let state = GitApprovalState::default();
    for action in ["", "checkout", "reset", "PUSH"] {
        assert!(state.grant("C:/repo", action).is_err());
    }
}

#[test]
fn only_read_only_fetch_is_remembered_for_the_session() {
    let state = GitApprovalState::default();
    assert!(!state.session_fetch_allowed("C:/repo"));
    state.remember_session_fetch("C:\\\\repo\\\\");
    assert!(state.session_fetch_allowed("C:/repo"));
    assert!(!state.session_fetch_allowed("C:/other"));
}
