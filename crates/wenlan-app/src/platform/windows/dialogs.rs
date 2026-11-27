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
            FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
            FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog,
            SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, Interface, PWSTR},
};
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
    struct ShellString(PWSTR);
    impl Drop for ShellString {
        fn drop(&mut self) {
            // SAFETY: GetDisplayName allocated this pointer with the COM task allocator.
            unsafe { CoTaskMemFree(Some(self.0.0.cast())) }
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
        Ok(Some(PathBuf::from(OsString::from_wide(path.0.as_wide()))))
    }
}
