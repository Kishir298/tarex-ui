//! Rust-owned permission engine for the local AI agent.
//!
//! The engine binds each agent session to an immutable canonical workspace
//! root, analyses shell commands and filesystem operations, and returns one of
//! three outcomes: allow, ask (prompt the user), or deny (never auto-approved).
//! "Always Allow" rules are scoped to one workspace and one exact operation.
//! Native agent commands re-evaluate and consume a single-use grant minted by
//! [`ai_permission_resolve`], so the renderer cannot bypass a native decision.

pub mod shell;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::modules::ai_session::AiSessionState;
use crate::modules::audit;
use crate::modules::fs::to_canon;

use shell::{analyze_with_env, canonical_with_suffix, Decision};

const APPROVAL_TTL: Duration = Duration::from_secs(300);
const GRANT_TTL: Duration = Duration::from_secs(300);
const MAX_RULES: usize = 2048;
const STORE_FILENAME: &str = "tarex-ai-permissions.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub workspace: String,
    pub tool: String,
    pub key: String,
}

#[derive(Clone, Debug)]
struct Pending {
    session: String,
    workspace: String,
    tool: String,
    key: String,
    created: Instant,
}

#[derive(Clone, Debug)]
struct Grant {
    session: String,
    workspace: String,
    tool: String,
    key: String,
    created: Instant,
    used: bool,
}

#[derive(Default)]
struct Inner {
    pending: HashMap<String, Pending>,
    grants: HashMap<String, Grant>,
    rules: Vec<Rule>,
    next_id: u64,
}

