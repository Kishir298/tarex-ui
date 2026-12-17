//! Handle-relative filesystem mutations.
//!
//! Directory create, file create, rename/move, delete and metadata checks are
//! performed from an opened handle for an authorized workspace root. Every
//! intermediate component is traversed with no-follow semantics, so a
//! symlink/junction swap after authorization cannot redirect the operation
//! outside the workspace.

use std::io;
use std::path::{Component, Path};

/// Metadata exposed to the move conflict-token logic.
pub struct EntryMeta {
    pub is_dir: bool,
    pub is_symlink: bool,
    pub token: String,
}

fn relative_components(root: &Path, target: &Path) -> io::Result<Vec<std::ffi::OsString>> {
    let relative = match target.strip_prefix(root) {
        Ok(relative) => relative.to_path_buf(),
        Err(_) => {
            #[cfg(windows)]
            {
                windows_relative(root, target)?
            }
            #[cfg(not(windows))]
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "path is outside the authorized workspace: {}",
                        target.display()
                    ),
                ));
            }
        }
    };
    let mut components = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => components.push(name.to_os_string()),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("invalid relative path: {}", target.display()),
                ));
            }
        }
    }
    if components.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "cannot mutate the workspace root itself",
        ));
    }
    Ok(components)
}

#[cfg(windows)]
fn windows_relative(root: &Path, target: &Path) -> io::Result<std::path::PathBuf> {
    fn parts(path: &Path) -> Vec<String> {
        let raw = path.to_string_lossy().replace('\\', "/");
        let raw = if let Some(rest) = raw.strip_prefix("//?/UNC/") {
            format!("//{rest}")
        } else if let Some(rest) = raw.strip_prefix("//?/") {
            rest.to_string()
        } else {
            raw
        };
        raw.split('/')
            .filter(|part| !part.is_empty())
            .map(|part| part.to_ascii_lowercase())
            .collect()
    }
    let root_parts = parts(root);
    let target_parts = parts(target);
    if target_parts.len() <= root_parts.len() || !target_parts.starts_with(&root_parts) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "path is outside the authorized workspace: {}",
                target.display()
            ),
        ));
    }
    let skip = root.components().count();
    let mut relative = std::path::PathBuf::new();
    for component in target.components().skip(skip) {
        relative.push(component.as_os_str());
    }
    Ok(relative)
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::ffi::{CStr, CString, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::RawFd;

    fn errno_location() -> *mut libc::c_int {
        #[cfg(target_os = "macos")]
        unsafe {
            libc::__error()
        }
        #[cfg(not(target_os = "macos"))]
        unsafe {
            libc::__errno_location()
        }
    }

    pub struct DirHandle {
        fd: RawFd,
    }

    impl Drop for DirHandle {
        fn drop(&mut self) {
            if self.fd >= 0 {
                unsafe {
                    libc::close(self.fd);
                }
            }
        }
    }

    fn cstring(bytes: &[u8]) -> io::Result<CString> {
        CString::new(bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains a NUL byte"))
    }

    fn open_root(root: &Path) -> io::Result<DirHandle> {
        let path = cstring(root.as_os_str().as_bytes())?;
        let fd = unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(DirHandle { fd })
        }
    }

    fn open_child_dir(parent: &DirHandle, name: &OsStr) -> io::Result<DirHandle> {
        let name = cstring(name.as_bytes())?;
        let fd = unsafe {
            libc::openat(
                parent.fd,
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(DirHandle { fd })
        }
    }

    fn open_parent(root: &Path, target: &Path) -> io::Result<(DirHandle, CString)> {
        let components = relative_components(root, target)?;
        let mut current = open_root(root)?;
        for component in &components[..components.len() - 1] {
            current = open_child_dir(&current, component)?;
        }
        let name = cstring(components[components.len() - 1].as_bytes())?;
        Ok((current, name))
    }

    pub fn create_file_exclusive(root: &Path, target: &Path) -> io::Result<()> {
        let (parent, name) = open_parent(root, target)?;
        let fd = unsafe {
            libc::openat(
                parent.fd,
                name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                // openat is variadic: the mode argument is promoted like C's
                // default argument promotion, which is c_uint everywhere.
                0o666 as libc::c_uint,
            )
        };
        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            unsafe {
                libc::close(fd);
            }
            Ok(())
        }
    }

    pub fn create_dir_all_exclusive(root: &Path, target: &Path) -> io::Result<()> {
        let components = relative_components(root, target)?;
        let mut current = open_root(root)?;
        let last = components.len() - 1;
        for (index, component) in components.iter().enumerate() {
            let name = cstring(component.as_bytes())?;
            if index == last {
                let result =
                    unsafe { libc::mkdirat(current.fd, name.as_ptr(), 0o777 as libc::mode_t) };
                if result != 0 {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            match open_child_dir(&current, component) {
                Ok(child) => current = child,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let result =
                        unsafe { libc::mkdirat(current.fd, name.as_ptr(), 0o777 as libc::mode_t) };
                    if result != 0 {
                        let mkdir_error = io::Error::last_os_error();
                        if mkdir_error.kind() != io::ErrorKind::AlreadyExists {
                            return Err(mkdir_error);
                        }
                    }
                    current = open_child_dir(&current, component)?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn remove_dir_fd(fd: RawFd) -> io::Result<()> {
        let dir = unsafe { libc::fdopendir(fd) };
        if dir.is_null() {
            let error = io::Error::last_os_error();
            unsafe {
                libc::close(fd);
            }
            return Err(error);
        }
        let result: io::Result<()> = (|| loop {
            unsafe {
                *errno_location() = 0;
            }
            let entry = unsafe { libc::readdir(dir) };
            if entry.is_null() {
                let errno = unsafe { *errno_location() };
                if errno == 0 {
                    return Ok(());
                }
                return Err(io::Error::from_raw_os_error(errno));
            }
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            let bytes = name.to_bytes();
            if bytes == b"." || bytes == b".." {
                continue;
            }
            let mut stat: libc::stat = unsafe { std::mem::zeroed() };
            let stat_result = unsafe {
                libc::fstatat(
                    libc::dirfd(dir),
                    name.as_ptr(),
                    &mut stat,
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            };
            if stat_result != 0 {
                return Err(io::Error::last_os_error());
            }
            if (stat.st_mode & libc::S_IFMT) == libc::S_IFDIR {
                let child_name = cstring(bytes)?;
                let child_fd = unsafe {
                    libc::openat(
                        libc::dirfd(dir),
                        child_name.as_ptr(),
                        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                    )
                };
                if child_fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                remove_dir_fd(child_fd)?;
                let removed = unsafe {
                    libc::unlinkat(libc::dirfd(dir), child_name.as_ptr(), libc::AT_REMOVEDIR)
                };
                if removed != 0 {
                    return Err(io::Error::last_os_error());
                }
            } else {
                let removed = unsafe { libc::unlinkat(libc::dirfd(dir), name.as_ptr(), 0) };
                if removed != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
        })();
        unsafe {
            libc::closedir(dir);
        }
        result
    }

    pub fn remove_entry(root: &Path, target: &Path) -> io::Result<()> {
        let (parent, name) = open_parent(root, target)?;
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        let stat_result = unsafe {
            libc::fstatat(
                parent.fd,
                name.as_ptr(),
                &mut stat,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if stat_result != 0 {
            return Err(io::Error::last_os_error());
        }
        if (stat.st_mode & libc::S_IFMT) == libc::S_IFDIR {
            let fd = unsafe {
                libc::openat(
                    parent.fd,
                    name.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
                )
            };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            remove_dir_fd(fd)?;
            let removed = unsafe { libc::unlinkat(parent.fd, name.as_ptr(), libc::AT_REMOVEDIR) };
            if removed != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        } else {
            let removed = unsafe { libc::unlinkat(parent.fd, name.as_ptr(), 0) };
            if removed != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    pub fn lstat_entry(root: &Path, target: &Path) -> io::Result<Option<EntryMeta>> {
        let (parent, name) = match open_parent(root, target) {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::fstatat(
                parent.fd,
                name.as_ptr(),
                &mut stat,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if result != 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::NotFound {
                return Ok(None);
            }
            return Err(error);
        }
        let kind = stat.st_mode & libc::S_IFMT;
        Ok(Some(EntryMeta {
            is_dir: kind == libc::S_IFDIR,
            is_symlink: kind == libc::S_IFLNK,
            token: format!(
                "{}:{}:{}:{}:{}:{}",
                stat.st_dev,
                stat.st_ino,
                stat.st_mode,
                stat.st_size,
                stat.st_mtime,
                stat.st_mtime_nsec
            ),
        }))
    }

    fn rename_no_replace(
        from_parent: &DirHandle,
        from: &CStr,
        to_parent: &DirHandle,
        to: &CStr,
    ) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            let result = unsafe {
                libc::renameatx_np(
                    from_parent.fd,
                    from.as_ptr(),
                    to_parent.fd,
                    to.as_ptr(),
                    libc::RENAME_EXCL,
                )
            };
            if result == 0 {
                return Ok(());
            }
            return Err(io::Error::last_os_error());
        }
        #[cfg(target_os = "linux")]
        {
            let result = unsafe {
                libc::renameat2(
                    from_parent.fd,
                    from.as_ptr(),
                    to_parent.fd,
                    to.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            };
            if result == 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ENOSYS)
                || error.raw_os_error() == Some(libc::EINVAL)
            {
                // Fall back to check-then-rename on filesystems without
                // RENAME_NOREPLACE support.
            } else {
                return Err(error);
            }
        }
        // Fallback: refuse when the destination exists, then rename through
        // the already-open parent handles.
        let mut stat: libc::stat = unsafe { std::mem::zeroed() };
        let exists = unsafe {
            libc::fstatat(
                to_parent.fd,
                to.as_ptr(),
                &mut stat,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        if exists == 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "destination already exists",
            ));
        }
        let result =
            unsafe { libc::renameat(from_parent.fd, from.as_ptr(), to_parent.fd, to.as_ptr()) };
        if result == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    pub fn rename_entry(
        from_root: &Path,
        from_target: &Path,
        to_root: &Path,
        to_target: &Path,
        replace: bool,
    ) -> io::Result<()> {
        let (from_parent, from_name) = open_parent(from_root, from_target)?;
        let (to_parent, to_name) = open_parent(to_root, to_target)?;
        if replace {
            let result = unsafe {
                libc::renameat(
                    from_parent.fd,
                    from_name.as_ptr(),
                    to_parent.fd,
                    to_name.as_ptr(),
                )
            };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        } else {
            rename_no_replace(&from_parent, &from_name, &to_parent, &to_name)
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::{c_void, OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::ptr;
    use windows_sys::Wdk::Foundation::{NtClose, OBJECT_ATTRIBUTES};
    use windows_sys::Wdk::Storage::FileSystem::{
        FileBasicInformation, FileDirectoryInformation, FileDispositionInformation,
        FileRenameInformation, FileStandardInformation, NtCreateFile, NtQueryDirectoryFile,
        NtQueryInformationFile, NtSetInformationFile, FILE_BASIC_INFORMATION, FILE_CREATE,
        FILE_DIRECTORY_FILE, FILE_DIRECTORY_INFORMATION, FILE_DISPOSITION_INFORMATION,
        FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION,
        FILE_STANDARD_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
    };
    use windows_sys::Win32::Foundation::{
        HANDLE, STATUS_ACCESS_DENIED, STATUS_FILE_IS_A_DIRECTORY, STATUS_NOT_A_DIRECTORY,
        STATUS_NO_MORE_FILES, STATUS_OBJECT_NAME_COLLISION, STATUS_OBJECT_NAME_NOT_FOUND,
        STATUS_OBJECT_PATH_NOT_FOUND, UNICODE_STRING,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_LIST_DIRECTORY,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
        FILE_WRITE_DATA, SYNCHRONIZE,
    };
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    const DIR_ACCESS: u32 = FILE_LIST_DIRECTORY
        | FILE_TRAVERSE
        | FILE_READ_ATTRIBUTES
        | FILE_ADD_FILE
        | FILE_ADD_SUBDIRECTORY
        | SYNCHRONIZE;

    pub struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    NtClose(self.0);
                }
            }
        }
    }

    fn nt_error(status: i32) -> io::Error {
        match status {
            STATUS_OBJECT_NAME_COLLISION => {
                io::Error::new(io::ErrorKind::AlreadyExists, "destination already exists")
            }
            STATUS_OBJECT_NAME_NOT_FOUND | STATUS_OBJECT_PATH_NOT_FOUND => {
                io::Error::new(io::ErrorKind::NotFound, format!("NTSTATUS {status:#x}"))
            }
            STATUS_ACCESS_DENIED => {
                io::Error::new(io::ErrorKind::PermissionDenied, "access denied")
            }
            STATUS_NOT_A_DIRECTORY | STATUS_FILE_IS_A_DIRECTORY => io::Error::new(
                io::ErrorKind::NotADirectory,
                format!("NTSTATUS {status:#x}"),
            ),
            _ => io::Error::other(format!("NTSTATUS {status:#x}")),
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().collect()
    }

    fn nt_absolute_path(path: &Path) -> Vec<u16> {
        let raw = path.as_os_str().to_string_lossy();
        let nt = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            format!(r"\??\UNC\{rest}")
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            format!(r"\??\{rest}")
        } else if let Some(rest) = raw.strip_prefix(r"\\") {
            format!(r"\??\UNC\{rest}")
        } else {
            format!(r"\??\{raw}")
        };
        nt.encode_utf16().collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn nt_create(
        root: Option<&Handle>,
        name: &[u16],
        access: u32,
        attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
    ) -> io::Result<Handle> {
        let mut unicode = UNICODE_STRING {
            Length: (name.len() * 2) as u16,
            MaximumLength: (name.len() * 2) as u16,
            Buffer: name.as_ptr() as *mut u16,
        };
        let attrs = OBJECT_ATTRIBUTES {
            Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: root.map_or(ptr::null_mut(), |handle| handle.0),
            ObjectName: &mut unicode,
            Attributes: windows_sys::Win32::Foundation::OBJ_CASE_INSENSITIVE,
            SecurityDescriptor: ptr::null(),
            SecurityQualityOfService: ptr::null(),
        };
        let mut handle: HANDLE = ptr::null_mut();
        let mut iosb: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        let status = unsafe {
            NtCreateFile(
                &mut handle,
                access,
                &attrs,
                &mut iosb,
                ptr::null(),
                attributes,
                share,
                disposition,
                options,
                ptr::null(),
                0,
            )
        };
        if status < 0 {
            Err(nt_error(status))
        } else {
            Ok(Handle(handle))
        }
    }

    fn nt_basic(handle: &Handle) -> io::Result<FILE_BASIC_INFORMATION> {
        let mut info: FILE_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let mut iosb: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        let status = unsafe {
            NtQueryInformationFile(
                handle.0,
                &mut iosb,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<FILE_BASIC_INFORMATION>() as u32,
                FileBasicInformation,
            )
        };
        if status < 0 {
            Err(nt_error(status))
        } else {
            Ok(info)
        }
    }

    fn nt_standard(handle: &Handle) -> io::Result<FILE_STANDARD_INFORMATION> {
        let mut info: FILE_STANDARD_INFORMATION = unsafe { std::mem::zeroed() };
        let mut iosb: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        let status = unsafe {
            NtQueryInformationFile(
                handle.0,
                &mut iosb,
                &mut info as *mut _ as *mut c_void,
                std::mem::size_of::<FILE_STANDARD_INFORMATION>() as u32,
                FileStandardInformation,
            )
        };
        if status < 0 {
            Err(nt_error(status))
        } else {
            Ok(info)
        }
    }

    fn open_root(root: &Path) -> io::Result<Handle> {
        let name = nt_absolute_path(root);
        nt_create(
            None,
            &name,
            DIR_ACCESS,
            FILE_ATTRIBUTE_DIRECTORY,
            SHARE_ALL,
            FILE_OPEN,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
        )
    }

    fn open_child_dir(parent: &Handle, name: &OsStr) -> io::Result<Handle> {
        let wide_name = wide(name);
        let handle = nt_create(
            Some(parent),
            &wide_name,
            DIR_ACCESS,
            FILE_ATTRIBUTE_DIRECTORY,
            SHARE_ALL,
            FILE_OPEN,
            FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
        )?;
        let basic = nt_basic(&handle)?;
        if basic.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "refusing to follow a reparse point",
            ));
        }
        Ok(handle)
    }

    fn open_parent(root: &Path, target: &Path) -> io::Result<(Handle, Vec<u16>)> {
        let components = relative_components(root, target)?;
        let mut current = open_root(root)?;
        for component in &components[..components.len() - 1] {
            current = open_child_dir(&current, component)?;
        }
        Ok((current, wide(&components[components.len() - 1])))
    }

    pub fn create_file_exclusive(root: &Path, target: &Path) -> io::Result<()> {
        let (parent, name) = open_parent(root, target)?;
        let handle = nt_create(
            Some(&parent),
            &name,
            FILE_WRITE_DATA | SYNCHRONIZE,
            FILE_ATTRIBUTE_NORMAL,
            SHARE_ALL,
            FILE_CREATE,
            FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
        )?;
        drop(handle);
        Ok(())
    }

    pub fn create_dir_all_exclusive(root: &Path, target: &Path) -> io::Result<()> {
        let components = relative_components(root, target)?;
        let mut current = open_root(root)?;
        let last = components.len() - 1;
        for (index, component) in components.iter().enumerate() {
            let name = wide(component);
            if index == last {
                nt_create(
                    Some(&current),
                    &name,
                    DIR_ACCESS,
                    FILE_ATTRIBUTE_DIRECTORY,
                    SHARE_ALL,
                    FILE_CREATE,
                    FILE_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
                )?;
                return Ok(());
            }
            match open_child_dir(&current, component) {
                Ok(child) => current = child,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let child = match nt_create(
                        Some(&current),
                        &name,
                        DIR_ACCESS,
                        FILE_ATTRIBUTE_DIRECTORY,
                        SHARE_ALL,
                        FILE_CREATE,
                        FILE_DIRECTORY_FILE
                            | FILE_OPEN_REPARSE_POINT
                            | FILE_SYNCHRONOUS_IO_NONALERT,
                    ) {
                        Ok(child) => child,
                        Err(create_error)
                            if create_error.kind() == io::ErrorKind::AlreadyExists =>
                        {
                            open_child_dir(&current, component)?
                        }
                        Err(create_error) => return Err(create_error),
                    };
                    current = child;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn open_entry_for_info(parent: &Handle, name: &[u16]) -> io::Result<Handle> {
        let base = FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT;
        match nt_create(
            Some(parent),
            name,
            FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            0,
            SHARE_ALL,
            FILE_OPEN,
            base,
        ) {
            Ok(handle) => Ok(handle),
            Err(error) if error.kind() == io::ErrorKind::NotADirectory => nt_create(
                Some(parent),
                name,
                FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_ATTRIBUTE_DIRECTORY,
                SHARE_ALL,
                FILE_OPEN,
                base | FILE_DIRECTORY_FILE,
            ),
            Err(error) => Err(error),
        }
    }

    fn list_directory(handle: &Handle) -> io::Result<Vec<OsString>> {
        let mut names = Vec::new();
        let mut buffer = vec![0u64; 8192];
        let byte_len = (buffer.len() * 8) as u32;
        let mut restart = true;
        loop {
            let mut iosb: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
            let status = unsafe {
                NtQueryDirectoryFile(
                    handle.0,
                    ptr::null_mut(),
                    None,
                    ptr::null(),
                    &mut iosb,
                    buffer.as_mut_ptr() as *mut c_void,
                    byte_len,
                    FileDirectoryInformation,
                    false,
                    ptr::null(),
                    restart,
                )
            };
            restart = false;
            if status == STATUS_NO_MORE_FILES {
                break;
            }
            if status < 0 {
                return Err(nt_error(status));
            }
            let base = buffer.as_ptr() as *const u8;
            let mut offset = 0usize;
            loop {
                let entry_ptr = unsafe { base.add(offset) } as *const FILE_DIRECTORY_INFORMATION;
                let info = unsafe { ptr::read_unaligned(entry_ptr) };
                let name_offset = std::mem::offset_of!(FILE_DIRECTORY_INFORMATION, FileName);
                let name_ptr = unsafe { base.add(offset + name_offset) } as *const u16;
                let name_len = (info.FileNameLength / 2) as usize;
                let slice = unsafe { std::slice::from_raw_parts(name_ptr, name_len) };
                if slice != [0x2e] && slice != [0x2e, 0x2e] {
                    names.push(OsString::from_wide(slice));
                }
                if info.NextEntryOffset == 0 {
                    break;
                }
                offset += info.NextEntryOffset as usize;
            }
        }
        Ok(names)
    }

    fn set_delete(handle: &Handle) -> io::Result<()> {
        let info = FILE_DISPOSITION_INFORMATION { DeleteFile: true };
        let mut iosb: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        let status = unsafe {
            NtSetInformationFile(
                handle.0,
                &mut iosb,
                &info as *const _ as *const c_void,
                std::mem::size_of::<FILE_DISPOSITION_INFORMATION>() as u32,
                FileDispositionInformation,
            )
        };
        if status < 0 {
            Err(nt_error(status))
        } else {
            Ok(())
        }
    }

    fn remove_dir_contents(handle: &Handle) -> io::Result<()> {
        for name in list_directory(handle)? {
            let wide_name = wide(&name);
            let info_handle = open_entry_for_info(handle, &wide_name)?;
            let basic = nt_basic(&info_handle)?;
            let is_reparse = basic.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
            let is_dir = basic.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 && !is_reparse;
            drop(info_handle);
            let access = if is_dir {
                DELETE | FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
            } else {
                DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
            };
            let options = FILE_OPEN_REPARSE_POINT
                | FILE_SYNCHRONOUS_IO_NONALERT
                | if is_dir { FILE_DIRECTORY_FILE } else { 0 };
            let child = nt_create(
                Some(handle),
                &wide_name,
                access,
                if is_dir { FILE_ATTRIBUTE_DIRECTORY } else { 0 },
                SHARE_ALL,
                FILE_OPEN,
                options,
            )?;
            if is_dir {
                remove_dir_contents(&child)?;
            }
            set_delete(&child)?;
        }
        Ok(())
    }

    pub fn remove_entry(root: &Path, target: &Path) -> io::Result<()> {
        let meta = lstat_entry(root, target)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("not found: {}", target.display()),
            )
        })?;
        let (parent, name) = open_parent(root, target)?;
        let is_real_dir = meta.is_dir && !meta.is_symlink;
        let access = if is_real_dir {
            DELETE | FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
        } else {
            DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE
        };
        let options = FILE_OPEN_REPARSE_POINT
            | FILE_SYNCHRONOUS_IO_NONALERT
            | if is_real_dir { FILE_DIRECTORY_FILE } else { 0 };
        let handle = nt_create(
            Some(&parent),
            &name,
            access,
            if is_real_dir {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                0
            },
            SHARE_ALL,
            FILE_OPEN,
            options,
        )?;
        if is_real_dir {
            remove_dir_contents(&handle)?;
        }
        set_delete(&handle)?;
        Ok(())
    }

    pub fn lstat_entry(root: &Path, target: &Path) -> io::Result<Option<EntryMeta>> {
        let (parent, name) = match open_parent(root, target) {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let handle = match open_entry_for_info(&parent, &name) {
            Ok(handle) => handle,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let basic = nt_basic(&handle)?;
        let standard = nt_standard(&handle)?;
        let is_link = basic.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0;
        let is_dir = basic.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        Ok(Some(EntryMeta {
            is_dir,
            is_symlink: is_link,
            token: format!(
                "{}:{}:{}:{}",
                basic.FileAttributes,
                basic.CreationTime,
                basic.LastWriteTime,
                standard.EndOfFile as u64
            ),
        }))
    }

    pub fn rename_entry(
        from_root: &Path,
        from_target: &Path,
        to_root: &Path,
        to_target: &Path,
        replace: bool,
    ) -> io::Result<()> {
        let meta = lstat_entry(from_root, from_target)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("not found: {}", from_target.display()),
            )
        })?;
        let (from_parent, from_name) = open_parent(from_root, from_target)?;
        let is_real_dir = meta.is_dir && !meta.is_symlink;
        let options = FILE_OPEN_REPARSE_POINT
            | FILE_SYNCHRONOUS_IO_NONALERT
            | if is_real_dir { FILE_DIRECTORY_FILE } else { 0 };
        let source = nt_create(
            Some(&from_parent),
            &from_name,
            DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            if is_real_dir {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                0
            },
            SHARE_ALL,
            FILE_OPEN,
            options,
        )?;
        let (to_parent, to_name) = open_parent(to_root, to_target)?;
        let name_offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
        let total = name_offset + to_name.len() * 2;
        let mut buffer = vec![0u8; total];
        let ptr = buffer.as_mut_ptr();
        unsafe {
            let info = ptr as *mut FILE_RENAME_INFORMATION;
            (*info).Anonymous.ReplaceIfExists = replace;
            (*info).RootDirectory = to_parent.0;
            (*info).FileNameLength = (to_name.len() * 2) as u32;
            ptr::copy_nonoverlapping(
                to_name.as_ptr() as *const u8,
                ptr.add(name_offset),
                to_name.len() * 2,
            );
        }
        let mut iosb: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        let status = unsafe {
            NtSetInformationFile(
                source.0,
                &mut iosb,
                ptr as *const c_void,
                total as u32,
                FileRenameInformation,
            )
        };
        if status < 0 {
            Err(nt_error(status))
        } else {
            Ok(())
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod platform {
    use super::*;

    fn unsupported<T>() -> io::Result<T> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "handle-relative mutations are not supported on this platform",
        ))
    }

    pub fn create_file_exclusive(_root: &Path, _target: &Path) -> io::Result<()> {
        unsupported()
    }

    pub fn create_dir_all_exclusive(_root: &Path, _target: &Path) -> io::Result<()> {
        unsupported()
    }

    pub fn remove_entry(_root: &Path, _target: &Path) -> io::Result<()> {
        unsupported()
    }

    pub fn lstat_entry(_root: &Path, _target: &Path) -> io::Result<Option<EntryMeta>> {
        unsupported()
    }

    pub fn rename_entry(
        _from_root: &Path,
        _from_target: &Path,
        _to_root: &Path,
        _to_target: &Path,
        _replace: bool,
    ) -> io::Result<()> {
        unsupported()
    }
}

pub fn create_file_exclusive(root: &Path, target: &Path) -> io::Result<()> {
    platform::create_file_exclusive(root, target)
}

pub fn create_dir_all_exclusive(root: &Path, target: &Path) -> io::Result<()> {
    platform::create_dir_all_exclusive(root, target)
}

pub fn remove_entry(root: &Path, target: &Path) -> io::Result<()> {
    platform::remove_entry(root, target)
}

pub fn lstat_entry(root: &Path, target: &Path) -> io::Result<Option<EntryMeta>> {
    platform::lstat_entry(root, target)
}

pub fn rename_entry(
    from_root: &Path,
    from_target: &Path,
    to_root: &Path,
    to_target: &Path,
    replace: bool,
) -> io::Result<()> {
    platform::rename_entry(from_root, from_target, to_root, to_target, replace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn handle_relative_create_rename_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let file = root.join("one.txt");
        create_file_exclusive(&root, &file).unwrap();
        assert!(file.is_file());
        assert_eq!(
            create_file_exclusive(&root, &file).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );

        let nested = root.join("a/b/c");
        create_dir_all_exclusive(&root, &nested).unwrap();
        assert!(nested.is_dir());
        assert_eq!(
            create_dir_all_exclusive(&root, &nested).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );

        let moved = root.join("a/renamed.txt");
        rename_entry(&root, &file, &root, &moved, false).unwrap();
        assert!(!file.exists());
        assert!(moved.is_file());

        remove_entry(&root, &moved).unwrap();
        assert!(!moved.exists());
        remove_entry(&root, &root.join("a")).unwrap();
        assert!(!root.join("a").exists());
    }
}
