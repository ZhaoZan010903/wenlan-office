use super::SaveTarget;
use anyhow::Result;
use iced::futures::{channel::oneshot, future::BoxFuture};
use std::path::PathBuf;

pub enum DialogKind {
    Open,
    Directory,
    Save(String),
}
pub enum Selection {
    Path(PathBuf),
    Save(SaveTarget),
}
pub trait Dialogs {
    fn documents(&self) -> Result<PathBuf> {
        super::known_folder("Documents")
    }
    fn choose(
        &self,
        owner: Option<isize>,
        kind: DialogKind,
    ) -> BoxFuture<'static, Result<Option<Selection>>>;
}

#[derive(Default)]
pub struct NativeDialogs;
impl Dialogs for NativeDialogs {
    fn choose(
        &self,
        owner: Option<isize>,
        kind: DialogKind,
    ) -> BoxFuture<'static, Result<Option<Selection>>> {
        Box::pin(async move {
            let owner = owner
                .filter(|h| *h != 0)
                .ok_or_else(|| anyhow::anyhow!("窗口正在启动，请稍后再试"))?;
            let (tx, rx) = oneshot::channel();
            std::thread::Builder::new()
                .name("wenlan-file-dialog".into())
                .spawn(move || {
                    let _ = tx.send(choose(owner, kind));
                })?;
            rx.await
                .map_err(|_| anyhow::anyhow!("系统文件窗口意外关闭，请重试"))?
        })
    }
}
#[cfg(windows)]
use crate::platform::choose_path as choose;
#[cfg(not(windows))]
pub fn known_folder(name: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        matches!(name, "Desktop" | "Documents" | "Downloads"),
        "未知的系统文件夹"
    );
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("找不到用户目录"))?;
    Ok(PathBuf::from(home).join(name))
}
#[cfg(not(windows))]
fn choose(_owner: isize, _kind: DialogKind) -> Result<Option<Selection>> {
    anyhow::bail!("native file picker is available on the Windows desktop")
}