#[derive(Default)]
pub struct PermissionState {
    inner: Mutex<Inner>,
    store: Mutex<Option<PathBuf>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    pub decision: Decision,
    pub key: String,
    pub request_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolveResult {
    pub decision: String,
    pub approval_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionCheckResponse {
    pub decision: String,
    pub reason: Option<String>,
    pub request_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionResolveResponse {
    pub decision: String,
    pub approval_id: Option<String>,
    pub reason: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRuleInfo {
    pub tool: String,
    pub key: String,
}

pub fn process_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn workspace_identity(path: &Path) -> (PathBuf, String) {
    let canonical = canonical_with_suffix(path);
    let key = to_canon(&canonical);
    (canonical, key)
}

fn command_key(command: &str) -> String {
    command.trim().to_string()
}

fn random_token(prefix: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        let mix = nanos ^ COUNTER.fetch_add(1, Ordering::Relaxed).rotate_left(17);
        bytes[..8].copy_from_slice(&mix.to_le_bytes());
        bytes[8..].copy_from_slice(&(mix >> 1).to_le_bytes());
    }
    let encoded: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}-{encoded}")
}

fn is_read_tool(tool: &str) -> bool {
    matches!(tool, "read_file" | "list_directory" | "grep" | "glob")
}

fn classify_path_tool(tool: &str) -> bool {
    matches!(
        tool,
        "read_file"
            | "list_directory"
            | "grep"
            | "glob"
            | "write_file"
            | "edit"
            | "multi_edit"
            | "create_directory"
            | "create_file"
            | "delete"
            | "move"
            | "copy"
    )
}

/// Evaluates a path operation against the canonical workspace root.
/// Returns the decision and the canonical operation key.
pub fn evaluate_path(
    tool: &str,
    raw_path: &str,
    workspace: &Path,
    cwd: &Path,
    env: shell::EnvLookup<'_>,
) -> (Decision, String) {
    if raw_path.trim().is_empty() {
        return (Decision::Deny("empty path".into()), String::new());
    }
    let resolved = match shell::resolve_agent_path(raw_path, cwd, env) {
        Ok(path) => path,
        Err(error) => {
            return (
                Decision::Ask(format!("{raw_path}: {error}")),
                raw_path.to_string(),
            )
        }
    };
    let key = to_canon(&resolved);
    let sensitive = if is_read_tool(tool) {
        crate::modules::fs::protect::readable_violation(&resolved)
    } else {
        crate::modules::fs::protect::writable_violation(&resolved)
    };
    if let Some(reason) = sensitive {
        return (Decision::Deny(reason), key);
    }
    if !resolved.starts_with(workspace) {
        return (
            Decision::Ask(format!(
                "path is outside the agent workspace: {}",
                resolved.display()
            )),
            key,
        );
    }
    (Decision::Allow, key)
}

pub fn evaluate_request(
    tool: &str,
    command: Option<&str>,
    path: Option<&str>,
    workspace: &Path,
    cwd: &Path,
    env: shell::EnvLookup<'_>,
) -> (Decision, String) {
    if tool == "shell" {
        let command = command.unwrap_or_default();
        let result = analyze_with_env(command, workspace, cwd, env);
        (result.decision, command_key(command))
    } else if classify_path_tool(tool) {
        evaluate_path(tool, path.unwrap_or_default(), workspace, cwd, env)
    } else {
        (
            Decision::Deny(format!("unknown agent tool: {tool}")),
            String::new(),
        )
    }
}

impl PermissionState {
    pub fn configure_store(&self, path: PathBuf) {
        if let Ok(mut slot) = self.store.lock() {
            *slot = Some(path.clone());
        }
        self.load_rules(&path);
    }

    fn load_rules(&self, path: &Path) {
        let Ok(contents) = fs::read_to_string(path) else {
            return;
        };
        let Ok(rules) = serde_json::from_str::<Vec<Rule>>(&contents) else {
            return;
        };
        if let Ok(mut inner) = self.inner.lock() {
            inner.rules = rules.into_iter().take(MAX_RULES).collect();
        }
    }

    fn persist(&self, rules: &[Rule]) -> Result<(), String> {
        let path = self
            .store
            .lock()
            .map_err(|_| "permission store lock poisoned".to_string())?
            .clone();
        let Some(path) = path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = serde_json::to_string_pretty(rules).map_err(|e| e.to_string())?;
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, format!("{body}\n")).map_err(|e| e.to_string())?;
        fs::rename(&temp, &path).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn cleanup(inner: &mut Inner) {
        let now = Instant::now();
        inner
            .pending
            .retain(|_, entry| now.duration_since(entry.created) < APPROVAL_TTL);
        inner
            .grants
            .retain(|_, entry| now.duration_since(entry.created) < GRANT_TTL);
    }

    fn has_rule(inner: &Inner, workspace: &str, tool: &str, key: &str) -> bool {
        inner
            .rules
            .iter()
            .any(|rule| rule.workspace == workspace && rule.tool == tool && rule.key == key)
    }

    pub fn check(
        &self,
        session: &str,
        workspace_root: &Path,
        tool: &str,
        command: Option<&str>,
        path: Option<&str>,
        cwd: Option<&Path>,
    ) -> Result<CheckResult, String> {
        let (workspace, workspace_key) = workspace_identity(workspace_root);
        let cwd = cwd
            .map(canonical_with_suffix)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| workspace.clone());
        let env = process_env;
        let (mut decision, key) = evaluate_request(tool, command, path, &workspace, &cwd, &env);

        let rule_allowed = matches!(decision, Decision::Ask(_))
            && self
                .inner
                .lock()
                .map(|inner| Self::has_rule(&inner, &workspace_key, tool, &key))
                .unwrap_or(false);
        if rule_allowed {
            decision = Decision::Allow;
        }

        match decision {
            Decision::Allow => {
                audit::record(
                    "agent-permission",
                    "allowed",
                    &format!("tool={tool} workspace={workspace_key} key={key}"),
                );
                Ok(CheckResult {
                    decision: Decision::Allow,
                    key,
                    request_id: None,
                })
            }
            Decision::Deny(reason) => {
                audit::record(
                    "agent-permission",
                    "denied",
                    &format!("tool={tool} workspace={workspace_key} reason={reason}"),
                );
                Ok(CheckResult {
                    decision: Decision::Deny(reason),
                    key,
                    request_id: None,
                })
            }
            Decision::Ask(reason) => {
                let mut inner = self
                    .inner
                    .lock()
                    .map_err(|_| "permission state lock poisoned".to_string())?;
                Self::cleanup(&mut inner);
                inner.next_id += 1;
                let request_id = random_token(&format!("perm-{}", inner.next_id));
                inner.pending.insert(
                    request_id.clone(),
                    Pending {
                        session: session.to_string(),
                        workspace: workspace_key.clone(),
                        tool: tool.to_string(),
                        key: key.clone(),
                        created: Instant::now(),
                    },
                );
                drop(inner);
                audit::record(
                    "agent-permission",
                    "prompted",
                    &format!("tool={tool} workspace={workspace_key} reason={reason}"),
                );
                Ok(CheckResult {
                    decision: Decision::Ask(reason),
                    key,
                    request_id: Some(request_id),
                })
            }
        }
    }

    pub fn resolve(
        &self,
        session: &str,
        request_id: &str,
        choice: &str,
    ) -> Result<ResolveResult, String> {
        let choice = choice.to_ascii_lowercase();
        if !matches!(choice.as_str(), "allow_once" | "always_allow" | "deny") {
            return Err("invalid permission choice".into());
        }
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "permission state lock poisoned".to_string())?;
        Self::cleanup(&mut inner);
        let Some(pending) = inner.pending.get(request_id).cloned() else {
            audit::record(
                "agent-permission",
                "denied",
                "approval request unknown or expired",
            );
            return Err("permission request is unknown or expired".into());
        };
        if pending.session != session {
            audit::record(
                "agent-permission",
                "denied",
                "approval request belongs to another session",
            );
            return Err("permission request does not belong to this session".into());
        }
        inner.pending.remove(request_id);
        if choice == "deny" {
            drop(inner);
            audit::record(
                "agent-permission",
                "denied",
                &format!(
                    "tool={} workspace={} key={} user denied",
                    pending.tool, pending.workspace, pending.key
                ),
            );
            return Ok(ResolveResult {
                decision: "deny".into(),
                approval_id: None,
                reason: Some("denied by user".into()),
            });
        }
        let grant_id = random_token("grant");
        inner.grants.insert(
            grant_id.clone(),
            Grant {
                session: pending.session.clone(),
                workspace: pending.workspace.clone(),
                tool: pending.tool.clone(),
                key: pending.key.clone(),
                created: Instant::now(),
                used: false,
            },
        );
        let mut rules_snapshot = None;
        if choice == "always_allow" {
            let rule = Rule {
                workspace: pending.workspace.clone(),
                tool: pending.tool.clone(),
                key: pending.key.clone(),
            };
            if !inner.rules.contains(&rule) {
                if inner.rules.len() >= MAX_RULES {
                    inner.rules.remove(0);
                }
                inner.rules.push(rule);
            }
            rules_snapshot = Some(inner.rules.clone());
        }
        drop(inner);
        if let Some(rules) = &rules_snapshot {
            if let Err(error) = self.persist(rules) {
                audit::record(
                    "agent-permission",
                    "denied",
                    &format!("could not persist permission rule: {error}"),
                );
                return Err(format!("could not persist permission rule: {error}"));
            }
        }
        audit::record(
            "agent-permission",
            "allowed",
            &format!(
                "tool={} workspace={} key={} choice={}",
                pending.tool, pending.workspace, pending.key, choice
            ),
        );
        Ok(ResolveResult {
            decision: "allow".into(),
            approval_id: Some(grant_id),
            reason: None,
        })
    }

