//! Local references keep stable object identities and may remember the revision last captured.
use crate::ModelError;
use crate::codec::{Decoder, Wire};
use crate::id::{
    AxisRunId, BlockId, DocumentId, EdgeId, LinkId, NodeId, RecordId, SheetId, SlideId,
    SlideObjectId,
};
use crate::sheet::{Axis, ColId, RowId, Sheet};
use crate::workspace::{Page, PageContent};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Owned<T> {
    pub page: DocumentId,
    pub id: T,
}

impl<T: Wire> Wire for Owned<T> {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        self.page.write_to(w)?;
        self.id.write_to(w)
    }

    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            page: DocumentId::read_from(r)?,
            id: T::read_from(r)?,
        })
    }
}

/// Inclusive logical rectangle in the current sheet. Boundary cells may be empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SheetRange {
    pub page: DocumentId,
    pub sheet: SheetId,
    pub first_row: RowId,
    pub first_col: ColId,
    pub last_row: RowId,
    pub last_col: ColId,
}
wire_struct!(SheetRange {
    page,
    sheet,
    first_row,
    first_col,
    last_row,
    last_col
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SlideObjectRef {
    pub page: DocumentId,
    pub slide: SlideId,
    pub object: SlideObjectId,
}
wire_struct!(SlideObjectRef {
    page,
    slide,
    object
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Page(DocumentId),
    Block(Owned<BlockId>),
    Range(SheetRange),
    Record(Owned<RecordId>),
    Node(Owned<NodeId>),
    Edge(Owned<EdgeId>),
    Slide(Owned<SlideId>),
    SlideObject(SlideObjectRef),
}
wire_variants!(Target {
    Page(DocumentId)=0, Block(Owned<BlockId>)=1, Range(SheetRange)=2,
    Record(Owned<RecordId>)=3, Node(Owned<NodeId>)=4, Edge(Owned<EdgeId>)=5,
    Slide(Owned<SlideId>)=6, SlideObject(SlideObjectRef)=7,
});

impl Target {
    pub const fn page(self) -> DocumentId {
        match self {
            Self::Page(id) => id,
            Self::Block(v) => v.page,
            Self::Range(v) => v.page,
            Self::Record(v) => v.page,
            Self::Node(v) => v.page,
            Self::Edge(v) => v.page,
            Self::Slide(v) => v.page,
            Self::SlideObject(v) => v.page,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalLink {
    pub id: LinkId,
    pub source: Target,
    pub target: Target,
    /// Revision of the target page when its content was last captured.
    pub captured_revision: Option<u64>,
}
wire_struct!(LocalLink {
    id,
    source,
    target,
    captured_revision
});

pub(crate) fn validate_links(
    links: &[LocalLink],
    pages: &BTreeMap<DocumentId, &Page>,
) -> Result<(), ModelError> {
    // Store only referenced endpoints. A popular anchor is checked once, and
    // entities belonging to an unrelated page need no second validation pass.
    let mut requests = BTreeMap::<DocumentId, BTreeSet<Target>>::new();
    for link in links {
        for anchor in [link.source, link.target] {
            let page = pages
                .get(&anchor.page())
                .ok_or_else(|| ModelError::new("local link page is missing"))?;
            if anchor == link.target
                && link
                    .captured_revision
                    .is_some_and(|rev| rev > page.revision)
            {
                return Err(ModelError::new(
                    "local link captures a future target revision",
                ));
            }
            if !matches!(anchor, Target::Page(_)) {
                requests.entry(page.id).or_default().insert(anchor);
            }
        }
    }
    for (page_id, mut wanted) in requests {
        let page = pages[&page_id];
        match &page.content {
            PageContent::Document(document) => {
                for block in &document.blocks {
                    wanted.remove(&Target::Block(Owned {
                        page: page_id,
                        id: block.id,
                    }));
                }
            }
            PageContent::Database(base) => {
                for record in &base.records {
                    wanted.remove(&Target::Record(Owned {
                        page: page_id,
                        id: record.id,
                    }));
                }
            }
            PageContent::Board(board) => {
                for node in &board.nodes {
                    wanted.remove(&Target::Node(Owned {
                        page: page_id,
                        id: node.id,
                    }));
                }
                for edge in &board.edges {
                    wanted.remove(&Target::Edge(Owned {
                        page: page_id,
                        id: edge.id,
                    }));
                }
            }
            PageContent::Presentation(deck) => {
                for slide in &deck.slides {
                    wanted.remove(&Target::Slide(Owned {
                        page: page_id,
                        id: slide.id,
                    }));
                    for obj in &slide.objects {
                        wanted.remove(&Target::SlideObject(SlideObjectRef {
                            page: page_id,
                            slide: slide.id,
                            object: obj.id,
                        }));
                    }
                }
            }
            PageContent::Spreadsheet(book) => {
                let mut by_sheet = BTreeMap::<SheetId, Vec<SheetRange>>::new();
                for &anchor in &wanted {
                    let Target::Range(range) = anchor else {
                        return Err(ModelError::new("local anchor has wrong page type"));
                    };
                    by_sheet.entry(range.sheet).or_default().push(range);
                }
                for sheet in &book.sheets {
                    if let Some(ranges) = by_sheet.remove(&sheet.id) {
                        validate_ranges(sheet, &ranges)?;
                    }
                }
                if !by_sheet.is_empty() {
                    return Err(ModelError::new("linked sheet is missing"));
                }
                continue;
            }
        }
        if !wanted.is_empty() {
            return Err(ModelError::new(
                "local anchor is absent or has a different owner or type",
            ));
        }
    }
    Ok(())
}

// The page was validated before its anchors. Iterate the ordered axis segments
// once and resolve just the requested identities, including hidden rows/columns.
fn endpoint_ranks(
    axis: &Axis,
    endpoints: impl Iterator<Item = (AxisRunId, u32)>,
) -> Result<BTreeMap<(AxisRunId, u32), u32>, ModelError> {
    let wanted: BTreeSet<_> = endpoints.collect();
    let mut ranks = BTreeMap::new();
    let mut origin = 0u32;
    for seg in &axis.segments {
        let end = seg
            .first
            .checked_add(seg.length)
            .ok_or_else(|| ModelError::new("axis interval overflow"))?;
        for &(run, offset) in wanted.range((seg.run, seg.first)..(seg.run, end)) {
            let rank = origin
                .checked_add(offset - seg.first)
                .ok_or_else(|| ModelError::new("axis rank overflow"))?;
            ranks.insert((run, offset), rank);
        }
        origin = origin
            .checked_add(seg.length)
            .ok_or_else(|| ModelError::new("axis rank overflow"))?;
    }
    if ranks.len() != wanted.len() {
        return Err(ModelError::new(
            "linked range endpoint does not belong to the active axis",
        ));
    }
    Ok(ranks)
}

fn validate_ranges(sheet: &Sheet, ranges: &[SheetRange]) -> Result<(), ModelError> {
    let rows = endpoint_ranks(
        &sheet.rows,
        ranges
            .iter()
            .flat_map(|r| [r.first_row, r.last_row])
            .map(|r| (r.run, r.offset)),
    )?;
    let cols = endpoint_ranks(
        &sheet.columns,
        ranges
            .iter()
            .flat_map(|r| [r.first_col, r.last_col])
            .map(|c| (c.run, c.offset)),
    )?;
    for r in ranges {
        if rows[&(r.first_row.run, r.first_row.offset)] > rows[&(r.last_row.run, r.last_row.offset)]
            || cols[&(r.first_col.run, r.first_col.offset)]
                > cols[&(r.last_col.run, r.last_col.offset)]
        {
            return Err(ModelError::new("local sheet range endpoints are reversed"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Block, BlockContent, Document};
    use crate::id::WorkspaceId;
    use crate::sheet::{Address, Workbook};
    use crate::workspace::Workspace;
    use crate::{Validate, decode, encode};

    fn doc(n: u128) -> DocumentId {
        DocumentId::from_u128(n).unwrap()
    }

    #[test]
    fn rename_move_soft_delete_and_roundtrip_preserve_local_refs() {
        let source = doc(1);
        let target = doc(2);
        let bid = BlockId::from_u128(3).unwrap();
        let mut ws = Workspace::new(WorkspaceId::from_u128(4).unwrap());
        let src = Page::new(
            source,
            "总览",
            PageContent::Document(Document::default()),
            0,
        );
        let mut dst = Page::new(
            target,
            "科目",
            PageContent::Document(Document {
                blocks: vec![Block {
                    id: bid,
                    parent: None,
                    content: BlockContent::Paragraph(vec![]),
                }],
            }),
            0,
        );
        dst.revision = 2;
        ws.revision = 3;
        ws.pages = vec![src, dst];
        let link = LocalLink {
            id: LinkId::from_u128(5).unwrap(),
            source: Target::Page(source),
            target: Target::Block(Owned {
                page: target,
                id: bid,
            }),
            captured_revision: Some(1),
        };
        ws.links.push(link.clone());
        ws.move_page(target, Some(source)).unwrap();
        ws.pages[1].title = "修订科目".into();
        ws.pages[1].deleted_at = Some(0);
        let mut buf = Vec::new();
        encode(&ws, &mut buf).unwrap();
        let restored: Workspace = decode(&buf[..]).unwrap();
        assert_eq!(restored.links, [link]);
        assert_eq!(restored.pages[1].parent, Some(source));
        ws.links[0].captured_revision = Some(3);
        assert!(ws.validate().is_err());
        ws.links[0].captured_revision = None;
        ws.links[0].target = Target::Node(Owned {
            page: target,
            id: NodeId::from_u128(bid.get()).unwrap(),
        });
        assert!(ws.validate().is_err());
        ws.links[0].target = Target::Block(Owned {
            page: source,
            id: bid,
        });
        assert!(ws.validate().is_err());
    }

    #[test]
    fn range_targets_allow_implicit_cells_and_check_both_axis_owners_and_order() {
        let page_id = doc(10);
        let sheet = Sheet::new(
            SheetId::from_u128(11).unwrap(),
            "经费",
            AxisRunId::from_u128(12).unwrap(),
            AxisRunId::from_u128(13).unwrap(),
        )
        .unwrap();
        let (first_row, first_col) = sheet.ids_at(Address::new(3, 4).unwrap()).unwrap();
        let (last_row, last_col) = sheet.ids_at("XFD1048576".parse().unwrap()).unwrap();
        let range = SheetRange {
            page: page_id,
            sheet: sheet.id,
            first_row,
            first_col,
            last_row,
            last_col,
        };
        assert!(sheet.cells().is_empty());
        let page = Page::new(
            page_id,
            "报表",
            PageContent::Spreadsheet(Workbook::new(sheet)),
            0,
        );
        let pages = BTreeMap::from([(page_id, &page)]);
        let mut link = LocalLink {
            id: LinkId::from_u128(14).unwrap(),
            source: Target::Page(page_id),
            target: Target::Range(range),
            captured_revision: Some(0),
        };
        assert!(validate_links(std::slice::from_ref(&link), &pages).is_ok());
        for broken in [
            SheetRange {
                sheet: SheetId::from_u128(88).unwrap(),
                ..range
            },
            SheetRange {
                first_row: last_row,
                last_row: first_row,
                ..range
            },
            SheetRange {
                first_col: last_col,
                last_col: first_col,
                ..range
            },
            SheetRange {
                first_col: ColId {
                    run: first_row.run,
                    offset: first_col.offset,
                },
                ..range
            },
        ] {
            link.target = Target::Range(broken);
            assert!(validate_links(std::slice::from_ref(&link), &pages).is_err());
        }
    }
}
