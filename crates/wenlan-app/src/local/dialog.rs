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
fn choose(_directory: bool, _suggested: Option<String>) -> Result<Option<PathBuf>> {
    anyhow::bail!("native file picker is available on the Windows desktop")
}