    fn consume_grant(
        &self,
        session: &str,
        workspace: &str,
        tool: &str,
        key: &str,
        approval_id: &str,
    ) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        Self::cleanup(&mut inner);
        let Some(grant) = inner.grants.get_mut(approval_id) else {
            return false;
        };
        if grant.used {
            return false;
        }
        let matches = grant.session == session
            && grant.workspace == workspace
            && grant.tool == tool
            && grant.key == key
            && Instant::now().duration_since(grant.created) < GRANT_TTL;
        if matches {
            grant.used = true;
            inner.grants.remove(approval_id);
        }
        matches
    }

    /// Native enforcement for an agent operation. Re-evaluates against the
    /// immutable session workspace and returns an error unless the operation is
    /// automatically allowed, matches an Always Allow rule, or carries a valid
    /// single-use grant for this exact operation.
    #[allow(clippy::too_many_arguments)]
    pub fn authorize(
        &self,
        session: &str,
        workspace_root: &Path,
        tool: &str,
        command: Option<&str>,
        path: Option<&str>,
        cwd: Option<&Path>,
        approval_id: Option<&str>,
    ) -> Result<(), String> {
        let (workspace, workspace_key) = workspace_identity(workspace_root);
        let cwd = cwd
            .map(canonical_with_suffix)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| workspace.clone());
        let env = process_env;
        let (decision, key) = evaluate_request(tool, command, path, &workspace, &cwd, &env);
        match decision {
            Decision::Allow => {
                audit::record(
                    "agent-permission",
                    "allowed",
                    &format!("tool={tool} workspace={workspace_key} key={key} mode=auto"),
                );
                Ok(())
            }
            Decision::Deny(reason) => {
                audit::record(
                    "agent-permission",
                    "denied",
                    &format!("tool={tool} workspace={workspace_key} reason={reason}"),
                );
                Err(reason)
            }
            Decision::Ask(reason) => {
                let has_rule = self
                    .inner
                    .lock()
                    .map(|inner| Self::has_rule(&inner, &workspace_key, tool, &key))
                    .unwrap_or(false);
                if has_rule {
                    audit::record(
                        "agent-permission",
                        "allowed",
                        &format!("tool={tool} workspace={workspace_key} key={key} mode=rule"),
                    );
                    return Ok(());
                }
                if let Some(id) = approval_id {
                    if self.consume_grant(session, &workspace_key, tool, &key, id) {
                        audit::record(
                            "agent-permission",
                            "allowed",
                            &format!(
                                "tool={tool} workspace={workspace_key} key={key} mode=approved"
                            ),
                        );
                        return Ok(());
                    }
                    audit::record(
                        "agent-permission",
                        "denied",
                        &format!("tool={tool} workspace={workspace_key} invalid approval grant"),
                    );
                    return Err("permission approval is invalid, expired, or already used".into());
                }
                audit::record(
                    "agent-permission",
                    "denied",
                    &format!("tool={tool} workspace={workspace_key} missing approval: {reason}"),
                );
                Err(format!("permission required: {reason}"))
            }
        }
    }

    pub fn rules_for(&self, workspace_root: &Path) -> Vec<PermissionRuleInfo> {
        let (_workspace, workspace_key) = workspace_identity(workspace_root);
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        inner
            .rules
            .iter()
            .filter(|rule| rule.workspace == workspace_key)
            .map(|rule| PermissionRuleInfo {
                tool: rule.tool.clone(),
                key: rule.key.clone(),
            })
            .collect()
    }
}

