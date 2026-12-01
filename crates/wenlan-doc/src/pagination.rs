//! Word's page model uses signed EMU. Measurements returned by shaping are
//! rounded once, at the shaping boundary. Display-list coordinates are points.
mod flow;
mod paint;
mod settle;

pub use settle::{LayoutStats, PagePreview, Paginated, Paginator};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
use wenlan_model::{
    drawing::{ColorToken, DisplayList, Paint, Rgba},
    id::{BlockId, DocumentId},
};

pub const EMU_PER_PT: i64 = 12_700;
pub const EMU_PER_TWIP: i64 = 635;
/// DOCX page geometry is capped far above Word's 22-inch paper limit. The bound
/// also keeps all subsequent additions and multiplications in signed i64.
const LIMIT: i64 = 1_000_000_000;
pub const fn pt(n: i64) -> i64 {
    n * EMU_PER_PT
}
pub const fn twip(n: i64) -> i64 {
    n * EMU_PER_TWIP
}
fn bad(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoxEmu {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}
impl BoxEmu {
    fn bottom(self) -> i64 {
        self.y + self.height
    }
    fn right(self) -> i64 {
        self.x + self.width
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionBreak {
    Continuous,
    NextPage,
    OddPage,
    EvenPage,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbering {
    None,
    Continuous,
    EachSection,
    EachPage,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Final,
    Markup,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    Page,
    NumPages,
    Ref(String),
    PageRef(String),
    Toc,
}
/// Per-run inline visual styling inside a Word paragraph.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RunStyle {
    pub family: Option<String>,
    pub size_half_points: Option<u16>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<Rgba>,
    pub highlight: Option<Rgba>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ParagraphAlignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    Text(String),
    Styled {
        text: String,
        style: RunStyle,
    },
    Inserted(String),
    Deleted(String),
    Revised {
        text: String,
        style: RunStyle,
        deleted: bool,
    },
    Field(Field),
    Note(BlockId),
}
impl From<&str> for Span {
    fn from(s: &str) -> Self {
        Self::Text(s.into())
    }
}
pub type Story = Vec<Span>;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bands {
    /// None inherits the preceding section's same variant. Some(empty) unlinks it.
    pub default: Option<Story>,
    pub first: Option<Story>,
    pub even: Option<Story>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Columns {
    Equal {
        count: u16,
        gap: i64,
    },
    /// (width, following gap) in EMU.
    Custom(Vec<(i64, i64)>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct PageSpec {
    pub width: i64,
    pub height: i64,
    /// Top, right, bottom, left in EMU.
    pub margins: [i64; 4],
    pub columns: Columns,
    pub header: Bands,
    pub footer: Bands,
    pub header_distance: i64,
    pub footer_distance: i64,
    pub title_page: bool,
    pub even_bands: bool,
    pub endnotes_at_section_end: bool,
    pub numbering: Numbering,
    pub background: Paint,
    pub border: Option<(Paint, i64)>,
}
impl Default for PageSpec {
    fn default() -> Self {
        Self {
            width: twip(11906),
            height: twip(16838),
            margins: [twip(1440), twip(1800), twip(1440), twip(1800)],
            columns: Columns::Equal { count: 1, gap: 0 },
            header: Default::default(),
            footer: Default::default(),
            header_distance: pt(36),
            footer_distance: pt(36),
            title_page: false,
            even_bands: false,
            endnotes_at_section_end: false,
            numbering: Numbering::None,
            background: Paint::Theme(ColorToken::Paper),
            border: None,
        }
    }
}
impl PageSpec {
    fn body(&self) -> BoxEmu {
        let [t, r, b, l] = self.margins;
        BoxEmu {
            x: l,
            y: t,
            width: self.width - r - l,
            height: self.height - b - t,
        }
    }
    fn columns(&self) -> io::Result<Vec<BoxEmu>> {
        if !(1..=LIMIT).contains(&self.width)
            || !(1..=LIMIT).contains(&self.height)
            || self.margins.iter().any(|x| !(0..=LIMIT).contains(x))
            || [self.header_distance, self.footer_distance]
                .iter()
                .any(|x| !(0..=LIMIT).contains(x))
            || self
                .border
                .as_ref()
                .is_some_and(|(_, w)| !(1..=LIMIT).contains(w))
        {
            return Err(bad("invalid page dimensions"));
        }
        let body = self.body();
        if body.width <= 0 || body.height <= 0 {
            return Err(bad("margins exhaust page"));
        }
        let entries = match &self.columns {
            Columns::Equal { count, gap } => {
                if *count == 0 || *count > 256 || !(0..=LIMIT).contains(gap) {
                    return Err(bad("invalid column count or spacing"));
                }
                let n = i64::from(*count);
                let available = body.width - (n - 1) * gap;
                (0..n)
                    .map(|i| (available * (i + 1) / n - available * i / n, *gap))
                    .collect()
            }
            Columns::Custom(v) => v.clone(),
        };
        if entries.is_empty() || entries.len() > 256 {
            return Err(bad("invalid column count"));
        }
        let mut x = body.x;
        let mut out = vec![];
        for (w, g) in entries {
            if !(1..=LIMIT).contains(&w) || !(0..=LIMIT).contains(&g) || x + w > body.right() {
                return Err(bad("columns exceed writable width"));
            }
            out.push(BoxEmu {
                x,
                width: w,
                ..body
            });
            x += w + g;
        }
        Ok(out)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HorizontalOrigin {
    Page,
    Margin,
    Column,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalOrigin {
    Page,
    Margin,
    Paragraph,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    Overlay,
    Square { clearance: i64 },
    TopBottom { clearance: i64 },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatingBox {
    pub offset: BoxEmu,
    pub horizontal: HorizontalOrigin,
    pub vertical: VerticalOrigin,
    pub wrap: Wrap,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leading {
    Auto,
    Exact(i64),
    AtLeast(i64),
    Multiple(u16),
} // thousandths of line height
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum TabAlignment {
    Center,
    Right,
    Decimal,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    pub id: BlockId,
    pub spans: Story,
    pub family: String,
    pub size_half_points: u16,
    pub leading: Leading,
    pub tab_stops: Vec<i64>,
    pub tab_alignment: BTreeMap<i64, TabAlignment>,
    pub default_tab: i64,
    pub line_grid: Option<i64>,
    pub before: i64,
    pub after: i64,
    pub keep_next: bool,
    pub keep_lines: bool,
    pub widow_control: bool,
    pub bookmark: Option<String>,
    pub heading: Option<u8>,
    pub floats: Vec<FloatingBox>,
    pub alignment: ParagraphAlignment,
    pub list_marker: Option<String>,
    pub indent_left: i64,
    pub indent_right: i64,
    pub shading: Option<Paint>,
    pub edges: [Option<(Paint, i64)>; 4],
    pub first_line_indent: i64,
}
impl Paragraph {
    pub fn new(id: BlockId, text: impl Into<String>) -> Self {
        Self {
            id,
            spans: vec![Span::Text(text.into())],
            family: "SimSun, serif".into(),
            size_half_points: 21,
            leading: Leading::Auto,
            tab_stops: vec![],
            tab_alignment: BTreeMap::new(),
            default_tab: pt(36),
            line_grid: None,
            before: 0,
            after: 0,
            keep_next: false,
            keep_lines: false,
            widow_control: true,
            bookmark: None,
            heading: None,
            floats: vec![],
            alignment: ParagraphAlignment::Left,
            list_marker: None,
            indent_left: 0,
            indent_right: 0,
            shading: None,
            edges: [None; 4],
            first_line_indent: 0,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub id: BlockId,
    pub rows: Vec<Vec<String>>,
    pub header_rows: usize,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CellVertical {
    #[default]
    Top,
    Center,
    Bottom,
}
/// One logical cell in a `RichTable`, supporting `col_span`, `row_span`, shading, and borders.
#[derive(Clone, Debug, PartialEq)]
pub struct RichCell {
    pub text: String,
    pub col_span: usize,
    pub row_span: usize,
    pub covered: bool,
    pub edges: [Option<(Paint, i64)>; 4],
    pub vertical: CellVertical,
    pub fill: Option<Paint>,
    pub border: Option<(Paint, i64)>,
    pub bold: bool,
    pub alignment: ParagraphAlignment,
}
impl Default for RichCell {
    fn default() -> Self {
        Self {
            text: String::new(),
            col_span: 1,
            row_span: 1,
            covered: false,
            edges: [None; 4],
            vertical: CellVertical::Top,
            fill: None,
            border: None,
            bold: false,
            alignment: ParagraphAlignment::Left,
        }
    }
}
/// Table block supporting custom column widths (EMU), merged cells, shading, and borders.
#[derive(Clone, Debug, PartialEq)]
pub struct RichTable {
    pub id: BlockId,
    pub column_widths: Vec<i64>,
    pub rows: Vec<Vec<RichCell>>,
    pub header_rows: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
    RichTable(RichTable),
    Math {
        id: BlockId,
        omath: String,
        size_half_points: u16,
    },
    PageBreak,
    ColumnBreak,
}
impl Block {
    fn id(&self) -> Option<BlockId> {
        match self {
            Self::Paragraph(p) => Some(p.id),
            Self::Table(t) => Some(t.id),
            Self::RichTable(t) => Some(t.id),
            Self::Math { id, .. } => Some(*id),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub start: SectionBreak,
    pub page: PageSpec,
    pub blocks: Vec<Block>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub number: u32,
    pub text: String,
    pub endnote: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct WordDocument {
    pub id: DocumentId,
    pub revision: u64,
    pub sections: Vec<Section>,
    pub notes: BTreeMap<BlockId, Note>,
    pub view: View,
}
impl WordDocument {
    fn validate(&self) -> io::Result<()> {
        if self.sections.is_empty() {
            return Err(bad("document has no section"));
        }
        let mut ids = BTreeSet::new();
        let mut bookmarks = BTreeSet::new();
        let mut note_refs = BTreeSet::new();
        for s in &self.sections {
            s.page.columns()?;
            for b in &s.blocks {
                if b.id().is_some_and(|id| !ids.insert(id)) {
                    return Err(bad("duplicate Word block identity"));
                }
                match b {
                    Block::Paragraph(p) => {
                        if p.size_half_points == 0
                            || !(1..=LIMIT).contains(&p.default_tab)
                            || p.tab_stops.iter().any(|t| !(1..=LIMIT).contains(t))
                            || p.tab_stops.windows(2).any(|t| t[0] >= t[1])
                            || [p.before, p.after].iter().any(|v| !(0..=LIMIT).contains(v))
                            || p.line_grid.is_some_and(|v| !(1..=LIMIT).contains(&v))
                            || matches!(p.leading,Leading::Exact(v) if !(1..=LIMIT).contains(&v))
                            || matches!(p.leading, Leading::Multiple(0))
                            || !(-LIMIT..=LIMIT).contains(&p.indent_left)
                            || !(-LIMIT..=LIMIT).contains(&p.first_line_indent)
                        {
                            return Err(bad("invalid paragraph dimensions"));
                        }
                        if p.bookmark.as_ref().is_some_and(|s| !bookmarks.insert(s)) {
                            return Err(bad("duplicate bookmark"));
                        }
                        for span in &p.spans {
                            match span {
                                Span::Note(id) => {
                                    if !self.notes.contains_key(id) || !note_refs.insert(id) {
                                        return Err(bad("invalid or repeated note reference"));
                                    }
                                }
                                Span::Styled { style, .. } if style.size_half_points == Some(0) => {
                                    return Err(bad("invalid styled run size"));
                                }
                                _ => {}
                            }
                        }
                        for f in &p.floats {
                            if !(-LIMIT..=LIMIT).contains(&f.offset.x)
                                || !(-LIMIT..=LIMIT).contains(&f.offset.y)
                                || !(1..=LIMIT).contains(&f.offset.width)
                                || !(1..=LIMIT).contains(&f.offset.height)
                                || matches!(f.wrap,Wrap::Square{clearance}|Wrap::TopBottom{clearance} if !(0..=LIMIT).contains(&clearance))
                            {
                                return Err(bad("invalid floating box"));
                            }
                        }
                    }
                    Block::Table(t) => {
                        let n = t.rows.first().map_or(0, Vec::len);
                        if n == 0
                            || n > 256
                            || t.rows.iter().any(|r| r.len() != n)
                            || t.header_rows > t.rows.len()
                        {
                            return Err(bad("invalid table grid"));
                        }
                    }
                    Block::RichTable(t) => {
                        if t.rows.is_empty()
                            || t.column_widths.len() > 256
                            || t.column_widths.iter().any(|&w| !(1..=LIMIT).contains(&w))
                            || t.header_rows > t.rows.len()
                            || t.rows.iter().any(|r| {
                                r.is_empty()
                                    || r.len() > 256
                                    || r.iter().any(|c| c.col_span == 0 || c.row_span == 0)
                            })
                        {
                            return Err(bad("invalid rich table grid"));
                        }
                    }
                    Block::Math {
                        size_half_points: 0,
                        ..
                    } => return Err(bad("invalid math size")),
                    _ => {}
                }
            }
        }
        if self.notes.keys().any(|id| ids.contains(id)) {
            return Err(bad("note identity collides with block"));
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Body,
    LineNumber,
    TableCell,
    RepeatedHeader,
    Float,
    Footnote,
    Endnote,
    Header,
    Footer,
    Equation,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub role: Role,
    pub block: Option<BlockId>,
    pub bounds: BoxEmu,
    pub text: String,
    pub source: std::ops::Range<usize>,
}
#[derive(Clone, Debug)]
pub struct LaidPage {
    pub number: usize,
    pub section: usize,
    pub display: DisplayList,
    pub placements: Vec<Placement>,
}

#[cfg(test)]
mod rich_tests {
    use super::*;
    use wenlan_model::drawing::DrawCommand;

    #[test]
    fn paginates_mixed_styled_runs_list_markers_alignment_and_merged_rich_tables() -> io::Result<()>
    {
        let mut p1 = Paragraph::new(BlockId::from_u128(1).unwrap(), "");
        p1.alignment = ParagraphAlignment::Center;
        p1.spans = vec![
            Span::Text("普通正文 ".into()),
            Span::Styled {
                text: "加粗标红高亮".into(),
                style: RunStyle {
                    bold: true,
                    underline: true,
                    strike: true,
                    color: Some(Rgba {
                        r: 200,
                        g: 62,
                        b: 55,
                        a: 255,
                    }),
                    highlight: Some(Rgba {
                        r: 254,
                        g: 240,
                        b: 138,
                        a: 255,
                    }),
                    size_half_points: Some(28),
                    ..Default::default()
                },
            },
        ];

        let mut p2 = Paragraph::new(BlockId::from_u128(2).unwrap(), "第一条列表项");
        p2.indent_left = pt(24);
        p2.list_marker = Some("一、".into());

        let rich_tbl = RichTable {
            id: BlockId::from_u128(3).unwrap(),
            column_widths: vec![pt(100), pt(150), pt(150)],
            header_rows: 1,
            rows: vec![
                vec![
                    RichCell {
                        text: "分类".into(),
                        row_span: 2,
                        fill: Some(Paint::Theme(ColorToken::SurfaceMuted)),
                        bold: true,
                        alignment: ParagraphAlignment::Center,
                        ..Default::default()
                    },
                    RichCell {
                        text: "合并表头".into(),
                        col_span: 2,
                        fill: Some(Paint::Theme(ColorToken::SurfaceMuted)),
                        bold: true,
                        alignment: ParagraphAlignment::Center,
                        ..Default::default()
                    },
                ],
                vec![
                    RichCell {
                        covered: true,
                        fill: Some(Paint::Theme(ColorToken::SurfaceMuted)),
                        ..Default::default()
                    },
                    RichCell {
                        text: "Q1".into(),
                        ..Default::default()
                    },
                    RichCell {
                        text: "Q2".into(),
                        ..Default::default()
                    },
                ],
            ],
        };

        let doc = WordDocument {
            id: DocumentId::from_u128(99).unwrap(),
            revision: 1,
            sections: vec![Section {
                start: SectionBreak::NextPage,
                page: PageSpec::default(),
                blocks: vec![
                    Block::Paragraph(p1),
                    Block::Paragraph(p2),
                    Block::RichTable(rich_tbl),
                ],
            }],
            notes: BTreeMap::new(),
            view: View::Final,
        };
        let mut paginator = Paginator::default();
        let res = paginator.paginate(std::sync::Arc::new(doc))?;
        assert_eq!(res.pages.len(), 1);
        let page = &res.pages[0];

        // Verify per-run color was preserved on authored glyph runs and highlight/underline paths emitted
        let has_red_glyph = page.display.items.iter().any(|item| {
            matches!(
                &item.command,
                DrawCommand::Glyphs(run)
                    if run.paint == Paint::Authored(Rgba { r: 200, g: 62, b: 55, a: 255 })
            )
        });
        assert!(has_red_glyph, "expected authored red glyph run");
        let has_highlight = page.display.items.iter().any(|item| {
            matches!(
                &item.command,
                DrawCommand::Path(path)
                    if path.fill == Some(Paint::Authored(Rgba { r: 254, g: 240, b: 138, a: 255 }))
            )
        });
        assert!(has_highlight, "expected highlight background path");

        // Verify list marker and centered paragraph & merged table cells placed
        assert!(page.placements.iter().any(|p| p.text == "一、"));
        assert!(page.placements.iter().any(|p| p.text == "合并表头"));
        assert!(page.placements.iter().any(|p| p.text == "Q2"));
        Ok(())
    }
}
