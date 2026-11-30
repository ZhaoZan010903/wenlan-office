//! Desktop commands over the recoverable SQLite/file center. Native dialogs are
//! injected; all file mutation paths go through the storage boundary.
mod center;
pub use center::{BackupPreview, SourceLocation, SourceMatch};
mod dialog;
mod disk;
mod export;
pub use export::ExportDestination;
mod pages;
mod spaces;
mod targets;
#[cfg(windows)]
pub use crate::platform::known_folder;
use anyhow::{Context, Result, ensure};
#[cfg(not(windows))]
pub use dialog::known_folder;
pub use dialog::{DialogKind, Dialogs, NativeDialogs, Selection};
pub use disk::{BackupRow, DirectoryRow, DiskBinding, TrashRow};
pub use pages::{NoteMeta, PageRow, SearchRow};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
pub use spaces::SpaceRow;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
pub use targets::{file_name_with_extension, path_with_extension};
use uuid::Uuid;
use wenlan_model::id::{BlockId, DocumentId, FileId};
pub use wenlan_storage::files::SaveTarget;
use wenlan_storage::{
    database::{Change, Database, Id, ImmediateWrite},
    files::{DiskFile, OpenFile},
    search::IndexWorker,
};

const DISK_WS: Id = *b"WenLan.DiskCache";
pub struct Local {
    profile: PathBuf,
    db: Database,
    workspace: Id,
    _index: Option<IndexWorker>,
}
fn new_id() -> Id {
    *Uuid::now_v7().as_bytes()
}
fn unix_time() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs() as i64)
}
impl Local {
    pub fn profile_path() -> PathBuf {
        std::env::var_os("WENLAN_PROFILE")
            .map(PathBuf::from)
            .or_else(|| {
                let exe = std::env::current_exe().ok()?;
                let dir = exe.parent()?.join("portable-data");
                dir.is_dir().then_some(dir)
            })
            .or_else(|| {
                std::env::var_os("APPDATA")
                    .or_else(|| std::env::var_os("XDG_DATA_HOME"))
                    .map(|d| PathBuf::from(d).join("WenLan"))
            })
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir)
                    .join(".local/share/WenLan")
            })
    }
    pub fn open(profile: &Path) -> Result<Self> {
        let mut db = wenlan_storage::open_profile(profile)?;
        let tx = db
            .connection_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let migrate_roots: bool = tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='desktop_roots')", [], |r| r.get(0))?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS desktop_roots(
            path TEXT PRIMARY KEY COLLATE NOCASE);
            CREATE TABLE IF NOT EXISTS desktop_pins(
            path TEXT PRIMARY KEY COLLATE NOCASE, file_id BLOB REFERENCES files(file_id));
            CREATE TRIGGER IF NOT EXISTS bind_desktop_pin AFTER INSERT ON files
            BEGIN UPDATE desktop_pins SET file_id=NEW.file_id WHERE path=NEW.path COLLATE NOCASE AND file_id IS NULL; END;
            CREATE TABLE IF NOT EXISTS desktop_disk_drafts(
            file_id BLOB PRIMARY KEY REFERENCES files(file_id), doc_id BLOB NOT NULL UNIQUE REFERENCES documents(doc_id));
            CREATE TABLE IF NOT EXISTS desktop_draft_chunks(file_id BLOB NOT NULL REFERENCES desktop_disk_drafts(file_id), ordinal INTEGER NOT NULL,
            data BLOB NOT NULL, PRIMARY KEY(file_id,ordinal)) WITHOUT ROWID;")?;
        if migrate_roots {
            tx.execute("INSERT OR IGNORE INTO desktop_roots SELECT value FROM file_settings WHERE key='root'", [])?;
        }
        // Two launches against a fresh profile must choose the same visible
        // workspace before either window creates its first page.
        tx.execute("INSERT INTO workspaces(ws_id) SELECT ?1 WHERE NOT EXISTS (SELECT 1 FROM workspaces WHERE ws_id<>?2)",params![new_id(),DISK_WS])?;
        tx.execute(
            "INSERT OR IGNORE INTO workspaces(ws_id) VALUES(?)",
            [DISK_WS],
        )?;
        let workspace = spaces::initialize(&tx)?;
        tx.commit()?;
        let center = db.file_center()?;
        center.enable_backup_history()?;
        center.recover_locations()?;
        center.recover()?;
        let index = IndexWorker::start(db.path())?;
        Ok(Self {
            db,
            workspace,
            profile: profile.to_owned(),
            _index: Some(index),
        })
    }
    /// Background queries and save jobs share the desktop's SQLite generation.
    /// Startup recovery and the long-lived indexer belong to the main session.
    pub fn worker(profile: &Path) -> Result<Self> {
        let db = wenlan_storage::open_profile(profile)?;
        let workspace = db
            .connection()
            .query_row(
                "SELECT ws_id FROM desktop_active_space WHERE slot=1",
                [],
                |r| r.get(0),
            )
            .context("initialize the local desktop profile before starting a worker")?;
        Ok(Self {
            db,
            workspace,
            profile: profile.to_owned(),
            _index: None,
        })
    }
    pub fn legacy_path() -> Option<PathBuf> {
        let p = PathBuf::from(std::env::var_os("APPDATA")?).join("YanYe");
        (p.join("workspace.sqlite").is_file() || p.join("workspace.json").is_file()).then_some(p)
    }
    pub fn migrate(&mut self, source: &Path) -> Result<usize> {
        let report = wenlan_storage::migration::migrate_and_activate(source, &self.profile)?;
        *self = Self::open(&self.profile)?;
        Ok(report.pages)
    }
    pub fn root(&self) -> Result<Option<PathBuf>> {
        self.db.file_center()?.root()
    }
    pub fn roots(&self) -> Result<Vec<PathBuf>> {
        let mut q = self
            .db
            .connection()
            .prepare("SELECT path FROM desktop_roots ORDER BY path")?;
        Ok(q.query_map([], |r| r.get::<_, String>(0))?
            .map(|s| s.map(PathBuf::from))
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn select_root(&self, path: &Path) -> Result<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            self.db.connection(),
            TransactionBehavior::Immediate,
        )?;
        self.db.file_center()?.select_root(path)?;
        let path = self.root()?.context("missing selected directory")?;
        tx.execute(
            "INSERT OR IGNORE INTO desktop_roots VALUES(?)",
            [path.to_str().context("invalid directory path")?],
        )?;
        tx.execute(
            "DELETE FROM file_settings WHERE key='desktop_browse_root'",
            [],
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn browse_root(&self, path: &Path) -> Result<()> {
        self.db.connection().write_immediate(|tx| {
            self.db.file_center()?.select_root(path)?;
            tx.execute(
                "INSERT OR REPLACE INTO file_settings(key,value)
                SELECT 'desktop_browse_root',value FROM file_settings WHERE key='root'",
                [],
            )?;
            Ok(())
        })
    }
    pub fn favorite_root(&self, path: &Path) -> Result<()> {
        let path = self.db.file_center()?.validated_root(path)?;
        self.db.connection().execute_immediate(
            "INSERT OR IGNORE INTO desktop_roots VALUES(?)",
            [path.to_str().context("无效的目录路径")?],
        )?;
        Ok(())
    }
    pub fn remove_root(&self, path: &Path) -> Result<()> {
        let name = path.to_str().context("invalid directory path")?;
        let tx = rusqlite::Transaction::new_unchecked(
            self.db.connection(),
            TransactionBehavior::Immediate,
        )?;
        tx.execute("DELETE FROM desktop_roots WHERE path=?", [name])?;
        tx.execute(
            "DELETE FROM file_settings WHERE key='root' AND value=?1 COLLATE NOCASE AND NOT EXISTS
               (SELECT 1 FROM file_settings WHERE key='desktop_browse_root' AND value=?1 COLLATE NOCASE)",
            [name],
        )?;
        tx.commit()?;
        Ok(())
    }
    fn change(&mut self, ws: Id, changes: &[Change]) -> Result<u64> {
        let rev = self.db.revision(ws)?;
        Ok(self.db.commit(ws, new_id(), rev, changes)? as u64)
    }
}
#[cfg(test)]
mod tests;
