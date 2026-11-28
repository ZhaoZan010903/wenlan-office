use anyhow::{Context, Result, bail, ensure};
use std::fs::{self, File, OpenOptions};
use std::path::{Component, Path, PathBuf};

pub fn valid_name(name: &str) -> Result<&str> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|v| {
            matches!(
                v,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    ensure!(
        !name.trim().is_empty()
            && name.encode_utf16().count() <= 255
            && !reserved
            && !name.ends_with(['.', ' '])
            && !name.chars().any(|c| c < ' ' || r#"<>:"/\|?*"#.contains(c)),
        "invalid Windows filename: {name:?}"
    );
    Ok(name)
}

pub(super) fn text(path: &Path) -> Result<&str> {
    path.to_str().context("path is not Unicode")
}
pub(super) fn key(path: &Path) -> Result<String> {
    let raw = text(path)?;
    #[cfg(windows)]
    {
        Ok(raw.replace('/', "\\").to_lowercase())
    }
    #[cfg(not(windows))]
    {
        Ok(raw.to_owned())
    }
}
pub(crate) fn within(base: &Path, child: &Path) -> Result<bool> {
    Ok(Path::new(&key(child)?).starts_with(key(base)?))
}
pub(super) fn lexical(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "expected absolute local path");
    for part in path.components() {
        match part {
            Component::Normal(name) => {
                valid_name(name.to_str().context("invalid path component")?)?;
            }
            Component::RootDir => (),
            #[cfg(windows)]
            Component::Prefix(prefix) => {
                use std::path::Prefix;
                ensure!(
                    matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
                    "use a local drive path"
                );
            }
            _ => bail!("ambiguous or non-local path component"),
        }
    }
    Ok(())
}
pub(super) fn regular(handle: &File, directory: bool) -> Result<()> {
    let m = handle.metadata()?;
    #[cfg(windows)]
    if is_reparse(&m) {
        ensure!(
            allowed_tag(reparse_tag(handle)?),
            "不支持符号链接或目录联接"
        );
    }
    ensure!(
        entry_directory(&m) == Some(directory),
        "unexpected filesystem object"
    );
    Ok(())
}

pub(super) fn entry_directory(metadata: &fs::Metadata) -> Option<bool> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_DIRECTORY,
        };
        let attributes = metadata.file_attributes();
        (attributes & FILE_ATTRIBUTE_DEVICE == 0)
            .then_some(attributes & FILE_ATTRIBUTE_DIRECTORY != 0)
    }
    #[cfg(not(windows))]
    {
        (metadata.is_file() || metadata.is_dir()).then_some(metadata.is_dir())
    }
}

#[cfg(windows)]
fn is_reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(windows)]
fn allowed_tag(tag: u32) -> bool {
    use windows_sys::Win32::System::SystemServices::{
        IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK,
    };
    !matches!(tag, IO_REPARSE_TAG_SYMLINK | IO_REPARSE_TAG_MOUNT_POINT)
}

#[cfg(all(test, windows))]
#[test]
fn windows_reparse_policy_distinguishes_cloud_placeholders_from_links() {
    use windows_sys::Win32::System::SystemServices::{
        IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_ONEDRIVE,
        IO_REPARSE_TAG_SYMLINK,
    };
    for variant in 0..=15 {
        assert!(allowed_tag(IO_REPARSE_TAG_CLOUD | (variant << 12)));
    }
    assert!(allowed_tag(IO_REPARSE_TAG_ONEDRIVE));
    assert!(!allowed_tag(IO_REPARSE_TAG_SYMLINK));
    assert!(!allowed_tag(IO_REPARSE_TAG_MOUNT_POINT));
}

#[cfg(windows)]
fn reparse_tag(handle: &File) -> Result<u32> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_TAG_INFO, FileAttributeTagInfo, GetFileInformationByHandleEx,
    };
    let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: handle stays open and info is a writable buffer of the requested type and size.
    #[allow(unsafe_code, reason = "Win32 tag query on a no-follow handle")]
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle().cast(),
            FileAttributeTagInfo,
            (&raw mut info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(info.ReparseTag)
}

