use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::Serialize;
use tauri::Emitter;
use tempfile::NamedTempFile;

use crate::modules::workspace::{
    ensure_authorized, ensure_authorized_path, resolve_path, WorkspaceEnv, WorkspaceRegistry,
};

const MAX_READ_BYTES: u64 = 10 * 1024 * 1024; // 10 MB
/// Ceiling for explicit "open anyway"; mirrored as FORCE_READ_LIMIT in useDocument.ts.
const FORCE_MAX_READ_BYTES: u64 = 50 * 1024 * 1024;
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ReadResult {
    Text {
        content: String,
        size: u64,
        mtime: u64,
    },
    Binary {
        size: u64,
    },
    /// File exceeds MAX_READ_BYTES. UI decides whether to offer "open anyway".
    TooLarge {
        size: u64,
        limit: u64,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StatKind {
    File,
    Dir,
    Symlink,
}

#[derive(Serialize)]
pub struct FileStat {
    pub size: u64,
    pub mtime: u64,
    pub kind: StatKind,
}

fn mtime_millis(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Identity of an open file handle. Used to confirm that an already-open
/// handle still points at the path that passed authorization, closing the
/// window where a symlink is swapped after validation.
#[cfg(unix)]
fn identity_token(file: &fs::File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    Ok((meta.dev(), meta.ino()))
}

#[cfg(target_os = "windows")]
fn identity_token(file: &fs::File) -> io::Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
    Ok((info.dwVolumeSerialNumber as u64, index))
}

#[cfg(not(any(unix, target_os = "windows")))]
fn identity_token(file: &fs::File) -> io::Result<(u64, u64)> {
    let meta = file.metadata()?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_nanos() as u64);
    Ok((modified, meta.len()))
}

/// Opens `target` and proves, after the handle exists, that the path still
/// resolves to an authorized file and that the handle is that same file. A
/// local writer that swaps a component to a symlink between the pre-check and
/// the open makes the second canonicalization or identity check fail.
fn open_verified_authorized(
    registry: &WorkspaceRegistry,
    target: &Path,
) -> Result<(fs::File, fs::Metadata), String> {
    let file = fs::File::open(target).map_err(|e| {
        log::debug!("fs_read_file open({}) failed: {e}", target.display());
        e.to_string()
    })?;
    let handle_meta = file.metadata().map_err(|e| e.to_string())?;
    let handle_token = identity_token(&file).map_err(|e| e.to_string())?;
    let actual = fs::canonicalize(target).map_err(|e| e.to_string())?;
    ensure_authorized_path(registry, &actual)?;
    let actual_file = fs::File::open(&actual).map_err(|e| e.to_string())?;
    let actual_token = identity_token(&actual_file).map_err(|e| e.to_string())?;
    if handle_token != actual_token {
        return Err("path changed while it was being opened".into());
    }
    Ok((file, handle_meta))
}

#[tauri::command]
pub async fn fs_read_file(
    path: String,
    workspace: Option<WorkspaceEnv>,
    force: Option<bool>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<ReadResult, String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let target = ensure_authorized_path(&registry, &resolve_path(&path, &workspace))?;
    let (file, meta) = open_verified_authorized(&registry, &target)?;
    read_opened_file(file, meta, force.unwrap_or(false))
}

fn read_opened_file(file: fs::File, meta: fs::Metadata, force: bool) -> Result<ReadResult, String> {
    let size = meta.len();
    let limit = if force {
        FORCE_MAX_READ_BYTES
    } else {
        MAX_READ_BYTES
    };
    if size > limit {
        return Ok(ReadResult::TooLarge { size, limit });
    }

    let mut bytes = Vec::with_capacity(size.min(limit) as usize);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Ok(ReadResult::TooLarge {
            size: bytes.len() as u64,
            limit,
        });
    }

    // Null-byte sniff on the first chunk. Not perfect (misses UTF-16 BOM
    // cases) but catches the common "this is a PNG" mistake cheaply.
    let sniff_len = bytes.len().min(BINARY_SNIFF_BYTES);
    if bytes[..sniff_len].contains(&0) {
        return Ok(ReadResult::Binary { size });
    }

    match String::from_utf8(bytes) {
        Ok(content) => Ok(ReadResult::Text {
            content,
            size,
            mtime: mtime_millis(&meta),
        }),
        Err(_) => Ok(ReadResult::Binary { size }),
    }
}

