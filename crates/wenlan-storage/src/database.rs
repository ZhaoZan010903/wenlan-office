//! Revision-checked local mutations under an immediate SQLite write transaction.
pub mod axis;
mod content;
pub mod links;
mod maintenance;
mod presentations;
mod projections;
mod spreadsheets;
mod text;
pub use content::{content_kind, put_block, put_page_content, read_page_content};
pub use maintenance::{Checkpoint, ReclaimOutcome};
pub use text::{
    read_block_text, replace_block_text, replace_block_text_from, splice_block_text,
    write_block_text,
};

use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use wenlan_model::{
    Validate,
    document::{Block, BlockContent, Document},
    id::{AxisRunId, BlockId},
    sheet::{CellInput, ColId, RowId},
    workspace::PageContent,
};

pub type Id = [u8; 16];
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
const APP_ID: i64 = 0x574c4e31;
const SCHEMA_VERSION: i64 = 3;
const JOURNAL_VERSION: i64 = 2;

/// Reserve the main database writer before reading or changing its state.
/// File services also run inside migration and desktop transactions on this connection.
pub trait ImmediateWrite {
    fn write_immediate<T>(&self, write: impl FnOnce(&Connection) -> Result<T>) -> Result<T>;

    fn execute_immediate(&self, sql: &str, params: impl rusqlite::Params) -> Result<usize> {
        self.write_immediate(|db| Ok(db.execute(sql, params)?))
    }
}
impl ImmediateWrite for Connection {
    fn write_immediate<T>(&self, write: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        if !self.is_autocommit() {
            ensure!(
                self.transaction_state(Some(rusqlite::MAIN_DB))?
                    == rusqlite::TransactionState::Write,
                "write requires an existing writer transaction"
            );
            return write(self);
        }
        let tx = Transaction::new_unchecked(self, TransactionBehavior::Immediate)?;
        let result = write(&tx)?;
        tx.commit()?;
        Ok(result)
    }
}

