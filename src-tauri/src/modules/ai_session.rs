//! Agent session tokens, native plan-mode enforcement, and the native
//! permission gate for agent file and shell operations.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

use tauri::State;

use crate::modules::ai_permission::{self, PermissionState};
use crate::modules::audit;
use crate::modules::fs;
use crate::modules::shell::{self, session::SessionRunOutput, ShellState};
use crate::modules::workspace::{WorkspaceEnv, WorkspaceRegistry};

/// Refusal returned while plan mode is on. The frontend matches the prefix to
/// queue the edit for review instead of surfacing it as a failure.
pub const PLAN_MODE_ERROR: &str = "plan mode is active: the change was queued for review instead";

/// Refusal for a token Rust did not issue (or one that has been superseded).
const SESSION_ERROR: &str = "agent session token is not active";

#[derive(Default)]
pub struct AiSessionState {
    /// Active tokens mapped to their immutable canonical agent workspace root.
    sessions: RwLock<HashMap<String, PathBuf>>,
    plan_mode: AtomicBool,
}

impl AiSessionState {
    /// Creates a new session token bound to `workspace`. The binding is
    /// immutable for the life of the token.
    fn issue_for(&self, workspace: PathBuf) -> String {
        let token = new_token();
        self.sessions
            .write()
            .expect("agent session state poisoned")
            .insert(token.clone(), workspace);
        token
    }

    #[cfg(test)]
    fn issue(&self) -> String {
        self.issue_for(default_workspace())
    }

    pub fn workspace_root(&self, candidate: &str) -> Option<PathBuf> {
        self.sessions
            .read()
            .expect("agent session state poisoned")
            .get(candidate)
            .cloned()
    }

    fn matches(&self, candidate: &str) -> bool {
        self.sessions
            .read()
            .expect("agent session state poisoned")
            .contains_key(candidate)
    }

    fn set_plan_mode(&self, active: bool) {
        self.plan_mode.store(active, Ordering::Relaxed);
    }

    fn plan_mode(&self) -> bool {
        self.plan_mode.load(Ordering::Relaxed)
    }
}

fn default_workspace() -> PathBuf {
    crate::modules::ai_permission::shell::canonical_with_suffix(
        &crate::modules::workspace::launch_cwd_snapshot()
            .or_else(|| std::env::current_dir().ok())
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from(".")),
    )
}

/// Process-unique, non-sequential token. Secrecy is not the point — the
/// renderer could mint one anyway — uniqueness is, so a stale token from a
/// previous run can never satisfy [`ensure_writable`].
fn new_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    format!(
        "as-{}-{}-{}",
        std::process::id(),
        nanos,
        COUNTER.fetch_add(1, AtomicOrdering::Relaxed)
    )
}

/// The single gate every agent mutation passes through: writes, directory
/// creation, and shell execution (including background spawns). Plan mode means
/// "propose, do not apply", so a shell cannot run there either; read-only
/// investigation goes through the `fs_*` tools instead.
pub fn ensure_agent_action(state: &AiSessionState, token: &str) -> Result<(), String> {
    if !state.matches(token) {
        audit::record("agent-gate", "denied", "agent session token is not active");
        return Err(SESSION_ERROR.into());
    }
    if state.plan_mode() {
        audit::record(
            "agent-gate",
            "denied",
            "plan mode blocked an agent mutation",
        );
        return Err(PLAN_MODE_ERROR.into());
    }
    Ok(())
}

/// Agent write gate. Kept as the name the write commands call.
pub fn ensure_writable(state: &AiSessionState, token: &str) -> Result<(), String> {
    ensure_agent_action(state, token)
}

/// Creates a scoped agent session. Each call issues a fresh token bound to the
/// canonical workspace root; the root cannot be changed afterwards.
#[tauri::command]
pub fn ai_session_create(
    workspace_root: Option<String>,
    state: State<'_, AiSessionState>,
) -> Result<String, String> {
    let root = match workspace_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            let canonical = ai_permission::shell::canonical_with_suffix(Path::new(raw));
            #[cfg(not(windows))]
            let wsl_like = raw.starts_with('/');
            #[cfg(windows)]
            let wsl_like = raw.starts_with('/') && !Path::new(raw).exists();
            if !canonical.is_dir() && !wsl_like {
                return Err(format!("agent workspace is not a directory: {raw}"));
            }
            canonical
        }
        None => default_workspace(),
    };
    Ok(state.issue_for(root))
}

/// Returns the new plan-mode state so the caller can treat a refused IPC the
/// same way as a local toggle failure.
#[tauri::command]
pub fn ai_session_set_plan_mode(state: State<'_, AiSessionState>, active: bool) -> bool {
    state.set_plan_mode(active);
    active
}