/// Normal directory entries already carry their size, attributes and timestamps.
/// Only tagged entries need an additional metadata-only, no-follow query.
pub(super) fn allowed_entry(path: &Path, metadata: &fs::Metadata) -> Result<bool> {
    #[cfg(windows)]
    if is_reparse(metadata) {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        };
        let handle = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        return Ok(allowed_tag(reparse_tag(&handle)?));
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(!metadata.file_type().is_symlink())
}
/// Returns false when the name is now owned by a different object.
pub(super) fn remove_artifact(
    path: &Path,
    sha: super::Sha256Digest,
    expected_id: &[u8],
) -> Result<bool> {
    let _pin = DirectoryGuard::acquire(path.parent().context("artifact has no directory")?)?;
    #[cfg(windows)]
    let mut file = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{
            Foundation::GENERIC_READ,
            Storage::FileSystem::{
                DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
            },
        };
        OpenOptions::new()
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?
    };
    #[cfg(not(windows))]
    let mut file = read_file(path, true)?;
    regular(&file, false)?;
    if identity(&file)? != expected_id || super::revision(&mut file)?.0 != sha {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
        };
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: file owns the live handle with DELETE access. info is an initialized
        // FILE_DISPOSITION_INFO with the size required for FileDispositionInfo.
        #[allow(unsafe_code, reason = "Win32 handle-based file disposition")]
        let changed = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle().cast(),
                FileDispositionInfo,
                (&info as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of_val(&info) as u32,
            )
        };
        if changed == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(not(windows))]
    fs::remove_file(path)?;
    Ok(true)
}
fn open_handle(
    path: &Path,
    directory: bool,
    allow_delete: bool,
    allow_write: bool,
) -> Result<File> {
    #[cfg(unix)]
    let before = fs::symlink_metadata(path)?;
    #[cfg(unix)]
    ensure!(
        !before.file_type().is_symlink(),
        "symbolic links are not allowed"
    );
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | if directory { libc::O_DIRECTORY } else { 0 });
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        options
            .custom_flags(
                FILE_FLAG_OPEN_REPARSE_POINT
                    | if directory {
                        FILE_FLAG_BACKUP_SEMANTICS
                    } else {
                        0
                    },
            )
            .share_mode(
                FILE_SHARE_READ
                    | if allow_write { FILE_SHARE_WRITE } else { 0 }
                    | if allow_delete { FILE_SHARE_DELETE } else { 0 },
            );
        if !directory {
            options.access_mode(FILE_READ_ATTRIBUTES);
        }
    }
    let file = options.open(path)?;
    regular(&file, directory)?;
    #[cfg(windows)]
    if !directory {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Foundation::GENERIC_READ;
        // Windows can mask cloud tags for ordinary desktop processes. Always let
        // the provider service the data read after checking the no-follow handle.
        let reader = options
            .access_mode(GENERIC_READ)
            .custom_flags(0)
            .open(path)?;
        ensure!(
            identity(&file)? == identity(&reader)?,
            "文件在打开期间已被替换"
        );
        return Ok(reader);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = (allow_delete, allow_write);
        ensure!(
            (before.dev(), before.ino()) == (file.metadata()?.dev(), file.metadata()?.ino()),
            "path changed during open"
        );
    }
    Ok(file)
}

/// On Windows these open, no-delete-shared directory handles pin the complete
/// path for as long as the caller might operate on a name beneath it.
pub(crate) struct DirectoryGuard {
    _handles: Vec<File>,
}
impl DirectoryGuard {
    pub(crate) fn acquire(path: &Path) -> Result<Self> {
        lexical(path)?;
        let mut components: Vec<_> = path.ancestors().collect();
        components.reverse();
        #[cfg(windows)]
        {
            use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
            use windows_sys::Win32::System::WindowsProgramming::DRIVE_REMOTE;
            let root = components.first().context("missing drive root")?;
            // A DOS drive letter can refer to a network share despite local-looking syntax.
            let root_wide = wide(root);
            // SAFETY: root_wide holds the NUL-terminated drive root for the full call.
            #[allow(unsafe_code, reason = "Win32 drive type query")]
            let drive_type = unsafe { GetDriveTypeW(root_wide.as_ptr()) };
            ensure!(
                drive_type != DRIVE_REMOTE,
                "network drives are outside the local file center"
            );
        }
        let mut handles = Vec::with_capacity(components.len());
        for directory in components {
            handles.push(open_handle(directory, true, false, true)?);
        }
        Ok(Self { _handles: handles })
    }
}
pub(crate) fn read_file(path: &Path, allow_delete: bool) -> Result<File> {
    guarded_read(path, allow_delete, true)
}

pub(super) fn stable_read(path: &Path, allow_delete: bool) -> Result<File> {
    guarded_read(path, allow_delete, false)
}

