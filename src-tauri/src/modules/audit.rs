//! Append-only local security trail for privileged actions.
//!
//! It records approvals, refusals and process control outcomes, never file
//! contents and never a value that looks like a credential. The log is a local
//! JSONL file under the app data directory; nothing is sent anywhere.

use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const LOG_FILE: &str = "audit.log";
const ROTATED_FILE: &str = "audit.1.log";
const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DETAIL_CHARS: usize = 512;
const MAX_KIND_CHARS: usize = 64;
const MAX_TAIL: usize = 200;

const SECRET_KEYS: &[&str] = &[
    "api_key",
    "apikey",
    "api-key",
    "token",
    "access_token",
    "refresh_token",
    "secret",
    "client_secret",
    "password",
    "passwd",
    "authorization",
    "cookie",
    "private_key",
    "key",
];

const SECRET_PREFIXES: &[&str] = &[
    "sk-", "sk_", "ghp_", "gho_", "ghs_", "xoxb-", "xoxp-", "akia", "aiza", "bearer",
];

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub at: u64,
    pub kind: String,
    pub outcome: String,
    pub detail: String,
}

/// Keeps the last `max` characters, never splitting a UTF-8 sequence.
fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_owned();
    }
    let mut kept: String = value.chars().take(max).collect();
    kept.push('…');
    kept
}

fn normalize_key(value: &str) -> String {
    value
        .trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c == ':')
        .to_ascii_lowercase()
}

fn is_secret_key(value: &str) -> bool {
    SECRET_KEYS.contains(&normalize_key(value).as_str())
}

/// Long opaque runs are credentials far more often than they are prose.
fn looks_like_secret(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    if SECRET_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    {
        return true;
    }
    let body = lower.trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c == ';');
    body.len() >= 32
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '='))
}

/// Redacts credential-shaped tokens from an audit detail string.
pub fn redact(input: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut redact_next = false;
    for word in input.split_whitespace() {
        let bare = word.trim_matches(|c: char| c == ':' || c == ',' || c == ';');
        if redact_next {
            // `Authorization: Bearer <token>` spans two words, so the scheme
            // word must keep the redaction armed for the token after it.
            redact_next = bare.eq_ignore_ascii_case("bearer");
            out.push("[redacted]".to_owned());
            continue;
        }
        if bare.eq_ignore_ascii_case("bearer") {
            out.push("[redacted]".to_owned());
            redact_next = true;
            continue;
        }
        if looks_like_secret(word) {
            out.push("[redacted]".to_owned());
            continue;
        }
        let mut split: Option<(&str, char, &str)> = None;
        if let Some((key, value)) = word.split_once('=') {
            split = Some((key, '=', value));
        } else if let Some((key, value)) = word.split_once(':') {
            split = Some((key, ':', value));
        }
        if let Some((key, separator, value)) = split {
            if is_secret_key(key) {
                let inline = value.trim_matches(|c: char| c == '"' || c == '\'');
                if inline.is_empty() {
                    out.push(format!("{key}{separator}"));
                    redact_next = true;
                } else {
                    out.push(format!("{key}{separator}[redacted]"));
                }
                continue;
            }
        }
        if is_secret_key(bare) {
            out.push(word.to_owned());
            redact_next = true;
            continue;
        }
        out.push(word.to_owned());
    }
    truncate(&out.join(" "), MAX_DETAIL_CHARS)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub struct AuditLog {
    dir: PathBuf,
    write_lock: Mutex<()>,
}

impl AuditLog {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            write_lock: Mutex::new(()),
        }
    }

    fn path(&self) -> PathBuf {
        self.dir.join(LOG_FILE)
    }

    pub fn record(&self, kind: &str, outcome: &str, detail: &str) -> Result<(), String> {
        let entry = AuditEntry {
            at: now_ms(),
            kind: truncate(kind, MAX_KIND_CHARS),
            outcome: truncate(outcome, MAX_KIND_CHARS),
            detail: redact(detail),
        };
        let mut line = serde_json::to_string(&entry).map_err(|error| error.to_string())?;
        line.push('\n');

        let _guard = self.write_lock.lock().map_err(|error| error.to_string())?;
        fs::create_dir_all(&self.dir).map_err(|error| error.to_string())?;
        let path = self.path();
        if fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0) >= MAX_LOG_BYTES {
            let _ = fs::rename(&path, self.dir.join(ROTATED_FILE));
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|error| error.to_string())?;
        file.write_all(line.as_bytes())
            .map_err(|error| error.to_string())
    }

    /// Newest-last window over the current log. Malformed lines are skipped.
    pub fn tail(&self, limit: usize) -> Result<Vec<AuditEntry>, String> {
        let limit = limit.min(MAX_TAIL);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let path = self.path();
        let contents = match fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        };
        let mut entries: Vec<AuditEntry> = contents
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        let start = entries.len().saturating_sub(limit);
        Ok(entries.split_off(start))
    }
}

