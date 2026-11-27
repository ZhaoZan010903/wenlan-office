use super::{Id, read_block_text, replace_block_text};
use super::{presentations, spreadsheets};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, Transaction, params};
use wenlan_model::document::{Block, BlockContent, Document, TextRun};
use wenlan_model::id::BlockId;
use wenlan_model::{Validate, parts, workspace::PageContent};

pub(crate) fn packed<T: parts::Part>(part: &T) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    parts::encode(part, &mut bytes)?;
    Ok(bytes)
}

pub(super) fn entity(tx: &Transaction<'_>, doc: &Id, id: &Id, kind: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO entities(entity_id,doc_id,kind) VALUES(?,?,?)",
        params![id, doc, kind],
    )?;
    Ok(())
}

pub(super) fn payloads<T: parts::Part>(conn: &Connection, sql: &str, id: &Id) -> Result<Vec<T>> {
    let mut q = conn.prepare(sql)?;
    let mut rows = q.query([id])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push(parts::decode::<T>(row.get_ref(0)?.as_blob()?)?);
    }
    Ok(out)
}

fn runs_mut(content: &mut BlockContent) -> Option<&mut [TextRun]> {
    match content {
        BlockContent::Paragraph(r)
        | BlockContent::Quote(r)
        | BlockContent::Bullet(r)
        | BlockContent::Numbered(r) => Some(r),
        BlockContent::Heading(v) => Some(&mut v.runs),
        BlockContent::Task(v) => Some(&mut v.runs),
        _ => None,
    }
}

pub fn put_block(
    tx: &Transaction<'_>,
    doc: &Id,
    b: &Block,
    order: i64,
    revision: i64,
) -> Result<()> {
    let id = b.id.to_bytes();
    let mut attrs = b.content.clone();
    let kind = match &attrs {
        BlockContent::Paragraph(_) => "paragraph",
        BlockContent::Heading(_) => "heading",
        BlockContent::Quote(_) => "quote",
        BlockContent::Bullet(_) => "bullet",
        BlockContent::Numbered(_) => "numbered",
        BlockContent::Task(_) => "task",
        BlockContent::Code(_) => "code",
        BlockContent::Image(_) => "image",
        BlockContent::ChildPage(_) => "child_page",
        BlockContent::Source(_) => "source",
    };
    let mut spans = Vec::new();
    let text = if let Some(runs) = runs_mut(&mut attrs) {
        let mut text = String::new();
        for run in runs {
            spans.push(run.text.len() as i64);
            text.push_str(&run.text);
            run.text.clear();
        }
        text
    } else {
        match &mut attrs {
            BlockContent::Code(v) => std::mem::take(&mut v.source),
            BlockContent::Source(s) => std::mem::take(s),
            BlockContent::Image(i) => std::mem::take(&mut i.alt),
            _ => String::new(),
        }
    };
    tx.execute("INSERT INTO entities(entity_id,doc_id,kind) VALUES(?,?,'block') ON CONFLICT(entity_id) DO NOTHING",params![id,doc])?;
    let owns: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM entities WHERE entity_id=? AND doc_id=? AND kind='block')",
        params![id, doc],
        |r| r.get(0),
    )?;
    ensure!(owns, "block ID belongs to another document or kind");
    tx.execute("INSERT INTO blocks(block_id,doc_id,parent_block_id,order_key,kind,attrs,content_rev) VALUES(?,?,?,?,?,?,?) ON CONFLICT(block_id) DO UPDATE SET parent_block_id=excluded.parent_block_id,order_key=excluded.order_key,kind=excluded.kind,attrs=excluded.attrs,content_rev=excluded.content_rev",
        params![id,doc,b.parent.map(|x|x.to_bytes()),order,kind,packed(&attrs)?,revision])?;
    replace_block_text(tx, &id, &text)?;
    tx.execute("DELETE FROM block_page_targets WHERE block_id=?", [id])?;
    if let BlockContent::ChildPage(target) = b.content {
        tx.execute("INSERT INTO block_page_targets(block_id,doc_id,ws_id,target_doc) SELECT ?,doc_id,ws_id,? FROM documents WHERE doc_id=?",params![id,target.to_bytes(),doc])?;
    }
    tx.execute("DELETE FROM block_spans WHERE block_id=?", [id])?;
    for (pos, len) in spans.iter().enumerate() {
        tx.execute(
            "INSERT INTO block_spans VALUES(?,?,?)",
            params![id, pos as i64, len],
        )?;
    }
    Ok(())
}

