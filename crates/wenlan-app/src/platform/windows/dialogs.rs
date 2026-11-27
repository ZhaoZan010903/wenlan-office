//! Common Item Dialog uses an independent STA; no TSF COM context crosses threads.
use anyhow::{Result, anyhow};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
            FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog,
            IFileOpenDialog, IFileSaveDialog, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
            SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, Interface, PWSTR},
};
// Owned NUL-terminated path allocated by a Windows Shell API.
struct ShellString(PWSTR);
impl ShellString {
    #[allow(
        unsafe_code,
        reason = "Copy the owned, NUL-terminated Shell path before releasing it"
    )]
    fn into_path(self) -> PathBuf {
        // SAFETY: Both constructors receive an owned PWSTR on a successful Shell call.
        PathBuf::from(OsString::from_wide(unsafe { self.0.as_wide() }))
    }
}

/// Ask the locally registered Windows print handler to print this prepared snapshot.
#[allow(
    unsafe_code,
    reason = "ShellExecuteW is the Win32 API for a registered document print verb"
)]
pub fn print_file(path: &std::path::Path) -> std::io::Result<()> {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{PCWSTR, w},
    };
    let name = HSTRING::from(path.as_os_str());
    // SAFETY: The verb is static and the NUL-terminated path is alive through this call.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("print"),
            &name,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "Windows 无法打开此格式的打印程序（错误 {code}）"
        )))
    }
}
impl Drop for ShellString {
    #[allow(
        unsafe_code,
        reason = "Both Shell APIs allocate returned paths with the COM task allocator"
    )]
    fn drop(&mut self) {
        // SAFETY: The allocation is uniquely owned by this guard.
        unsafe { CoTaskMemFree(Some(self.0.0.cast())) }
    }
}
#[allow(
    unsafe_code,
    reason = "Resolve the current user's known folder, including Windows folder redirection"
)]
pub fn known_folder(name: &str) -> Result<PathBuf> {
    let id = match name {
        "Desktop" => FOLDERID_Desktop,
        "Documents" => FOLDERID_Documents,
        _ => anyhow::bail!("未知的系统文件夹"),
    };
    // SAFETY: The GUID lives for this call. No token means the current user.
    let path = unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) }?;
    Ok(ShellString(path).into_path())
}
pub(crate) fn choose_path(directory: bool, suggested: Option<String>) -> Result<Option<PathBuf>> {
    std::thread::Builder::new()
        .name("wenlan-native-dialog".into())
        .spawn(move || picker(directory, suggested))?
        .join()
        .map_err(|_| anyhow!("Windows dialog thread stopped"))?
}
#[allow(
    unsafe_code,
    reason = "The Windows Common Item Dialog interfaces require a COM apartment and shell-owned path allocation"
)]
fn picker(directory: bool, suggested: Option<String>) -> Result<Option<PathBuf>> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: This guard is created once for a successful CoInitializeEx on this STA thread.
            unsafe { CoUninitialize() }
        }
    }
    // SAFETY: No prior apartment has been created on this fresh thread; COM reserves the first parameter.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let _apartment = Apartment;
    let dlg: IFileDialog = if suggested.is_some() {
        // SAFETY: The file-save coclass implements IFileSaveDialog, used on its creating STA.
        let dialog: IFileSaveDialog =
            unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }?;
        dialog.cast()?
    } else {
        // SAFETY: The file-open coclass implements IFileOpenDialog, used on its creating STA.
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }?;
        dialog.cast()?
    };
    // SAFETY: The live COM interface and temporary NUL-terminated filename are valid through these synchronous calls.
    unsafe {
        let mut opts = dlg.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        if directory {
            opts |= FOS_PICKFOLDERS
        } else if suggested.is_none() {
            opts |= FOS_FILEMUSTEXIST
        }
        dlg.SetOptions(opts)?;
        if let Some(name) = suggested {
            dlg.SetFileName(&HSTRING::from(name))?;
        }
        match dlg.Show(None) {
            Ok(()) => (),
            Err(e) if e.code().0 as u32 == 0x800704C7 => return Ok(None),
            Err(e) => return Err(e.into()),
        }
        let item = dlg.GetResult()?;
        let path = ShellString(item.GetDisplayName(SIGDN_FILESYSPATH)?);
        Ok(Some(path.into_path()))
    }
}
