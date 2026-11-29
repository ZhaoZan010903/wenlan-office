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
            FileSaveState::Bound => "已打开",
            FileSaveState::Draft => "未保存",
            FileSaveState::Written => "已保存",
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
    pub time_label: String,
}
fn modified(time: Option<SystemTime>) -> u64 {
    time.and_then(|s| s.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

impl Local {
    pub fn import_source(&self, path: &Path) -> Result<std::fs::File> {
        self.db.file_center()?.preview_source(path)
    }
    pub fn inspect(&self, path: &Path) -> Result<OpenFile> {
        let center = self.db.file_center()?;
        center.open_path(path)
    }
    pub fn markdown_files(&self, directory: &Path) -> Result<Vec<PathBuf>> {
        let center = self.db.file_center()?;
        let mut files = Vec::new();
        for e in center.list_selected_directory(directory)? {
            if !e.directory
                && e.path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("md"))
                && !center.parked(&e.path)?
            {
                files.push(e.path);
            }
        }
        Ok(files)
    }
    pub fn list(&self, relative: &str) -> Result<Vec<DirectoryRow>> {
        let center = self.db.file_center()?;
        let mut rows = vec![];
        for e in center.list(relative)? {
            if center.parked(&e.path)? {
                continue;
            }
            let modified = modified(e.modified);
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
                    modified: modified(m.modified().ok()),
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
        self.create_file_with_content(relative, name, io::empty())
    }
    pub fn create_file_with_content(
        &self,
        relative: &str,
        name: &str,
        data: impl Read,
    ) -> Result<OpenFile> {
        let center = self.db.file_center()?;
        let intent = center.prepare_new_relative(relative, name, None, data)?;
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
        let mut q=conn.prepare("WITH versions(file_id,sha256,seq) AS (
             SELECT file_id,sha256,seq FROM file_backup_versions
             UNION ALL SELECT l.file_id,l.sha256,9223372036854775807 FROM file_backups l
             WHERE NOT EXISTS(SELECT 1 FROM file_backup_versions v WHERE v.file_id=l.file_id AND v.sha256=l.sha256)
         ) SELECT f.file_id,f.path,a.byte_len,b.sha256,b.sha256=latest.sha256,
             datetime(t.captured_at,'unixepoch','localtime') FROM versions b JOIN files f USING(file_id)
           JOIN blobs a USING(sha256) JOIN file_backups latest ON latest.file_id=b.file_id
           LEFT JOIN file_backup_times t ON t.file_id=b.file_id AND t.sha256=b.sha256
           ORDER BY t.captured_at DESC,b.seq DESC,f.path")?;
        let mut rows = q.query([])?;
        let mut out = vec![];
        let center = self.db.file_center()?;
        while let Some(row) = rows.next()? {
            let id = FileId::from_bytes(row.get(0)?)?;
            let p: String = row.get(1)?;
            let digest = row.get(3)?;
            let time_label = match row.get::<_, Option<String>>(5)? {
                Some(stamp) => format!("备份于 {stamp}"),
                None => match center
                    .archived_object_modified(digest)
                    .ok()
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                {
                    Some(age) => {
                        let stamp: Option<String> = conn.query_row(
                            "SELECT datetime(?,'unixepoch','localtime')",
                            [age.as_secs()],
                            |r| r.get(0),
                        )?;
                        stamp.map_or_else(|| "时间未记录".into(), |s| format!("归档文件修改于 {s}"))
                    }
                    None => "时间未记录".into(),
                },
            };
            out.push(BackupRow {
                id,
                path: p.into(),
                bytes: row.get(2)?,
                digest,
                latest: row.get(4)?,
                time_label,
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
        ensure!(!pending, "请先保存修改或另存副本，再恢复原件");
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
            metadata.sha256 = state.base.context("无法确认原件版本，请重新打开文件")?;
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
        // Select the private page and journal its creation under one writer
        // reservation. Concurrent opens must never allocate an orphan page.
        let tx = rusqlite::Transaction::new_unchecked(
            self.db.connection(),
            TransactionBehavior::Immediate,
        )?;
        let owner: Option<Id> = tx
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
            let prior: Option<Id> = tx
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
                let head: i64 = tx.query_row(
                    "SELECT head_rev FROM workspaces WHERE ws_id=?",
                    [DISK_WS],
                    |r| r.get(0),
                )?;
                Database::commit_in(
                    &tx,
                    DISK_WS,
                    new_id(),
                    head,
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
            tx.execute(
                "INSERT INTO desktop_disk_drafts VALUES(?,?)",
                params![key, id],
            )?;
            DocumentId::from_bytes(id)?
        };
        let b = self.db.file_center()?.bind_document(file, doc)?;
        let mut metadata = file.clone();
        metadata.sha256 = b.base.context("无法确认原件版本，请重新打开文件")?;
        let wrote:bool=self.db.connection().query_row("SELECT EXISTS(SELECT 1 FROM write_receipts WHERE file_id=? AND sha256=? AND output_rev=?)",params![key,metadata.sha256,b.saved_revision],|r|r.get(0))?;
        tx.commit()?;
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
        verify_snapshot(&tx, b)?;
        if !b.dirty {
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
    /// Discard only this tab's private revision. Leave another window's
    /// newer draft intact, including a revision created after the prompt opened.
    pub fn discard_draft(&self, b: &DiskBinding) -> Result<()> {
        if !b.dirty {
            return Ok(());
        }
        self.db.connection().write_immediate(|tx| {
            let changed = tx.execute(
                "UPDATE bindings SET dirty=0,close_acknowledged=0,current_doc_rev=current_doc_rev+1,
                    saved_doc_rev=current_doc_rev+1 WHERE file_id=? AND doc_id=?
                    AND current_doc_rev=? AND dirty=1 AND base_sha256=?",
                params![b.file.id.to_bytes(), b.doc.to_bytes(), b.revision, b.file.sha256],
            )?;
            if changed == 1 {
                tx.execute(
                    "DELETE FROM desktop_draft_chunks WHERE file_id=?",
                    [b.file.id.to_bytes()],
                )?;
            }
            Ok(())
        })
    }
    pub fn store_draft(&mut self, b: &mut DiskBinding, mut data: impl Read) -> Result<()> {
        let key = b.file.id.to_bytes();
        let tx = self
            .db
            .connection_mut()
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        verify_snapshot(&tx, b)?;
        let current = b.revision;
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
            current.checked_add(1).context("无法继续保存，请另存副本")?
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
        let file = self.load_draft(b)?.context("找不到本次修改，请重新保存")?;
        let center = self.db.file_center()?;
        let intent =
            center.prepare_save(b.file.id, b.file.sha256, Some((b.doc, b.revision)), file)?;
        center.publish(intent)?;
        self.acknowledge_publication(b)
    }
    pub(super) fn acknowledge_publication(&self, b: &mut DiskBinding) -> Result<()> {
        let center = self.db.file_center()?;
        let state = center.binding(b.file.id, b.doc)?;
        let out = center.open_recent(b.file.id)?.metadata;
        ensure!(
            state.saved_revision == b.revision && state.base == Some(out.sha256),
            "另一个窗口已更改刚保存的原件"
        );
        b.file = out;
        // This tab's own frozen revision made it to disk. Another window
        // may already own a newer unpublished draft on the shared binding.
        b.dirty = false;
        b.written = true;
        self.db.connection().execute_immediate("DELETE FROM desktop_draft_chunks WHERE file_id=? AND EXISTS(SELECT 1 FROM bindings WHERE file_id=? AND doc_id=? AND current_doc_rev=? AND dirty=0)",
            params![b.file.id.to_bytes(),b.file.id.to_bytes(),b.doc.to_bytes(),b.revision])?;
        Ok(())
    }
}

fn verify_snapshot(tx: &rusqlite::Transaction<'_>, b: &DiskBinding) -> Result<()> {
    let matches: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM bindings WHERE file_id=? AND doc_id=?
            AND current_doc_rev=? AND base_sha256=? AND dirty=?)",
        params![
            b.file.id.to_bytes(),
            b.doc.to_bytes(),
            b.revision,
            b.file.sha256,
            b.dirty
        ],
        |row| row.get(0),
    )?;
    ensure!(matches, "另一个窗口已更改这份文档");
    Ok(())
}
