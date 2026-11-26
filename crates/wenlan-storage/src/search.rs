//! Incremental literal search. SQLite supplies candidates, original text supplies
//! the UTF-8 byte offsets. Both are read under the same WAL snapshot.
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{
    collections::{HashSet, VecDeque},
    path::Path,
    sync::mpsc,
    thread,
    time::Duration,
};
use uuid::Uuid;

struct Source {
    table: &'static str,
    key: &'static str,
    doc: &'static str,
    text: &'static str,
    change: &'static str,
}
const CELL_KEY: &str = "unhex(hex(@sheet_id)||hex(@row_run)||printf('%08X',@row_off)||hex(@col_run)||printf('%08X',@col_off))";
const SHEET_DOC: &str = "(SELECT s.doc_id FROM sheets s WHERE s.sheet_id=@sheet_id)";
const SOURCES: &[Source] = &[
    Source {
        table: "documents",
        key: "@doc_id",
        doc: "@doc_id",
        text: "title",
        change: "title",
    },
    Source {
        table: "blocks",
        key: "@block_id",
        doc: "@doc_id",
        text: "",
        change: "content_rev",
    },
    Source {
        table: "base_records",
        key: "@record_id",
        doc: "@doc_id",
        text: "search_text",
        change: "search_text",
    },
    Source {
        table: "slides",
        key: "@slide_id",
        doc: "@doc_id",
        text: "notes",
        change: "notes",
    },
    Source {
        table: "slide_objects",
        key: "@object_id",
        doc: "@doc_id",
        text: "search_text",
        change: "search_text",
    },
    Source {
        table: "canvas_nodes",
        key: "@node_id",
        doc: "@doc_id",
        text: "label",
        change: "label",
    },
    Source {
        table: "canvas_edges",
        key: "@edge_id",
        doc: "@doc_id",
        text: "label",
        change: "label",
    },
    Source {
        table: "pdf_annotations",
        key: "@annotation_id",
        doc: "@doc_id",
        text: "search_text",
        change: "search_text",
    },
    Source {
        table: "cells",
        key: CELL_KEY,
        doc: SHEET_DOC,
        text: "search_text",
        change: "search_text",
    },
    Source {
        table: "sheet_objects",
        key: "@object_id",
        doc: SHEET_DOC,
        text: "search_text",
        change: "search_text",
    },
];
/// All interpolated identifiers are compile-time schema constants.
pub(crate) fn install_triggers(db: &Connection) -> rusqlite::Result<()> {
    for s in SOURCES {
        let update = format!("UPDATE OF {}", s.change);
        for (suffix, timing, row) in [
            ("i", "AFTER INSERT", "NEW."),
            ("u", &format!("AFTER {update}"), "NEW."),
            ("d", "BEFORE DELETE", "OLD."),
        ] {
            let key = s.key.replace('@', row);
            let doc = s.doc.replace('@', row);
            db.execute_batch(&format!("CREATE TRIGGER idx_{table}_{suffix} {timing} ON {table} BEGIN
                INSERT INTO index_queue(kind,entity_id,doc_id,requested_rev)
                SELECT '{table}',{key},{doc},COALESCE((SELECT doc_rev FROM documents WHERE doc_id={doc}),0) WHERE {doc} IS NOT NULL
                ON CONFLICT(kind,entity_id) DO UPDATE SET doc_id=excluded.doc_id, requested_rev=excluded.requested_rev;
                END;",table=s.table))?;
        }
    }
    for (name, event, row) in [
        ("i", "AFTER INSERT", "NEW"),
        ("d", "BEFORE DELETE", "OLD"),
        ("u", "AFTER UPDATE", "NEW"),
    ] {
        db.execute_batch(&format!(
            "CREATE TRIGGER idx_piece_{name} {event} ON text_pieces BEGIN
            INSERT INTO index_queue SELECT 'blocks',{row}.block_id,b.doc_id,d.doc_rev
            FROM blocks b JOIN documents d USING(doc_id) WHERE b.block_id={row}.block_id
            ON CONFLICT(kind,entity_id) DO UPDATE SET requested_rev=excluded.requested_rev; END;"
        ))?;
    }
    Ok(())
}

fn fold(c: char) -> std::char::ToLowercase {
    let c = match c {
        '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap(),
        '　' => ' ',
        other => other,
    };
    c.to_lowercase()
}
fn index_char(c: char) -> char {
    if c == '\0' { ' ' } else { c }
}

/// Keys are the canonical 16-byte entity ID, or (sheet,row run,row offset,
/// column run,column offset) in big-endian order for sparse cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub document: Uuid,
    pub kind: String,
    pub entity: Vec<u8>,
    pub start_byte: u64,
    pub end_byte: u64,
    pub revision: i64,
}

/// The visitor can stop after filling the requested page of results.
fn visit(
    db: &Connection,
    kind: &str,
    key: &[u8],
    mut visitor: impl FnMut(&str) -> Result<bool>,
) -> Result<()> {
    let s = SOURCES
        .iter()
        .find(|s| s.table == kind)
        .context("unknown search source")?;
    if kind == "blocks" {
        let mut stmt=db.prepare_cached("SELECT substr(c.data,p.start_byte+1,p.byte_len)
          FROM text_pieces p JOIN text_chunks c USING(chunk_id) WHERE p.block_id=? ORDER BY p.piece_key")?;
        let mut rows = stmt.query([key])?;
        while let Some(row) = rows.next()? {
            if !visitor(std::str::from_utf8(row.get_ref(0)?.as_blob()?)?)? {
                break;
            }
        }
    } else if kind == "cells" {
        ensure!(key.len() == 56, "damaged cell search key");
        let row = i64::from(u32::from_be_bytes(key[32..36].try_into()?));
        let col = i64::from(u32::from_be_bytes(key[52..56].try_into()?));
        let mut stmt=db.prepare_cached("SELECT search_text FROM cells WHERE sheet_id=? AND row_run=? AND row_off=? AND col_run=? AND col_off=? AND EXISTS(SELECT 1 FROM axis_segments WHERE sheet_id=cells.sheet_id AND axis=0 AND run_id=cells.row_run AND cells.row_off>=first_offset AND cells.row_off<first_offset+count) AND EXISTS(SELECT 1 FROM axis_segments WHERE sheet_id=cells.sheet_id AND axis=1 AND run_id=cells.col_run AND cells.col_off>=first_offset AND cells.col_off<first_offset+count)")?;
        let mut rows = stmt.query(params![&key[..16], &key[16..32], row, &key[36..52], col])?;
        if let Some(r) = rows.next()? {
            visitor(r.get_ref(0)?.as_str()?)?;
        }
    } else {
        let sql = format!("SELECT {} FROM {} WHERE {}=?", s.text, s.table, &s.key[1..]);
        let mut stmt = db.prepare_cached(&sql)?;
        let mut rows = stmt.query([key])?;
        if let Some(r) = rows.next()? {
            visitor(r.get_ref(0)?.as_str()?)?;
        }
    }
    Ok(())
}

const FRAGMENT: usize = 2048;
fn reindex(db: &Connection, kind: &str, key: &[u8], doc: &[u8], rev: i64) -> Result<()> {
    db.execute(
        "DELETE FROM search_units WHERE kind=? AND entity_id=?",
        params![kind, key],
    )?;
    db.execute(
        "DELETE FROM search_short WHERE kind=? AND entity_id=?",
        params![kind, key],
    )?;
    let mut fragment = String::new();
    let mut tail = VecDeque::with_capacity(2);
    let mut terms = HashSet::new();
    let mut part = 0;
    let mut count = 0;
    let mut units = db.prepare_cached(
        "INSERT INTO search_units(kind,entity_id,doc_id,part,revision,folded) VALUES(?,?,?,?,?,?)",
    )?;
    let mut short = db.prepare_cached(
        "INSERT OR IGNORE INTO search_short(term,kind,entity_id,doc_id) VALUES (?,?,?,?)",
    )?;
    let mut flush = |frag: &str, terms: &mut HashSet<String>| -> Result<()> {
        units.execute(params![kind, key, doc, part, rev, frag])?;
        for term in terms.drain() {
            short.execute(params![term, kind, key, doc])?;
        }
        part += 1;
        Ok(())
    };
    visit(db, kind, key, |text| {
        for c in text.chars().flat_map(fold).map(index_char) {
            fragment.push(c);
            terms.insert(c.to_string());
            if let Some(&prev) = tail.back() {
                terms.insert([prev, c].iter().collect());
            }
            if tail.len() == 2 {
                tail.pop_front();
            }
            tail.push_back(c);
            count += 1;
            if count == FRAGMENT {
                flush(&fragment, &mut terms)?;
                fragment.clear();
                fragment.extend(tail.iter());
                count = 0;
            }
        }
        Ok(true)
    })?;
    if count > 0 {
        flush(&fragment, &mut terms)?;
    }
    Ok(())
}

/// Index at most `limit` changed entities, each in its own atomic transaction.
pub fn index_pending(db: &mut Connection, limit: usize) -> Result<usize> {
    for n in 0..limit {
        if !db.query_row("SELECT EXISTS(SELECT 1 FROM index_queue)", [], |r| {
            r.get::<_, bool>(0)
        })? {
            return Ok(n);
        }
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let next = tx
            .query_row(
                "SELECT q.kind,q.entity_id,q.doc_id,coalesce(d.doc_rev,q.requested_rev)
          FROM index_queue q LEFT JOIN documents d USING(doc_id) LIMIT 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Vec<u8>>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((kind, key, doc, rev)) = next else {
            return Ok(n);
        };
        reindex(&tx, &kind, &key, &doc, rev)?;
        tx.execute(
            "DELETE FROM index_queue WHERE kind=? AND entity_id=?",
            params![kind, key],
        )?;
        tx.commit()?;
    }
    Ok(limit)
}

const VISIBLE: &str = "WITH RECURSIVE visible(doc_id,doc_rev) AS (
 SELECT doc_id,doc_rev FROM documents WHERE ws_id=?1 AND parent_id IS NULL AND deleted_at IS NULL
 UNION ALL SELECT d.doc_id,d.doc_rev FROM documents d JOIN visible v ON v.doc_id=d.parent_id
 WHERE d.ws_id=?1 AND d.deleted_at IS NULL)";
/// Literal matching with full-width ASCII and Unicode lowercase folding.
pub fn search(db: &mut Connection, workspace: Uuid, query: &str, limit: usize) -> Result<Vec<Hit>> {
    ensure!(!query.is_empty(), "empty search query");
    if limit == 0 {
        return Ok(Vec::new());
    }
    let needle: Vec<_> = query.chars().flat_map(fold).collect();
    let mut prefix = vec![0; needle.len()];
    for i in 1..needle.len() {
        let mut j = prefix[i - 1];
        while j > 0 && needle[i] != needle[j] {
            j = prefix[j - 1];
        }
        if needle[i] == needle[j] {
            j += 1;
        }
        prefix[i] = j;
    }
    let term: String = needle.iter().take(3).copied().map(index_char).collect();
    let (indexed, param) = if needle.len() >= 3 {
        (
            "SELECT u.kind,u.entity_id,u.doc_id FROM search_fts f JOIN search_units u ON u.rowid=f.rowid WHERE search_fts MATCH ?2",
            format!("\"{}\"", term.replace('"', "\"\"")),
        )
    } else {
        (
            "SELECT kind,entity_id,doc_id FROM search_short WHERE term=?2",
            term,
        )
    };
    let sql = format!(
        "{VISIBLE}, candidates AS ({indexed} UNION SELECT kind,entity_id,doc_id FROM index_queue)
        SELECT kind,entity_id,c.doc_id,v.doc_rev FROM candidates c JOIN visible v USING(doc_id)
        ORDER BY c.doc_id,kind,entity_id"
    );
    let tx = db.transaction()?;
    let mut stmt = tx.prepare(&sql)?;
    let mut rows = stmt.query(params![workspace.as_bytes(), param])?;
    let mut hits = Vec::new();
    while let Some(r) = rows.next()? {
        let kind = r.get_ref(0)?.as_str()?;
        let key = r.get_ref(1)?.as_blob()?;
        let doc = Uuid::from_slice(r.get_ref(2)?.as_blob()?)?;
        let revision = r.get(3)?;
        let mut starts = VecDeque::new();
        let (mut matched, mut offset) = (0usize, 0u64);
        visit(&tx, kind, key, |text| {
            for c in text.chars() {
                let end = offset + c.len_utf8() as u64;
                for v in fold(c) {
                    if starts.len() == needle.len() {
                        starts.pop_front();
                    }
                    starts.push_back(offset);
                    while matched > 0 && v != needle[matched] {
                        matched = prefix[matched - 1];
                    }
                    if v == needle[matched] {
                        matched += 1;
                    }
                    if matched == needle.len() {
                        hits.push(Hit {
                            document: doc,
                            kind: kind.into(),
                            entity: key.into(),
                            start_byte: starts[0],
                            end_byte: end,
                            revision,
                        });
                        if hits.len() == limit {
                            return Ok(false);
                        }
                        matched = prefix[matched - 1];
                    }
                }
                offset = end;
            }
            Ok(true)
        })?;
        if hits.len() == limit {
            break;
        }
    }
    Ok(hits)
}

impl Hit {
    pub fn is_current(&self, db: &Connection, workspace: Uuid) -> Result<bool> {
        Ok(db.query_row(
            &format!(
                "{VISIBLE} SELECT EXISTS(SELECT 1 FROM visible WHERE doc_id=?2 AND doc_rev=?3)"
            ),
            params![
                workspace.as_bytes(),
                self.document.as_bytes(),
                self.revision
            ],
            |r| r.get(0),
        )?)
    }
}

pub struct IndexWorker {
    stop: mpsc::Sender<()>,
    thread: Option<thread::JoinHandle<Result<()>>>,
}
impl IndexWorker {
    pub fn start(path: impl AsRef<Path>) -> Result<Self> {
        let mut db = crate::database::Database::open(path.as_ref())?;
        let (stop, rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("wenlan-search".into())
            .spawn(move || {
                loop {
                    let n = match index_pending(db.connection_mut(), 8) {
                        Ok(n) => n,
                        Err(e)
                            if matches!(
                                e.downcast_ref::<rusqlite::Error>()
                                    .and_then(|err| err.sqlite_error_code()),
                                Some(
                                    rusqlite::ErrorCode::DatabaseBusy
                                        | rusqlite::ErrorCode::DatabaseLocked
                                )
                            ) =>
                        {
                            0
                        }
                        Err(e) => return Err(e),
                    };
                    let delay = if n == 8 {
                        Duration::ZERO
                    } else {
                        Duration::from_millis(100)
                    };
                    match rx.recv_timeout(delay) {
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        _ => break,
                    }
                }
                Ok(())
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }
    pub fn shutdown(mut self) -> Result<()> {
        let _ = self.stop.send(());
        match self.thread.take().unwrap().join() {
            Ok(result) => result,
            Err(_) => bail!("search worker panicked"),
        }
    }
}
impl Drop for IndexWorker {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
