//! Common Item Dialog uses an independent STA; no TSF COM context crosses threads.
use crate::local::{DialogKind, SaveTarget, Selection, path_with_extension};
use anyhow::{Context, Result};
use std::sync::{Arc, Mutex};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FDE_OVERWRITE_RESPONSE, FDE_SHAREVIOLATION_RESPONSE,
            FDEOR_DEFAULT, FDESVR_DEFAULT, FOLDERID_Desktop, FOLDERID_Documents,
            FOLDERID_Downloads, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT,
            FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FOS_STRICTFILETYPES, FileOpenDialog,
            FileSaveDialog, IFileDialog, IFileDialogEvents, IFileDialogEvents_Impl,
            IFileOpenDialog, IFileSaveDialog, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
            SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR, Ref, implement},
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
        "Downloads" => FOLDERID_Downloads,
        _ => anyhow::bail!("未知的系统文件夹"),
    };
    // SAFETY: The GUID lives for this call. No token means the current user.
    let path = unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None) }?;
    Ok(ShellString(path).into_path())
}
// Capture the existing version when the Shell is about to ask for replacement.
type OverwriteRecord = Arc<Mutex<Option<(PathBuf, Result<SaveTarget, String>)>>>;

fn trace_dialog(message: impl std::fmt::Display) {
    use std::io::Write;
    if let Some(path) = std::env::var_os("WENLAN_DIALOG_TRACE")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let _ = writeln!(file, "pid={} {message}", std::process::id());
    }
}
#[allow(
    unsafe_code,
    reason = "windows-rs generates the COM vtable for this STA-only dialog event sink"
)]
mod event_sink {
    use super::*;
    // SAFETY: All Shell notifications and the event sink are confined to the dialog's STA.
    #[implement(IFileDialogEvents, Agile = false)]
    pub(super) struct OverwriteEvents(pub(super) OverwriteRecord, pub(super) isize);
}
use event_sink::{OverwriteEvents, OverwriteEvents_Impl};
impl IFileDialogEvents_Impl for OverwriteEvents_Impl {
    fn OnFileOk(&self, _: Ref<IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnFolderChanging(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    #[allow(
        unsafe_code,
        reason = "Read the live dialog HWND and owner for opt-in desktop diagnostics"
    )]
    fn OnFolderChange(&self, dialog: Ref<IFileDialog>) -> windows::core::Result<()> {
        use windows::Win32::{
            System::Ole::IOleWindow,
            UI::WindowsAndMessaging::{GW_OWNER, GetWindow},
        };
        if std::env::var_os("WENLAN_DIALOG_TRACE").is_some()
            && let Some(win) = dialog.as_ref().and_then(|d| d.cast::<IOleWindow>().ok())
        {
            // SAFETY: The creating STA owns the dialog throughout this notification.
            if let Ok(hwnd) = unsafe { win.GetWindow() } {
                let owner = unsafe { GetWindow(hwnd, GW_OWNER) }
                    .map(|h| h.0 as isize)
                    .unwrap_or(0);
                trace_dialog(format_args!(
                    "show hwnd={} expected_owner={} actual_owner={owner}",
                    hwnd.0 as isize, self.1
                ));
            }
        }
        Ok(())
    }
    fn OnSelectionChange(&self, _: Ref<IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnShareViolation(
        &self,
        _: Ref<IFileDialog>,
        _: Ref<IShellItem>,
    ) -> windows::core::Result<FDE_SHAREVIOLATION_RESPONSE> {
        Ok(FDESVR_DEFAULT)
    }
    fn OnTypeChange(&self, _: Ref<IFileDialog>) -> windows::core::Result<()> {
        Ok(())
    }
    #[allow(
        unsafe_code,
        reason = "The Shell lends the selected item during the overwrite notification"
    )]
    fn OnOverwrite(
        &self,
        _: Ref<IFileDialog>,
        item: Ref<IShellItem>,
    ) -> windows::core::Result<FDE_OVERWRITE_RESPONSE> {
        // SAFETY: GetDisplayName returns an owned path for the live callback parameter.
        let path =
            ShellString(unsafe { item.ok()?.GetDisplayName(SIGDN_FILESYSPATH) }?).into_path();
        let version = SaveTarget::existing(&path).map_err(|e| format!("{e:#}"));
        if let Ok(mut record) = self.0.lock() {
            *record = Some((path, version));
        }
        Ok(FDEOR_DEFAULT)
    }
}
#[allow(
    unsafe_code,
    reason = "The Windows Common Item Dialog interfaces require a COM apartment and shell-owned path allocation"
)]
pub(crate) fn choose_path(owner: isize, kind: DialogKind) -> Result<Option<Selection>> {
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
    let dlg: IFileDialog = if matches!(kind, DialogKind::Save(_)) {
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
        let record = OverwriteRecord::default();
        let events: IFileDialogEvents = OverwriteEvents(record.clone(), owner).into();
        match &kind {
            DialogKind::Directory => opts |= FOS_PICKFOLDERS,
            DialogKind::Open => opts |= FOS_FILEMUSTEXIST,
            DialogKind::Save(name) => {
                let ext = std::path::Path::new(name)
                    .extension()
                    .and_then(|v| v.to_str())
                    .context("缺少保存格式")?;
                let label = HSTRING::from(format!("{} 文件 (*.{ext})", ext.to_uppercase()));
                let mask = HSTRING::from(format!("*.{ext}"));
                dlg.SetFileTypes(&[COMDLG_FILTERSPEC {
                    pszName: PCWSTR(label.as_ptr()),
                    pszSpec: PCWSTR(mask.as_ptr()),
                }])?;
                dlg.SetDefaultExtension(&HSTRING::from(ext))?;
                dlg.SetFileName(&HSTRING::from(name.as_str()))?;
                opts |= FOS_OVERWRITEPROMPT | FOS_STRICTFILETYPES;
                // The Shell calls OnOverwrite before presenting its replace confirmation.
            }
        }
        dlg.SetOptions(opts)?;
        let hwnd = HWND(owner as *mut _);
        let cookie = dlg.Advise(&events)?;
        let result = dlg.Show(Some(hwnd));
        dlg.Unadvise(cookie)?;
        match result {
            Ok(()) => trace_dialog("accepted"),
            Err(e) if e.code().0 as u32 == 0x800704C7 => {
                trace_dialog("cancelled");
                return Ok(None);
            }
            Err(e) => return Err(e.into()),
        }
        let item = dlg.GetResult()?;
        let path = ShellString(item.GetDisplayName(SIGDN_FILESYSPATH)?);
        let path = path.into_path();
        if let DialogKind::Save(name) = kind {
            let ext = std::path::Path::new(&name)
                .extension()
                .and_then(|v| v.to_str())
                .context("缺少保存格式")?;
            let path = path_with_extension(&path, ext)?;
            let prior = record
                .lock()
                .map_err(|_| anyhow::anyhow!("无法核对目标文件"))?
                .take();
            let target = match prior {
                Some((confirmed, version)) if confirmed == path => {
                    version.map_err(anyhow::Error::msg)?
                }
                _ => SaveTarget::new_file(path),
            };
            Ok(Some(Selection::Save(target)))
        } else {
            Ok(Some(Selection::Path(path)))
        }
    }
}

#[allow(
    unsafe_code,
    reason = "GetLogicalDrives returns a bitmask and takes no pointers"
)]
pub fn computer_drives() -> Vec<PathBuf> {
    // SAFETY: this call has no input or output buffer.
    let mask = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| PathBuf::from(format!("{}:\\", char::from(b'A' + i))))
        .collect()
}
