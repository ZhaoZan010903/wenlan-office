//! Persistent cross-document navigation. A range keeps stable run/offset
//! coordinates in the typed payload; the owner index points to its sheet.
use super::Id;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use wenlan_model::{
    id::DocumentId,
    links::{LocalLink, Target},
    parts,
};

fn rank(conn: &Connection, sheet: Id, axis: i64, run: Id, offset: u32) -> Result<(i64, u32)> {
    Ok(conn
        .query_row(
            "SELECT order_key,?4-first_offset FROM axis_segments
        WHERE sheet_id=?1 AND axis=?2 AND run_id=?3 AND first_offset<=?4 AND ?4<first_offset+count",
            params![sheet, axis, run, offset],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .context("unknown or retired range coordinate")?)
}

fn endpoint(conn: &Connection, ws: Id, target: Target) -> Result<(Option<Id>, u64)> {
    let page = target.page().to_bytes();
    let rev = conn
        .query_row(
            "SELECT doc_rev FROM documents WHERE ws_id=? AND doc_id=?",
            params![ws, page],
            |r| r.get(0),
        )
        .context("link page belongs to another workspace or does not exist")?;
    let (entity, kind) = match target {
        Target::Page(_) => return Ok((None, rev)),
        Target::Block(v) => (v.id.to_bytes(), "block"),
        Target::Record(v) => (v.id.to_bytes(), "record"),
        Target::Node(v) => (v.id.to_bytes(), "node"),
        Target::Edge(v) => (v.id.to_bytes(), "edge"),
        Target::Slide(v) => (v.id.to_bytes(), "slide"),
        Target::SlideObject(v) => {
            let valid:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM slide_objects WHERE doc_id=? AND slide_id=? AND object_id=?)",
                params![page,v.slide.to_bytes(),v.object.to_bytes()],|r|r.get(0))?;
            ensure!(valid, "link object is not on the referenced slide");
            (v.object.to_bytes(), "slide_object")
        }
        Target::Range(v) => {
            let sheet = v.sheet.to_bytes();
            ensure!(
                rank(
                    conn,
                    sheet,
                    0,
                    v.first_row.run.to_bytes(),
                    v.first_row.offset
                )? <= rank(conn, sheet, 0, v.last_row.run.to_bytes(), v.last_row.offset)?
                    && rank(
                        conn,
                        sheet,
                        1,
                        v.first_col.run.to_bytes(),
                        v.first_col.offset
                    )? <= rank(conn, sheet, 1, v.last_col.run.to_bytes(), v.last_col.offset)?,
                "range link has reversed boundaries"
            );
            (sheet, "sheet")
        }
    };
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM entities WHERE doc_id=? AND entity_id=? AND kind=?)",
        params![page, entity, kind],
        |r| r.get(0),
    )?;
    ensure!(exists, "wrong owner or type for link endpoint");
    Ok((Some(entity), rev))
}

pub(super) fn put(tx: &Transaction<'_>, ws: Id, link: &LocalLink) -> Result<()> {
    let (source, _) = endpoint(tx, ws, link.source)?;
    let (target, revision) = endpoint(tx, ws, link.target)?;
    ensure!(
        link.captured_revision.is_none_or(|r| r <= revision),
        "captured link revision is in the future"
    );
    let id = link.id.to_bytes();
    let owner:Option<Id>=tx.query_row("SELECT ws_id FROM documents d JOIN doc_links l ON d.doc_id=l.source_doc WHERE link_id=?",[id],|r|r.get(0)).optional()?;
    ensure!(
        owner.is_none_or(|w| w == ws),
        "link ID is owned by another workspace"
    );
    let mut frame = Vec::new();
    parts::encode(link, &mut frame)?;
    tx.execute("INSERT INTO doc_links(link_id,source_doc,source_anchor,target_doc,target_anchor,kind,captured_rev,payload)
        VALUES(?,?,?,?,?,'navigation',?,?) ON CONFLICT(link_id) DO UPDATE SET source_doc=excluded.source_doc,
        source_anchor=excluded.source_anchor,target_doc=excluded.target_doc,target_anchor=excluded.target_anchor,captured_rev=excluded.captured_rev,payload=excluded.payload",
        params![id,link.source.page().to_bytes(),source,link.target.page().to_bytes(),target,link.captured_revision,frame])?;
    Ok(())
}
pub(super) fn remove(tx: &Transaction<'_>, ws: Id, id: Id) -> Result<()> {
    ensure!(tx.execute("DELETE FROM doc_links WHERE link_id=? AND kind='navigation' AND source_doc IN (SELECT doc_id FROM documents WHERE ws_id=?)",
        params![id,ws])?==1,"unknown link in this workspace");
    Ok(())
}

/// Inspect incoming links, including references to a soft-deleted document.
pub fn incoming(conn: &Connection, page: DocumentId) -> Result<Vec<LocalLink>> {
    let mut query = conn.prepare(
        "SELECT payload FROM doc_links WHERE target_doc=? AND kind='navigation' ORDER BY link_id",
    )?;
    let mut rows = query.query([page.to_bytes()])?;
    let mut links = Vec::new();
    while let Some(row) = rows.next()? {
        links.push(parts::decode(row.get_ref(0)?.as_blob()?)?);
    }
    Ok(links)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::{Change, Database};
    use wenlan_model::{
        document::{Block, BlockContent},
        id::{BlockId, LinkId},
        links::Owned,
    };
    #[test]
    fn link_ownership_and_captured_revision_are_transactional() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut db = Database::open(dir.path().join("data.sqlite"))?;
        let ws = [1; 16];
        let doc = DocumentId::from_bytes([2; 16])?;
        let to = DocumentId::from_bytes([3; 16])?;
        let block = BlockId::from_bytes([4; 16])?;
        db.create_workspace(ws)?;
        let page = |id| Change::CreateDocument {
            id,
            parent: None,
            order: 0,
            title: "文稿".into(),
            now: 0,
        };
        db.commit(
            ws,
            [9; 16],
            0,
            &[
                page(doc.to_bytes()),
                page(to.to_bytes()),
                Change::block(
                    to.to_bytes(),
                    &Block {
                        id: block,
                        parent: None,
                        content: BlockContent::Source("章节".into()),
                    },
                    0,
                )?,
            ],
        )?;
        let mut link = LocalLink {
            id: LinkId::from_bytes([5; 16])?,
            source: Target::Page(doc),
            target: Target::Block(Owned {
                page: to,
                id: block,
            }),
            captured_revision: Some(1),
        };
        let as_change = |link: &LocalLink| -> Result<Change> {
            let mut frame = Vec::new();
            parts::encode(link, &mut frame)?;
            Ok(Change::PutLink { frame })
        };
        db.commit(ws, [6; 16], 1, &[as_change(&link)?])?;
        assert_eq!(incoming(db.connection(), to)?, vec![link.clone()]);
        link.captured_revision = Some(100);
        assert!(db.commit(ws, [7; 16], 2, &[as_change(&link)?]).is_err());
        link.captured_revision = None;
        link.target = Target::Block(Owned {
            page: doc,
            id: block,
        });
        assert!(db.commit(ws, [7; 16], 2, &[as_change(&link)?]).is_err());
        db.commit(
            ws,
            [7; 16],
            2,
            &[Change::RemoveLink {
                link: link.id.to_bytes(),
            }],
        )?;
        assert!(incoming(db.connection(), to)?.is_empty());
        Ok(())
    }
}
