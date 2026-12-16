use crate::modules::fs::relative;
use crate::modules::workspace::{
    ensure_authorized, ensure_writable, ensure_writable_path, resolve_path, WorkspaceEnv,
    WorkspaceRegistry,
};
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum FsMoveResult {
    Moved,
    Conflict { replaceable: bool, token: String },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FsDeleteBatchResult {
    deleted: Vec<String>,
    failed: usize,
}

fn is_conflict(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty
    )
}

fn io_error(error: io::Error, path: &Path) -> String {
    match error.kind() {
        io::ErrorKind::AlreadyExists => format!("already exists: {}", path.display()),
        io::ErrorKind::NotFound => format!("not found: {}", path.display()),
        _ => error.to_string(),
    }
}

fn resolve_authorized_root(
    root: &str,
    workspace: &WorkspaceEnv,
    registry: &WorkspaceRegistry,
) -> Result<PathBuf, String> {
    let resolved = resolve_path(root, workspace);
    let canonical = registry
        .canonicalize_cached(resolved)
        .map_err(|error| format!("workspace root is not accessible: {error}"))?;
    if registry.is_authorized(&canonical) {
        Ok(canonical)
    } else {
        Err(format!(
            "workspace root is not authorized: {}",
            canonical.display()
        ))
    }
}

fn authorization_root(registry: &WorkspaceRegistry, target: &Path) -> Result<PathBuf, String> {
    registry.authorization_root(target).ok_or_else(|| {
        format!(
            "path is outside the authorized workspace: {}",
            target.display()
        )
    })
}

fn move_conflict(meta: &relative::EntryMeta, replaceable: bool) -> FsMoveResult {
    FsMoveResult::Conflict {
        replaceable,
        token: meta.token.clone(),
    }
}

/// Creates a new empty file. Fails if the file already exists.
#[tauri::command]
pub fn fs_create_file(
    path: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let resolved = resolve_path(&path, &workspace);
    let target = ensure_writable_path(&registry, &resolved)?;
    let root = authorization_root(&registry, &target)?;
    fs_create_file_impl(&root, &target)
}

fn fs_create_file_impl(root: &Path, target: &Path) -> Result<(), String> {
    relative::create_file_exclusive(root, target).map_err(|error| {
        log::debug!("fs_create_file({}) failed: {error}", target.display());
        io_error(error, target)
    })
}

/// Creates a new directory. Fails if the directory already exists.
/// Parents are created as needed, relative to the opened workspace root handle.
#[tauri::command]
pub fn fs_create_dir(
    path: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let resolved = resolve_path(&path, &workspace);
    let target = ensure_writable_path(&registry, &resolved)?;
    let root = authorization_root(&registry, &target)?;
    fs_create_dir_impl(&root, &target)
}

fn fs_create_dir_impl(root: &Path, target: &Path) -> Result<(), String> {
    relative::create_dir_all_exclusive(root, target).map_err(|error| {
        log::debug!("fs_create_dir({}) failed: {error}", target.display());
        io_error(error, target)
    })
}

/// Renames (or moves) a path. Refuses to overwrite an existing target.
#[tauri::command]
pub fn fs_rename(
    from: String,
    to: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let from_target = ensure_writable_path(&registry, &resolve_path(&from, &workspace))?;
    let to_target = ensure_writable_path(&registry, &resolve_path(&to, &workspace))?;
    let from_root = authorization_root(&registry, &from_target)?;
    let to_root = authorization_root(&registry, &to_target)?;
    fs_rename_impl(&from_root, &from_target, &to_root, &to_target)
}

fn fs_rename_impl(
    from_root: &Path,
    from_target: &Path,
    to_root: &Path,
    to_target: &Path,
) -> Result<(), String> {
    relative::rename_entry(from_root, from_target, to_root, to_target, false).map_err(|error| {
        log::debug!(
            "fs_rename({} -> {}) failed: {error}",
            from_target.display(),
            to_target.display()
        );
        if error.kind() == io::ErrorKind::AlreadyExists {
            format!("already exists: {}", to_target.display())
        } else {
            io_error(error, from_target)
        }
    })
}