fn document(conn: &Connection, doc: &Id) -> Result<Document> {
    let mut q=conn.prepare("SELECT block_id,parent_block_id,attrs FROM blocks WHERE doc_id=? ORDER BY order_key,block_id")?;
    let mut rows = q.query([doc])?;
    let mut blocks = Vec::new();
    while let Some(row) = rows.next()? {
        let id: Id = row.get(0)?;
        let parent: Option<Id> = row.get(1)?;
        let attrs = row.get_ref(2)?.as_blob()?;
        let text = read_block_text(conn, &id)?;
        let mut content = if attrs.is_empty() {
            BlockContent::Source(String::new())
        } else {
            parts::decode::<BlockContent>(attrs)?
        };
        if let Some(runs) = runs_mut(&mut content) {
            let mut spans =
                conn.prepare("SELECT byte_len FROM block_spans WHERE block_id=? ORDER BY ordinal")?;
            let lengths = spans
                .query_map([id], |r| r.get::<_, usize>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            ensure!(
                lengths.len() == runs.len(),
                "stored text run count mismatch"
            );
            let mut pos = 0usize;
            for (run, length) in runs.iter_mut().zip(lengths) {
                let end = pos.checked_add(length).context("span length overflow")?;
                run.text = text
                    .get(pos..end)
                    .context("invalid rich text boundary")?
                    .into();
                pos = end;
            }
            ensure!(pos == text.len(), "unassigned rich text");
        } else {
            match &mut content {
                BlockContent::Code(c) => c.source = text,
                BlockContent::Source(s) => *s = text,
                BlockContent::Image(i) => i.alt = text,
                _ => ensure!(text.is_empty(), "text on non-text block"),
            }
        }
        blocks.push(Block {
            id: BlockId::from_bytes(id)?,
            parent: parent.map(BlockId::from_bytes).transpose()?,
            content,
        });
    }
    Ok(Document { blocks })
}

pub fn content_kind(content: &PageContent) -> &'static str {
    match content {
        PageContent::Document(_) => "document",
        PageContent::Spreadsheet(_) => "spreadsheet",
        PageContent::Database(_) => "database",
        PageContent::Presentation(_) => "presentation",
        PageContent::Board(_) => "board",
    }
}

/// Full aggregate import or replacement. Normal edits use the individual row/field operations.
pub fn put_page_content(
    tx: &Transaction<'_>,
    doc_id: &Id,
    content: &PageContent,
    revision: i64,
) -> Result<()> {
    content.validate()?;
    let old: i64 = tx.query_row(
        "SELECT doc_rev FROM documents WHERE doc_id=?",
        [doc_id],
        |r| r.get(0),
    )?;
    ensure!(revision >= old, "stale document content");
    // A bulk import can update intact sheets. Changing an existing sequence
    // requires an axis operation so evicted offsets retain their history.
    let mut sheets = tx.prepare("SELECT sheet_id FROM sheets WHERE doc_id=?")?;
    for row in sheets.query_map([doc_id], |r| r.get::<_, Id>(0))? {
        let sheet = row?;
        let keep = if let PageContent::Spreadsheet(book) = content {
            book.sheets.iter().find(|s| s.id.to_bytes() == sheet)
        } else {
            None
        };
        if let Some(s) = keep {
            ensure!(
                spreadsheets::read_axis(tx, &sheet, 0)? == s.rows
                    && spreadsheets::read_axis(tx, &sheet, 1)? == s.columns,
                "change an existing axis with incremental operations"
            );
        } else {
            tx.execute(
                "INSERT OR IGNORE INTO retired_runs SELECT run_id FROM axis_runs WHERE sheet_id=?",
                [sheet],
            )?;
        }
    }
    let history:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM axis_heads h JOIN sheets s ON s.sheet_id=h.sheet_id WHERE s.doc_id=?1) OR EXISTS(SELECT 1 FROM axis_pins p JOIN axis_runs a ON a.run_id=p.run_id WHERE a.doc_id=?1)",[doc_id],|r|r.get(0))?;
    ensure!(
        !history,
        "whole content replacement would detach axis geometry, pins or history"
    );
    let protected:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sheets s WHERE s.doc_id=?1 AND (EXISTS(SELECT 1 FROM sheet_ranges r WHERE r.sheet_id=s.sheet_id) OR EXISTS(SELECT 1 FROM sheet_objects o WHERE o.sheet_id=s.sheet_id) OR EXISTS(SELECT 1 FROM formula_defs f WHERE f.sheet_id=s.sheet_id))) OR EXISTS(SELECT 1 FROM axis_tombstones WHERE doc_id=?1) OR EXISTS(SELECT 1 FROM anchors WHERE doc_id=?1)",[doc_id],|r|r.get(0))?;
    ensure!(
        !protected,
        "whole-document replacement would remove retained objects or undo anchors; use an incremental edit"
    );
    // Delete only the native model projection. Foreign package data, PDF objects, and links
    // are independent and must survive a content replacement. Deferred incoming links are
    // rechecked when the transaction ends so a removed external target cannot silently dangle.
    tx.execute("DELETE FROM entities WHERE doc_id=? AND kind IN ('block','sheet','axis','field','option','record','view','master','slide','slide_object','effect','group','node','port','edge','stroke')",[doc_id])?;
    for table in ["workbooks", "bases", "decks"] {
        tx.execute(&format!("DELETE FROM {table} WHERE doc_id=?"), [doc_id])?;
    }
    tx.execute(
        "UPDATE documents SET kind=?,doc_rev=? WHERE doc_id=?",
        params![content_kind(content), revision, doc_id],
    )?;
    match content {
        PageContent::Document(v) => {
            for (idx, b) in v.blocks.iter().enumerate() {
                put_block(tx, doc_id, b, idx as i64, revision)?;
            }
        }
        PageContent::Spreadsheet(v) => spreadsheets::put_book(tx, doc_id, v)?,
        PageContent::Database(v) => spreadsheets::put_base(tx, doc_id, v)?,
        PageContent::Presentation(v) => presentations::put_deck(tx, doc_id, v)?,
        PageContent::Board(v) => presentations::put_board(tx, doc_id, v)?,
    }
    Ok(())
}

