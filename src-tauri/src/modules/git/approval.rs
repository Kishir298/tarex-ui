//! Single-use approval tokens for remote Git actions.
//!
//! `git_fetch`, `git_pull_ff_only` and `git_push` talk to a remote. The
//! `git_approval_grant` command shows a native confirmation dialog owned by
//! Rust and only mints a token after the user answers it. The renderer cannot
//! mint a token on its own, so a compromised webview cannot approve a remote
//! action without a human seeing the prompt.
//!
//! Each token is bound to one repository and one action and is consumed before
//! the command runs `git`. Missing, reused, expired or mismatched tokens are
//! refused at the native boundary and recorded in the audit log. A plain fetch
//! is remembered for the session after its first native confirmation so the
//! opt-in background fetch does not prompt on every refresh; push and pull
//! always ask again.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::modules::audit;

/// The actions that may leave the machine. Anything else is refused before a
/// token is minted.
pub const REMOTE_ACTIONS: [&str; 3] = ["fetch", "pull", "push"];

/// How long an approval stays usable. The renderer mints a token right before
/// the action, so a short window is enough and a leaked token goes stale.
pub const APPROVAL_TTL: Duration = Duration::from_secs(60);

/// Upper bound on unused approvals, so a renderer cannot grow the map without
/// limit by granting tokens it never consumes.
const MAX_PENDING: usize = 64;

pub const APPROVAL_ERROR: &str = "remote git action is not approved";

/// An approval token that Rust issued and that has not been used yet.
#[derive(Default)]
pub struct GitApprovalState {
    pending: Mutex<HashMap<String, PendingApproval>>,
    /// Repositories whose read-only fetch the user confirmed this session.
    session_fetch: Mutex<HashSet<String>>,
    counter: AtomicU64,
}

struct PendingApproval {
    action: String,
    repo_root: String,
    expires: Instant,
}

fn action_valid(action: &str) -> bool {
    REMOTE_ACTIONS.contains(&action)
}

/// Compares repository roots the way the renderer and `git` name them:
/// forward slashes, no trailing slash. Case is left alone because Unix paths
/// are case-sensitive.
fn normalize_repo_root(repo_root: &str) -> String {
    let normalized = repo_root.trim().replace('\\', "/");
    normalized.trim_end_matches('/').to_string()
}

fn new_token(counter: u64) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    // Uniqueness comes from the process id, the clock and the counter, not
    // from secrecy.
    format!("ga-{}-{}-{}", std::process::id(), nanos, counter)
}

impl GitApprovalState {
    /// Mint an approval for one repository and one action.
    pub fn grant(&self, repo_root: &str, action: &str) -> Result<String, String> {
        self.grant_with(repo_root, action, Instant::now(), APPROVAL_TTL)
    }

    fn grant_with(
        &self,
        repo_root: &str,
        action: &str,
        now: Instant,
        ttl: Duration,
    ) -> Result<String, String> {
        if !action_valid(action) {
            audit::record(
                "git-remote",
                "denied",
                &format!("grant refused: unknown action={action}"),
            );
            return Err(format!("unknown remote git action: {action}"));
        }
        let repo_root = normalize_repo_root(repo_root);
        if repo_root.is_empty() {
            return Err("a repository root is required for remote approval".into());
        }
        let sequence = self.counter.fetch_add(1, Ordering::Relaxed);
        let token = new_token(sequence);
        let mut pending = self.pending.lock().expect("git approval state poisoned");
        if pending.len() >= MAX_PENDING {
            pending.retain(|_, entry| entry.expires > now);
            if pending.len() >= MAX_PENDING {
                return Err("too many pending remote git approvals".into());
            }
        }
        pending.insert(
            token.clone(),
            PendingApproval {
                action: action.to_string(),
                repo_root,
                expires: now + ttl,
            },
        );
        Ok(token)
    }

    /// `true` when the user already confirmed a fetch for this repository in
    /// the current process. Only the read-only fetch is remembered.
    pub fn session_fetch_allowed(&self, repo_root: &str) -> bool {
        let key = normalize_repo_root(repo_root);
        self.session_fetch
            .lock()
            .expect("git approval state poisoned")
            .contains(&key)
    }

