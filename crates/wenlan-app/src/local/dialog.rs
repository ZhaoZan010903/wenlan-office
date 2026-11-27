use anyhow::Result;
use std::path::PathBuf;
pub trait Dialogs {
    fn open_file(&self) -> Result<Option<PathBuf>>;
    fn save_file(&self, suggested: &str) -> Result<Option<PathBuf>>;
    fn directory(&self) -> Result<Option<PathBuf>>;
}
#[derive(Default)]
pub struct NativeDialogs;
impl Dialogs for NativeDialogs {
    fn open_file(&self) -> Result<Option<PathBuf>> {
        choose(false, None)
    }
    fn directory(&self) -> Result<Option<PathBuf>> {
        choose(true, None)
    }
    fn save_file(&self, suggested: &str) -> Result<Option<PathBuf>> {
        choose(false, Some(suggested.to_owned()))
    }
}
#[cfg(windows)]
use crate::platform::choose_path as choose;
#[cfg(not(windows))]
pub fn known_folder(name: &str) -> Result<PathBuf> {
    anyhow::ensure!(matches!(name, "Desktop" | "Documents"), "未知的系统文件夹");
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("找不到用户目录"))?;
    Ok(PathBuf::from(home).join(name))
}
#[cfg(not(windows))]
fn choose(_directory: bool, _suggested: Option<String>) -> Result<Option<PathBuf>> {
    anyhow::bail!("native file picker is available on the Windows desktop")
}
