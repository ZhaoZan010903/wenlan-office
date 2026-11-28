use super::*;
use tempfile::NamedTempFile;

impl FileCenter<'_> {
    pub fn copy_original_as(
        &self,
        id: FileId,
        expected: Sha256Digest,
        target: &Path,
    ) -> Result<FileId> {
        ensure!(
            format(&self.bound_path(id)?)? == format(target)?,
            "copy extension differs"
        );
        let source = self.checked_original(id, expected)?;
        self.publish(self.prepare_new(target, None, source)?)
    }
    pub fn attach_workbook_base(
        &self,
        id: FileId,
        doc: DocumentId,
        doc_rev: u64,
        sha: Sha256Digest,
    ) -> Result<()> {
        self.conn.write_immediate(|db| {
            db.execute("INSERT INTO binding_bases VALUES(?,?,?,?) ON CONFLICT(file_id,doc_id,doc_rev) DO NOTHING",
                params![id.to_bytes(), doc.to_bytes(), doc_rev, sha])?;
            let pinned: Sha256Digest = db.query_row(
                "SELECT base_sha256 FROM binding_bases WHERE file_id=? AND doc_id=? AND doc_rev=?",
                params![id.to_bytes(), doc.to_bytes(), doc_rev],
                |row| row.get(0),
            )?;
            ensure!(pinned == sha, "document revision already pinned to a different workbook");
            Ok(())
        })
    }
    pub fn workbook_base_at(&self, id: FileId, doc: DocumentId, doc_rev: u64) -> Result<File> {
        let sha = self.conn.query_row(
            "SELECT base_sha256 FROM binding_bases WHERE file_id=? AND doc_id=? AND doc_rev=?",
            params![id.to_bytes(), doc.to_bytes(), doc_rev],
            |r| r.get(0),
        )?;
        self.workbook_base(id, sha)
    }
    /// Conversion is always made from the SHA-verified, deny-write source.
    pub fn open_converted(
        &self,
        id: FileId,
        sha: Sha256Digest,
        engine: &crate::conversion::Converter,
    ) -> Result<NamedTempFile> {
        let source = self.bound_path(id)?;
        let from = format(&source)?;
        let modern = from
            .conversion_target()
            .context("file is already a native format")?;
        let verified = self.checked_original(id, sha)?;
        let mut output = engine.convert_reader(
            verified,
            from,
            modern,
            &std::sync::atomic::AtomicBool::new(false),
        )?;
        if modern == FileFormat::Xlsx {
            let (converted_sha, _) = revision(output.as_file_mut())?;
            self.pin_imported_base(id, converted_sha, output.as_file_mut())?;
            output.as_file_mut().rewind()?;
        }
        Ok(output)
    }
    pub fn prepare_converted_save(
        &self,
        id: FileId,
        sha: Sha256Digest,
        document: Option<(DocumentId, u64)>,
        modern_path: &Path,
        engine: &crate::conversion::Converter,
    ) -> Result<Intent> {
        let legacy = format(&self.bound_path(id)?)?;
        let modern = legacy.conversion_target().context("not a legacy format")?;
        let mut converted = engine.convert(modern_path, modern, legacy)?;
        converted.as_file_mut().rewind()?;
        self.prepare_save(id, sha, document, converted.as_file_mut())
    }
    /// Save a patched Office/PDF copy. The bound workbook's pinned original
    /// can authorize an independent copy after an external program edits disk.
    pub fn save_edited_copy(
        &self,
        id: FileId,
        base_sha: Sha256Digest,
        target: &Path,
        input: impl Read,
    ) -> Result<FileId> {
        let kind = format(&self.bound_path(id)?)?;
        ensure!(kind == format(target)?, "copy extension differs");
        match kind {
            FileFormat::Xlsx | FileFormat::Xlsm => {
                self.checked_original(id, base_sha)
                    .or_else(|_| self.workbook_base(id, base_sha))?;
            }
            FileFormat::Pdf | FileFormat::Pptx | FileFormat::Docx => {
                self.checked_original(id, base_sha)?;
            }
            _ => bail!("expected an Office package or PDF"),
        }
        let mut data = io::BufReader::new(input);
        let required: &[u8] = if kind == FileFormat::Pdf {
            b"%PDF-"
        } else {
            b"PK\x03\x04"
        };
        // Read exactly the header even when a streaming producer yields one byte at a time.
        let mut header = vec![0; required.len()];
        data.read_exact(&mut header)?;
        ensure!(header == required, "invalid edited copy header");
        let intent = self.prepare_new(target, None, io::Cursor::new(header).chain(data))?;
        self.publish(intent)
    }
    pub fn prune_workbook_bases(
        &self,
        keep: &std::collections::HashSet<(FileId, Sha256Digest)>,
    ) -> Result<usize> {
        let tx = self.write_transaction()?;
        let rows = {
            let mut q = tx.prepare("SELECT b.file_id,b.base_sha256 FROM package_bases b WHERE NOT EXISTS
                (SELECT 1 FROM binding_bases v WHERE v.file_id=b.file_id AND v.base_sha256=b.base_sha256)")?;
            q.query_map([], |r| {
                Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Sha256Digest>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut retired = 0;
        for (id, sha) in rows {
            if !keep.contains(&(blob_id(id.clone())?, sha)) {
                tx.execute(
                    "DELETE FROM package_bases WHERE file_id=? AND base_sha256=?",
                    params![id, sha],
                )?;
                tx.execute(
                    "DELETE FROM blob_refs WHERE owner_id=? AND role='workbook-base' AND sha256=?",
                    params![id, sha],
                )?;
                retired += 1;
            }
        }
        // Shared blobs also serve backups, in-flight readers and checkpoint retention.
        tx.commit()?;
        Ok(retired)
    }
    pub fn put_blob(
        &self,
        owner: wenlan_model::id::AssetId,
        role: &str,
        source: impl Read,
    ) -> Result<Sha256Digest> {
        ensure!(!role.is_empty(), "blob reference needs a role");
        let sha = self.archive_blob(source, None)?;
        self.conn.execute_immediate(
            "INSERT OR IGNORE INTO blob_refs VALUES(?,?,?)",
            params![owner.to_bytes(), role, sha],
        )?;
        Ok(sha)
    }
    pub fn read_blob(
        &self,
        owner: wenlan_model::id::AssetId,
        role: &str,
        sha: Sha256Digest,
    ) -> Result<File> {
        ensure!(
            self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM blob_refs WHERE owner_id=? AND role=? AND sha256=?)",
                params![owner.to_bytes(), role, sha],
                |r| r.get::<_, bool>(0)
            )?,
            "unknown asset reference"
        );
        self.verified_blob(sha)
    }
    fn blob_path(&self, sha: Sha256Digest) -> Result<PathBuf> {
        Ok(self
            .private_dir("blobs")?
            .join(format!("{}.blob", hex::encode(sha))))
    }
    /// Older databases record no per-version creation time. Only the archived
    /// object's own modification time is available, including for shared blobs.
    pub fn archived_object_modified(&self, sha: Sha256Digest) -> Result<std::time::SystemTime> {
        let path = self.blob_path(sha)?;
        let metadata = fs::symlink_metadata(&path)?;
        ensure!(
            metadata.is_file() && paths::allowed_entry(&path, &metadata)?,
            "归档对象不可用"
        );
        Ok(metadata.modified()?)
    }
    fn archive_blob(
        &self,
        source: impl Read,
        expected: Option<Sha256Digest>,
    ) -> Result<Sha256Digest> {
        let dir = self.private_dir("blobs")?;
        let _pin = DirectoryGuard::acquire(&dir)?;
        let mut staged = NamedTempFile::new_in(&dir)?;
        let (sha, length) = stream_hash(source, staged.as_file_mut())?;
        ensure!(
            expected.is_none_or(|want| want == sha),
            "archive source failed SHA-256 verification"
        );
        staged.as_file().sync_all()?;
        let path = self.blob_path(sha)?;
        match staged.persist_noclobber(&path) {
            Ok(_) => (),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                self.verified_blob(sha)?;
            }
            Err(e) => return Err(e.into()),
        }
        self.conn.execute_immediate(
            "INSERT OR IGNORE INTO blobs(sha256,byte_len) VALUES(?,?)",
            params![sha, length],
        )?;
        Ok(sha)
    }
    pub(super) fn verified_blob(&self, sha: Sha256Digest) -> Result<File> {
        let mut file = read_file(&self.blob_path(sha)?, false)?;
        ensure!(
            revision(&mut file)?.0 == sha,
            "stored immutable object failed SHA-256 verification"
        );
        Ok(file)
    }
    pub fn pin_imported_base(&self, id: FileId, sha: Sha256Digest, src: impl Read) -> Result<()> {
        ensure!(
            matches!(
                format(&self.bound_path(id)?)?,
                FileFormat::Xls | FileFormat::Ods | FileFormat::Xlsx | FileFormat::Xlsm
            ),
            "not a workbook binding"
        );
        self.archive_blob(src, Some(sha))?;
        self.conn.write_immediate(|db| {
            db.execute(
                "INSERT OR IGNORE INTO package_bases VALUES(?,?)",
                params![id.to_bytes(), sha],
            )?;
            db.execute(
                "INSERT OR IGNORE INTO blob_refs VALUES(?,'workbook-base',?)",
                params![id.to_bytes(), sha],
            )?;
            Ok(())
        })
    }
    pub fn pin_workbook_base(&self, id: FileId, sha: Sha256Digest) -> Result<()> {
        ensure!(
            matches!(
                format(&self.bound_path(id)?)?,
                FileFormat::Xlsx | FileFormat::Xlsm
            ),
            "pin the converted XLSX for a legacy workbook"
        );
        self.pin_imported_base(id, sha, self.checked_original(id, sha)?)
    }
    pub fn workbook_base(&self, id: FileId, sha: Sha256Digest) -> Result<File> {
        ensure!(
            self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM package_bases WHERE file_id=? AND base_sha256=?)",
                params![id.to_bytes(), sha],
                |r| r.get::<_, bool>(0)
            )?,
            "unknown workbook base"
        );
        self.verified_blob(sha)
    }
    pub fn import_backup(&self, id: FileId, src: impl Read) -> Result<()> {
        self.bound_path(id)?;
        let sha = self.archive_blob(src, None)?;
        self.record_backup(id, sha)
    }
    pub(super) fn preserve_original(
        &self,
        id: FileId,
        sha: Sha256Digest,
        src: impl Read,
    ) -> Result<()> {
        self.archive_blob(src, Some(sha))?;
        self.record_backup(id, sha)
    }
    fn record_backup(&self, id: FileId, sha: Sha256Digest) -> Result<()> {
        let dir = self.private_dir("file-backups")?;
        let _pin = DirectoryGuard::acquire(&dir)?;
        let path = dir.join(format!("{}.bak", uuid(id)));
        let mut temp = NamedTempFile::new_in(&dir)?;
        io::copy(&mut self.verified_blob(sha)?, temp.as_file_mut())?;
        temp.as_file().sync_all()?;
        if path.try_exists()? {
            read_file(&path, true)?;
        }
        temp.persist(&path)?;
        self.conn.write_immediate(|db| {
            db.execute_batch(include_str!("history.sql"))?;
            db.execute("INSERT INTO file_backups VALUES(?,?) ON CONFLICT(file_id) DO UPDATE SET sha256=excluded.sha256", params![id.to_bytes(),sha])?;
            db.execute("INSERT INTO file_backup_times(file_id,sha256,captured_at) VALUES(?,?,unixepoch())
                ON CONFLICT(file_id,sha256) DO UPDATE SET captured_at=excluded.captured_at", params![id.to_bytes(),sha])?;
            db.execute("DELETE FROM file_backup_times WHERE file_id=? AND sha256<>? AND NOT EXISTS(
                SELECT 1 FROM file_backup_versions h WHERE h.file_id=file_backup_times.file_id AND h.sha256=file_backup_times.sha256)", params![id.to_bytes(),sha])?;
            Ok(())
        })
    }
    pub fn enable_backup_history(&self) -> Result<()> {
        let tx = self.write_transaction()?;
        let migrated: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM file_settings WHERE key='history_prefs_v1')",
            [],
            |row| row.get(0),
        )?;
        if !migrated {
            tx.execute_batch("DROP TRIGGER IF EXISTS capture_original_insert; DROP TRIGGER IF EXISTS capture_original_update;")?;
            tx.execute(
                "INSERT INTO file_settings(key,value) VALUES('history_prefs_v1','1')",
                [],
            )?;
        }
        tx.execute_batch(include_str!("history.sql"))?;
        tx.execute("INSERT OR IGNORE INTO file_backup_versions(file_id,sha256) SELECT file_id,sha256 FROM file_backups WHERE COALESCE((SELECT value FROM file_settings WHERE key='keep_backup_history'),'1')='1'",[])?;
        tx.commit()?;
        Ok(())
    }
    pub fn backup_version(&self, id: FileId, sha: Sha256Digest) -> Result<File> {
        let current: Option<Sha256Digest> = self
            .conn
            .query_row(
                "SELECT sha256 FROM file_backups WHERE file_id=?",
                [id.to_bytes()],
                |r| r.get(0),
            )
            .optional()?;
        if current != Some(sha) {
            ensure!(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM file_backup_versions WHERE file_id=? AND sha256=?)",params![id.to_bytes(),sha],|r|r.get::<_,bool>(0))?,"unknown backup version");
        }
        self.verified_blob(sha)
    }
    pub fn export_backup_version(
        &self,
        id: FileId,
        sha: Sha256Digest,
        target: &Path,
    ) -> Result<()> {
        self.check_backup_extension(id, target)?;
        self.export_exclusive(target, self.backup_version(id, sha)?)
    }
    pub fn backup_reader(&self, id: FileId) -> Result<File> {
        let sha: Sha256Digest = self.conn.query_row(
            "SELECT sha256 FROM file_backups WHERE file_id=?",
            [id.to_bytes()],
            |r| r.get(0),
        )?;
        self.verified_blob(sha)
    }
    pub fn export_backup(&self, id: FileId, target: &Path) -> Result<()> {
        self.check_backup_extension(id, target)?;
        self.export_exclusive(target, self.backup_reader(id)?)
    }
    fn check_backup_extension(&self, id: FileId, target: &Path) -> Result<()> {
        // Export reads the archived blob. The original may be in the recycle
        // bin or off-line; extension validation requires only its registered name.
        let name: String = self.conn.query_row(
            "SELECT path FROM files WHERE file_id=?",
            [id.to_bytes()],
            |row| row.get(0),
        )?;
        ensure!(
            format(Path::new(&name))? == format(target)?,
            "backup extension differs"
        );
        Ok(())
    }
    fn export_exclusive(&self, target: &Path, src: impl Read) -> Result<()> {
        let target = normalized(target)?;
        protect(&self.protected_home, &target)?;
        ensure!(
            !self.parked(&target)?,
            "restore recycled item before exporting into it"
        );
        let parent = target.parent().context("no target parent")?;
        let _pin = DirectoryGuard::acquire(parent)?;
        let mut output = NamedTempFile::new_in(parent)?;
        stream_hash(src, output.as_file_mut())?;
        output.as_file().sync_all()?;
        output.persist_noclobber(target)?;
        Ok(())
    }
}