static LOG: OnceLock<AuditLog> = OnceLock::new();

pub fn init(dir: PathBuf) -> &'static AuditLog {
    LOG.get_or_init(|| AuditLog::new(dir))
}

/// Best-effort write for call sites that must not fail a user action.
pub fn record(kind: &str, outcome: &str, detail: &str) {
    if let Some(log) = LOG.get() {
        if let Err(error) = log.record(kind, outcome, detail) {
            log::warn!("audit record failed: {error}");
        }
    }
}

#[tauri::command]
pub fn audit_record(kind: String, outcome: String, detail: String) -> Result<(), String> {
    let log = LOG
        .get()
        .ok_or_else(|| "the audit log is not initialised".to_owned())?;
    log.record(&kind, &outcome, &detail)
}

#[tauri::command]
pub fn audit_tail(limit: Option<usize>) -> Result<Vec<AuditEntry>, String> {
    let log = LOG
        .get()
        .ok_or_else(|| "the audit log is not initialised".to_owned())?;
    log.tail(limit.unwrap_or(50))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_log(name: &str) -> AuditLog {
        let dir = std::env::temp_dir().join(format!(
            "tarex-audit-{name}-{}-{}",
            std::process::id(),
            now_ms()
        ));
        AuditLog::new(dir)
    }

    #[test]
    fn redacts_values_behind_secret_keys() {
        let redacted = redact("api_key=sk-live-123 password: hunter2 token abc");
        assert!(!redacted.contains("sk-live-123"));
        assert!(!redacted.contains("hunter2"));
        assert!(!redacted.contains("abc"));
        assert!(redacted.contains("api_key=[redacted]"));
        assert!(redacted.contains("password: [redacted]"));
    }

    #[test]
    fn redacts_bearer_credentials_and_provider_keys() {
        let redacted = redact("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9 ghp_abcdefghijklmnop");
        assert!(!redacted.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!redacted.contains("ghp_abcdefghijklmnop"));
        assert!(redacted.contains("[redacted]"));
    }

    #[test]
    fn keeps_ordinary_audit_details_readable() {
        let detail = "end task python pid=4242";
        assert_eq!(redact(detail), detail);
        let path = "write_file src/modules/audit.rs";
        assert_eq!(redact(path), path);
    }

    #[test]
    fn bounds_the_recorded_detail() {
        let long = "a".repeat(MAX_DETAIL_CHARS * 2);
        assert!(redact(&long).chars().count() <= MAX_DETAIL_CHARS + 1);
    }

    #[test]
    fn writes_jsonl_and_tails_newest_last() {
        let log = temp_log("tail");
        log.record("tool-approval", "allowed", "write_file src/main.ts")
            .unwrap();
        log.record("tool-approval", "denied", "run_command npm install")
            .unwrap();

        let entries = log.tail(10).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].outcome, "allowed");
        assert_eq!(entries[1].outcome, "denied");
        assert_eq!(entries[1].detail, "run_command npm install");

        let limited = log.tail(1).unwrap();
        assert_eq!(limited.len(), 1);
        assert_eq!(limited[0].outcome, "denied");

        let raw = fs::read_to_string(log.path()).unwrap();
        assert_eq!(raw.lines().count(), 2);
        assert_eq!(log.tail(0).unwrap().len(), 0);

        let _ = fs::remove_dir_all(&log.dir);
    }

    #[test]
    fn skips_a_malformed_line_instead_of_failing() {
        let log = temp_log("malformed");
        fs::create_dir_all(&log.dir).unwrap();
        fs::write(
            log.path(),
            "{\"at\":1,\"kind\":\"a\",\"outcome\":\"allowed\",\"detail\":\"ok\"}\nnot json\n",
        )
        .unwrap();
        let entries = log.tail(10).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].kind, "a");
        let _ = fs::remove_dir_all(&log.dir);
    }

    #[test]
    fn tail_is_empty_before_the_first_record() {
        let log = temp_log("empty");
        assert!(log.tail(5).unwrap().is_empty());
    }
}