fn guarded_read(path: &Path, allow_delete: bool, allow_write: bool) -> Result<File> {
    lexical(path)?;
    let _guard = DirectoryGuard::acquire(path.parent().context("file has no parent")?)?;
    open_handle(path, false, allow_delete, allow_write)
}
pub(super) fn identity(file: &File) -> Result<Vec<u8>> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the borrowed File keeps the handle open and info is a writable
        // instance of the exact output structure required by the Win32 function.
        #[allow(unsafe_code, reason = "Win32 volume and file identity query")]
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        ensure!(
            info.nFileIndexHigh != 0 || info.nFileIndexLow != 0,
            "volume supplies no durable file identity"
        );
        Ok([
            info.dwVolumeSerialNumber.to_be_bytes(),
            info.nFileIndexHigh.to_be_bytes(),
            info.nFileIndexLow.to_be_bytes(),
        ]
        .concat())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        Ok([meta.dev().to_be_bytes(), meta.ino().to_be_bytes()].concat())
    }
}

pub(super) fn object_identity(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(parent) = path.parent() else {
        bail!("missing parent")
    };
    let _pin = DirectoryGuard::acquire(parent)?;
    let m = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let file = open_handle(
        path,
        entry_directory(&m).context("unexpected filesystem object")?,
        true,
        true,
    )?;
    Ok(Some(identity(&file)?))
}
pub(super) fn lock_handle(path: &Path) -> Result<File> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(!meta.file_type().is_symlink(), "unexpected lock symlink");
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        options
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    }
    let f = options.open(path)?;
    regular(&f, false)?;
    Ok(f)
}
pub(super) fn normalized(path: &Path) -> Result<PathBuf> {
    lexical(path)?;
    let parent = path.parent().context("target must have a parent")?;
    let _pin = DirectoryGuard::acquire(parent)?;
    Ok(dunce::canonicalize(parent)?.join(path.file_name().context("expected filename")?))
}
pub(super) fn protect(profile: &Path, path: &Path) -> Result<()> {
    ensure!(
        !within(profile, path)? && !within(path, profile)?,
        "application profile and ancestors are protected"
    );
    let _parent = DirectoryGuard::acquire(path.parent().context("no external parent")?)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(allowed_entry(path, &metadata)?, "不支持符号链接或目录联接");
            let canonical = dunce::canonicalize(path)?;
            ensure!(
                !within(profile, &canonical)? && !within(&canonical, profile)?,
                "application profile alias is protected"
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    Ok(())
}
pub(super) fn child(dir: &Path, relative: &str) -> Result<PathBuf> {
    let mut result = dir.to_path_buf();
    if !relative.is_empty() {
        for part in relative.split('/') {
            result.push(valid_name(part)?);
        }
    }
    Ok(result)
}

#[cfg(windows)]
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}
pub(crate) fn move_exclusive(source: &Path, target: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
        // SAFETY: both NUL-terminated UTF-16 buffers live through the call.
        // The move operates on names and does not take ownership of either buffer.
        #[allow(unsafe_code, reason = "Win32 exclusive atomic move")]
        let moved = unsafe {
            MoveFileExW(
                wide(source).as_ptr(),
                wide(target).as_ptr(),
                MOVEFILE_WRITE_THROUGH,
            )
        };
        if moved == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let source = CString::new(source.as_os_str().as_bytes())?;
        let target = CString::new(target.as_os_str().as_bytes())?;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        // SAFETY: the CStrings own both NUL-terminated paths until renameat2
        // returns. AT_FDCWD is the OS-defined base descriptor.
        #[allow(unsafe_code, reason = "POSIX no-replace filesystem primitive")]
        let rc = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                target.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(target_os = "macos")]
        // SAFETY: both pointers borrow live, NUL-terminated CStrings.
        #[allow(unsafe_code, reason = "Darwin exclusive rename")]
        let rc = unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(not(any(
        windows,
        target_os = "linux",
        target_os = "android",
        target_os = "macos"
    )))]
    {
        ensure!(
            source.is_file(),
            "exclusive directory moves require the Windows backend"
        );
        fs::hard_link(source, target)?;
        fs::remove_file(source)?;
    }
    Ok(())
}
pub(super) fn replace_existing(source: &Path, target: &Path, displaced: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
        // SAFETY: the three NUL-terminated UTF-16 filenames stay live through
        // ReplaceFileW. Its two reserved pointer parameters must be null.
        #[allow(
            unsafe_code,
            reason = "Win32 atomic replacement with a displaced-file copy"
        )]
        let replaced = unsafe {
            ReplaceFileW(
                wide(target).as_ptr(),
                wide(source).as_ptr(),
                wide(displaced).as_ptr(),
                0,
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if replaced == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(not(windows))]
    {
        fs::hard_link(target, displaced)?;
        fs::rename(source, target)?;
    }
    Ok(())
}
