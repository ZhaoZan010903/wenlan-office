use super::*;
use std::fs::OpenOptions;

/// Selection made in a save dialog. Only an explicit overwrite decision can
/// authorize replacing a particular disk object and byte revision.
#[derive(Clone, Debug)]
pub struct SaveTarget {
    path: PathBuf,
    prior: Option<(Vec<u8>, Sha256Digest)>,
}
impl SaveTarget {
    pub fn new_file(path: PathBuf) -> Self {
        Self { path, prior: None }
    }
    pub fn existing(path: &Path) -> Result<Self> {
        let mut file = read_file(path, true)?;
        let prior = Some((identity(&file)?, revision(&mut file)?.0));
        Ok(Self {
            path: path.to_owned(),
            prior,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn replaces_existing(&self) -> bool {
        self.prior.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intent(pub Uuid);
#[derive(Debug)]
pub struct OriginalChanged;
impl std::fmt::Display for OriginalChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("磁盘原件已更改或被替换")
    }
}
impl std::error::Error for OriginalChanged {}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntentState {
    Retryable,
    Published,
    Conflict,
}
struct Work {
    handle: Intent,
    file: FileId,
    path: PathBuf,
    old: Option<Sha256Digest>,
    identity: Option<Vec<u8>>,
    new: Sha256Digest,
    doc: Option<DocumentId>,
    rev: u64,
    stage_identity: Vec<u8>,
    phase: String,
}
impl Work {
    fn artifact(&self, ext: &str) -> PathBuf {
        self.path
            .with_file_name(format!(".wenlan-{}.{}", self.handle.0, ext))
    }
}
impl FileCenter<'_> {
    fn lock_file(&self, id: FileId) -> Result<File> {
        let dir = self.private_dir("file-locks")?;
        let _pin = DirectoryGuard::acquire(&dir)?;
        let path = dir.join(format!("{}.lock", uuid(id)));
        let file = paths::lock_handle(&path)?;
        file.lock()?;
        Ok(file)
    }
    pub fn prepare_save(
        &self,
        id: FileId,
        expected: Sha256Digest,
        document: Option<(DocumentId, u64)>,
        data: impl Read,
    ) -> Result<Intent> {
        let path = self.bound_path(id)?;
        protect(&self.protected_home, &path)?;
        let observed: Option<Vec<u8>> = self.conn.query_row(
            "SELECT observed_identity FROM files WHERE file_id=?",
            [id.to_bytes()],
            |r| r.get(0),
        )?;
        let mut original = paths::stable_read(&path, true)?;
        let ident = identity(&original)?;
        if observed.as_ref().is_some_and(|v| v != &ident) || revision(&mut original)?.0 != expected
        {
            return Err(OriginalChanged.into());
        }
        if let Some((doc, rev)) = document {
            let state = self.binding(id, doc)?;
            ensure!(
                state.base == Some(expected)
                    && rev >= state.saved_revision
                    && rev <= state.current_revision,
                "save revision is outside this binding"
            );
        }
        self.stage(&path, id, Some((expected, ident)), document, data)
    }
    /// A new path is always published exclusively. The source binding remains valid.
    pub fn prepare_new(
        &self,
        path: &Path,
        document: Option<(DocumentId, u64)>,
        data: impl Read,
    ) -> Result<Intent> {
        let path = normalized(path)?;
        ensure!(
            !self.parked(&path)?,
            "restore recycled item before creating files in it"
        );
        protect(&self.protected_home, &path)?;
        format(&path)?;
        if path.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("文件已存在：{}", path.display()),
            )
            .into());
        }
        let registered = self
            .conn
            .query_row(
                "SELECT file_id FROM files WHERE path_key=? AND trashed=0",
                [key(&path)?],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()?
            .map(blob_id)
            .transpose()?;
        self.stage(
            &path,
            registered.unwrap_or(fresh_id()?),
            None,
            document,
            data,
        )
    }
    pub fn prepare_selected_target(&self, target: &SaveTarget, data: impl Read) -> Result<Intent> {
        self.prepare_selected(target, None, data)
    }
    pub fn prepare_selected_binding(
        &self,
        target: &SaveTarget,
        id: FileId,
        doc: DocumentId,
        revision: u64,
        data: impl Read,
    ) -> Result<Intent> {
        self.prepare_selected(target, Some((id, doc, revision)), data)
    }
    fn prepare_selected(
        &self,
        target: &SaveTarget,
        binding: Option<(FileId, DocumentId, u64)>,
        data: impl Read,
    ) -> Result<Intent> {
        let Some((prior_id, prior_sha)) = &target.prior else {
            ensure!(binding.is_none(), "原件已移走，请重新选择保存位置");
            return self.prepare_new(target.path(), None, data);
        };
        let current = self.open_matching(target.path(), Some((prior_id, *prior_sha)))?;
        let id = current.metadata.id;
        let document = if let Some((bound_id, doc, revision)) = binding {
            ensure!(bound_id == id, "所选位置与当前标签的原件不一致");
            let state = self.binding(id, doc)?;
            ensure!(
                state.saved_revision <= revision && revision <= state.current_revision,
                "这份草稿已在另一窗口中更新"
            );
            Some((doc, revision))
        } else {
            let dirty: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM bindings WHERE file_id=? AND dirty=1)",
                [id.to_bytes()],
                |r| r.get(0),
            )?;
            ensure!(
                !dirty,
                "目标文件有未保存的草稿，请先保存草稿，或选择另一个文件名"
            );
            None
        };
        self.stage(
            &current.metadata.path,
            id,
            Some((*prior_sha, prior_id.clone())),
            document,
            data,
        )
    }
    pub fn prepare_new_relative(
        &self,
        directory: &str,
        name: &str,
        document: Option<(DocumentId, u64)>,
        data: impl Read,
    ) -> Result<Intent> {
        self.prepare_new(
            &self.relative(directory)?.join(valid_name(name)?),
            document,
            data,
        )
    }
    fn stage(
        &self,
        path: &Path,
        id: FileId,
        old: Option<(Sha256Digest, Vec<u8>)>,
        doc: Option<(DocumentId, u64)>,
        data: impl Read,
    ) -> Result<Intent> {
        let parent = path.parent().context("missing parent")?;
        let _guard = DirectoryGuard::acquire(parent)?;
        let handle = Intent(Uuid::now_v7());
        let stage = parent.join(format!(".wenlan-{}.part", handle.0));
        let temp = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&stage)?;
        let temp_path = tempfile::TempPath::try_from_path(&stage)?;
        let mut output = temp;
        let (sha, _) = stream_hash(data, &mut output)?;
        output.sync_all()?;
        let ident = identity(&output)?;
        drop(output);
        let (before_sha, before_id) = old
            .map(|(sha, id)| (Some(sha), Some(id)))
            .unwrap_or_default();
        // Ordering this short registration against directory mutation prevents a
        // staged save from being bound to a pathname that has just moved.
        let _location = self.location_lock()?;
        self.recover_locations_locked()?;
        if before_sha.is_some() {
            ensure!(
                key(&self.bound_path(id)?)? == key(path)?,
                "file moved during staging"
            );
        }
        let inserted = self.conn.execute_immediate(
            "INSERT INTO write_intents VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'prepared')
             ON CONFLICT(path_key) DO NOTHING",
            params![
                handle.0.to_string(),
                id.to_bytes(),
                text(path)?,
                key(path)?,
                before_sha,
                before_id,
                sha,
                doc.map(|x| x.0.to_bytes()),
                doc.map_or(0, |x| x.1),
                ident
            ],
        )?;
        if inserted == 0 {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "同名文件已有待完成的保存操作",
            )
            .into());
        }
        temp_path.keep()?;
        Ok(handle)
    }
    fn load_intent(&self, handle: Intent) -> Result<Work> {
        let (id,path,old,identity,new,doc,rev,stage_identity,phase)=self.conn.query_row(
            "SELECT file_id,path,before_sha,before_identity,after_sha,doc_id,output_rev,stage_identity,phase FROM write_intents WHERE intent_id=?",
            [handle.0.to_string()],|r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,String>(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get::<_,Option<[u8;16]>>(5)?,r.get(6)?,r.get(7)?,r.get(8)?)))?;
        Ok(Work {
            handle,
            file: blob_id(id)?,
            path: PathBuf::from(path),
            old,
            identity,
            new,
            doc: doc.map(DocumentId::from_bytes).transpose()?,
            rev,
            stage_identity,
            phase,
        })
    }
    fn observed(path: &Path) -> Result<Option<(File, Sha256Digest, Vec<u8>)>> {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            other => {
                other?;
            }
        }
        let mut file = paths::stable_read(path, true)?;
        let ident = identity(&file)?;
        let (sha, _) = revision(&mut file)?;
        Ok(Some((file, sha, ident)))
    }
    fn status(
        &self,
        w: &Work,
        observed: &Option<(File, Sha256Digest, Vec<u8>)>,
    ) -> Result<IntentState> {
        if w.phase == "conflict" {
            return Ok(IntentState::Conflict);
        }
        // ReplaceFileW retains the displaced object. If a third-party renamer won
        // the last race, keep both objects and never acknowledge the draft.
        if let Some((_, sha, id)) = Self::observed(&w.artifact("displaced"))? {
            if Some(sha) != w.old || Some(&id) != w.identity.as_ref() {
                return Ok(IntentState::Conflict);
            }
        }
        match observed {
            Some((_, sha, id))
                if *sha == w.new
                    && (id == &w.stage_identity
                        || (w.old == Some(w.new) && Some(id) == w.identity.as_ref())) =>
            {
                Ok(IntentState::Published)
            }
            Some((_, sha, id)) if Some(*sha) == w.old && Some(id) == w.identity.as_ref() => {
                Ok(IntentState::Retryable)
            }
            None if w.old.is_none() => Ok(IntentState::Retryable),
            _ => Ok(IntentState::Conflict),
        }
    }

    /// Win32 has no conditional rename by expected file ID. ReplaceFileW
    /// returns the actual object displaced during its atomic operation. If a
    /// renamer slipped in after the last check, restore those bytes while
    /// retaining the candidate (or another racer's object) under the stage name.
    fn restore_unexpected_displacement(&self, w: &Work) -> Result<()> {
        let displaced = w.artifact("displaced");
        let part = w.artifact("part");
        let Some((old_file, sha, id)) = Self::observed(&displaced)? else {
            return Ok(());
        };
        if Some(sha) == w.old && Some(&id) == w.identity.as_ref() {
            return Ok(());
        }
        let Some((_current, now, current_id)) = Self::observed(&w.path)? else {
            return Ok(());
        };
        if now == w.new && current_id == w.stage_identity && !part.try_exists()? {
            // The replacement argument must be opened by the OS for writing.
            drop(old_file);
            paths::replace_existing(&displaced, &w.path, &part)?;
        }
        Ok(())
    }
    pub fn pending(&self) -> Result<Vec<(Intent, IntentState)>> {
        let mut out = Vec::new();
        let mut q = self
            .conn
            .prepare("SELECT intent_id FROM write_intents ORDER BY intent_id")?;
        for key in q.query_map([], |r| r.get::<_, String>(0))? {
            let handle = Intent(Uuid::parse_str(&key?)?);
            let w = self.load_intent(handle)?;
            let state = protect(&self.protected_home, &w.path)
                .and_then(|_| Self::observed(&w.path))
                .and_then(|o| self.status(&w, &o))
                .unwrap_or(IntentState::Conflict);
            out.push((handle, state));
        }
        Ok(out)
    }
    pub fn publish(&self, handle: Intent) -> Result<FileId> {
        let receipt = || -> Result<Option<FileId>> {
            self.conn
                .query_row(
                    "SELECT file_id FROM write_receipts WHERE intent_id=?",
                    [handle.0.to_string()],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .optional()?
                .map(blob_id)
                .transpose()
        };
        if let Some(id) = receipt()? {
            return Ok(id);
        }
        let w = self.load_intent(handle)?;
        let _lock = self.lock_file(w.file)?;
        if let Some(id) = receipt()? {
            return Ok(id);
        }
        self.publish_locked(&self.load_intent(handle)?)
    }
    fn publish_locked(&self, w: &Work) -> Result<FileId> {
        protect(&self.protected_home, &w.path)?;
        let _guard = DirectoryGuard::acquire(w.path.parent().context("no destination parent")?)?;
        let mut observed = Self::observed(&w.path)?;
        match self.status(w, &observed)? {
            IntentState::Conflict => return self.conflict(w),
            IntentState::Published => {
                return self.finish(
                    w,
                    observed
                        .as_ref()
                        .context("missing published object")?
                        .2
                        .clone(),
                );
            }
            IntentState::Retryable => (),
        }
        let stage = w.artifact("part");
        let (stage_file, sha, stage_id) =
            Self::observed(&stage)?.context("save staging file missing")?;
        ensure!(
            sha == w.new && stage_id == w.stage_identity,
            "staging object changed"
        );
        drop(stage_file);
        if let Some((original, old, ident)) = &mut observed {
            let format = format(&w.path)?;
            if matches!(format, FileFormat::Doc | FileFormat::Xls | FileFormat::Ppt) {
                ensure!(
                    !crate::conversion::has_vba(&w.path, format)?,
                    "legacy VBA original requires Save As"
                );
            }
            self.preserve_original(w.file, *old, &mut *original)?;
            self.conn.execute_immediate(
                "UPDATE write_intents SET phase='backed' WHERE intent_id=?",
                [w.handle.0.to_string()],
            )?;
            let (_, current_sha, current_id) =
                Self::observed(&w.path)?.context("disk original disappeared")?;
            if current_sha != *old || current_id != *ident {
                return self.conflict(w);
            }
            let displaced = w.artifact("displaced");
            ensure!(
                !displaced.try_exists()?,
                "displaced recovery object already exists"
            );
            paths::replace_existing(&stage, &w.path, &displaced)?;
        } else {
            paths::move_exclusive(&stage, &w.path)?;
        }
        let result = Self::observed(&w.path)?;
        if self.status(w, &result)? != IntentState::Published {
            return self.conflict(w);
        }
        self.finish(w, result.context("published target missing")?.2)
    }
    fn conflict<T>(&self, w: &Work) -> Result<T> {
        self.restore_unexpected_displacement(w)?;
        self.conn.execute_immediate(
            "UPDATE write_intents SET phase='conflict' WHERE intent_id=?",
            [w.handle.0.to_string()],
        )?;
        Err(anyhow::Error::new(OriginalChanged)).with_context(|| {
            format!(
                "disk save conflict; retained staging/recovery data for {}",
                w.path.display()
            )
        })
    }
    fn finish(&self, w: &Work, identity: Vec<u8>) -> Result<FileId> {
        let tx = self.write_transaction()?;
        tx.execute("INSERT INTO files(file_id,path,path_key,observed_sha,observed_identity,recent) VALUES(?1,?2,?3,?4,?5,(SELECT COALESCE(MAX(recent),0)+1 FROM files))
            ON CONFLICT(file_id) DO UPDATE SET observed_sha=excluded.observed_sha,observed_identity=excluded.observed_identity,recent=excluded.recent",
            params![w.file.to_bytes(),text(&w.path)?,key(&w.path)?,w.new,identity])?;
        if let Some(doc) = w.doc {
            let doc_rev: u64 = tx.query_row(
                "SELECT doc_rev FROM documents WHERE doc_id=?",
                [doc.to_bytes()],
                |r| r.get(0),
            )?;
            tx.execute("INSERT INTO bindings(file_id,doc_id,base_sha256,saved_doc_rev,current_doc_rev,dirty,close_acknowledged,extension) VALUES(?1,?2,?3,?4,MAX(?4,?6),?6>?4,0,?5) ON CONFLICT(file_id,doc_id) DO UPDATE SET
                base_sha256=excluded.base_sha256,saved_doc_rev=excluded.saved_doc_rev,
                current_doc_rev=MAX(bindings.current_doc_rev,excluded.current_doc_rev),dirty=MAX(bindings.current_doc_rev,excluded.current_doc_rev)>excluded.saved_doc_rev,close_acknowledged=0",
                params![w.file.to_bytes(),doc.to_bytes(),w.new,w.rev,format(&w.path)?.extension(),doc_rev])?;
        }
        tx.execute(
            "INSERT INTO write_receipts VALUES(?,?,?,?)",
            params![w.handle.0.to_string(), w.file.to_bytes(), w.new, w.rev],
        )?;
        tx.execute(
            "DELETE FROM write_intents WHERE intent_id=?",
            [w.handle.0.to_string()],
        )?;
        tx.execute(
            "INSERT INTO file_cleanup VALUES(?,?,'part',?,?)",
            params![
                w.handle.0.to_string(),
                text(&w.path)?,
                w.new,
                w.stage_identity
            ],
        )?;
        if let (Some(sha), Some(id)) = (w.old, w.identity.as_ref()) {
            tx.execute(
                "INSERT INTO file_cleanup VALUES(?,?,'displaced',?,?)",
                params![w.handle.0.to_string(), text(&w.path)?, sha, id],
            )?;
        }
        tx.commit()?;
        self.clean_published(Some(w.handle))?;
        Ok(w.file)
    }
    fn clean_published(&self, only: Option<Intent>) -> Result<()> {
        let mut q=self.conn.prepare("SELECT intent_id,target,suffix,expected_sha,expected_identity FROM file_cleanup WHERE ?1 IS NULL OR intent_id=?1")?;
        let rows = q
            .query_map([only.map(|i| i.0.to_string())], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Sha256Digest>(3)?,
                    r.get::<_, Vec<u8>>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (key, target, suffix, sha, id) in rows {
            let handle = Uuid::parse_str(&key)?;
            ensure!(
                matches!(suffix.as_str(), "part" | "displaced"),
                "invalid cleanup suffix"
            );
            let p = Path::new(&target).with_file_name(format!(".wenlan-{handle}.{suffix}"));
            let Ok(_pin) = DirectoryGuard::acquire(p.parent().context("invalid cleanup target")?)
            else {
                continue;
            };
            if protect(&self.protected_home, &p).is_err() {
                continue;
            }
            if p.try_exists()? && paths::remove_artifact(&p, sha, &id).is_err() {
                continue;
            }
            self.conn.execute_immediate(
                "DELETE FROM file_cleanup WHERE intent_id=? AND suffix=?",
                params![key, suffix],
            )?;
        }
        Ok(())
    }
    pub fn recover(&self) -> Result<Vec<(Intent, IntentState)>> {
        self.recover_locations()?;
        self.clean_published(None)?;
        let states = self.pending()?;
        for (handle, state) in &states {
            if *state == IntentState::Published {
                self.publish(*handle)?;
            } else if *state == IntentState::Conflict {
                let w = self.load_intent(*handle)?;
                if protect(&self.protected_home, &w.path).is_ok()
                    && w.artifact("displaced").try_exists()?
                {
                    let _lock = self.lock_file(w.file)?;
                    let _pin =
                        DirectoryGuard::acquire(w.path.parent().context("no target directory")?)?;
                    self.restore_unexpected_displacement(&w)?;
                }
            }
        }
        Ok(states)
    }
    /// Preserve edits from a conflicted intent by publishing its verified output at a fresh path.
    pub fn save_intent_as(&self, handle: Intent, target: &Path) -> Result<FileId> {
        let w = self.load_intent(handle)?;
        ensure!(format(&w.path)? == format(target)?, "copy format mismatch");
        let reader = if let Some((reader, sha, id)) = Self::observed(&w.artifact("part"))? {
            ensure!(
                sha == w.new && id == w.stage_identity,
                "staging output changed"
            );
            reader
        } else {
            let restored = self
                .profile
                .join("pending")
                .join(format!("{}.part", handle.0));
            let mut reader = read_file(&restored, false)
                .context("neither live nor checkpointed staging output is available")?;
            ensure!(
                revision(&mut reader)?.0 == w.new,
                "restored staging output changed"
            );
            reader
        };
        self.publish(self.prepare_new(target, w.doc.map(|doc| (doc, w.rev)), reader)?)
    }
    pub fn discard_pending(&self, handle: Intent) -> Result<()> {
        let w = self.load_intent(handle)?;
        let _lock = self.lock_file(w.file)?;
        let _guard =
            DirectoryGuard::acquire(w.path.parent().context("pending save has no directory")?)?;
        if self.status(&w, &Self::observed(&w.path)?)? == IntentState::Published {
            self.publish_locked(&w)?;
            return Ok(());
        }
        ensure!(
            !w.artifact("displaced").try_exists()?,
            "recover the displaced file before discarding this save"
        );
        if let Some((_, sha, id)) = Self::observed(&w.artifact("part"))? {
            ensure!(
                sha == w.new && id == w.stage_identity,
                "staging path now belongs to another file"
            );
            ensure!(
                paths::remove_artifact(&w.artifact("part"), sha, &id)?,
                "staging output changed during discard"
            );
        }
        self.conn.execute_immediate(
            "DELETE FROM write_intents WHERE intent_id=?",
            [handle.0.to_string()],
        )?;
        Ok(())
    }
}