/// Installs the persisted rule file in the app data directory. Called once
/// during app setup. Renders cannot write this file (see `fs::protect`).
pub fn init_store(app: &tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("app data dir unavailable: {e}"))?;
    let state = app.state::<PermissionState>();
    state.configure_store(directory.join(STORE_FILENAME));
    Ok(())
}

fn session_workspace(agent: &AiSessionState, session: &str) -> Result<PathBuf, String> {
    agent
        .workspace_root(session)
        .ok_or_else(|| "agent session token is not active".to_string())
}

fn decision_label(decision: &Decision) -> (&'static str, Option<String>) {
    match decision {
        Decision::Allow => ("allow", None),
        Decision::Ask(reason) => ("ask", Some(reason.clone())),
        Decision::Deny(reason) => ("deny", Some(reason.clone())),
    }
}

#[tauri::command]
pub fn ai_permission_check(
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    session: String,
    tool: String,
    command: Option<String>,
    path: Option<String>,
    cwd: Option<String>,
) -> Result<PermissionCheckResponse, String> {
    let workspace = session_workspace(agent.inner(), &session)?;
    let cwd_path = cwd
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let result = permissions.check(
        &session,
        &workspace,
        &tool,
        command.as_deref(),
        path.as_deref(),
        cwd_path.as_deref(),
    )?;
    let (decision, reason) = decision_label(&result.decision);
    Ok(PermissionCheckResponse {
        decision: decision.into(),
        reason,
        request_id: result.request_id,
    })
}