/// Moves a path without clobbering unless replacement was explicitly approved.
#[tauri::command]
pub fn fs_move(
    from: String,
    to: String,
    root: String,
    expected_conflict: Option<String>,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<FsMoveResult, String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let root = resolve_authorized_root(&root, &workspace, &registry)?;
    let from_target = ensure_writable_path(&registry, &resolve_path(&from, &workspace))?;
    let to_target = ensure_writable_path(&registry, &resolve_path(&to, &workspace))?;
    fs_move_impl(
        &from_target,
        &to_target,
        &root,
        expected_conflict.as_deref(),
    )
}

fn fs_move_impl(
    from_p: &Path,
    to_p: &Path,
    root: &Path,
    expected_conflict: Option<&str>,
) -> Result<FsMoveResult, String> {
    if from_p == to_p {
        return Ok(FsMoveResult::Moved);
    }
    let from_meta = relative::lstat_entry(root, from_p)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("not found: {}", from_p.display()))?;
    let to_meta = relative::lstat_entry(root, to_p).map_err(|error| error.to_string())?;

    if let Some(to_meta) = to_meta {
        let replaceable = !from_meta.is_dir && !to_meta.is_dir;
        if !replaceable || expected_conflict != Some(to_meta.token.as_str()) {
            return Ok(move_conflict(&to_meta, replaceable));
        }
        relative::rename_entry(root, from_p, root, to_p, true).map_err(|error| {
            log::warn!(
                "fs_move replace({} -> {}) failed: {error}",
                from_p.display(),
                to_p.display()
            );
            error.to_string()
        })?;
        return Ok(FsMoveResult::Moved);
    }

    match relative::rename_entry(root, from_p, root, to_p, false) {
        Ok(()) => Ok(FsMoveResult::Moved),
        Err(error) if is_conflict(&error) => {
            let to_meta = relative::lstat_entry(root, to_p)
                .map_err(|metadata_error| metadata_error.to_string())?
                .ok_or_else(|| "destination changed while moving".to_string())?;
            let replaceable = !from_meta.is_dir && !to_meta.is_dir;
            Ok(move_conflict(&to_meta, replaceable))
        }
        Err(error) => {
            log::warn!(
                "fs_move({} -> {}) failed: {error}",
                from_p.display(),
                to_p.display()
            );
            Err(error.to_string())
        }
    }
}

/// Deletes a file or directory (recursively for dirs). Callers are
/// responsible for confirming destructive operations with the user.
#[tauri::command]
pub fn fs_delete(
    path: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let resolved = resolve_path(&path, &workspace);
    let target = ensure_writable_path(&registry, &resolved)?;
    let root = authorization_root(&registry, &target)?;
    fs_delete_impl(&root, &target)
}

fn fs_delete_impl(root: &Path, target: &Path) -> Result<(), String> {
    relative::remove_entry(root, target).map_err(|error| {
        log::warn!("fs_delete({}) failed: {error}", target.display());
        io_error(error, target)
    })
}

#[tauri::command]
pub fn fs_delete_batch(
    paths: Vec<String>,
    root: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<FsDeleteBatchResult, String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let Ok(root) = resolve_authorized_root(&root, &workspace, &registry) else {
        return Ok(FsDeleteBatchResult {
            deleted: Vec::new(),
            failed: paths.len(),
        });
    };
    let prepared: Vec<(String, Result<PathBuf, String>)> = paths
        .into_iter()
        .map(|path| {
            let resolved = resolve_path(&path, &workspace);
            let authorized = ensure_writable_path(&registry, &resolved);
            (path, authorized)
        })
        .collect();
    Ok(fs_delete_batch_impl(prepared, &root))
}

fn fs_delete_batch_impl(
    paths: Vec<(String, Result<PathBuf, String>)>,
    root: &Path,
) -> FsDeleteBatchResult {
    let mut deleted = Vec::with_capacity(paths.len());
    let mut failed = 0;
    for (original, target) in paths {
        let result = match target {
            Ok(target) => relative::remove_entry(root, &target).map_err(|error| error.to_string()),
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => deleted.push(original),
            Err(error) => {
                failed += 1;
                log::warn!("fs_delete_batch({original}) failed: {error}");
            }
        }
    }
    FsDeleteBatchResult { deleted, failed }
}

