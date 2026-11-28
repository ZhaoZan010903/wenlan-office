use super::{Local, SaveTarget};
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

pub struct ExportDestination {
    path: PathBuf,
    replacement: Option<(PathBuf, SaveTarget)>,
}
impl From<PathBuf> for ExportDestination {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            replacement: None,
        }
    }
}
impl ExportDestination {
    pub fn selected(profile: PathBuf, target: SaveTarget) -> Self {
        Self {
            path: target.path().into(),
            replacement: target.replaces_existing().then_some((profile, target)),
        }
    }
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Exporters publish new files exclusively. Render a replacement in an isolated
    /// directory first, then ask storage to verify the version approved in the dialog.
    pub fn write(&self, render: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
        let Some((profile, target)) = &self.replacement else {
            return render(&self.path);
        };
        let stage = tempfile::tempdir()?;
        let name = self
            .path
            .file_name()
            .ok_or_else(|| io::Error::other("缺少文件名"))?;
        let temp = stage.path().join(name);
        render(&temp)?;
        let file = File::open(temp)?;
        Local::worker(profile)
            .and_then(|db| db.save_to_target(target, file))
            .map(|_| ())
            .map_err(|e| io::Error::other(format!("{e:#}")))
    }
}