pub struct Database {
    conn: Connection,
    path: PathBuf,
    pub(crate) profile_home: PathBuf,
}
impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = std::path::absolute(path.as_ref())?;
        let mut conn = Connection::open(&path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        fn identify(conn: &Connection) -> Result<i64> {
            let v: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
            let app: i64 = conn.pragma_query_value(None, "application_id", |r| r.get(0))?;
            if v == 0 {
                let n: i64 = conn.query_row(
                    "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                    [],
                    |r| r.get(0),
                )?;
                ensure!(
                    n == 0 && app == 0,
                    "unidentified existing database; use the legacy import path"
                );
            } else {
                ensure!(
                    (1..=SCHEMA_VERSION).contains(&v) && app == APP_ID,
                    "unsupported WenLan database version or application ID"
                );
            }
            Ok(v)
        }
        // Refuse foreign databases before changing their journal mode.
        let probe = conn.unchecked_transaction()?;
        identify(&probe)?;
        probe.commit()?;
        // Two new connections may both hold read locks while asking to upgrade the
        // journal. SQLite can return BUSY immediately to avoid a lock-upgrade deadlock
        // even when busy_timeout is set. Finish the statement, then request WAL again.
        let deadline = std::time::Instant::now() + BUSY_TIMEOUT;
        let mode: String = loop {
            match conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0)) {
                Ok(mode) => break mode,
                Err(e)
                    if matches!(
                        e.sqlite_error_code(),
                        Some(
                            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                        )
                    ) && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(e).context("enabling local WAL"),
            }
        };
        ensure!(
            mode.eq_ignore_ascii_case("wal"),
            "database must support local WAL"
        );
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = identify(&tx)?;
        if version == 0 {
            for sql in [
                include_str!("schema.sql"),
                include_str!("file_schema.sql"),
                include_str!("migration_schema.sql"),
                include_str!("search_schema.sql"),
            ] {
                tx.execute_batch(sql)?;
            }
            crate::search::install_triggers(&tx)?;
            tx.pragma_update(None, "application_id", APP_ID)?;
        } else if version == 1 {
            crate::search::upgrade_v1(&tx)?;
        }
        if version < 3 {
            tx.execute_batch(include_str!("axis_schema.sql"))?;
        }
        if version < SCHEMA_VERSION {
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        tx.commit()?;
        let path = dunce::canonicalize(path)?;
        let profile_home = path
            .parent()
            .context("missing profile directory")?
            .to_owned();
        Ok(Self {
            conn,
            path,
            profile_home,
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn file_center(&self) -> Result<crate::files::FileCenter<'_>> {
        crate::files::FileCenter::open_generation(
            self.path.parent().context("missing profile directory")?,
            &self.profile_home,
            &self.conn,
        )
    }
    pub fn connection(&self) -> &Connection {
        &self.conn
    }
    pub fn connection_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
    pub fn create_workspace(&mut self, id: Id) -> Result<()> {
        ensure!(id != [0; 16], "zero workspace ID");
        self.conn.execute_immediate(
            "INSERT INTO workspaces(ws_id) VALUES(?) ON CONFLICT(ws_id) DO NOTHING",
            [id],
        )?;
        Ok(())
    }
    pub fn revision(&self, ws: Id) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT head_rev FROM workspaces WHERE ws_id=?", [ws], |r| {
                r.get(0)
            })?)
    }

    pub fn commit(&mut self, ws: Id, op: Id, base_rev: i64, changes: &[Change]) -> Result<i64> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let revision = Self::commit_in(&tx, ws, op, base_rev, changes)?;
        tx.commit()?;
        Ok(revision)
    }

    /// Append the same revision-checked journal operation within an existing
    /// writer transaction, alongside its caller's associated database records.
    pub fn commit_in(
        tx: &Transaction<'_>,
        ws: Id,
        op: Id,
        base_rev: i64,
        changes: &[Change],
    ) -> Result<i64> {
        ensure!(
            op != [0; 16] && base_rev >= 0 && !changes.is_empty(),
            "invalid operation envelope"
        );
        let mut digest = Sha256::new();
        digest.update(ws);
        digest.update(base_rev.to_be_bytes());
        let prior = tx
            .query_row(
                "SELECT ws_id,base_rev,commit_rev,payload_version,payload_sha256 FROM operations WHERE op_id=?",
                [op],
                |r| {
                    Ok((
                        r.get::<_, Id>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, [u8; 32]>(4)?,
                    ))
                },
            )
            .optional()?;
        if let Some((owner, base, revision, version, hash)) = prior {
            ensure!(
                owner == ws && base == base_rev,
                "operation ID reused with different content"
            );
            let sink = DigestSink(&mut digest);
            match version {
                1 => serde_json::to_writer(sink, changes)?,
                JOURNAL_VERSION => frames::write_journal(sink, changes)?,
                _ => bail!("unknown operation payload version {version}"),
            }
            ensure!(
                hash == <[u8; 32]>::from(digest.finalize()),
                "operation ID reused with different content"
            );
            return Ok(revision);
        }
        let current: i64 =
            tx.query_row("SELECT head_rev FROM workspaces WHERE ws_id=?", [ws], |r| {
                r.get(0)
            })?;
        ensure!(
            current == base_rev,
            "workspace revision conflict: expected {base_rev}, actual {current}"
        );
        let revision = current.checked_add(1).context("revision overflow")?;
        for change in changes {
            change.apply(tx, ws, revision)?;
        }
        if changes.iter().any(|c| {
            matches!(
                c,
                Change::CreateDocument { .. }
                    | Change::Move { .. }
                    | Change::Recycle { .. }
                    | Change::Active { .. }
            )
        }) {
            validate_tree(tx, ws)?;
        }
        // The receipt and its parts share this transaction. Fill the digest after the
        // streaming write, before committing, so even a large frame is encoded only once.
        tx.execute("INSERT INTO operations(op_id,ws_id,base_rev,commit_rev,payload_version,payload_sha256) VALUES(?,?,?,?,?,zeroblob(32))",params![op,ws,current,revision,JOURNAL_VERSION])?;
        let mut sink = OperationWriter {
            tx,
            id: op,
            ordinal: 0,
            buffer: Vec::with_capacity(65536),
            digest,
        };
        frames::write_journal(&mut sink, changes)?;
        sink.flush()?;
        let hash: [u8; 32] = sink.digest.finalize().into();
        tx.execute(
            "UPDATE operations SET payload_sha256=? WHERE op_id=?",
            params![hash, op],
        )?;
        tx.execute(
            "UPDATE workspaces SET head_rev=? WHERE ws_id=?",
            params![revision, ws],
        )?;
        Ok(revision)
    }
}