#[cfg(test)]
fn read_file_sync(p: &Path, force: bool) -> Result<ReadResult, String> {
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    let file = fs::File::open(p).map_err(|e| e.to_string())?;
    read_opened_file(file, meta, force)
}

#[derive(Serialize, Clone)]
struct FileWrittenEvent {
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

/// Atomic write via O_EXCL tempfile in the target's parent, then rename.
/// The random suffix is what blocks pre-staged symlink attacks.
///
/// `verify` runs immediately before the rename so the caller can confirm the
/// target and its parent are still the authorized path. A symlink at the
/// target name is replaced, never written through.
#[cfg(test)]
fn write_atomic(target: &Path, content: &[u8]) -> Result<(), String> {
    write_atomic_verified(target, content, || Ok(()))
}

fn write_atomic_verified(
    target: &Path,
    content: &[u8],
    verify: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| "path has no parent".to_string())?;
    let mut tmp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    tmp.as_file_mut()
        .write_all(content)
        .map_err(|e| e.to_string())?;
    tmp.as_file_mut().sync_all().map_err(|e| e.to_string())?;
    verify()?;
    tmp.persist(target).map_err(|e| e.error.to_string())?;
    Ok(())
}

/// Returns the new mtime so the editor can track disk state for conflict
/// detection without a follow-up stat.
#[tauri::command]
pub async fn fs_write_file(
    path: String,
    content: String,
    workspace: Option<WorkspaceEnv>,
    source: Option<String>,
    app: tauri::AppHandle,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<u64, String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let target = ensure_authorized_path(&registry, &resolve_path(&path, &workspace))?;
    let original_permissions = fs::metadata(&target).ok().map(|m| m.permissions());
    let reg = &*registry;
    write_atomic_verified(&target, content.as_bytes(), || {
        let actual_parent = fs::canonicalize(
            target
                .parent()
                .ok_or_else(|| "path has no parent".to_string())?,
        )
        .map_err(|e| e.to_string())?;
        if Some(actual_parent.as_path()) != target.parent() {
            return Err("target directory changed while writing".into());
        }
        ensure_authorized_path(reg, &target).map(|_| ())
    })
    .map_err(|e| {
        log::warn!("fs_write_file({}) failed: {e}", target.display());
        e
    })?;

    if let Some(perms) = original_permissions {
        let _ = fs::set_permissions(&target, perms);
    }
    let mtime = fs::metadata(&target).map(|m| mtime_millis(&m)).unwrap_or(0);
    let _ = app.emit(
        "fs:file-written",
        FileWrittenEvent {
            path: path.clone(),
            source,
        },
    );

    Ok(mtime)
}

#[tauri::command]
pub async fn fs_canonicalize(
    path: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<String, String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let p = resolve_path(&path, &workspace);
    // Authorize first: canonicalize alone would confirm any path on disk.
    let canon = ensure_authorized_path(&registry, &p)?;
    Ok(super::to_canon(&canon))
}