pub fn read_page_content(conn: &Connection, doc_id: &Id) -> Result<PageContent> {
    if conn.is_autocommit() {
        let tx = conn.unchecked_transaction()?;
        let content = read_page_content(&tx, doc_id)?;
        tx.commit()?;
        return Ok(content);
    }
    let kind: String =
        conn.query_row("SELECT kind FROM documents WHERE doc_id=?", [doc_id], |r| {
            r.get(0)
        })?;
    let content = match kind.as_str() {
        "document" => PageContent::Document(document(conn, doc_id)?),
        "spreadsheet" => PageContent::Spreadsheet(spreadsheets::book(conn, doc_id)?),
        "database" => PageContent::Database(spreadsheets::base(conn, doc_id)?),
        "presentation" => PageContent::Presentation(presentations::deck(conn, doc_id)?),
        "board" => PageContent::Board(presentations::board(conn, doc_id)?),
        _ => bail!("unknown document kind {kind}"),
    };
    content.validate()?;
    if let PageContent::Document(d) = &content {
        for block in &d.blocks {
            if let BlockContent::ChildPage(target) = block.content {
                let exists:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM block_page_targets t JOIN documents d ON d.ws_id=t.ws_id AND d.doc_id=t.target_doc WHERE t.block_id=? AND t.doc_id=? AND t.target_doc=?)",params![block.id.to_bytes(),doc_id,target.to_bytes()],|r|r.get(0))?;
                ensure!(exists, "unresolved child-page reference");
            }
        }
    }
    Ok(content)
}

pub(super) fn adjust_spans(
    tx: &Transaction<'_>,
    block: &Id,
    start: u64,
    removed: u64,
    inserted: u64,
    kind: &str,
) -> Result<()> {
    let end = start.checked_add(removed).context("text range overflow")?;
    let mut stmt =
        tx.prepare("SELECT ordinal,byte_len FROM block_spans WHERE block_id=? ORDER BY ordinal")?;
    let spans = stmt
        .query_map([block], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut pos = 0;
    let mut inherited = false;
    for (idx, len) in &spans {
        let next: u64 = pos + len;
        let cut = next.min(end).saturating_sub(pos.max(start));
        let mut new_len = len - cut;
        if !inherited && start <= next {
            new_len += inserted;
            inherited = true;
        }
        if new_len != *len {
            tx.execute(
                "UPDATE block_spans SET byte_len=? WHERE block_id=? AND ordinal=?",
                params![new_len, block, idx],
            )?;
        }
        pos = next;
    }
    if spans.is_empty()
        && inserted > 0
        && matches!(
            kind,
            "paragraph" | "quote" | "bullet" | "numbered" | "heading" | "task"
        )
    {
        let bytes: Vec<u8> =
            tx.query_row("SELECT attrs FROM blocks WHERE block_id=?", [block], |r| {
                r.get(0)
            })?;
        let mut attrs = parts::decode::<BlockContent>(bytes.as_slice())?;
        let runs = match &mut attrs {
            BlockContent::Paragraph(r)
            | BlockContent::Quote(r)
            | BlockContent::Bullet(r)
            | BlockContent::Numbered(r) => r,
            BlockContent::Heading(v) => &mut v.runs,
            BlockContent::Task(v) => &mut v.runs,
            _ => bail!("rich text type mismatch"),
        };
        ensure!(runs.is_empty(), "missing rich text spans");
        runs.push(TextRun::default());
        tx.execute(
            "UPDATE blocks SET attrs=? WHERE block_id=?",
            params![packed(&attrs)?, block],
        )?;
        tx.execute(
            "INSERT INTO block_spans VALUES(?,0,?)",
            params![block, inserted],
        )?;
    }
    tx.execute("UPDATE anchors SET text_position=CASE WHEN text_position<?1 THEN text_position WHEN text_position>?2 THEN text_position-?3+?4 WHEN affinity=1 THEN ?1+?4 ELSE ?1 END WHERE block_id=?5 AND text_position>=?1",params![start,end,removed,inserted,block])?;
    Ok(())
}