struct DigestSink<'a>(&'a mut Sha256);
impl Write for DigestSink<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.update(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
struct OperationWriter<'a, 'b> {
    tx: &'a Transaction<'b>,
    id: Id,
    ordinal: i64,
    buffer: Vec<u8>,
    digest: Sha256,
}
impl Write for OperationWriter<'_, '_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = (65536 - self.buffer.len()).min(b.len());
        self.buffer.extend_from_slice(&b[..n]);
        self.digest.update(&b[..n]);
        if self.buffer.len() == 65536 {
            self.flush()?;
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        if !self.buffer.is_empty() {
            self.tx
                .execute(
                    "INSERT INTO operation_parts VALUES(?,?,?)",
                    params![self.id, self.ordinal, self.buffer],
                )
                .map_err(io::Error::other)?;
            self.ordinal += 1;
            self.buffer.clear();
        }
        Ok(())
    }
}

/// The journal changes only binary frame fields. IDs and all other values keep their
/// existing JSON representation. Serde's ordinary JSON formatter emits the v1 decimal
/// arrays; the v2 formatter writes padded Base64 directly into the chunked writer.
mod frames {
    use base64::{Engine, display::Base64Display, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
    use std::{
        fmt,
        io::{self, Write},
    };

    struct CompactFrames;
    impl serde_json::ser::Formatter for CompactFrames {
        fn write_byte_array<W: ?Sized + Write>(
            &mut self,
            writer: &mut W,
            bytes: &[u8],
        ) -> io::Result<()> {
            write!(writer, "\"{}\"", Base64Display::new(bytes, &STANDARD))
        }
    }

    pub(super) fn write_journal(
        writer: impl Write,
        changes: &[super::Change],
    ) -> serde_json::Result<()> {
        changes.serialize(&mut serde_json::Serializer::with_formatter(
            writer,
            CompactFrames,
        ))
    }

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(bytes)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        struct Visitor;
        impl<'de> de::Visitor<'de> for Visitor {
            type Value = Vec<u8>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a Base64 frame or a legacy byte array")
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Vec<u8>, E> {
                STANDARD.decode(value).map_err(E::custom)
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<u8>, A::Error> {
                let mut bytes = Vec::new();
                while let Some(byte) = seq.next_element::<u8>()? {
                    bytes.push(byte);
                }
                Ok(bytes)
            }
        }
        deserializer.deserialize_any(Visitor)
    }

    pub(super) mod optional {
        use super::*;
        pub(crate) fn serialize<S: Serializer>(
            bytes: &Option<Vec<u8>>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            match bytes {
                Some(bytes) => serializer.serialize_bytes(bytes),
                None => serializer.serialize_none(),
            }
        }
        pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<Vec<u8>>, D::Error> {
            #[derive(Deserialize)]
            struct Frame(#[serde(deserialize_with = "super::deserialize")] Vec<u8>);
            Option::<Frame>::deserialize(deserializer).map(|frame| frame.map(|f| f.0))
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Change {
    CreateDocument {
        id: Id,
        parent: Option<Id>,
        title: String,
        order: i64,
        now: i64,
    },
    Rename {
        document: Id,
        title: String,
    },
    Move {
        document: Id,
        parent: Option<Id>,
        order: i64,
    },
    Favorite {
        document: Id,
        value: bool,
    },
    Recycle {
        document: Id,
        deleted_at: Option<i64>,
    },
    Active {
        document: Option<Id>,
    },
    Collapse {
        document: Id,
        value: bool,
    },
    PutContent {
        document: Id,
        kind: String,
        #[serde(with = "frames")]
        frame: Vec<u8>,
    },
    PutBlock {
        document: Id,
        block: Id,
        parent: Option<Id>,
        order: i64,
        #[serde(with = "frames")]
        frame: Vec<u8>,
    },
    Splice {
        document: Id,
        block: Id,
        start: u64,
        removed: u64,
        inserted: String,
    },
    SetCell {
        document: Id,
        sheet: Id,
        row_run: Id,
        row_off: u32,
        col_run: Id,
        col_off: u32,
        #[serde(with = "frames::optional")]
        frame: Option<Vec<u8>>,
    },
    /// Replace a contiguous axis segment, archiving detached identity ranges for undo.
    ReplaceAxisSegment {
        document: Id,
        sheet: Id,
        axis: u8,
        order: i64,
        new_run: Id,
    },
    RestoreAxisSegment {
        document: Id,
        sheet: Id,
        axis: u8,
        order: i64,
        old_run: Id,
        first: u32,
    },
    EditAxis {
        document: Id,
        sheet: Id,
        axis: u8,
        undo: bool,
        #[serde(with = "frames")]
        frame: Vec<u8>,
    },
    PutProjection {
        document: Id,
        row: projections::ProjectionRow,
    },
    RemoveProjection {
        document: Id,
        id: Id,
    },
    SetFieldValue {
        document: Id,
        record: Id,
        field: Id,
        #[serde(with = "frames::optional")]
        frame: Option<Vec<u8>>,
    },
    SetSlideObject {
        document: Id,
        #[serde(with = "frames")]
        frame: Vec<u8>,
    },
    PositionNode {
        document: Id,
        node: Id,
        x: f64,
        y: f64,
        label: String,
    },
    PutLink {
        #[serde(with = "frames")]
        frame: Vec<u8>,
    },
    RemoveLink {
        link: Id,
    },
}

impl Change {
    pub fn axis_edit(
        document: Id,
        sheet: Id,
        axis: u8,
        edit: &wenlan_model::sheet::AxisEdit,
        undo: bool,
    ) -> Result<Self> {
        Ok(Self::EditAxis {
            document,
            sheet,
            axis,
            undo,
            frame: content::packed(edit)?,
        })
    }
    pub fn projection(document: Id, p: &axis::StoredProjection) -> Result<Self> {
        Ok(Self::PutProjection {
            document,
            row: projections::pack(p)?,
        })
    }
    /// Commit the editing-bar formula and its stable parsed bindings together.
    pub fn bound_formula(
        document: Id,
        sheet: Id,
        owner: Id,
        row: wenlan_model::sheet::RowId,
        column: wenlan_model::sheet::ColId,
        p: &wenlan_model::sheet::FormulaProjection,
    ) -> Result<Self> {
        Ok(Self::PutProjection {
            document,
            row: projections::bound(sheet, owner, row, column, p)?,
        })
    }
    pub fn content(document: Id, value: &PageContent) -> Result<Self> {
        let mut frame = Vec::new();
        match value {
            PageContent::Document(v) => wenlan_model::encode(v, &mut frame)?,
            PageContent::Spreadsheet(v) => wenlan_model::encode(v, &mut frame)?,
            PageContent::Database(v) => wenlan_model::encode(v, &mut frame)?,
            PageContent::Presentation(v) => wenlan_model::encode(v, &mut frame)?,
            PageContent::Board(v) => wenlan_model::encode(v, &mut frame)?,
        }
        Ok(Self::PutContent {
            document,
            kind: content_kind(value).into(),
            frame,
        })
    }
    pub fn block(document: Id, block: &Block, order: i64) -> Result<Self> {
        Ok(Self::PutBlock {
            document,
            block: block.id.to_bytes(),
            parent: block.parent.map(|p| p.to_bytes()),
            order,
            frame: content::packed(&block.content)?,
        })
    }
    pub fn field_value(
        document: Id,
        record: Id,
        field: Id,
        value: Option<&wenlan_model::base::Value>,
    ) -> Result<Self> {
        Ok(Self::SetFieldValue {
            document,
            record,
            field,
            frame: value.map(content::packed).transpose()?,
        })
    }
    pub fn slide_object(document: Id, object: &wenlan_model::deck::SlideObject) -> Result<Self> {
        Ok(Self::SetSlideObject {
            document,
            frame: content::packed(object)?,
        })
    }
    pub fn link(link: &wenlan_model::links::LocalLink) -> Result<Self> {
        Ok(Self::PutLink {
            frame: content::packed(link)?,
        })
    }
    fn apply(&self, tx: &Transaction<'_>, ws: Id, revision: i64) -> Result<()> {
        use Change::*;
        let document = match self {
            CreateDocument { id, .. } => Some(*id),
            Rename { document, .. }
            | Move { document, .. }
            | Favorite { document, .. }
            | Recycle { document, .. }
            | Collapse { document, .. }
            | PutContent { document, .. }
            | PutBlock { document, .. }
            | Splice { document, .. }
            | SetCell { document, .. }
            | ReplaceAxisSegment { document, .. }
            | EditAxis { document, .. }
            | PutProjection { document, .. }
            | RemoveProjection { document, .. }
            | RestoreAxisSegment { document, .. }
            | SetFieldValue { document, .. }
            | SetSlideObject { document, .. }
            | PositionNode { document, .. } => Some(*document),
            Active { document } => *document,
            PutLink { .. } | RemoveLink { .. } => None,
        };
        if let Some(doc) = document {
            ensure!(doc != [0; 16], "zero document ID");
            if !matches!(self, CreateDocument { .. }) {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM documents WHERE ws_id=? AND doc_id=?)",
                    params![ws, doc],
                    |r| r.get(0),
                )?;
                ensure!(exists, "unknown document in this workspace");
            }
        }
        match self {
            CreateDocument {
                id,
                parent,
                title,
                order,
                now,
            } => {
                tx.execute("INSERT INTO documents(doc_id,ws_id,parent_id,kind,order_key,title,created_at,updated_at,doc_rev) VALUES(?,?,?,'document',?,?,?,?,?)",params![id,ws,parent,order,title,now,now,revision])?;
            }
            Rename { document, title } => {
                tx.execute(
                    "UPDATE documents SET title=?,doc_rev=? WHERE doc_id=?",
                    params![title, revision, document],
                )?;
            }
            Move {
                document,
                parent,
                order,
            } => {
                tx.execute(
                    "UPDATE documents SET parent_id=?,order_key=?,doc_rev=? WHERE doc_id=?",
                    params![parent, order, revision, document],
                )?;
            }
            Favorite { document, value } => {
                tx.execute(
                    "UPDATE documents SET favorite=?,doc_rev=? WHERE doc_id=?",
                    params![value, revision, document],
                )?;
            }
            Recycle {
                document,
                deleted_at,
            } => {
                tx.execute(
                    "UPDATE documents SET deleted_at=?,doc_rev=? WHERE doc_id=?",
                    params![deleted_at, revision, document],
                )?;
                if deleted_at.is_some() {
                    tx.execute("INSERT INTO tombstones(doc_id,deleted_rev) VALUES(?,?) ON CONFLICT(doc_id) DO UPDATE SET deleted_rev=excluded.deleted_rev",params![document,revision])?;
                } else {
                    tx.execute("DELETE FROM tombstones WHERE doc_id=?", [document])?;
                }
            }
            Active { document } => {
                tx.execute(
                    "UPDATE workspaces SET active_doc_id=? WHERE ws_id=?",
                    params![document, ws],
                )?;
            }
            Collapse { document, value } => {
                if *value {
                    tx.execute(
                        "INSERT INTO tree_state VALUES(?,?) ON CONFLICT DO NOTHING",
                        params![ws, document],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM tree_state WHERE ws_id=? AND doc_id=?",
                        params![ws, document],
                    )?;
                }
            }
            PutContent {
                document,
                kind,
                frame,
            } => {
                let bytes = frame.as_slice();
                let c = match kind.as_str() {
                    "document" => PageContent::Document(wenlan_model::decode(bytes)?),
                    "spreadsheet" => PageContent::Spreadsheet(wenlan_model::decode(bytes)?),
                    "database" => PageContent::Database(wenlan_model::decode(bytes)?),
                    "presentation" => PageContent::Presentation(wenlan_model::decode(bytes)?),
                    "board" => PageContent::Board(wenlan_model::decode(bytes)?),
                    _ => bail!("unknown page content type"),
                };
                put_page_content(tx, document, &c, revision)?;
            }
            PutBlock {
                document,
                block,
                parent,
                order,
                frame,
            } => {
                let block = Block {
                    id: BlockId::from_bytes(*block)?,
                    parent: parent.map(BlockId::from_bytes).transpose()?,
                    content: wenlan_model::parts::decode::<BlockContent>(frame.as_slice())?,
                };
                Document {
                    blocks: vec![Block {
                        parent: None,
                        ..block.clone()
                    }],
                }
                .validate()?;
                let kind: String = tx.query_row(
                    "SELECT kind FROM documents WHERE doc_id=?",
                    [document],
                    |r| r.get(0),
                )?;
                ensure!(kind == "document", "block owner is not a document");
                put_block(tx, document, &block, *order, revision)?;
            }
            Splice {
                document,
                block,
                start,
                removed,
                inserted,
            } => {
                let kind: String = tx.query_row(
                    "SELECT kind FROM blocks WHERE block_id=? AND doc_id=?",
                    params![block, document],
                    |r| r.get(0),
                )?;
                ensure!(kind != "child_page", "child page link cannot hold text");
                splice_block_text(tx, block, *start, *removed, inserted)?;
                content::adjust_spans(tx, block, *start, *removed, inserted.len() as u64, &kind)?;
                tx.execute(
                    "UPDATE blocks SET content_rev=? WHERE block_id=?",
                    params![revision, block],
                )?;
            }
            SetCell {
                document,
                sheet,
                row_run,
                row_off,
                col_run,
                col_off,
                frame,
            } => {
                check_sheet(tx, document, sheet)?;
                let v = frame
                    .as_ref()
                    .map(|b| wenlan_model::parts::decode::<CellInput>(b.as_slice()))
                    .transpose()?;
                spreadsheets::put_cell(
                    tx,
                    sheet,
                    RowId {
                        run: AxisRunId::from_bytes(*row_run)?,
                        offset: *row_off,
                    },
                    ColId {
                        run: AxisRunId::from_bytes(*col_run)?,
                        offset: *col_off,
                    },
                    v.as_ref(),
                )?;
            }
            ReplaceAxisSegment {
                document,
                sheet,
                axis,
                order,
                new_run,
            } => {
                check_sheet(tx, document, sheet)?;
                maintenance::replace_axis_segment(
                    tx, document, sheet, *axis, *order, new_run, revision,
                )?;
            }
            RestoreAxisSegment {
                document,
                sheet,
                axis,
                order,
                old_run,
                first,
            } => {
                check_sheet(tx, document, sheet)?;
                maintenance::restore_axis_segment(
                    tx, document, sheet, *axis, *order, old_run, *first, revision,
                )?;
            }
            SetFieldValue {
                document,
                record,
                field,
                frame,
            } => {
                let v = frame
                    .as_ref()
                    .map(|b| wenlan_model::parts::decode::<wenlan_model::base::Value>(b.as_slice()))
                    .transpose()?;
                spreadsheets::set_record_value(tx, document, record, field, v)?;
            }
            SetSlideObject { document, frame } => presentations::update_object(
                tx,
                document,
                &wenlan_model::parts::decode(frame.as_slice())?,
            )?,
            PositionNode {
                document,
                node,
                x,
                y,
                label,
            } => presentations::position_node(tx, document, node, *x, *y, label)?,
            EditAxis {
                document,
                sheet,
                axis,
                undo,
                frame,
            } => axis::apply(tx, document, sheet, *axis, *undo, frame, revision)?,
            PutProjection { document, row } => projections::put(tx, document, row)?,
            RemoveProjection { document, id } => projections::remove(tx, document, *id)?,
            PutLink { frame } => {
                links::put(tx, ws, &wenlan_model::parts::decode(frame.as_slice())?)?
            }
            RemoveLink { link } => links::remove(tx, ws, *link)?,
        }
        if matches!(
            self,
            PutContent { .. }
                | PutBlock { .. }
                | Splice { .. }
                | SetCell { .. }
                | ReplaceAxisSegment { .. }
                | EditAxis { .. }
                | PutProjection { .. }
                | RemoveProjection { .. }
                | RestoreAxisSegment { .. }
                | SetFieldValue { .. }
                | SetSlideObject { .. }
                | PositionNode { .. }
        ) {
            tx.execute(
                "UPDATE documents SET doc_rev=? WHERE doc_id=?",
                params![revision, document],
            )?;
            tx.execute("UPDATE bindings SET current_doc_rev=?, dirty=1,close_acknowledged=0 WHERE doc_id=?",params![revision,document])?;
        }
        Ok(())
    }
}

fn check_sheet(tx: &Transaction<'_>, doc: &Id, sheet: &Id) -> Result<()> {
    let own: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sheets WHERE doc_id=? AND sheet_id=?)",
        params![doc, sheet],
        |r| r.get(0),
    )?;
    ensure!(own, "sheet belongs to another document");
    Ok(())
}

fn validate_tree(conn: &Connection, ws: Id) -> Result<()> {
    let cycle:bool=conn.query_row("WITH RECURSIVE ok(id) AS (SELECT doc_id FROM documents WHERE ws_id=?1 AND parent_id IS NULL UNION ALL SELECT d.doc_id FROM documents d JOIN ok ON d.parent_id=ok.id WHERE d.ws_id=?1) SELECT (SELECT count(*) FROM ok)!=(SELECT count(*) FROM documents WHERE ws_id=?1)",[ws],|r|r.get(0))?;
    ensure!(!cycle, "document tree has an unknown parent or a cycle");
    let hidden:bool=conn.query_row("WITH RECURSIVE parents(id) AS (SELECT active_doc_id FROM workspaces WHERE ws_id=?1 UNION SELECT d.parent_id FROM documents d JOIN parents p ON d.doc_id=p.id) SELECT EXISTS(SELECT 1 FROM parents p JOIN documents d ON d.doc_id=p.id WHERE d.deleted_at IS NOT NULL)",[ws],|r|r.get(0))?;
    ensure!(!hidden, "active document is in the recycle bin");
    Ok(())
}

#[cfg(test)]
mod journal_tests;