#[tauri::command]
pub async fn fs_stat(
    path: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<FileStat, String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let resolved = resolve_path(&path, &workspace);
    // Check-only: `p` must stay unresolved so a symlink entry still reports
    // `StatKind::Symlink` instead of its target's kind.
    ensure_authorized(&registry, &resolved)?;
    let p = resolved;
    let meta = std::fs::metadata(&p).map_err(|e| e.to_string())?;
    // fs::metadata follows symlinks, so the link check needs symlink_metadata.
    let kind = if std::fs::symlink_metadata(&p)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        StatKind::Symlink
    } else if meta.is_dir() {
        StatKind::Dir
    } else {
        StatKind::File
    };
    Ok(FileStat {
        size: meta.len(),
        mtime: mtime_millis(&meta),
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_file_classifies_utf8_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.txt");
        std::fs::write(&f, b"hello world").unwrap();
        match read_file_sync(&f, false).unwrap() {
            ReadResult::Text {
                content,
                size,
                mtime,
            } => {
                assert_eq!(content, "hello world");
                assert_eq!(size, 11);
                assert!(mtime > 0);
            }
            _ => panic!("expected text"),
        }
    }

    #[test]
    fn read_file_detects_binary_via_null_byte() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.bin");
        std::fs::write(&f, b"PNG\0\x89image").unwrap();
        assert!(matches!(
            read_file_sync(&f, false).unwrap(),
            ReadResult::Binary { .. }
        ));
    }

    #[test]
    fn read_file_detects_binary_via_invalid_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.bin");
        // Invalid UTF-8 with no null byte: must still classify as binary.
        std::fs::write(&f, [0xff, 0xfe, 0xfd, 0xfc]).unwrap();
        assert!(matches!(
            read_file_sync(&f, false).unwrap(),
            ReadResult::Binary { .. }
        ));
    }

    #[test]
    fn force_lifts_the_default_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("big.txt");
        std::fs::write(&f, vec![b'a'; (MAX_READ_BYTES + 1) as usize]).unwrap();
        assert!(matches!(
            read_file_sync(&f, false).unwrap(),
            ReadResult::TooLarge { .. }
        ));
        assert!(matches!(
            read_file_sync(&f, true).unwrap(),
            ReadResult::Text { .. }
        ));
    }

    #[test]
    fn overwrites_existing_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"old").unwrap();
        write_atomic(&target, b"new").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn does_not_follow_legacy_staging_symlink() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.txt");
        std::fs::write(&outside, b"untouched").unwrap();

        let target = dir.path().join("note.txt");
        // Pre-stage a symlink at the legacy deterministic staging path.
        let legacy = dir.path().join(".note.txt.tarex.tmp");
        symlink(&outside, &legacy).unwrap();

        write_atomic(&target, b"payload").unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"payload");
        // The pre-staged symlink target must not have been written through.
        assert_eq!(std::fs::read(&outside).unwrap(), b"untouched");
    }

    #[test]
    fn identity_token_distinguishes_different_files() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let file_a = std::fs::File::open(&a).unwrap();
        let file_b = std::fs::File::open(&b).unwrap();
        assert_eq!(
            identity_token(&file_a).unwrap(),
            identity_token(&file_a).unwrap()
        );
        assert_ne!(
            identity_token(&file_a).unwrap(),
            identity_token(&file_b).unwrap()
        );
    }

    #[test]
    fn open_verified_rejects_a_symlink_escape() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        let outside = dir.path().join("outside.txt");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::write(&outside, b"secret").unwrap();
        let registry = WorkspaceRegistry::default();
        registry.authorize(&workspace).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = workspace.join("link.txt");
            symlink(&outside, &link).unwrap();
            let error = open_verified_authorized(&registry, &link).unwrap_err();
            assert!(!error.is_empty());
        }
        // A normal file inside the workspace still opens.
        let inside = workspace.join("ok.txt");
        std::fs::write(&inside, b"ok").unwrap();
        let (_, meta) = open_verified_authorized(&registry, &inside).unwrap();
        assert_eq!(meta.len(), 2);
    }

    #[test]
    fn write_atomic_verified_refuses_when_verification_fails() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"old").unwrap();
        let result = write_atomic_verified(&target, b"new", || Err("swap".into()));
        assert!(result.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
    }
}