#[tauri::command]
pub fn ai_permission_resolve(
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    session: String,
    request_id: String,
    choice: String,
) -> Result<PermissionResolveResponse, String> {
    // Session must still be live; an expired session cannot resolve approvals.
    let _ = session_workspace(agent.inner(), &session)?;
    let result = permissions.resolve(&session, &request_id, &choice)?;
    Ok(PermissionResolveResponse {
        decision: result.decision,
        approval_id: result.approval_id,
        reason: result.reason,
    })
}

#[tauri::command]
pub fn ai_permission_rules(
    agent: State<'_, AiSessionState>,
    permissions: State<'_, PermissionState>,
    session: String,
) -> Result<Vec<PermissionRuleInfo>, String> {
    let workspace = session_workspace(agent.inner(), &session)?;
    Ok(permissions.rules_for(&workspace))
}

/// Shared helper used by `ai_session` commands to enforce a native permission
/// decision before executing an agent operation.
#[allow(clippy::too_many_arguments)]
pub fn require_permission(
    agent: &AiSessionState,
    permissions: &PermissionState,
    session: &str,
    tool: &str,
    command: Option<&str>,
    path: Option<&str>,
    cwd: Option<&Path>,
    approval_id: Option<&str>,
) -> Result<(), String> {
    let workspace = session_workspace(agent, session)?;
    permissions.authorize(session, &workspace, tool, command, path, cwd, approval_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let workspace = canonical_with_suffix(root.path());
        (root, workspace)
    }

    fn env_for(workspace: &Path) -> impl Fn(&str) -> Option<String> + '_ {
        let home = workspace.parent().unwrap().join("fake-home");
        move |key: &str| match key.to_ascii_uppercase().as_str() {
            "HOME" | "USERPROFILE" => Some(home.to_string_lossy().into_owned()),
            _ => None,
        }
    }

    #[test]
    fn path_ops_allow_inside_and_ask_outside() {
        let (_root, workspace) = fixture();
        let outside = tempfile::tempdir().unwrap();
        let home_env = env_for(&workspace);
        let inside = workspace.join("src/new.ts");
        let (decision, key) = evaluate_path(
            "write_file",
            &inside.to_string_lossy(),
            &workspace,
            &workspace,
            &home_env,
        );
        assert_eq!(decision, Decision::Allow);
        assert!(key.ends_with("new.ts"));

        let (decision, _) = evaluate_path(
            "read_file",
            &outside.path().join("secret.txt").to_string_lossy(),
            &workspace,
            &workspace,
            &home_env,
        );
        assert!(matches!(decision, Decision::Ask(_)));

        let (decision, _) = evaluate_path(
            "write_file",
            "../escape.txt",
            &workspace,
            &workspace,
            &home_env,
        );
        assert!(matches!(decision, Decision::Ask(_)));

        let (decision, _) = evaluate_path(
            "read_file",
            &workspace.join(".env").to_string_lossy(),
            &workspace,
            &workspace,
            &home_env,
        );
        assert!(matches!(decision, Decision::Deny(_)));
    }

    #[test]
    fn check_creates_request_and_resolve_allow_once_is_single_use() {
        let (_root, workspace) = fixture();
        let state = PermissionState::default();
        let result = state
            .check(
                "s1",
                &workspace,
                "shell",
                Some("touch ../outside.txt"),
                None,
                None,
            )
            .unwrap();
        assert!(matches!(result.decision, Decision::Ask(_)));
        let request_id = result.request_id.clone().expect("ask has request id");
        let resolved = state.resolve("s1", &request_id, "allow_once").unwrap();
        assert_eq!(resolved.decision, "allow");
        let grant = resolved.approval_id.expect("grant id");
        // Original request was removed.
        assert!(state.resolve("s1", &request_id, "allow_once").is_err());
        // Grant works once for the exact operation.
        assert!(state
            .authorize(
                "s1",
                &workspace,
                "shell",
                Some("touch ../outside.txt"),
                None,
                None,
                Some(&grant)
            )
            .is_ok());
        assert!(state
            .authorize(
                "s1",
                &workspace,
                "shell",
                Some("touch ../outside.txt"),
                None,
                None,
                Some(&grant)
            )
            .is_err());
        // A grant for one command cannot authorize another operation.
        let second = state
            .check(
                "s1",
                &workspace,
                "shell",
                Some("touch ../other.txt"),
                None,
                None,
            )
            .unwrap();
        let second_id = second.request_id.unwrap();
        let second_grant = state
            .resolve("s1", &second_id, "allow_once")
            .unwrap()
            .approval_id
            .unwrap();
        assert!(state
            .authorize(
                "s1",
                &workspace,
                "shell",
                Some("touch ../outside.txt"),
                None,
                None,
                Some(&second_grant)
            )
            .is_err());
    }

    #[test]
    fn always_allow_rule_is_scoped_to_workspace_and_operation_and_persists() {
        let (_root, workspace_a) = fixture();
        let (_root_b, workspace_b) = fixture();
        let store_dir = tempfile::tempdir().unwrap();
        let store_path = store_dir.path().join(STORE_FILENAME);
        let state = PermissionState::default();
        state.configure_store(store_path.clone());

        let ask = state
            .check(
                "s1",
                &workspace_a,
                "write_file",
                None,
                Some("../outside.txt"),
                None,
            )
            .unwrap();
        assert!(matches!(ask.decision, Decision::Ask(_)));
        let request_id = ask.request_id.unwrap();
        state.resolve("s1", &request_id, "always_allow").unwrap();

        // Same workspace and operation is now allowed without approval.
        let again = state
            .check(
                "s1",
                &workspace_a,
                "write_file",
                None,
                Some("../outside.txt"),
                None,
            )
            .unwrap();
        assert_eq!(again.decision, Decision::Allow);
        // Different workspace does not share the rule.
        let other = state
            .check(
                "s2",
                &workspace_b,
                "write_file",
                None,
                Some("../outside.txt"),
                None,
            )
            .unwrap();
        assert!(matches!(other.decision, Decision::Ask(_)));
        // Different operation in the same workspace does not share the rule.
        let other_op = state
            .check(
                "s1",
                &workspace_a,
                "write_file",
                None,
                Some("../other.txt"),
                None,
            )
            .unwrap();
        assert!(matches!(other_op.decision, Decision::Ask(_)));

        // Rules reload from the persisted file.
        let reloaded = PermissionState::default();
        reloaded.configure_store(store_path);
        let after_reload = reloaded
            .check(
                "s3",
                &workspace_a,
                "write_file",
                None,
                Some("../outside.txt"),
                None,
            )
            .unwrap();
        assert_eq!(after_reload.decision, Decision::Allow);
    }

    #[test]
    fn deny_records_denial_and_never_executes_or_grants() {
        let (_root, workspace) = fixture();
        let state = PermissionState::default();
        let result = state
            .check("s1", &workspace, "shell", Some("rm -rf /"), None, None)
            .unwrap();
        assert!(matches!(result.decision, Decision::Deny(_)));
        assert!(result.request_id.is_none());
        assert!(state
            .authorize(
                "s1",
                &workspace,
                "shell",
                Some("rm -rf /"),
                None,
                None,
                None
            )
            .is_err());
    }

    #[test]
    fn pending_request_cannot_be_resolved_by_another_session() {
        let (_root, workspace) = fixture();
        let state = PermissionState::default();
        let result = state
            .check(
                "s1",
                &workspace,
                "shell",
                Some("touch ../outside.txt"),
                None,
                None,
            )
            .unwrap();
        let request_id = result.request_id.unwrap();
        assert!(state.resolve("s2", &request_id, "allow_once").is_err());
        // Still resolvable by its own session.
        assert!(state.resolve("s1", &request_id, "deny").is_ok());
    }

    #[test]
    fn native_authorize_refuses_missing_or_forged_approval() {
        let (_root, workspace) = fixture();
        let state = PermissionState::default();
        assert!(state
            .authorize(
                "s1",
                &workspace,
                "shell",
                Some("touch ../outside.txt"),
                None,
                None,
                Some("grant-forged")
            )
            .is_err());
        let inside = workspace.join("inside.txt");
        assert!(state
            .authorize(
                "s1",
                &workspace,
                "write_file",
                None,
                Some(&inside.to_string_lossy()),
                None,
                None
            )
            .is_ok());
    }
}