#[tauri::command]
pub fn ai_session_plan_mode(state: State<'_, AiSessionState>) -> bool {
    state.plan_mode()
}

/// Agent counterpart of `fs_read_file`, gated on the session token and the
/// native permission engine before the shared filesystem implementation runs.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ai_read_file(
    path: String,
    workspace: Option<WorkspaceEnv>,
    force: Option<bool>,
    session: String,
    approval_id: Option<String>,
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    registry: State<'_, WorkspaceRegistry>,
) -> Result<fs::file::ReadResult, String> {
    ensure_agent_action(agent.inner(), &session)?;
    ai_permission::require_permission(
        agent.inner(),
        permissions.inner(),
        &session,
        "read_file",
        None,
        Some(&path),
        None,
        approval_id.as_deref(),
    )?;
    fs::file::fs_read_file(path, workspace, force, registry).await
}

/// Agent counterpart of `fs_read_dir`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ai_read_dir(
    path: String,
    show_hidden: bool,
    git_decorations: Option<bool>,
    workspace: Option<WorkspaceEnv>,
    session: String,
    approval_id: Option<String>,
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    registry: State<'_, WorkspaceRegistry>,
) -> Result<Vec<fs::tree::DirEntry>, String> {
    ensure_agent_action(agent.inner(), &session)?;
    ai_permission::require_permission(
        agent.inner(),
        permissions.inner(),
        &session,
        "list_directory",
        None,
        Some(&path),
        None,
        approval_id.as_deref(),
    )?;
    fs::tree::fs_read_dir(path, show_hidden, git_decorations, workspace, registry).await
}

/// Agent counterpart of `fs_write_file`. Gated on the session token and the
/// native permission engine, then handed to the same implementation the editor
/// uses so the two paths can never diverge on authorisation or atomicity.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn ai_write_file(
    path: String,
    content: String,
    workspace: Option<WorkspaceEnv>,
    session: String,
    approval_id: Option<String>,
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    app: tauri::AppHandle,
    registry: State<'_, WorkspaceRegistry>,
) -> Result<u64, String> {
    ensure_writable(agent.inner(), &session)?;
    ai_permission::require_permission(
        agent.inner(),
        permissions.inner(),
        &session,
        "write_file",
        None,
        Some(&path),
        None,
        approval_id.as_deref(),
    )?;
    fs::file::fs_write_file(path, content, workspace, Some("ai".into()), app, registry).await
}

#[tauri::command]
pub fn ai_create_file(
    path: String,
    workspace: Option<WorkspaceEnv>,
    session: String,
    approval_id: Option<String>,
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    registry: State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    ensure_writable(agent.inner(), &session)?;
    ai_permission::require_permission(
        agent.inner(),
        permissions.inner(),
        &session,
        "create_file",
        None,
        Some(&path),
        None,
        approval_id.as_deref(),
    )?;
    fs::mutate::fs_create_file(path, workspace, registry)
}

#[tauri::command]
pub fn ai_create_dir(
    path: String,
    workspace: Option<WorkspaceEnv>,
    session: String,
    approval_id: Option<String>,
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    registry: State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    ensure_writable(agent.inner(), &session)?;
    ai_permission::require_permission(
        agent.inner(),
        permissions.inner(),
        &session,
        "create_directory",
        None,
        Some(&path),
        None,
        approval_id.as_deref(),
    )?;
    fs::mutate::fs_create_dir(path, workspace, registry)
}

/// Agent counterpart of `shell_session_open`. Refused while plan mode is on so
/// a plan cannot spawn a shell, which would let it mutate the workspace
/// through an alternate path.
#[tauri::command]
pub fn ai_shell_session_open(
    state: tauri::State<'_, ShellState>,
    registry: tauri::State<'_, WorkspaceRegistry>,
    cwd: Option<String>,
    workspace: Option<WorkspaceEnv>,
    session: String,
    agent: tauri::State<'_, AiSessionState>,
) -> Result<u32, String> {
    ensure_agent_action(agent.inner(), &session)?;
    shell::open_session(state.inner(), registry.inner(), cwd, workspace)
}

/// Input for one agent shell command. Grouped so the command keeps a small
/// argument list; the fields are the same ones `shell_session_run` accepts.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellRunRequest {
    pub id: u32,
    pub command: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub approval_id: Option<String>,
}

