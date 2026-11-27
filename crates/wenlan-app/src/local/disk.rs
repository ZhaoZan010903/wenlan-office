use super::*;
use std::{
    fs,
    io::{self, Seek, Write},
};
use wenlan_storage::files::FileSaveState;
#[derive(Clone, Debug)]
pub struct DiskBinding {
    pub file: DiskFile,
    pub doc: DocumentId,
    pub revision: u64,
    pub dirty: bool,
    pub written: bool,
}
#[derive(Clone, Debug)]
pub struct DirectoryRow {
    pub path: PathBuf,
    pub directory: bool,
    pub bytes: u64,
    pub modified: u64,
    save_state: Option<FileSaveState>,
}
impl DirectoryRow {
    pub fn save_label(&self) -> Option<&'static str> {
        self.save_state.map(|state| match state {
            FileSaveState::Bound => "已绑定",
            FileSaveState::Draft => "本地草稿 · 待写回",
            FileSaveState::Written => "已写回 · SHA-256",
        })
    }
}
#[derive(Clone, Debug)]
pub struct TrashRow {
    pub key: String,
    pub original: PathBuf,
}
#[derive(Clone, Debug)]
pub struct BackupRow {
    pub id: FileId,
    pub path: PathBuf,
    pub bytes: u64,
    pub digest: [u8; 32],
    pub latest: bool,
}
fn modified(p: &Path) -> u64 {
    fs::symlink_metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|s| s.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

impl Local {
    pub fn inspect(&self, path: &Path) -> Result<OpenFile> {
        let center = self.db.file_center()?;
        center.open_path(path)
    }
    pub fn list(&self, relative: &str) -> Result<Vec<DirectoryRow>> {
        let center = self.db.file_center()?;
        let mut rows = vec![];
        for e in center.list(relative)? {
            if center.parked(&e.path)? {
                continue;
            }
            let modified = modified(&e.path);
            let save_state = if e.directory {
                None
            } else {
                center.recorded_save_state(&e.path)?
            };
            rows.push(DirectoryRow {
                path: e.path,
                directory: e.directory,
                bytes: e.bytes,
                modified,
                save_state,
            });
        }
        Ok(rows)
    }
    pub fn recent(&self) -> Result<Vec<DirectoryRow>> {
        let center = self.db.file_center()?;
        let mut rows = vec![];
        for (_, path) in center.recent(100)? {
            if center.parked(&path)? {
                continue;
            }
            let Ok(m) = fs::symlink_metadata(&path) else {
                continue;
            };
            if m.is_file() {
                let save_state = center.recorded_save_state(&path)?;
                rows.push(DirectoryRow {
                    modified: modified(&path),
                    path,
                    directory: false,
                    bytes: m.len(),
                    save_state,
                })
            }
        }
        Ok(rows)
    }
    pub fn create_dir(&self, relative: &str, name: &str) -> Result<PathBuf> {
        self.db.file_center()?.create_directory(relative, name)
    }
    pub fn create_file(&self, relative: &str, name: &str) -> Result<OpenFile> {
        let center = self.db.file_center()?;
        let intent = center.prepare_new_relative(relative, name, None, io::empty())?;
        let id = center.publish(intent)?;
        center.open_recent(id)
    }
    pub fn rename(&self, relative: &str, name: &str) -> Result<()> {
        self.db.file_center()?.rename(relative, name)
    }
    pub fn move_file(&self, relative: &str, directory: &str) -> Result<()> {
        self.db.file_center()?.move_to(relative, directory)
    }
    pub fn recycle_file(&self, relative: &str) -> Result<()> {
        self.db.file_center()?.recycle_relative(relative)
    }
    pub fn trash_entries(&self) -> Result<Vec<TrashRow>> {
        Ok(self
            .db
            .file_center()?
            .recycled_entries()?
            .into_iter()
            .map(|(key, original)| TrashRow { key, original })
            .collect())
    }
    pub fn restore_file(&self, key: &str) -> Result<()> {
        self.db.file_center()?.restore_recycled(key)
    }
    pub fn backups(&self) -> Result<Vec<BackupRow>> {
        let conn = self.db.connection();
        let mut q=conn.prepare("SELECT f.file_id,f.path,a.byte_len,b.sha256,b.sha256=latest.sha256 FROM file_backup_versions b JOIN files f USING(file_id) JOIN blobs a USING(sha256) JOIN file_backups latest ON latest.file_id=b.file_id ORDER BY b.seq DESC")?;
        let mut rows = q.query([])?;
        let mut out = vec![];
        while let Some(row) = rows.next()? {
            let id = FileId::from_bytes(row.get(0)?)?;
            let p: String = row.get(1)?;
            out.push(BackupRow {
                id,
                path: p.into(),
                bytes: row.get(2)?,
                digest: row.get(3)?,
                latest: row.get(4)?,
            });
        }
        Ok(out)
    }
    pub fn restore_backup(&self, id: FileId) -> Result<()> {
        let sha = self.db.connection().query_row(
            "SELECT sha256 FROM file_backups WHERE file_id=?",
            [id.to_bytes()],
            |r| r.get(0),
        )?;
        self.restore_backup_version(id, sha)
    }
    pub fn restore_backup_version(&self, id: FileId, sha: [u8; 32]) -> Result<()> {
        let center = self.db.file_center()?;
        let pending: bool = self.db.connection().query_row(
            "SELECT EXISTS(SELECT 1 FROM bindings WHERE file_id=? AND dirty=1)",
            [id.to_bytes()],
            |r| r.get(0),
        )?;
        ensure!(
            !pending,
            "save or export the active local draft before restoring its original"
        );
        let expected: [u8; 32] = self.db.connection().query_row(
            "SELECT observed_sha FROM files WHERE file_id=? AND trashed=0",
            [id.to_bytes()],
            |r| r.get(0),
        )?;
        let original = center.backup_version(id, sha)?;
        let intent = center.prepare_save(id, expected, None, original)?;
        center.publish(intent)?;
        Ok(())
    }
    pub fn export_backup(&self, id: FileId, target: &Path) -> Result<()> {
        self.db.file_center()?.export_backup(id, target)
    }
    pub fn export_backup_version(&self, id: FileId, sha: [u8; 32], target: &Path) -> Result<()> {
        self.db
            .file_center()?
            .export_backup_version(id, sha, target)
    }
    pub fn save_as(&self, target: &Path, data: impl Read) -> Result<OpenFile> {
        let center = self.db.file_center()?;
        let intent = center.prepare_new(target, None, data)?;
        let id = center.publish(intent)?;
        center.open_recent(id)
    }
    pub fn existing_binding(&self, file: &DiskFile) -> Result<Option<DiskBinding>> {
        let existing:Option<Id>=self.db.connection().query_row("SELECT d.doc_id FROM desktop_disk_drafts d JOIN bindings b ON d.file_id=b.file_id AND d.doc_id=b.doc_id WHERE d.file_id=?",[file.id.to_bytes()],|r|r.get(0)).optional()?;
        let Some(id) = existing else { return Ok(None) };
        let doc = DocumentId::from_bytes(id)?;
        let state = self.db.file_center()?.binding(file.id, doc)?;
        if !state.dirty && state.base != Some(file.sha256) {
            // Treat a changed clean source as a fresh open. Rebind only after an
            // ambiguous legacy encoding has been confirmed and decoded.
            return Ok(None);
        }
        let mut metadata = file.clone();
        if state.dirty {
            metadata.sha256 = state.base.context("missing original digest")?;
        }
        let wrote:bool=self.db.connection().query_row("SELECT EXISTS(SELECT 1 FROM write_receipts WHERE file_id=? AND sha256=? AND output_rev=?)",params![file.id.to_bytes(),metadata.sha256,state.saved_revision],|r|r.get(0))?;
        Ok(Some(DiskBinding {
            file: metadata,
            doc,
            revision: state.current_revision,
            dirty: state.dirty,
            written: wrote && !state.dirty,
        }))
    }
    pub fn bind(&mut self, file: &DiskFile) -> Result<DiskBinding> {
        let key = file.id.to_bytes();
        let owner: Option<Id> = self
            .db
            .connection()
            .query_row(
                "SELECT doc_id FROM desktop_disk_drafts WHERE file_id=?",
                [key],
                |r| r.get(0),
            )
            .optional()?;
        let doc = if let Some(owner) = owner {
            DocumentId::from_bytes(owner)?
        } else {
            // Recover an interrupted create before allocating another private draft.
            let title = Uuid::from_bytes(key).to_string();
            let prior: Option<Id> = self
                .db
                .connection()
                .query_row(
                    "SELECT doc_id FROM documents WHERE ws_id=? AND title=? ORDER BY rowid LIMIT 1",
                    params![DISK_WS, title],
                    |r| r.get(0),
                )
                .optional()?;
            let id = if let Some(id) = prior {
                id
            } else {
                let id = new_id();
                self.change(
                    DISK_WS,
                    &[Change::CreateDocument {
                        id,
                        parent: None,
                        title,
                        order: 0,
                        now: unix_time(),
                    }],
                )?;
                id
            };
            self.db.connection().execute(
                "INSERT OR IGNORE INTO desktop_disk_drafts VALUES(?,?)",
                params![key, id],
            )?;
            DocumentId::from_bytes(self.db.connection().query_row(
                "SELECT doc_id FROM desktop_disk_drafts WHERE file_id=?",
                [key],
                |r| r.get(0),
            )?)?
        };
        let b = self.db.file_center()?.bind_document(file, doc)?;
        if !b.dirty && b.base != Some(file.sha256) {
            self.db.connection().execute("UPDATE bindings SET base_sha256=? WHERE file_id=? AND doc_id=? AND dirty=0 AND current_doc_rev=?",
                params![file.sha256,key,doc.to_bytes(),b.current_revision])?;
        }
        let b = self.db.file_center()?.binding(file.id, doc)?;
        let mut metadata = file.clone();
        metadata.sha256 = b.base.context("missing original digest")?;
        let wrote:bool=self.db.connection().query_row("SELECT EXISTS(SELECT 1 FROM write_receipts WHERE file_id=? AND sha256=? AND output_rev=?)",params![key,metadata.sha256,b.saved_revision],|r|r.get(0))?;
        Ok(DiskBinding {
            file: metadata,
            doc,
            revision: b.current_revision,
            dirty: b.dirty,
            written: wrote && !b.dirty,
        })
    }
    /// Rehydrate a private read/seek file without building an in-memory text copy.
    pub fn load_draft(&self, b: &DiskBinding) -> Result<Option<File>> {
        let tx = self.db.connection().unchecked_transaction()?;
        let state: (bool, u64) = tx.query_row(
            "SELECT dirty,current_doc_rev FROM bindings WHERE file_id=? AND doc_id=?",
            params![b.file.id.to_bytes(), b.doc.to_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(
            state.1 == b.revision,
            "the draft was edited in another window"
        );
        if !state.0 {
            return Ok(None);
        }
        let mut file = tempfile::tempfile()?;
        {
            let mut q = tx.prepare(
                "SELECT data FROM desktop_draft_chunks WHERE file_id=? ORDER BY ordinal",
            )?;
            let mut rows = q.query([b.file.id.to_bytes()])?;
            while let Some(r) = rows.next()? {
                file.write_all(r.get_ref(0)?.as_blob()?)?;
            }
        }
        tx.commit()?;
        file.rewind()?;
        Ok(Some(file))
    }
    pub fn store_draft(&mut self, b: &mut DiskBinding, mut data: impl Read) -> Result<()> {
        let key = b.file.id.to_bytes();
        let tx = self
            .db
            .connection_mut()
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: u64 = tx.query_row(
            "SELECT current_doc_rev FROM bindings WHERE file_id=? AND doc_id=?",
            params![key, b.doc.to_bytes()],
            |r| r.get(0),
        )?;
        ensure!(
            current == b.revision,
            "the local draft changed in another window"
        );
        let mut index = 0_u64;
        let mut changed = false;
        let mut buffer = vec![0u8; 256 * 1024];
        {
            let mut write=tx.prepare_cached("INSERT INTO desktop_draft_chunks VALUES(?,?,?) ON CONFLICT(file_id,ordinal) DO UPDATE SET data=excluded.data WHERE data<>excluded.data")?;
            loop {
                let mut n = 0;
                while n < buffer.len() {
                    match data.read(&mut buffer[n..]) {
                        Ok(0) => break,
                        Ok(k) => n += k,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(e.into()),
                    }
                }
                if n == 0 {
                    break;
                }
                changed |= write.execute(params![key, index, &buffer[..n]])? > 0;
                index += 1;
                if n < buffer.len() {
                    break;
                }
            }
        }
        changed |= tx.execute(
            "DELETE FROM desktop_draft_chunks WHERE file_id=? AND ordinal>=?",
            params![key, index],
        )? > 0;
        let revision = if changed || !b.dirty {
            current.checked_add(1).context("revision overflow")?
        } else {
            current
        };
        tx.execute("UPDATE bindings SET current_doc_rev=?,dirty=1,close_acknowledged=0 WHERE file_id=? AND doc_id=?",params![revision,key,b.doc.to_bytes()])?;
        tx.commit()?;
        b.revision = revision;
        b.dirty = true;
        b.written = false;
        Ok(())
    }
    pub fn save(&mut self, b: &mut DiskBinding, data: impl Read) -> Result<()> {
        self.store_draft(b, data)?;
        let file = self.load_draft(b)?.context("saved draft missing")?;
        let center = self.db.file_center()?;
        let intent =
            center.prepare_save(b.file.id, b.file.sha256, Some((b.doc, b.revision)), file)?;
        center.publish(intent)?;
        let state = center.binding(b.file.id, b.doc)?;
        let out = center.open_recent(b.file.id)?.metadata;
        ensure!(
            state.base == Some(out.sha256),
            "disk changed immediately after save"
        );
        b.file = out;
        b.dirty = state.dirty;
        b.written = !state.dirty;
        b.revision = state.current_revision;
        if !state.dirty {
            self.db.connection().execute("DELETE FROM desktop_draft_chunks WHERE file_id=? AND EXISTS(SELECT 1 FROM bindings WHERE file_id=? AND doc_id=? AND current_doc_rev=? AND dirty=0)",
            params![b.file.id.to_bytes(),b.file.id.to_bytes(),b.doc.to_bytes(),state.current_revision])?;
        }
        Ok(())
    }
}
