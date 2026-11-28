//! Local file bindings and the boundary between database revisions and disk bytes.
mod packages;
mod paths;
mod publish;
mod recycle;
mod snapshots;
#[cfg(test)]
mod tests;
use crate::database::ImmediateWrite;
use anyhow::{Context, Result, bail, ensure};
pub use paths::valid_name;
pub(crate) use paths::{DirectoryGuard, move_exclusive, read_file, within};
use paths::{child, identity, key, normalized, protect, text};
pub use publish::{Intent, IntentState, OriginalChanged, SaveTarget};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
pub use snapshots::{snapshot_assets, verify_snapshot_assets};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;
use wenlan_model::{
    files::FileFormat,
    id::{DocumentId, FileId},
};

pub type Sha256Digest = [u8; 32];
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskFile {
    pub id: FileId,
    pub path: PathBuf,
    pub format: FileFormat,
    pub sha256: Sha256Digest,
    pub bytes: u64,
}
pub struct OpenFile {
    pub metadata: DiskFile,
    pub reader: File,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub saved_revision: u64,
    pub current_revision: u64,
    pub base: Option<Sha256Digest>,
    pub dirty: bool,
    pub close_acknowledged: bool,
}
#[derive(Debug)]
pub struct DirectoryEntry {
    pub path: PathBuf,
    pub directory: bool,
    pub bytes: u64,
    pub modified: Option<std::time::SystemTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSaveState {
    Bound,
    Draft,
    Written,
}

pub struct FileCenter<'a> {
    // Keep artifacts in the active generation; deny external access to every
    // generation, journal and backup under the owning profile.
    profile: PathBuf,
    protected_home: PathBuf,
    conn: &'a Connection,
}
fn format(path: &Path) -> Result<FileFormat> {
    FileFormat::from_extension(path.extension().and_then(|s| s.to_str()).unwrap_or(""))
        .context("unsupported local file format")
}
fn blob_id(id: Vec<u8>) -> Result<FileId> {
    Ok(FileId::from_bytes(
        id.try_into()
            .map_err(|_| anyhow::anyhow!("invalid file id length"))?,
    )?)
}
fn uuid(id: FileId) -> Uuid {
    Uuid::from_u128(id.get())
}
fn fresh_id() -> Result<FileId> {
    Ok(FileId::from_u128(Uuid::now_v7().as_u128())?)
}
pub(crate) fn stream_hash(
    mut input: impl Read,
    mut output: impl Write,
) -> Result<(Sha256Digest, u64)> {
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut count = 0u64;
    loop {
        let read = match input.read(&mut buffer) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
        count += read as u64;
    }
    Ok((hash.finalize().into(), count))
}
fn revision(reader: &mut File) -> Result<(Sha256Digest, u64)> {
    reader.rewind()?;
    let result = stream_hash(&mut *reader, io::sink())?;
    reader.rewind()?;
    Ok(result)
}

/// Freeze the exact bytes that the editor will parse, even if a shared writer
/// keeps the original open. Bound each pass so a growing file cannot block EOF.
fn snapshot_source(source: &mut File) -> Result<(File, Sha256Digest, u64)> {
    let mut snapshot = tempfile::tempfile()?;
    for _ in 0..2 {
        let length = source.metadata()?.len();
        source.rewind()?;
        snapshot.rewind()?;
        snapshot.set_len(0)?;
        let observed = stream_hash((&mut *source).take(length), &mut snapshot)?;
        if observed.1 != length || source.metadata()?.len() != length {
            continue;
        }
        source.rewind()?;
        let checked = stream_hash((&mut *source).take(length), io::sink())?;
        if checked == observed && source.metadata()?.len() == length {
            snapshot.rewind()?;
            return Ok((snapshot, observed.0, length));
        }
    }
    Err(OriginalChanged.into())
}