fn copy_recursive(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    if src.is_dir() {
        std::fs::create_dir(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

#[tauri::command]
pub async fn fs_save_copy(
    source: String,
    destination: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    let source = resolve_path(&source, &workspace);
    let destination = std::path::PathBuf::from(destination);
    if !destination.is_absolute() {
        return Err("Destination must be an absolute path".into());
    }
    ensure_authorized(&registry, &source)?;
    ensure_writable(&registry, &destination)?;
    tauri::async_runtime::spawn_blocking(move || {
        let parent = destination
            .parent()
            .ok_or("Missing destination directory")?;
        let temporary = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        std::fs::copy(source, temporary.path()).map_err(|e| e.to_string())?;
        temporary.as_file().sync_all().map_err(|e| e.to_string())?;
        temporary
            .persist(destination)
            .map_err(|e| e.error.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Copies external files/dirs into a destination directory, recursively for
/// dirs. Sources are absolute OS paths (from a drag-drop); only the destination
/// is workspace-resolved. Refuses to overwrite existing entries.
#[tauri::command]
pub fn fs_copy(
    sources: Vec<String>,
    dest_dir: String,
    workspace: Option<WorkspaceEnv>,
    registry: tauri::State<'_, WorkspaceRegistry>,
) -> Result<(), String> {
    let workspace = WorkspaceEnv::from_option(workspace);
    // Sources are external OS paths by design (drag-drop import); only the
    // destination must sit inside the workspace.
    ensure_writable(&registry, &resolve_path(&dest_dir, &workspace))?;
    fs_copy_impl(sources, dest_dir, &workspace)
}

fn fs_copy_impl(
    sources: Vec<String>,
    dest_dir: String,
    workspace: &WorkspaceEnv,
) -> Result<(), String> {
    let dest = resolve_path(&dest_dir, workspace);
    for source in &sources {
        let src = std::path::PathBuf::from(source);
        let name = src
            .file_name()
            .ok_or_else(|| format!("invalid source: {source}"))?;
        let target = dest.join(name);
        if target.exists() {
            return Err(format!("already exists: {}", target.display()));
        }
        copy_recursive(&src, &target).map_err(|e| {
            log::warn!(
                "fs_copy({} -> {}) failed: {e}",
                src.display(),
                target.display()
            );
            e.to_string()
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical_root(dir: &tempfile::TempDir) -> PathBuf {
        std::fs::canonicalize(dir.path()).unwrap()
    }

    fn move_path(
        root: &Path,
        from: &Path,
        to: &Path,
        expected_conflict: Option<&str>,
    ) -> Result<FsMoveResult, String> {
        let root = std::fs::canonicalize(root).unwrap();
        fs_move_impl(from, to, &root, expected_conflict)
    }

    fn conflict(result: FsMoveResult) -> (bool, String) {
        match result {
            FsMoveResult::Conflict { replaceable, token } => (replaceable, token),
            FsMoveResult::Moved => panic!("expected conflict"),
        }
    }

    #[test]
    fn create_file_makes_empty_and_refuses_to_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let f = root.join("new.txt");
        fs_create_file_impl(&root, &f).expect("create");
        assert!(f.exists());
        assert_eq!(std::fs::read(&f).unwrap(), b"");

        // A second create must error, not truncate existing content.
        std::fs::write(&f, b"data").unwrap();
        let err = fs_create_file_impl(&root, &f).unwrap_err();
        assert!(err.contains("already exists"), "got: {err}");
        assert_eq!(std::fs::read(&f).unwrap(), b"data");
    }

    #[test]
    fn create_dir_builds_nested_chain_and_refuses_existing() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let nested = root.join("a/b/c");
        fs_create_dir_impl(&root, &nested).expect("create dir");
        assert!(nested.is_dir());
        let err = fs_create_dir_impl(&root, &nested).unwrap_err();
        assert!(err.contains("already exists"), "got: {err}");
    }

    #[test]
    fn rename_moves_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let from = root.join("a.txt");
        let to = root.join("b.txt");
        std::fs::write(&from, b"payload").unwrap();

        fs_rename_impl(&root, &from, &root, &to).expect("rename");
        assert!(!from.exists());
        assert_eq!(std::fs::read(&to).unwrap(), b"payload");

        // Missing source is reported, not silently ignored.
        let err = fs_rename_impl(&root, &from, &root, &root.join("c.txt")).unwrap_err();
        assert!(err.contains("not found"), "got: {err}");

        // Refusing to overwrite an existing target is the data-loss guard.
        let occupied = root.join("keep.txt");
        std::fs::write(&occupied, b"keep").unwrap();
        let err = fs_rename_impl(&root, &to, &root, &occupied).unwrap_err();
        assert!(err.contains("already exists"), "got: {err}");
        assert_eq!(std::fs::read(&occupied).unwrap(), b"keep");
        assert!(to.exists());
    }

    #[test]
    fn move_reports_conflict_without_changing_either_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let from = root.join("from.txt");
        let to = root.join("to.txt");
        std::fs::write(&from, b"from").unwrap();
        std::fs::write(&to, b"to").unwrap();

        let result = move_path(&root, &from, &to, None).unwrap();

        assert!(conflict(result).0);
        assert_eq!(std::fs::read(from).unwrap(), b"from");
        assert_eq!(std::fs::read(to).unwrap(), b"to");
    }

    #[cfg(unix)]
    #[test]
    fn move_treats_a_broken_destination_symlink_as_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let from = root.join("from.txt");
        let to = root.join("to.txt");
        std::fs::write(&from, b"from").unwrap();
        std::os::unix::fs::symlink(root.join("missing"), &to).unwrap();

        let result = move_path(&root, &from, &to, None).unwrap();

        assert!(conflict(result).0);
        assert_eq!(std::fs::read(from).unwrap(), b"from");
        assert!(std::fs::symlink_metadata(to)
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[test]
    fn move_result_serializes_the_frontend_contract() {
        assert_eq!(
            serde_json::to_value(FsMoveResult::Conflict {
                replaceable: false,
                token: "opaque".into()
            })
            .unwrap(),
            serde_json::json!({
                "status": "conflict",
                "replaceable": false,
                "token": "opaque"
            })
        );
        assert_eq!(
            serde_json::to_value(FsMoveResult::Moved).unwrap(),
            serde_json::json!({ "status": "moved" })
        );
    }

    #[test]
    fn move_replaces_a_file_after_explicit_approval() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let from = root.join("from.txt");
        let to = root.join("to.txt");
        std::fs::write(&from, b"new").unwrap();
        std::fs::write(&to, b"old").unwrap();

        let (_, token) = conflict(move_path(&root, &from, &to, None).unwrap());
        let result = move_path(&root, &from, &to, Some(&token)).unwrap();

        assert_eq!(result, FsMoveResult::Moved);
        assert!(!from.exists());
        assert_eq!(std::fs::read(to).unwrap(), b"new");
    }

    #[test]
    fn move_does_not_replace_a_conflict_that_changed_after_approval() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let from = root.join("from.txt");
        let to = root.join("to.txt");
        std::fs::write(&from, b"new").unwrap();
        std::fs::write(&to, b"old").unwrap();
        let (_, token) = conflict(move_path(&root, &from, &to, None).unwrap());
        std::fs::write(&to, b"changed after prompt").unwrap();

        let result = move_path(&root, &from, &to, Some(&token)).unwrap();

        assert!(conflict(result).0);
        assert_eq!(std::fs::read(from).unwrap(), b"new");
        assert_eq!(std::fs::read(to).unwrap(), b"changed after prompt");
    }

    #[test]
    fn move_rejects_paths_outside_the_authorized_workspace() {
        let allowed = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let from = outside.path().join("from.txt");
        let to = allowed.path().join("to.txt");
        std::fs::write(&from, b"keep").unwrap();
        let root = canonical_root(&allowed);

        let error = fs_move_impl(&from, &to, &root, None).unwrap_err();

        assert!(error.contains("outside the authorized workspace"));
        assert_eq!(std::fs::read(from).unwrap(), b"keep");
    }

    #[test]
    fn move_refuses_to_replace_a_directory() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let from = root.join("from");
        let to = root.join("to");
        std::fs::create_dir(&from).unwrap();
        std::fs::create_dir(&to).unwrap();
        std::fs::write(from.join("new.txt"), b"new").unwrap();
        std::fs::write(to.join("old.txt"), b"old").unwrap();

        let result = move_path(&root, &from, &to, None).unwrap();

        assert!(!conflict(result).0);
        assert_eq!(std::fs::read(from.join("new.txt")).unwrap(), b"new");
        assert_eq!(std::fs::read(to.join("old.txt")).unwrap(), b"old");
    }

    #[test]
    fn copy_brings_file_and_dir_in_and_refuses_clobber() {
        let src = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("a.txt"), b"payload").unwrap();
        std::fs::create_dir_all(src.path().join("d/inner")).unwrap();
        std::fs::write(src.path().join("d/inner/y.txt"), b"y").unwrap();

        fs_copy_impl(
            vec![
                src.path().join("a.txt").to_string_lossy().into_owned(),
                src.path().join("d").to_string_lossy().into_owned(),
            ],
            dest.path().to_string_lossy().into_owned(),
            &WorkspaceEnv::Local,
        )
        .expect("copy");

        assert_eq!(
            std::fs::read(dest.path().join("a.txt")).unwrap(),
            b"payload"
        );
        assert_eq!(
            std::fs::read(dest.path().join("d/inner/y.txt")).unwrap(),
            b"y"
        );
        // copy, not move: the source survives.
        assert!(src.path().join("a.txt").exists());

        let err = fs_copy_impl(
            vec![src.path().join("a.txt").to_string_lossy().into_owned()],
            dest.path().to_string_lossy().into_owned(),
            &WorkspaceEnv::Local,
        )
        .unwrap_err();
        assert!(err.contains("already exists"), "got: {err}");
    }

    #[test]
    fn delete_removes_file_then_dir_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let f = root.join("x.txt");
        std::fs::write(&f, b"x").unwrap();
        fs_delete_impl(&root, &f).expect("delete file");
        assert!(!f.exists());

        let sub = root.join("sub");
        std::fs::create_dir_all(sub.join("inner")).unwrap();
        std::fs::write(sub.join("inner/y.txt"), b"y").unwrap();
        fs_delete_impl(&root, &sub).expect("delete dir");
        assert!(!sub.exists());

        let err = fs_delete_impl(&root, &root.join("missing")).unwrap_err();
        assert!(err.contains("not found"), "got: {err}");
    }

    #[test]
    fn batch_delete_reports_each_success_and_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let first = root.join("first.txt");
        let second = root.join("second.txt");
        let missing = root.join("missing.txt");
        std::fs::write(&first, b"first").unwrap();
        std::fs::write(&second, b"second").unwrap();
        let paths = vec![
            (first.to_string_lossy().into_owned(), Ok(first.clone())),
            (missing.to_string_lossy().into_owned(), Ok(missing.clone())),
            (second.to_string_lossy().into_owned(), Ok(second.clone())),
        ];

        let result = fs_delete_batch_impl(paths, &root);

        assert_eq!(result.deleted.len(), 2);
        assert_eq!(result.failed, 1);
        assert!(!first.exists());
        assert!(!second.exists());
    }

    // Deleting a symlink that points at a directory must remove only the link,
    // never recurse through it and wipe the target's contents.
    #[cfg(unix)]
    #[test]
    fn delete_does_not_follow_symlink_into_target() {
        let dir = tempfile::tempdir().unwrap();
        let root = canonical_root(&dir);
        let real = root.join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("keep.txt"), b"keep").unwrap();

        let link = root.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();

        fs_delete_impl(&root, &link).expect("delete symlink");
        assert!(!link.exists(), "symlink itself should be gone");
        assert!(real.is_dir(), "target dir must survive");
        assert_eq!(std::fs::read(real.join("keep.txt")).unwrap(), b"keep");
    }
}
