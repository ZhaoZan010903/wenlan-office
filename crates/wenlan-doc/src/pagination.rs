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
    drawing::{ColorToken, DisplayList, Paint},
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Span {
    Text(String),
    Inserted(String),
    Deleted(String),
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
    Multiple(u16),
} // thousandths of line height
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    pub id: BlockId,
    pub spans: Story,
    pub family: String,
    pub size_half_points: u16,
    pub leading: Leading,
    pub tab_stops: Vec<i64>,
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
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub id: BlockId,
    pub rows: Vec<Vec<String>>,
    pub header_rows: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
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
                        {
                            return Err(bad("invalid paragraph dimensions"));
                        }
                        if p.bookmark.as_ref().is_some_and(|s| !bookmarks.insert(s)) {
                            return Err(bad("duplicate bookmark"));
                        }
                        for span in &p.spans {
                            if let Span::Note(id) = span {
                                if !self.notes.contains_key(id) || !note_refs.insert(id) {
                                    return Err(bad("invalid or repeated note reference"));
                                }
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