    /// Remembers a confirmed fetch for this session. Other actions are ignored
    /// because they change local state or publish work to a remote.
    pub fn remember_session_fetch(&self, repo_root: &str) {
        let key = normalize_repo_root(repo_root);
        if key.is_empty() {
            return;
        }
        let mut set = self
            .session_fetch
            .lock()
            .expect("git approval state poisoned");
        if set.len() < MAX_PENDING {
            set.insert(key);
        }
    }

    /// Use an approval. The token is removed before it is checked, so a
    /// second call with the same token always fails.
    pub fn consume(&self, token: &str, repo_root: &str, action: &str) -> Result<(), String> {
        self.consume_at(token, repo_root, action, Instant::now())
    }

    fn consume_at(
        &self,
        token: &str,
        repo_root: &str,
        action: &str,
        now: Instant,
    ) -> Result<(), String> {
        let entry = {
            let mut pending = self.pending.lock().expect("git approval state poisoned");
            pending.remove(token.trim())
        };
        let Some(entry) = entry else {
            return Err(APPROVAL_ERROR.into());
        };
        if entry.expires <= now {
            return Err("remote git approval has expired".into());
        }
        if entry.action != action {
            return Err("remote git approval is for a different action".into());
        }
        if entry.repo_root != normalize_repo_root(repo_root) {
            return Err("remote git approval is for a different repository".into());
        }
        Ok(())
    }

    #[cfg(test)]
    fn pending_len(&self) -> usize {
        self.pending
            .lock()
            .expect("git approval state poisoned")
            .len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_granted_action_is_accepted_once() {
        let state = GitApprovalState::default();
        let token = state.grant("C:/repo", "push").unwrap();
        assert!(state.consume(&token, "C:/repo", "push").is_ok());
        assert_eq!(
            state.consume(&token, "C:/repo", "push").unwrap_err(),
            APPROVAL_ERROR
        );
    }

    #[test]
    fn an_unknown_token_is_refused() {
        let state = GitApprovalState::default();
        assert_eq!(
            state
                .consume("not-a-token", "C:/repo", "fetch")
                .unwrap_err(),
            APPROVAL_ERROR
        );
    }

    #[test]
    fn the_token_is_bound_to_one_action() {
        let state = GitApprovalState::default();
        let token = state.grant("C:/repo", "fetch").unwrap();
        let error = state.consume(&token, "C:/repo", "push").unwrap_err();
        assert!(
            error.contains("different action"),
            "unexpected error: {error}"
        );
        // The failed use already consumed the token.
        assert_eq!(state.pending_len(), 0);
    }

    #[test]
    fn the_token_is_bound_to_one_repository() {
        let state = GitApprovalState::default();
        let token = state.grant("C:/repo", "pull").unwrap();
        let error = state.consume(&token, "C:/other", "pull").unwrap_err();
        assert!(
            error.contains("different repository"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn separators_and_trailing_slashes_do_not_matter() {
        let state = GitApprovalState::default();
        let token = state.grant("C:\\repo\\", "push").unwrap();
        assert!(state.consume(&token, "C:/repo", "push").is_ok());
    }

    #[test]
    fn an_expired_approval_is_refused() {
        let state = GitApprovalState::default();
        let now = Instant::now();
        let token = state
            .grant_with("C:/repo", "push", now, Duration::from_secs(60))
            .unwrap();
        let later = now + Duration::from_secs(61);
        let error = state
            .consume_at(&token, "C:/repo", "push", later)
            .unwrap_err();
        assert!(error.contains("expired"), "unexpected error: {error}");
    }

    #[test]
    fn unknown_actions_are_refused_before_a_token_exists() {
        let state = GitApprovalState::default();
        assert!(state.grant("C:/repo", "checkout").is_err());
        assert!(state.grant("", "push").is_err());
        assert_eq!(state.pending_len(), 0);
    }

    #[test]
    fn only_fetch_is_remembered_for_the_session() {
        let state = GitApprovalState::default();
        assert!(!state.session_fetch_allowed("C:/repo"));
        state.remember_session_fetch("C:\\repo\\");
        assert!(state.session_fetch_allowed("C:/repo"));
        assert!(!state.session_fetch_allowed("C:/other"));
    }

    #[test]
    fn the_pending_map_is_bounded() {
        let state = GitApprovalState::default();
        let now = Instant::now();
        for _ in 0..MAX_PENDING {
            state
                .grant_with("C:/repo", "fetch", now, Duration::from_secs(60))
                .unwrap();
        }
        assert!(state
            .grant_with("C:/repo", "fetch", now, Duration::from_secs(60))
            .is_err());
    }
}