impl<'a> FileCenter<'a> {
    pub(crate) fn check_external(&self, path: &Path) -> Result<()> {
        protect(&self.protected_home, path)
    }
    fn write_transaction(&self) -> rusqlite::Result<rusqlite::Transaction<'_>> {
        // Reserve the WAL writer before reading a revision. A deferred read
        // snapshot cannot upgrade after an indexer or another editor commits.
        rusqlite::Transaction::new_unchecked(self.conn, rusqlite::TransactionBehavior::Immediate)
    }
    pub fn open(profile: &Path, conn: &'a Connection) -> Result<Self> {
        conn.busy_timeout(crate::database::BUSY_TIMEOUT)?;
        Self::open_generation(profile, profile, conn)
    }
    pub(crate) fn open_generation(
        profile: &Path,
        home: &Path,
        conn: &'a Connection,
    ) -> Result<Self> {
        let _pin = DirectoryGuard::acquire(profile)?;
        let profile = dunce::canonicalize(profile)?;
        let protected_home = dunce::canonicalize(home)?;
        ensure!(
            within(&protected_home, &profile)?,
            "generation outside profile"
        );
        Ok(Self {
            profile,
            protected_home,
            conn,
        })
    }
    fn private_dir(&self, name: &str) -> Result<PathBuf> {
        let _guard = DirectoryGuard::acquire(&self.profile)?;
        let dir = self.profile.join(valid_name(name)?);
        match fs::create_dir(&dir) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
        let _child = DirectoryGuard::acquire(&dir)?;
        Ok(dir)
    }
    pub fn select_root(&self, path: &Path) -> Result<()> {
        self.import_root(&self.validated_root(path)?)
    }
    pub fn validated_root(&self, path: &Path) -> Result<PathBuf> {
        let _pin = DirectoryGuard::acquire(path)?;
        let root = dunce::canonicalize(path)?;
        ensure!(
            !self.parked(&root)?,
            "restore recycled directory before authorizing it"
        );
        ensure!(
            !within(&self.protected_home, &root)?,
            "profile cannot be the file center root"
        );
        Ok(root)
    }
    pub fn import_root(&self, path: &Path) -> Result<()> {
        paths::lexical(path)?;
        ensure!(
            !within(&self.protected_home, path)?,
            "profile cannot be the file center root"
        );
        self.conn.execute_immediate("INSERT INTO file_settings VALUES('root',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[text(path)?])?;
        Ok(())
    }
    pub fn root(&self) -> Result<Option<PathBuf>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM file_settings WHERE key='root'",
                [],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(Into::into))
    }
    pub(crate) fn bound_path(&self, id: FileId) -> Result<PathBuf> {
        let path = PathBuf::from(
            self.conn
                .query_row(
                    "SELECT path FROM files WHERE file_id=?1 AND trashed=0",
                    [id.to_bytes()],
                    |r| r.get::<_, String>(0),
                )
                .context("unknown or removed local file")?,
        );
        ensure!(!self.parked(&path)?, "restore recycled item before editing");
        Ok(path)
    }
    fn relative(&self, s: &str) -> Result<PathBuf> {
        let root = self.root()?.context("choose a local directory first")?;
        let _pin = DirectoryGuard::acquire(&root)?;
        let p = child(&root, s)?;
        ensure!(!within(&self.protected_home, &p)?, "profile is protected");
        ensure!(!self.parked(&p)?, "restore recycled item before editing");
        Ok(p)
    }
    pub fn list(&self, relative: &str) -> Result<Vec<DirectoryEntry>> {
        self.list_selected_directory(&self.relative(relative)?)
    }
    /// Enumerate a directory selected by the user without replacing the file center's active root.
    pub fn list_selected_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>> {
        let _pin = DirectoryGuard::acquire(path)?;
        ensure!(!within(&self.protected_home, path)?, "profile is protected");
        ensure!(!self.parked(path)?, "restore recycled item before opening");
        Ok(self.directory_rows(fs::read_dir(path)?))
    }
    fn directory_rows(
        &self,
        entries: impl IntoIterator<Item = io::Result<fs::DirEntry>>,
    ) -> Vec<DirectoryEntry> {
        let mut out = Vec::new();
        for item in entries.into_iter().flatten() {
            let p = item.path();
            let Ok(metadata) = item.metadata() else {
                continue;
            };
            let Some(directory) = paths::entry_directory(&metadata) else {
                continue;
            };
            // A single child can disappear or deny attributes while enumerating.
            // Only show entries we can verify independently of their siblings.
            if !matches!(within(&self.protected_home, &p), Ok(false))
                || !matches!(paths::allowed_entry(&p, &metadata), Ok(true))
            {
                continue;
            }
            out.push(DirectoryEntry {
                path: p,
                directory,
                bytes: if directory { 0 } else { metadata.len() },
                modified: metadata.modified().ok(),
            });
        }
        out.sort_by_cached_key(|e| (!e.directory, e.path.to_string_lossy().to_lowercase()));
        out
    }
    pub fn create_directory(&self, relative: &str, name: &str) -> Result<PathBuf> {
        let parent = self.relative(relative)?;
        let _pin = DirectoryGuard::acquire(&parent)?;
        let target = parent.join(valid_name(name)?);
        protect(&self.protected_home, &target)?;
        fs::create_dir(&target)?;
        Ok(target)
    }
    pub fn open_relative(&self, relative: &str) -> Result<OpenFile> {
        self.open_path(&self.relative(relative)?)
    }
    pub fn open_recent(&self, id: FileId) -> Result<OpenFile> {
        self.open_path(&self.bound_path(id)?)
    }
    pub fn open_path(&self, path: &Path) -> Result<OpenFile> {
        self.open_matching(path, None)
    }
    fn open_matching(
        &self,
        path: &Path,
        expected: Option<(&[u8], Sha256Digest)>,
    ) -> Result<OpenFile> {
        let path = normalized(path)?;
        ensure!(!self.parked(&path)?, "restore recycled item before opening");
        protect(&self.protected_home, &path)?;
        let format = format(&path)?;
        let mut source = read_file(&path, true)?;
        let ident = identity(&source)?;
        let (reader, sha256, bytes) = snapshot_source(&mut source)?;
        if expected.is_some_and(|(known_id, sha)| known_id != ident || sha != sha256) {
            return Err(OriginalChanged.into());
        }
        let _locations = self.location_lock()?;
        self.recover_locations_locked()?;
        ensure!(
            paths::object_identity(&path)?.as_ref() == Some(&ident),
            "file moved during open"
        );
        let candidate = fresh_id()?;
        let id = self.conn.write_immediate(|db| {
            Ok(db.query_row(
                "INSERT INTO files(file_id,path,path_key,observed_sha,observed_identity,recent)
                 VALUES(?1,?2,?3,?4,?5,(SELECT COALESCE(max(recent),0)+1 FROM files))
                 ON CONFLICT(path_key) DO UPDATE SET observed_sha=excluded.observed_sha,
                 observed_identity=excluded.observed_identity, recent=excluded.recent,trashed=0
                 RETURNING file_id",
                params![
                    candidate.to_bytes(),
                    text(&path)?,
                    key(&path)?,
                    sha256,
                    ident
                ],
                |row| row.get::<_, Vec<u8>>(0),
            )?)
        })?;
        Ok(OpenFile {
            metadata: DiskFile {
                id: blob_id(id)?,
                path,
                format,
                sha256,
                bytes,
            },
            reader,
        })
    }
    /// Read a user-visible source without changing its revision, bindings or recent order.
    pub fn preview_source(&self, path: &Path) -> Result<File> {
        let path = normalized(path)?;
        self.check_external(&path)?;
        ensure!(!self.parked(&path)?, "文件在回收站中");
        read_file(&path, true)
    }
    pub fn checked_original(&self, id: FileId, expected: Sha256Digest) -> Result<File> {
        let path = self.bound_path(id)?;
        protect(&self.protected_home, &path)?;
        let mut file = paths::stable_read(&path, false)?;
        ensure!(revision(&mut file)?.0 == expected, "disk original changed");
        Ok(file)
    }
    pub fn recent(&self, limit: u32) -> Result<Vec<(FileId, PathBuf)>> {
        let mut q = self.conn.prepare(
            "SELECT file_id,path FROM files WHERE trashed=0 ORDER BY recent DESC,path_key LIMIT ?",
        )?;
        let mut result = Vec::new();
        let rows = q.query_map([limit], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, p) = row?;
            result.push((blob_id(id)?, p.into()));
        }
        Ok(result)
    }

    /// Last known state of a registered disk file. The file center can display
    /// the last checked digest without opening or hashing large disk sources.
    pub fn recorded_save_state(&self, path: &Path) -> Result<Option<FileSaveState>> {
        let mut q = self.conn.prepare_cached(
            "SELECT max(b.dirty), max(b.base_sha256 IS NOT NULL AND b.base_sha256=f.observed_sha
                AND EXISTS(SELECT 1 FROM write_receipts w WHERE w.file_id=b.file_id
                    AND w.sha256=b.base_sha256 AND w.output_rev=b.saved_doc_rev))
             FROM files f JOIN bindings b ON b.file_id=f.file_id
             WHERE f.path_key=? AND f.trashed=0 GROUP BY f.file_id",
        )?;
        Ok(q.query_row([key(path)?], |r| {
            let dirty: bool = r.get(0)?;
            let written: bool = r.get::<_, Option<bool>>(1)?.unwrap_or(false);
            Ok(if dirty {
                FileSaveState::Draft
            } else if written {
                FileSaveState::Written
            } else {
                FileSaveState::Bound
            })
        })
        .optional()?)
    }
    pub fn import_file(
        &self,
        id: FileId,
        path: &Path,
        order: i64,
        expected: Option<Sha256Digest>,
    ) -> Result<()> {
        paths::lexical(path)?;
        format(path)?;
        ensure!(!within(&self.protected_home, path)?, "profile is protected");
        self.conn.execute_immediate("INSERT INTO files(file_id,path,path_key,observed_sha,recent) VALUES(?1,?2,?3,?4,?5)
        ON CONFLICT(file_id) DO UPDATE SET observed_sha=COALESCE(excluded.observed_sha,observed_sha) WHERE path_key=excluded.path_key",
        params![id.to_bytes(),text(path)?,key(path)?,expected,order])?;
        ensure!(
            key(&self.bound_path(id)?)? == key(path)?,
            "imported id bound elsewhere"
        );
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub fn import_binding(
        &self,
        id: FileId,
        doc: DocumentId,
        saved_rev: u64,
        current_rev: u64,
        base_sha: Option<Sha256Digest>,
        dirty: bool,
        ack: bool,
    ) -> Result<()> {
        ensure!(
            saved_rev <= current_rev && (saved_rev == current_rev || dirty),
            "invalid bound revisions"
        );
        let extension = format(&self.bound_path(id)?)?.extension();
        self.conn.execute_immediate("INSERT INTO bindings(file_id,doc_id,base_sha256,saved_doc_rev,current_doc_rev,dirty,close_acknowledged,extension) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
            ON CONFLICT(file_id,doc_id) DO UPDATE SET base_sha256=excluded.base_sha256,saved_doc_rev=excluded.saved_doc_rev,
            current_doc_rev=excluded.current_doc_rev,dirty=excluded.dirty,close_acknowledged=excluded.close_acknowledged",
            params![id.to_bytes(),doc.to_bytes(),base_sha,saved_rev,current_rev,dirty,ack,extension])?;
        Ok(())
    }
    pub fn binding(&self, id: FileId, doc: DocumentId) -> Result<Binding> {
        Ok(self.conn.query_row("SELECT saved_doc_rev,current_doc_rev,base_sha256,dirty,close_acknowledged FROM bindings
        WHERE file_id=? AND doc_id=?",params![id.to_bytes(),doc.to_bytes()],|r|Ok(Binding{saved_revision:r.get(0)?,current_revision:r.get(1)?,
            base:r.get(2)?,dirty:r.get(3)?,close_acknowledged:r.get(4)?}))?)
    }
    /// Bind the exact revision opened by the editor. An existing dirty binding
    /// is returned as-is so reopening a tab cannot discard its draft.
    pub fn bind_document(&self, file: &DiskFile, doc: DocumentId) -> Result<Binding> {
        self.conn.write_immediate(|tx| {
            let current: u64 = tx.query_row(
                "SELECT doc_rev FROM documents WHERE doc_id=?",
                [doc.to_bytes()],
                |r| r.get(0),
            )?;
            let observed: Option<Sha256Digest> = tx.query_row(
                "SELECT observed_sha FROM files WHERE file_id=? AND path_key=? AND trashed=0",
                params![file.id.to_bytes(), key(&file.path)?],
                |r| r.get(0),
            )?;
            ensure!(
                observed == Some(file.sha256) && format(&file.path)? == file.format,
                "opened file revision is stale"
            );
            tx.execute(
                "INSERT INTO bindings(file_id,doc_id,base_sha256,saved_doc_rev,current_doc_rev,
                                      dirty,close_acknowledged,extension)
                 VALUES(?1,?2,?3,?4,?4,0,0,?5)
                 ON CONFLICT(file_id,doc_id) DO UPDATE SET base_sha256=excluded.base_sha256
                 WHERE dirty=0 AND base_sha256 IS NOT excluded.base_sha256",
                params![
                    file.id.to_bytes(),
                    doc.to_bytes(),
                    file.sha256,
                    current,
                    file.format.extension()
                ],
            )?;
            self.binding(file.id, doc)
        })
    }
    /// Acknowledge closing this revision while retaining any unsaved local draft.
    pub fn acknowledge_close(
        &self,
        id: FileId,
        doc: DocumentId,
        expected_revision: u64,
    ) -> Result<()> {
        ensure!(self.conn.execute_immediate("UPDATE bindings SET close_acknowledged=1 WHERE file_id=? AND doc_id=? AND current_doc_rev=?",
            params![id.to_bytes(),doc.to_bytes(),expected_revision])?==1,"bound draft changed before close confirmation");
        Ok(())
    }
    pub fn mark_dirty(&self, id: FileId, doc: DocumentId, current_rev: u64) -> Result<()> {
        ensure!(self.conn.execute_immediate("UPDATE bindings SET current_doc_rev=?1,dirty=1,close_acknowledged=0 WHERE file_id=?2 AND doc_id=?3 AND current_doc_rev<=?1",
            params![current_rev,id.to_bytes(),doc.to_bytes()])?==1,"unknown or stale bound revision");
        Ok(())
    }
    pub fn set_format_options(
        &self,
        id: FileId,
        doc: DocumentId,
        details: wenlan_model::files::FormatDetails,
    ) -> Result<()> {
        let path = self.bound_path(id)?;
        let metadata = wenlan_model::files::FileMetadata {
            id,
            path: text(&path)?.to_owned(),
            format: format(&path)?,
            observed: None,
            details,
        };
        let mut encoded = Vec::new();
        wenlan_model::encode(&metadata, &mut encoded)?;
        ensure!(
            self.conn.execute_immediate(
                "UPDATE bindings SET format_options=? WHERE file_id=? AND doc_id=? AND extension=?",
                params![
                    encoded,
                    id.to_bytes(),
                    doc.to_bytes(),
                    metadata.format.extension()
                ]
            )? == 1,
            "unknown or differently formatted binding"
        );
        Ok(())
    }
    pub fn format_options(
        &self,
        id: FileId,
        doc: DocumentId,
    ) -> Result<Option<wenlan_model::files::FormatDetails>> {
        let (bytes, ext): (Option<Vec<u8>>, String) = self.conn.query_row(
            "SELECT format_options,extension FROM bindings WHERE file_id=? AND doc_id=?",
            params![id.to_bytes(), doc.to_bytes()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        bytes
            .map(|data| {
                let m: wenlan_model::files::FileMetadata = wenlan_model::decode(data.as_slice())?;
                ensure!(
                    m.id == id && m.format.extension() == ext,
                    "file format options refer to a different binding"
                );
                Ok(m.details)
            })
            .transpose()
    }
    pub fn rename(&self, relative: &str, name: &str) -> Result<()> {
        ensure!(!relative.is_empty(), "cannot move library root");
        let src = self.relative(relative)?;
        let target = src
            .parent()
            .context("missing parent")?
            .join(valid_name(name)?);
        self.relocate(&src, &target)
    }
    pub fn move_to(&self, relative: &str, directory: &str) -> Result<()> {
        ensure!(!relative.is_empty(), "cannot move library root");
        let src = self.relative(relative)?;
        self.relocate(
            &src,
            &self
                .relative(directory)?
                .join(src.file_name().context("missing filename")?),
        )
    }
    fn affected(&self, path: &Path) -> Result<Vec<(FileId, PathBuf)>> {
        self.recent(u32::MAX)?
            .into_iter()
            .filter_map(|item| match within(path, &item.1) {
                Ok(true) => Some(Ok(item)),
                Ok(false) => None,
                Err(e) => Some(Err(e)),
            })
            .collect()
    }
    fn guard_mutation(&self, path: &Path) -> Result<()> {
        let mut q = self.conn.prepare("SELECT path FROM write_intents")?;
        for target in q.query_map([], |r| r.get::<_, String>(0))? {
            ensure!(
                !within(path, Path::new(&target?))?,
                "finish the pending write before relocating this item"
            );
        }
        Ok(())
    }
    fn record_location(&self, src: &Path, target: Option<&Path>) -> Result<()> {
        let identity = paths::object_identity(src)?.context("relocation source is missing")?;
        let tx = self.write_transaction()?;
        self.guard_mutation(src)?;
        if let Some(dst) = target {
            self.guard_mutation(dst)?;
        }
        tx.execute(
            "INSERT INTO file_location_intent VALUES(1,?,?,?)",
            params![text(src)?, target.map(text).transpose()?, identity],
        )?;
        tx.commit()?;
        Ok(())
    }
    fn apply_location(&self, src: &Path, target: Option<&Path>) -> Result<()> {
        let tx = self.write_transaction()?;
        for (id, p) in self.affected(src)? {
            if let Some(dst) = target {
                let suffix: PathBuf = p.components().skip(src.components().count()).collect();
                let out = if suffix.as_os_str().is_empty() {
                    dst.to_path_buf()
                } else {
                    dst.join(suffix)
                };
                tx.execute(
                    "UPDATE files SET path=?1,path_key=?2 WHERE file_id=?3",
                    params![text(&out)?, key(&out)?, id.to_bytes()],
                )?;
            } else {
                tx.execute(
                    "UPDATE files SET trashed=1,path_key=?1 WHERE file_id=?2",
                    params![format!("trashed:{}", uuid(id)), id.to_bytes()],
                )?;
            }
        }
        tx.execute("DELETE FROM file_location_intent WHERE slot=1", [])?;
        tx.commit()?;
        Ok(())
    }
    /// Reconcile a complete OS rename/recycle after interruption. A request
    /// that never reached the filesystem can be initiated again by the user.
    pub fn recover_locations(&self) -> Result<()> {
        let _lock = self.location_lock()?;
        self.recover_locations_locked()
    }
    fn location_lock(&self) -> Result<File> {
        let dir = self.private_dir("file-locks")?;
        let _pin = DirectoryGuard::acquire(&dir)?;
        let file = paths::lock_handle(&dir.join("directory-changes.lock"))?;
        file.lock()?;
        Ok(file)
    }
    fn recover_locations_locked(&self) -> Result<()> {
        let pending: Option<(String, Option<String>, Vec<u8>)> = self
            .conn
            .query_row(
                "SELECT source,target,identity FROM file_location_intent WHERE slot=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((src, dst, id)) = pending else {
            return Ok(());
        };
        let src = Path::new(&src);
        let dst = dst.as_deref().map(Path::new);
        let source = paths::object_identity(src)?;
        let completed = if let Some(target) = dst {
            if key(src)? == key(target)? {
                let p = target.parent().context("no target parent")?;
                let actual_case = fs::read_dir(p)?
                    .filter_map(|item| item.ok())
                    .any(|e| Some(e.file_name().as_os_str()) == target.file_name());
                actual_case && paths::object_identity(target)?.as_ref() == Some(&id)
            } else {
                paths::object_identity(target)?.as_ref() == Some(&id)
                    && source.as_ref() != Some(&id)
            }
        } else {
            source.is_none()
        };
        if completed {
            self.apply_location(src, dst)?;
        } else if source.as_ref() == Some(&id) {
            self.conn
                .execute_immediate("DELETE FROM file_location_intent WHERE slot=1", [])?;
        } else {
            bail!("interrupted move has conflicting locations; bindings remain recoverable");
        }
        Ok(())
    }
    fn relocate(&self, src: &Path, target: &Path) -> Result<()> {
        protect(&self.protected_home, src)?;
        protect(&self.protected_home, target)?;
        let _src_parent = DirectoryGuard::acquire(src.parent().context("no source parent")?)?;
        let _dst_parent = DirectoryGuard::acquire(target.parent().context("no target parent")?)?;
        if src.is_dir() {
            DirectoryGuard::acquire(src)?;
        } else {
            read_file(src, true)?;
        }
        if src == target {
            return Ok(());
        }
        if key(src)? != key(target)? {
            ensure!(
                !within(src, target)? && !target.try_exists()?,
                "destination exists or is inside source"
            );
        }
        for (_, p) in self.affected(src)? {
            if key(src)? == key(&p)? && src.is_file() {
                ensure!(
                    format(src)? == format(target)?,
                    "bound format may not change"
                );
            }
        }
        let _lock = self.location_lock()?;
        self.recover_locations_locked()?;
        for (id, p) in self.affected(src)? {
            let tail: PathBuf = p.components().skip(src.components().count()).collect();
            let next = if tail.as_os_str().is_empty() {
                target.to_owned()
            } else {
                target.join(tail)
            };
            let owner = self
                .conn
                .query_row(
                    "SELECT file_id FROM files WHERE path_key=? AND trashed=0",
                    [key(&next)?],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .optional()?
                .map(blob_id)
                .transpose()?;
            ensure!(
                owner.is_none_or(|other| other == id),
                "destination is already bound to another local file"
            );
        }
        self.record_location(src, Some(target))?;
        if let Err(e) = paths::move_exclusive(src, target) {
            self.recover_locations_locked()?;
            return Err(e);
        }
        self.apply_location(src, Some(target))?;
        Ok(())
    }
    pub fn trash(&self, relative: &str) -> Result<()> {
        ensure!(!relative.is_empty(), "cannot trash library root");
        let p = self.relative(relative)?;
        protect(&self.protected_home, &p)?;
        let _pin = DirectoryGuard::acquire(p.parent().context("missing parent")?)?;
        if p.is_dir() {
            DirectoryGuard::acquire(&p)?;
        } else {
            read_file(&p, true)?;
        }
        let _lock = self.location_lock()?;
        self.recover_locations_locked()?;
        self.record_location(&p, None)?;
        if let Err(e) = trash::delete(&p) {
            self.recover_locations_locked()?;
            return Err(e.into());
        }
        self.apply_location(&p, None)?;
        Ok(())
    }
}