/// Agent counterpart of `shell_session_run`.
#[tauri::command]
pub async fn ai_shell_session_run(
    state: tauri::State<'_, ShellState>,
    registry: tauri::State<'_, WorkspaceRegistry>,
    workspace: Option<WorkspaceEnv>,
    session: String,
    agent: tauri::State<'_, AiSessionState>,
    permissions: tauri::State<'_, PermissionState>,
    request: ShellRunRequest,
) -> Result<SessionRunOutput, String> {
    ensure_agent_action(agent.inner(), &session)?;
    let cwd = state
        .inner()
        .session_cwd(request.id)
        .or_else(|| request.cwd.clone());
    ai_permission::require_permission(
        agent.inner(),
        permissions.inner(),
        &session,
        "shell",
        Some(&request.command),
        None,
        cwd.as_deref().map(Path::new),
        request.approval_id.as_deref(),
    )?;
    shell::run_in_session(
        state.inner(),
        registry.inner(),
        request.id,
        request.command,
        request.cwd,
        request.timeout_secs,
        workspace,
    )
    .await
}

/// Agent counterpart of `shell_bg_spawn`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn ai_shell_bg_spawn(
    state: tauri::State<'_, ShellState>,
    registry: tauri::State<'_, WorkspaceRegistry>,
    command: String,
    cwd: Option<String>,
    workspace: Option<WorkspaceEnv>,
    session: String,
    approval_id: Option<String>,
    agent: tauri::State<'_, AiSessionState>,
    permissions: tauri::State<'_, PermissionState>,
) -> Result<u32, String> {
    ensure_agent_action(agent.inner(), &session)?;
    ai_permission::require_permission(
        agent.inner(),
        permissions.inner(),
        &session,
        "shell",
        Some(&command),
        None,
        cwd.as_deref().map(Path::new),
        approval_id.as_deref(),
    )?;
    shell::spawn_background(state.inner(), registry.inner(), command, cwd, workspace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_is_refused_without_a_live_token() {
        let state = AiSessionState::default();
        assert!(ensure_writable(&state, "made-up").is_err());
        let token = state.issue();
        assert!(ensure_writable(&state, &token).is_ok());
        assert!(ensure_writable(&state, "made-up").is_err());
    }

    #[test]
    fn each_session_has_its_own_immutable_workspace_root() {
        let state = AiSessionState::default();
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let root_a = ai_permission::shell::canonical_with_suffix(first.path());
        let root_b = ai_permission::shell::canonical_with_suffix(second.path());
        let token_a = state.issue_for(root_a.clone());
        let token_b = state.issue_for(root_b.clone());
        assert_ne!(token_a, token_b);
        assert_eq!(state.workspace_root(&token_a), Some(root_a));
        assert_eq!(state.workspace_root(&token_b), Some(root_b));
        assert!(state.workspace_root("made-up").is_none());
        // Tokens from one state never satisfy another.
        let other = AiSessionState::default();
        assert!(other.workspace_root(&token_a).is_none());
    }

    #[test]
    fn tokens_are_unique_across_states() {
        let a = AiSessionState::default().issue();
        let b = AiSessionState::default().issue();
        assert_ne!(a, b, "a token from one run must not satisfy another");
    }

    #[test]
    fn plan_mode_refuses_writes_but_still_requires_a_live_token() {
        let state = AiSessionState::default();
        let token = state.issue();

        state.set_plan_mode(true);
        let error = ensure_writable(&state, &token).unwrap_err();
        assert!(
            error.starts_with("plan mode is active"),
            "unexpected refusal: {error}"
        );

        // Shell execution uses the same gate, so plan mode cannot be bypassed
        // by spawning a process instead of calling a write tool.
        let shell_error = ensure_agent_action(&state, &token).unwrap_err();
        assert_eq!(shell_error, PLAN_MODE_ERROR);

        // An unknown token is refused for its own reason, not mistaken for
        // plan mode — the two failures must stay distinguishable.
        let unknown = ensure_writable(&state, "other").unwrap_err();
        assert_eq!(unknown, SESSION_ERROR);

        state.set_plan_mode(false);
        assert!(ensure_writable(&state, &token).is_ok());
        assert!(!state.plan_mode());
    }

    #[test]
    fn agent_actions_require_the_session_token() {
        let state = AiSessionState::default();
        let token = state.issue();
        assert!(ensure_agent_action(&state, &token).is_ok());
        assert_eq!(
            ensure_agent_action(&state, "other").unwrap_err(),
            SESSION_ERROR
        );
    }

    #[test]
    fn plan_mode_flag_round_trips_through_the_state() {
        let state = AiSessionState::default();
        assert!(!state.plan_mode());
        state.set_plan_mode(true);
        assert!(state.plan_mode());
        state.set_plan_mode(false);
        assert!(!state.plan_mode());
    }
}
