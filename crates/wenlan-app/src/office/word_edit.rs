use super::*;
use crate::ui::Button;
use iced::{
    Point, Rectangle,
    widget::{self, Column, row, stack},
};
use std::{collections::VecDeque, ops::Range};
use wenlan_ooxml::{
    docx::{self, Content, Element},
    opc::Package,
};
#[path = "word_review.rs"]
mod review;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Target {
    pub block: usize,
    pub cell: Option<usize>,
}
#[derive(Clone)]
pub struct Hit {
    pub target: Target,
    pub rect: Rectangle,
}
#[derive(Clone, Debug, PartialEq)]
pub enum WordCmd {
    Bold,
    Italic,
    Underline,
    Strike,
    Color(OfficeColor),
    Highlight(OfficeColor),
    Swatch { highlight: bool, color: SwatchColor },
    Font(String),
    Size(u16),
    Align(&'static str),
    List(bool),
    Style(u8),
    LineSpacing(u16),
    Indent(bool),
    Ruler,
    FitPage(bool),
    Grow(bool),
    ClearStyle,
    Painter,
    MarginsMm(u16, u16),
    PaperMm(u16, u16),
    Columns(u8),
    Table,
    Picture,
    PictureData(Arc<Vec<u8>>),
    PageBreak,
    Equation,
    Margins(bool),
    Landscape(bool),
    Outline,
    Zoom(bool),
    Paragraph,
    Review,
    Markup,
    Comment(Option<i64>),
    SaveComment(Option<i64>, String),
    DeleteComment(i64),
    AcceptNext,
    ResolveOne(i64, docx::Decision),
    HeaderFooter,
    SetBands(String, String),
    TableRow(bool),
    TableColumn(bool),
    Track,
    Resolve(docx::Decision),
}
impl WordCmd {
    pub(super) fn character_property(&self) -> Option<&'static str> {
        Some(match self {
            Self::Bold => "b",
            Self::Italic => "i",
            Self::Underline => "u",
            Self::Strike => "strike",
            Self::Color(_)
            | Self::Swatch {
                highlight: false, ..
            } => "color",
            Self::Swatch {
                highlight: true, ..
            } => "highlight",
            Self::Highlight(_) => "highlight",
            Self::Font(_) => "rFonts",
            Self::Size(_) => "sz",
            _ => return None,
        })
    }
}
#[derive(Clone, Debug)]
pub enum WordEvent {
    Choose(Target),
    CommentAnchor(i64),
    Travel {
        right: bool,
        extend: bool,
    },
    TravelLine {
        down: bool,
        extend: bool,
        x: f32,
        within: Option<usize>,
        bounds: Rectangle,
    },
    JoinPrevious,
    Place(Target, Point, Rectangle),
    Point(Point),
    Cmd(WordCmd),
    Page(usize),
}
#[derive(Clone)]
pub struct Word {
    doc: Arc<docx::Document>,
    past: VecDeque<WordDelta>,
    future: Vec<WordDelta>,
    session: Arc<std::sync::Mutex<super::word::Session>>,
    serial: Arc<std::sync::atomic::AtomicU64>,
    generation: u64,
    changed: Option<(u64, usize)>,
    pub target: Target,
    pub outline: bool,
    ruler: bool,
    whole_page: bool,
    painter: Option<Element>,
    pub review: bool,
    markup: bool,
    next_revision: Option<i64>,
    pub(super) flow: Option<((usize, usize), (usize, usize))>,
    pub(super) drag_anchor: Option<(usize, usize)>,
    pub zoom: f32,
    pub(super) fit_scale: f32,
    typing: Option<TypingFormat>,
}
#[derive(Clone)]
enum WordDelta {
    Block(usize, Arc<Element>),
    Range {
        start: usize,
        replace: usize,
        previous: Arc<Vec<Content>>,
    },
    Document(Arc<docx::Document>),
}
#[derive(Clone)]
struct TypingFormat {
    target: Target,
    byte: usize,
    properties: BTreeMap<&'static str, (WordCmd, bool)>,
}
fn paragraph_text(e: &Element) -> String {
    docx::Document::paragraph_text(e)
}
fn cells(tbl: &Element) -> impl Iterator<Item = (usize, usize, &Element)> {
    tbl.children_named("w", "tr")
        .enumerate()
        .flat_map(|(r, row)| {
            row.children_named("w", "tc")
                .enumerate()
                .filter(|(_, tc)| {
                    !tc.child("w", "tcPr")
                        .and_then(|p| p.child("w", "vMerge"))
                        .is_some_and(|m| m.attr("w:val") != Some("restart"))
                })
                .map(move |(c, tc)| (r, c, tc))
        })
}
fn first_target(doc: &docx::Document) -> Target {
    doc.body()
        .elements()
        .filter(|e| !e.is("w", "sectPr"))
        .enumerate()
        .find_map(|(block, e)| {
            if e.is("w", "p") {
                Some(Target { block, cell: None })
            } else if e.is("w", "tbl") && cells(e).next().is_some() {
                Some(Target {
                    block,
                    cell: Some(0),
                })
            } else {
                None
            }
        })
        .unwrap_or_default()
}
fn prop<'a>(e: &'a mut Element, k: &str) -> io::Result<&'a mut Element> {
    if e.child("w", k).is_none() {
        e.children.insert(0, Content::Element(Element::word(k)));
    }
    e.child_mut("w", k).ok_or_else(|| invalid("文档属性不可用"))
}
fn target_content(doc: &docx::Document, t: Target) -> io::Result<&Element> {
    let e = doc
        .try_body()?
        .elements()
        .filter(|e| !e.is("w", "sectPr"))
        .nth(t.block)
        .ok_or_else(|| invalid("段落已移除"))?;
    if let Some(n) = t.cell {
        cells(e)
            .nth(n)
            .map(|(_, _, c)| c)
            .ok_or_else(|| invalid("表格单元格不存在"))
    } else if e.is("w", "p") {
        Ok(e)
    } else {
        Err(invalid("请选择一个段落或单元格"))
    }
}
fn target_content_mut(doc: &mut docx::Document, t: Target) -> io::Result<&mut Element> {
    let coords = if let Some(n) = t.cell {
        let tbl = doc
            .try_body()?
            .elements()
            .nth(t.block)
            .ok_or_else(|| invalid("找不到表格"))?;
        Some(
            cells(tbl)
                .nth(n)
                .map(|(r, c, _)| (r, c))
                .ok_or_else(|| invalid("找不到单元格"))?,
        )
    } else {
        None
    };
    let e = doc
        .body_mut()
        .elements_mut()
        .filter(|e| !e.is("w", "sectPr"))
        .nth(t.block)
        .ok_or_else(|| invalid("找不到段落"))?;
    if let Some((row, col)) = coords {
        e.elements_mut()
            .filter(|e| e.is("w", "tr"))
            .nth(row)
            .and_then(|r| r.elements_mut().filter(|e| e.is("w", "tc")).nth(col))
            .ok_or_else(|| invalid("找不到单元格"))
    } else {
        Ok(e)
    }
}
fn target(doc: &docx::Document, t: Target) -> io::Result<&Element> {
    let content = target_content(doc, t)?;
    if t.cell.is_some() {
        content
            .child("w", "p")
            .ok_or_else(|| invalid("单元格缺少段落"))
    } else {
        Ok(content)
    }
}
fn target_mut(doc: &mut docx::Document, t: Target) -> io::Result<&mut Element> {
    let content = target_content_mut(doc, t)?;
    if t.cell.is_some() {
        content
            .child_mut("w", "p")
            .ok_or_else(|| invalid("单元格缺少段落"))
    } else {
        Ok(content)
    }
}
fn cell_text(cell: &Element) -> String {
    cell.children_named("w", "p")
        .map(paragraph_text)
        .collect::<Vec<_>>()
        .join("\n")
}
pub(super) fn changed_text(old: &str, text: &str) -> (Range<usize>, Range<usize>) {
    let prefix = old
        .chars()
        .zip(text.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(text[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    (prefix..old.len() - suffix, prefix..text.len() - suffix)
}
fn set_style(r: &mut Element, cmd: &WordCmd, enabled: bool) -> io::Result<()> {
    let pr = prop(r, "rPr")?;
    let (key, val) = match cmd {
        WordCmd::Bold => ("b", None),
        WordCmd::Italic => ("i", None),
        WordCmd::Underline => ("u", Some("single".to_string())),
        WordCmd::Strike => ("strike", None),
        WordCmd::Swatch { highlight, color } => {
            let rgb = color
                .preview_rgb()
                .map(|[r, g, b]| format!("{r:02X}{g:02X}{b:02X}"));
            if *highlight {
                pr.children.retain(|child| {
                    !child
                        .as_element()
                        .is_some_and(|e| e.is("w", "highlight") || e.is("w", "shd"))
                });
                if let Some(v) = rgb {
                    let shading = prop(pr, "shd")?;
                    shading.set_attr("w:val", "clear");
                    shading.set_attr("w:fill", &v);
                } else {
                    prop(pr, "highlight")?.set_attr("w:val", "none");
                }
            } else {
                let ink = prop(pr, "color")?;
                for attr in ["w:themeColor", "w:themeTint", "w:themeShade"] {
                    ink.remove_attr(attr);
                }
                ink.set_attr("w:val", rgb.as_deref().unwrap_or("auto"));
                if let SwatchColor::Theme {
                    slot, tint_milli, ..
                } = *color
                    && let Some(slot) = [
                        "light1", "dark1", "light2", "dark2", "accent1", "accent2", "accent3",
                        "accent4", "accent5", "accent6",
                    ]
                    .get(slot as usize)
                {
                    ink.set_attr("w:themeColor", *slot);
                    if tint_milli != 0 {
                        let val = ((1. - f64::from(tint_milli.unsigned_abs()) / 1000.) * 255.)
                            .round() as u8;
                        ink.set_attr(
                            if tint_milli > 0 {
                                "w:themeTint"
                            } else {
                                "w:themeShade"
                            },
                            &format!("{val:02X}"),
                        );
                    }
                }
            }
            return Ok(());
        }
        WordCmd::Color(color) => ("color", Some(color.word_ink())),
        WordCmd::Highlight(color) => ("highlight", Some(color.word_highlight().into())),
        WordCmd::Size(n) => ("sz", Some((u32::from(*n) * 2).to_string())),
        WordCmd::Font(name) => {
            let fonts = prop(pr, "rFonts")?;
            for attr in ["w:ascii", "w:hAnsi", "w:eastAsia"] {
                fonts.set_attr(attr, name);
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    let v = val.unwrap_or_else(|| if enabled { "1".into() } else { "0".into() });
    prop(pr, key)?.set_attr(
        "w:val",
        if !enabled && key == "u" {
            "none".into()
        } else {
            v
        },
    );
    Ok(())
}
fn style_range(p: &mut Element, sel: Range<usize>, cmd: &WordCmd, enabled: bool) -> io::Result<()> {
    docx::Document::style_range(p, sel, &mut |r| set_style(r, cmd, enabled))
}
fn style_target(
    doc: &mut docx::Document,
    t: Target,
    selection: Range<usize>,
    cmd: &WordCmd,
    enabled: bool,
) -> io::Result<()> {
    if t.cell.is_none() {
        return style_range(target_mut(doc, t)?, selection, cmd, enabled);
    }
    let mut offset = 0;
    for p in target_content_mut(doc, t)?
        .elements_mut()
        .filter(|e| e.is("w", "p"))
    {
        let len = paragraph_text(p).len();
        if selection.start < offset + len && selection.end > offset {
            style_range(
                p,
                selection.start.saturating_sub(offset).min(len)
                    ..selection.end.saturating_sub(offset).min(len),
                cmd,
                enabled,
            )?;
        }
        offset += len + 1;
    }
    Ok(())
}
impl Word {
    pub fn read(bytes: &[u8]) -> io::Result<Self> {
        let mut pkg = Package::open(Cursor::new(bytes), Default::default())?;
        let mut doc = docx::Document::read(&mut pkg)?;
        doc.load_theme_fonts(&mut pkg)?;
        doc.check_editable()?;
        let target = first_target(&doc);
        Ok(Self {
            doc: Arc::new(doc),
            session: Default::default(),
            serial: Default::default(),
            generation: 0,
            changed: None,
            past: VecDeque::new(),
            future: vec![],
            target,
            outline: true,
            ruler: true,
            whole_page: false,
            painter: None,
            review: false,
            markup: false,
            next_revision: None,
            flow: None,
            drag_anchor: None,
            zoom: 1.,
            fit_scale: 96. / 72.,
            typing: None,
        })
    }
    pub fn bytes(&self, original: &[u8]) -> io::Result<Arc<[u8]>> {
        let mut pkg = Package::open(Cursor::new(original), Default::default())?;
        let mut v = vec![];
        self.doc.save(&mut pkg, &mut v)?;
        Ok(v.into())
    }
    fn edit(&mut self, f: impl FnOnce(&mut docx::Document) -> io::Result<()>) -> io::Result<()> {
        let mut d = (*self.doc).clone();
        d.ensure_word_prefix()?;
        f(&mut d)?;
        self.past.push_back(WordDelta::Document(self.doc.clone()));
        self.mark_changed(None);
        if self.past.len() > 40 {
            self.past.pop_front();
        }
        self.future.clear();
        self.doc = Arc::new(d);
        Ok(())
    }
    fn mark_changed(&mut self, block: Option<usize>) {
        let parent = self.generation;
        self.generation = self
            .serial
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        self.changed = block.map(|b| (parent, b));
    }
    fn edit_block(
        &mut self,
        block: usize,
        f: impl FnOnce(&mut docx::Document) -> io::Result<()>,
    ) -> io::Result<()> {
        let t = Target { block, cell: None };
        let doc = Arc::make_mut(&mut self.doc);
        doc.ensure_word_prefix()?;
        let old = doc
            .body()
            .elements()
            .nth(block)
            .cloned()
            .ok_or_else(|| invalid("段落不存在"))?;
        if let Err(e) = f(doc) {
            if let Some(p) = doc.body_mut().elements_mut().nth(block) {
                *p = old;
            }
            return Err(e);
        }
        self.mark_changed(Some(t.block));
        self.past.push_back(WordDelta::Block(block, Arc::new(old)));
        if self.past.len() > 40 {
            self.past.pop_front();
        }
        self.future.clear();
        Ok(())
    }
    fn body_slice(doc: &docx::Document, start: usize, count: usize) -> io::Result<Range<usize>> {
        let positions = doc
            .body()
            .children
            .iter()
            .enumerate()
            .filter(|(_, n)| n.as_element().is_some())
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let from = *positions
            .get(start)
            .ok_or_else(|| invalid("文稿范围已失效"))?;
        let to = positions
            .get(
                start
                    .checked_add(count)
                    .ok_or_else(|| invalid("文稿范围过大"))?,
            )
            .copied()
            .unwrap_or(doc.body().children.len());
        Ok(from..to)
    }
    fn edit_blocks(
        &mut self,
        start: usize,
        count: usize,
        f: impl FnOnce(&mut docx::Document) -> io::Result<()>,
    ) -> io::Result<()> {
        let doc = Arc::make_mut(&mut self.doc);
        doc.ensure_word_prefix()?;
        let old_count = doc.body_block_count();
        let range = Self::body_slice(doc, start, count)?;
        let previous = doc.body().children[range].to_vec();
        let result = f(doc);
        let replaced = (count + doc.body_block_count()).saturating_sub(old_count);
        if let Err(error) = result {
            let range = Self::body_slice(doc, start, replaced)?;
            doc.body_mut().children.splice(range, previous);
            return Err(error);
        }
        self.mark_changed(None);
        self.past.push_back(WordDelta::Range {
            start,
            replace: replaced,
            previous: Arc::new(previous),
        });
        if self.past.len() > 40 {
            self.past.pop_front();
        }
        self.future.clear();
        Ok(())
    }
    pub fn undo(&mut self, redo: bool) -> bool {
        let delta = if redo {
            self.future.pop()
        } else {
            self.past.pop_back()
        };
        let Some(delta) = delta else { return false };
        let inverse = match delta {
            WordDelta::Document(doc) => {
                let prior = std::mem::replace(&mut self.doc, doc);
                self.mark_changed(None);
                WordDelta::Document(prior)
            }
            WordDelta::Range {
                start,
                replace,
                previous,
            } => {
                let doc = Arc::make_mut(&mut self.doc);
                let Ok(range) = Self::body_slice(doc, start, replace) else {
                    return false;
                };
                let count = previous.iter().filter(|n| n.as_element().is_some()).count();
                let prior = doc
                    .body_mut()
                    .children
                    .splice(range, Arc::unwrap_or_clone(previous))
                    .collect();
                self.mark_changed(None);
                WordDelta::Range {
                    start,
                    replace: count,
                    previous: Arc::new(prior),
                }
            }
            WordDelta::Block(i, old) => {
                let Some(p) = Arc::make_mut(&mut self.doc)
                    .body_mut()
                    .elements_mut()
                    .nth(i)
                else {
                    return false;
                };
                let prior = std::mem::replace(p, Arc::unwrap_or_clone(old));
                self.mark_changed(Some(i));
                WordDelta::Block(i, Arc::new(prior))
            }
        };
        if redo {
            self.past.push_back(inverse)
        } else {
            self.future.push(inverse)
        }
        self.typing = None;
        if target_content(&self.doc, self.target).is_err() {
            self.target = first_target(&self.doc);
        }
        true
    }
    pub(super) fn layout(&self, bytes: Arc<[u8]>) -> io::Result<super::Document> {
        self.session
            .lock()
            .map_err(|_| invalid("分页会话已关闭"))?
            .render(&self.doc, bytes, self.generation, self.changed, self.markup)
    }
    /// Reflow the current desktop edit into the same page cache used by the viewport.
    pub fn paginate(&self, original: Arc<[u8]>) -> io::Result<(usize, usize)> {
        self.layout(original)?;
        Ok(self.layout_stats())
    }
    pub fn layout_stats(&self) -> (usize, usize) {
        self.session
            .lock()
            .map_or((0, 0), |s| (s.stats.pages_composed, s.stats.pages_reused))
    }
    fn body_value(&self, i: usize) -> Option<String> {
        let p = self.doc.body().elements().nth(i)?;
        p.is("w", "p").then(|| paragraph_text(p))
    }
    pub(super) fn flow_text(&self) -> Option<String> {
        let (a, b) = self.flow?;
        let (start, end) = (a.min(b), a.max(b));
        let mut text = Vec::new();
        for i in start.0..=end.0 {
            let v = self.body_value(i)?;
            let first = if i == start.0 { start.1 } else { 0 };
            let last = if i == end.0 { end.1 } else { v.len() };
            text.push(v.get(first..last)?.to_owned());
        }
        Some(text.join("\n"))
    }
    pub(super) fn travel(&mut self, byte: usize, right: bool, extend: bool) -> io::Result<usize> {
        use unicode_segmentation::UnicodeSegmentation;
        let current = (self.target.block, byte);
        let text = self.value()?;
        if !text.is_char_boundary(byte) {
            return Err(invalid("无效光标位置"));
        }
        let dest = if right && byte == text.len() && self.body_value(current.0 + 1).is_some() {
            (current.0 + 1, 0)
        } else if !right
            && byte == 0
            && current.0 > 0
            && let Some(prev) = self.body_value(current.0 - 1)
        {
            (current.0 - 1, prev.len())
        } else if right {
            (
                current.0,
                byte + text[byte..].graphemes(true).next().map_or(0, str::len),
            )
        } else {
            (
                current.0,
                text[..byte]
                    .grapheme_indices(true)
                    .next_back()
                    .map_or(0, |v| v.0),
            )
        };
        let anchor = self.flow.map_or(current, |v| v.0);
        self.flow = (extend && anchor != dest).then_some((anchor, dest));
        self.target = Target {
            block: dest.0,
            cell: None,
        };
        Ok(dest.1)
    }
    pub(super) fn replace_flow(&mut self, text: &str) -> io::Result<Option<usize>> {
        let Some((a, b)) = self.flow else {
            return Ok(None);
        };
        let (start, end) = (a.min(b), a.max(b));
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = normalized.split('\n').collect();
        self.edit_blocks(start.0, end.0 - start.0 + 1, |doc| {
            if doc.is_tracking() {
                let index = |block| {
                    doc.body()
                        .elements()
                        .take(block)
                        .filter(|e| e.is("w", "p"))
                        .count()
                };
                let pos = |p: (usize, usize)| -> io::Result<docx::Position> {
                    let v = doc
                        .body()
                        .elements()
                        .nth(p.0)
                        .map(paragraph_text)
                        .ok_or_else(|| invalid("段落已移除"))?;
                    Ok(docx::Position {
                        paragraph: index(p.0),
                        character: v
                            .get(..p.1)
                            .ok_or_else(|| invalid("选区已改变"))?
                            .chars()
                            .count(),
                    })
                };
                let (a, b) = (pos(start)?, pos(end)?);
                let id = doc.next_revision_id()?;
                return docx::track_in_container(
                    doc.body_mut(),
                    a,
                    b,
                    &normalized,
                    docx::Reviewer {
                        author: "文澜",
                        date: "",
                    },
                    id,
                );
            }
            for i in (start.0..=end.0).rev() {
                let p = target_mut(
                    doc,
                    Target {
                        block: i,
                        cell: None,
                    },
                )?;
                let v = paragraph_text(p);
                let from = if i == start.0 { start.1 } else { 0 };
                let to = if i == end.0 { end.1 } else { v.len() };
                docx::Document::splice_text(p, from..to, if i == start.0 { lines[0] } else { "" })?;
            }
            for _ in start.0..end.0 {
                doc.merge_paragraphs(start.0)?;
            }
            if lines.len() > 1 {
                let paragraph = target_mut(
                    doc,
                    Target {
                        block: start.0,
                        cell: None,
                    },
                )?;
                let cursor = start.1 + lines[0].len();
                let mut remaining = lines.clone();
                remaining[0] = "";
                let tails =
                    docx::Document::splice_paragraph_lines(paragraph, cursor..cursor, &remaining)?;
                for (i, p) in tails.into_iter().enumerate() {
                    doc.insert_block_at(start.0 + i + 1, p)?;
                }
            }
            Ok(())
        })?;
        self.target = Target {
            block: start.0 + lines.len() - 1,
            cell: None,
        };
        self.flow = None;
        Ok(Some(if lines.len() == 1 {
            start.1 + lines[0].len()
        } else {
            lines.last().unwrap().len()
        }))
    }
    pub(super) fn join_previous(&mut self) -> io::Result<Option<usize>> {
        let i = self.target.block;
        if self.target.cell.is_some() || i == 0 {
            return Ok(None);
        }
        let Some(prev) = self.body_value(i - 1) else {
            return Ok(None);
        };
        self.flow = Some(((i - 1, prev.len()), (i, 0)));
        self.replace_flow("")
    }
    pub(super) fn selection_swatch(&self, fill: bool, byte: usize) -> SwatchColor {
        let default = if fill {
            SwatchColor::None
        } else {
            SwatchColor::Auto
        };
        if let Some(f) = self
            .typing
            .as_ref()
            .filter(|f| f.target == self.target && f.byte == byte)
            && let Some((WordCmd::Swatch { color, .. }, _)) =
                f.properties.get(if fill { "highlight" } else { "color" })
        {
            return *color;
        }
        let Ok(p) = target(&self.doc, self.target) else {
            return default;
        };
        let Ok(runs) = self.doc.resolved_runs(p) else {
            return default;
        };
        let mut end = 0;
        let color = runs
            .iter()
            .find(|r| {
                end += r.text.len();
                byte < end
            })
            .or_else(|| runs.last())
            .and_then(|r| {
                if fill {
                    &r.style.highlight
                } else {
                    &r.style.color
                }
                .as_deref()
            })
            .and_then(word::word_color);
        color.map_or(default, |v| SwatchColor::Rgb([v.r, v.g, v.b]))
    }
    pub(super) fn painter_ready(&self) -> bool {
        self.painter.is_some()
    }
    pub(super) fn font_at(&self, at: usize) -> Option<(String, u16)> {
        let runs = self
            .doc
            .resolved_runs(target(&self.doc, self.target).ok()?)
            .ok()?;
        let mut offset = 0;
        let style = &runs
            .iter()
            .find(|r| {
                offset += r.text.len();
                offset > at
            })
            .or_else(|| runs.last())?
            .style;
        Some((
            style
                .east_asia
                .as_ref()
                .or(style.ascii.as_ref())
                .cloned()
                .unwrap_or_else(|| "宋体".into()),
            style.size.map_or(11, |n| (n.0 / 2).clamp(1, 409) as u16),
        ))
    }
    pub(super) fn style_id(&self) -> Option<&str> {
        let p = target(&self.doc, self.target).ok()?;
        match p
            .child("w", "pPr")
            .and_then(|n| n.child("w", "pStyle"))
            .and_then(|n| n.attr("w:val"))
            .unwrap_or("Normal")
        {
            "Normal" => Some("normal"),
            "Heading1" => Some("heading1"),
            "Heading2" => Some("heading2"),
            "Heading3" => Some("heading3"),
            "Quote" => Some("quote"),
            _ => None,
        }
    }
    pub(super) fn active(&self, cmd: &WordCmd, byte: usize) -> bool {
        if matches!(cmd, WordCmd::Markup) {
            return self.markup;
        }
        if matches!(cmd, WordCmd::Review) {
            return self.review;
        }
        if matches!(cmd, WordCmd::Track) {
            return Self::tracking(&self.doc);
        }
        if let Some(key) = cmd.character_property()
            && let Some(typing) = &self.typing
            && typing.target == self.target
            && typing.byte == byte
            && let Some((selected, enabled)) = typing.properties.get(key)
        {
            return selected == cmd && *enabled;
        }
        let Ok(p) = target(&self.doc, self.target) else {
            return false;
        };
        let Ok(runs) = self.doc.resolved_runs(p) else {
            return false;
        };
        let mut end = 0;
        let style = runs
            .iter()
            .find(|r| {
                end += r.text.len();
                byte < end
            })
            .or_else(|| runs.last())
            .map(|r| &r.style);
        match cmd {
            WordCmd::Ruler => self.ruler,
            WordCmd::FitPage(v) => self.whole_page == *v,
            WordCmd::Painter => self.painter.is_some(),
            WordCmd::Outline => self.outline,
            WordCmd::Bold => style.is_some_and(|s| s.bold),
            WordCmd::Italic => style.is_some_and(|s| s.italic),
            WordCmd::Underline => style.is_some_and(|s| s.underline),
            WordCmd::Strike => style.is_some_and(|s| s.strike),
            WordCmd::Color(color) => {
                style.is_some_and(|s| s.color.as_deref() == Some(&color.word_ink()))
            }
            WordCmd::Highlight(color) => {
                style.is_some_and(|s| s.highlight.as_deref() == Some(color.word_highlight()))
            }
            WordCmd::Align(a) => style.and_then(|s| s.alignment.as_deref()).unwrap_or("left") == *a,
            _ => false,
        }
    }
    fn tracking(doc: &docx::Document) -> bool {
        doc.is_tracking()
    }
    pub(super) fn find_matches(&self, search: &find::Find, hits: &mut Vec<find::Match>) {
        for (block, e) in self
            .doc
            .body()
            .elements()
            .filter(|e| !e.is("w", "sectPr"))
            .enumerate()
        {
            if e.is("w", "p") {
                search.collect(
                    &paragraph_text(e),
                    find::Location::Word(Target { block, cell: None }),
                    hits,
                );
            } else if e.is("w", "tbl") {
                for (i, (_, _, cell)) in cells(e).enumerate() {
                    search.collect(
                        &cell_text(cell),
                        find::Location::Word(Target {
                            block,
                            cell: Some(i),
                        }),
                        hits,
                    );
                }
            }
        }
    }
    pub(super) fn plain_replace_all(
        &mut self,
        query: &str,
        replacement: &str,
        case: bool,
    ) -> io::Result<bool> {
        self.edit(|doc| {
            doc.replace_text_in_body(query, replacement, case, true)
                .map(|_| ())
        })?;
        Ok(true)
    }
    pub(super) fn replace_matches(
        &mut self,
        hits: &[find::Match],
        replacement: &str,
    ) -> io::Result<()> {
        self.edit(|doc| {
            for hit in hits.iter().rev() {
                let find::Location::Word(t) = hit.location else {
                    return Err(invalid("查找目标已改变"));
                };
                let e = target_content(doc, t)?;
                let value = if t.cell.is_some() {
                    cell_text(e)
                } else {
                    paragraph_text(e)
                };
                if value.get(hit.bytes.clone()).is_none() {
                    return Err(invalid("查找选区已改变"));
                }
                Self::splice_target(doc, t, &value, hit.bytes.clone(), replacement)?;
            }
            Ok(())
        })
    }
    fn splice_target(
        doc: &mut docx::Document,
        t: Target,
        old: &str,
        removed: Range<usize>,
        replacement: &str,
    ) -> io::Result<()> {
        if !Self::tracking(doc) {
            let e = target_content_mut(doc, t)?;
            if t.cell.is_none() {
                docx::Document::splice_text(e, removed, replacement)?;
            } else {
                docx::Document::splice_cell_text(e, removed, replacement)?;
            }
            return Ok(());
        }
        let base = if t.cell.is_some() {
            0
        } else {
            doc.body()
                .elements()
                .filter(|e| !e.is("w", "sectPr"))
                .take(t.block)
                .filter(|e| e.is("w", "p"))
                .count()
        };
        let position = |byte| -> io::Result<docx::Position> {
            if t.cell.is_some() {
                docx::Document::story_position(target_content(doc, t)?, byte)
            } else {
                let prefix = old
                    .get(..byte)
                    .ok_or_else(|| invalid("invalid Word edit boundary"))?;
                Ok(docx::Position {
                    paragraph: base,
                    character: prefix.chars().count(),
                })
            }
        };
        let from = position(removed.start)?;
        let to = position(removed.end)?;
        let next = doc.next_revision_id()?;
        let container = if t.cell.is_some() {
            target_content_mut(doc, t)?
        } else {
            doc.body_mut()
        };
        docx::track_in_container(
            container,
            from,
            to,
            replacement,
            docx::Reviewer {
                author: "文澜",
                date: "",
            },
            next,
        )?;
        // The revision date is optional in OOXML.
        fn omit_empty_date(e: &mut Element) {
            if (e.is("w", "ins") || e.is("w", "del")) && e.attr("w:date") == Some("") {
                e.remove_attr("w:date");
            }
            for n in e.elements_mut() {
                omit_empty_date(n);
            }
        }
        omit_empty_date(container);
        Ok(())
    }
    pub fn value(&self) -> io::Result<String> {
        let e = target_content(&self.doc, self.target)?;
        Ok(if self.target.cell.is_some() {
            cell_text(e)
        } else {
            paragraph_text(e)
        })
    }
    pub(super) fn entry_at(&self, byte: usize) -> io::Result<entry::Entry> {
        let mut e = self.entry()?;
        let u = e
            .editor
            .committed()
            .get(..byte)
            .ok_or_else(|| invalid("无效光标位置"))?
            .encode_utf16()
            .count();
        e.editor.select_acp(u..u);
        Ok(e)
    }
    pub(super) fn entry(&self) -> io::Result<entry::Entry> {
        self.entry_for(self.target)
    }
    pub(super) fn entry_for(&self, target: Target) -> io::Result<entry::Entry> {
        let content = target_content(&self.doc, target)?;
        let paragraphs = if target.cell.is_some() {
            content.children_named("w", "p").collect::<Vec<_>>()
        } else {
            vec![content]
        };
        let mut styles = Vec::new();
        let mut offset = 0;
        for p in paragraphs {
            for run in docx::Document::visible_runs(p) {
                let end = offset + paragraph_text(run).len();
                if end > offset {
                    styles.push((
                        offset..end,
                        word::run_style(self.doc.resolved_style(p, run)?),
                    ));
                }
                offset = end;
            }
            offset += 1;
        }
        let typing = self
            .typing
            .as_ref()
            .filter(|f| f.target == target)
            .map(|format| {
                let mut style = styles
                    .iter()
                    .find(|(r, _)| r.contains(&format.byte))
                    .or_else(|| styles.last())
                    .map(|(_, s)| s.clone())
                    .unwrap_or_default();
                for (cmd, on) in format.properties.values() {
                    match cmd {
                        WordCmd::Bold => style.bold = *on,
                        WordCmd::Italic => style.italic = *on,
                        WordCmd::Underline => style.underline = *on,
                        WordCmd::Strike => style.strike = *on,
                        WordCmd::Swatch { highlight, color } => {
                            let value =
                                color
                                    .preview_rgb()
                                    .map(|[r, g, b]| Rgba { r, g, b, a: 255 });
                            if *highlight {
                                style.highlight = value;
                            } else {
                                style.color = value;
                            }
                        }
                        WordCmd::Color(c) => style.color = word::word_color(&c.word_ink()),
                        WordCmd::Highlight(c) => {
                            style.highlight = word::word_color(c.word_highlight())
                        }
                        WordCmd::Font(f) => style.family = Some(f.clone()),
                        WordCmd::Size(n) => style.size_half_points = Some(n.saturating_mul(2)),
                        _ => {}
                    }
                }
                (format.byte, style)
            });
        let source = if target.cell.is_some() {
            cell_text(content)
        } else {
            paragraph_text(content)
        };
        let mut entry = entry::Entry::new(source.clone(), 11. * self.fit_scale * self.zoom);
        entry.word = Some(entry::WordText {
            source,
            styles,
            typing,
        });
        Ok(entry)
    }
    pub fn write(&mut self, text: &str) -> io::Result<bool> {
        let old = self.value()?;
        if old == text {
            return Ok(false);
        }
        let t = self.target;
        let (removed, added) = changed_text(&old, text);
        let typing = self
            .typing
            .clone()
            .filter(|f| f.target == t && f.byte == removed.start);
        self.edit_block(t.block, |doc| {
            Self::splice_target(doc, t, &old, removed.clone(), &text[added.clone()])?;
            if let Some(format) = &typing
                && !added.is_empty()
            {
                for (cmd, enabled) in format.properties.values() {
                    style_target(doc, t, added.clone(), cmd, *enabled)?;
                }
            }
            Ok(())
        })?;
        self.typing = typing.map(|mut f| {
            f.byte = added.end;
            f
        });
        Ok(true)
    }
    pub fn cmd(&mut self, cmd: WordCmd, selection: Range<usize>) -> io::Result<bool> {
        if let Some(changed) = self.review_command(&cmd)? {
            return Ok(changed);
        }
        let t = self.target;
        let at = t.block + 1;
        match cmd {
            WordCmd::Ruler => {
                self.ruler = !self.ruler;
                return Ok(false);
            }
            WordCmd::FitPage(v) => {
                self.whole_page = v;
                self.zoom = 1.;
                return Ok(false);
            }
            WordCmd::Grow(up) => {
                let p = target(&self.doc, t)?;
                let runs = self.doc.resolved_runs(p)?;
                let mut offset = 0;
                let size = runs
                    .iter()
                    .find(|r| {
                        offset += r.text.len();
                        offset > selection.start
                    })
                    .or_else(|| runs.last())
                    .and_then(|r| r.style.size)
                    .map_or(11, |n| n.0 / 2);
                return self.cmd(
                    WordCmd::Size((size + if up { 1 } else { -1 }).clamp(1, 409) as u16),
                    selection,
                );
            }
            WordCmd::ClearStyle | WordCmd::Painter => {
                if cmd == WordCmd::Painter && self.painter.is_none() {
                    let p = target(&self.doc, t)?;
                    let mut offset = 0;
                    let source = p.descendants("w", "r").into_iter().find(|r| {
                        offset += r.text().len();
                        offset > selection.start
                    });
                    self.painter = Some(
                        source
                            .and_then(|r| r.child("w", "rPr"))
                            .cloned()
                            .unwrap_or_else(|| Element::word("rPr")),
                    );
                    return Ok(false);
                }
                if selection.is_empty() {
                    return Err(invalid("请选中要应用格式的文字"));
                }
                let properties = if cmd == WordCmd::Painter {
                    self.painter.take()
                } else {
                    None
                };
                self.edit_block(t.block, |doc| {
                    docx::Document::style_range(target_mut(doc, t)?, selection, &mut |r| {
                        r.children
                            .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "rPr")));
                        if let Some(pr) = &properties {
                            r.children.insert(0, Content::Element(pr.clone()));
                        }
                        Ok(())
                    })
                })?;
                return Ok(true);
            }
            _ => {}
        }
        if let Some(key) = cmd.character_property() {
            if let Some((a, b)) = self.flow {
                let (start, end) = (a.min(b), a.max(b));
                let enabled = !self.active(&cmd, selection.start);
                self.edit_blocks(start.0, end.0 - start.0 + 1, |doc| {
                    for i in start.0..=end.0 {
                        let t = Target {
                            block: i,
                            cell: None,
                        };
                        let n = paragraph_text(target(doc, t)?).len();
                        let r = (if i == start.0 { start.1 } else { 0 })..(if i == end.0 {
                            end.1
                        } else {
                            n
                        });
                        if !r.is_empty() {
                            style_target(doc, t, r, &cmd, enabled)?;
                        }
                    }
                    Ok(())
                })?;
                return Ok(true);
            }
            let toggle = matches!(
                cmd,
                WordCmd::Bold | WordCmd::Italic | WordCmd::Underline | WordCmd::Strike
            );
            let enabled = !toggle || !self.active(&cmd, selection.start);
            if selection.is_empty() {
                if self
                    .typing
                    .as_ref()
                    .is_none_or(|f| f.target != t || f.byte != selection.start)
                {
                    self.typing = Some(TypingFormat {
                        target: t,
                        byte: selection.start,
                        properties: BTreeMap::new(),
                    });
                }
                if let Some(f) = &mut self.typing {
                    f.properties.insert(key, (cmd, enabled));
                }
                return Ok(false);
            }
            self.edit_block(t.block, |doc| {
                style_target(doc, t, selection, &cmd, enabled)
            })?;
            self.typing = None;
            return Ok(true);
        }
        match cmd {
            WordCmd::Markup => {
                self.markup = !self.markup;
                return Ok(false);
            }
            WordCmd::Review => {
                self.review = !self.review;
                return Ok(false);
            }
            WordCmd::Track => {
                let enabled = !Self::tracking(&self.doc);
                self.edit(|doc| doc.set_tracking(enabled))?;
                return Ok(true);
            }
            WordCmd::Resolve(decision) => {
                self.edit(|doc| doc.resolve_revisions(decision))?;
                if target_content(&self.doc, self.target).is_err() {
                    self.target = first_target(&self.doc);
                }
                return Ok(true);
            }
            WordCmd::Outline => {
                self.outline = !self.outline;
                return Ok(false);
            }
            WordCmd::Zoom(up) => {
                self.zoom = (self.zoom + if up { 0.1 } else { -0.1 }).clamp(0.5, 2.);
                return Ok(false);
            }
            WordCmd::Paragraph => {
                let value = self.value()?;
                if selection.end > value.len()
                    || !value.is_char_boundary(selection.start)
                    || !value.is_char_boundary(selection.end)
                {
                    return Err(invalid("选区已改变，请重新选择段落"));
                }
                if t.cell.is_some() {
                    let mut text = value;
                    text.replace_range(selection, "\n");
                    return self.write(&text);
                }
                self.edit_blocks(t.block, 1, |doc| {
                    if Self::tracking(doc) {
                        return Self::splice_target(doc, t, &value, selection, "\n");
                    }
                    let p = target_mut(doc, t)?;
                    let mut after = p.clone();
                    // Retain paragraph/run properties. Nontext objects are moved exactly once.
                    docx::Document::divide_paragraph(p, &mut after, selection)?;
                    doc.insert_block_at(at, after)
                })?;
                self.target = Target {
                    block: at,
                    cell: None,
                };
                return Ok(true);
            }
            _ => {}
        }
        self.edit(|doc| match cmd {
            WordCmd::Table => doc.insert_table(
                Some(at),
                &[vec!["".into(), "".into()], vec!["".into(), "".into()]],
                None,
            ),
            WordCmd::PageBreak => doc.insert_page_break(Some(at)),
            WordCmd::Equation => doc.insert_omath(
                Some(at),
                "<m:oMath><m:r><m:t>x = a + b</m:t></m:r></m:oMath>",
            ),
            WordCmd::PictureData(data) => {
                let img = image_reader(data.as_slice())?;
                let (w, h) = img.into_dimensions().map_err(invalid)?;
                let (ext, mime) = match ::image::guess_format(&data).map_err(invalid)? {
                    ::image::ImageFormat::Png => ("png", "image/png"),
                    ::image::ImageFormat::Jpeg => ("jpg", "image/jpeg"),
                    _ => return Err(invalid("请选择 PNG 或 JPEG 图片")),
                };
                let width = i64::from(w).saturating_mul(9525).clamp(91440, 5_500_000);
                let height = width * i64::from(h) / i64::from(w.max(1));
                doc.insert_inline_picture(
                    Some(at),
                    &format!("word/media/{}.{}", uuid::Uuid::now_v7(), ext),
                    mime,
                    (*data).clone(),
                    width,
                    height,
                )?;
                Ok(())
            }
            WordCmd::Margins(narrow) => {
                doc.set_page_layout(Some([if narrow { 720 } else { 1440 }; 4]), None)
            }
            WordCmd::Landscape(_)
            | WordCmd::PaperMm(..)
            | WordCmd::MarginsMm(..)
            | WordCmd::Columns(_) => doc.edit_section_at(t.block, |s| {
                let tw = |mm: u16| docx::Twips((i64::from(mm) * 14400 + 127) / 254);
                match cmd {
                    WordCmd::MarginsMm(v, h) => {
                        s.margins = [Some(tw(v)), Some(tw(h)), Some(tw(v)), Some(tw(h))]
                    }
                    WordCmd::Columns(n) => {
                        s.column_count = Some(i64::from(n.clamp(1, 2)));
                        s.equal_width = Some(true);
                        s.columns.clear();
                    }
                    WordCmd::PaperMm(w, h) => {
                        let landscape = s.orientation.as_deref() == Some("landscape");
                        s.width = Some(tw(if landscape { h } else { w }));
                        s.height = Some(tw(if landscape { w } else { h }));
                    }
                    WordCmd::Landscape(v) => {
                        let w = s.width.unwrap_or(tw(210)).0;
                        let h = s.height.unwrap_or(tw(297)).0;
                        s.width = Some(docx::Twips(if v { w.max(h) } else { w.min(h) }));
                        s.height = Some(docx::Twips(if v { w.min(h) } else { w.max(h) }));
                        s.orientation = Some(if v { "landscape" } else { "portrait" }.into());
                    }
                    _ => {}
                }
            }),
            WordCmd::LineSpacing(v) => {
                let spacing = prop(prop(target_mut(doc, t)?, "pPr")?, "spacing")?;
                spacing.set_attr("w:line", v.to_string());
                spacing.set_attr("w:lineRule", "auto");
                Ok(())
            }
            WordCmd::Indent(up) => {
                let ind = prop(prop(target_mut(doc, t)?, "pPr")?, "ind")?;
                let old = ind
                    .attr("w:left")
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                ind.set_attr(
                    "w:left",
                    (old + if up { 420 } else { -420 })
                        .clamp(0, 31680)
                        .to_string(),
                );
                Ok(())
            }
            WordCmd::Align(a) => {
                prop(prop(target_mut(doc, t)?, "pPr")?, "jc")?.set_attr("w:val", a);
                Ok(())
            }
            WordCmd::Style(level) => {
                let preset = crate::ui::wps_menus::WORD_STYLE_PRESETS
                    .get(usize::from(level))
                    .ok_or_else(|| invalid("未知段落样式"))?;
                let style_id = match level {
                    0 => "Normal".into(),
                    4 => "Quote".into(),
                    n => format!("Heading{n}"),
                };
                let path = doc
                    .parts
                    .iter()
                    .find(|(_, e)| e.is("w", "styles"))
                    .map(|(p, _)| p.clone())
                    .unwrap_or_else(|| "word/styles.xml".into());
                if !doc.parts.contains_key(&path) {
                    doc.add_xml("styles", &path, Element::word("styles"))?;
                }
                let root = doc
                    .parts
                    .get_mut(&path)
                    .ok_or_else(|| invalid("样式部件不可用"))?;
                if !root
                    .children_named("w", "style")
                    .any(|e| e.attr("w:styleId") == Some(&style_id))
                {
                    let el = |k: &str, v: String| Element::word(k).with_attr("w:val", v);
                    let mut rp = Element::word("rPr");
                    if preset.bold {
                        rp.push(Element::word("b"));
                    }
                    if let Some([r, g, b]) = preset.color_rgb {
                        rp.push(el("color", format!("{r:02X}{g:02X}{b:02X}")));
                    }
                    rp.push(el("sz", (preset.font_pt * 2).to_string()));
                    let mut st = Element::word("style")
                        .with_attr("w:type", "paragraph")
                        .with_attr("w:styleId", &style_id)
                        .with(el("name", preset.label.into()));
                    if level != 0 {
                        st.push(el("basedOn", "Normal".into()));
                    }
                    st.push(rp);
                    root.push(st);
                }
                let p = target_mut(doc, t)?;
                let pr = prop(p, "pPr")?;
                prop(pr, "pStyle")?.set_attr("w:val", style_id);
                prop(pr, "outlineLvl")?.set_attr(
                    "w:val",
                    if matches!(level, 0 | 4) { 9 } else { level - 1 }.to_string(),
                );
                Ok(())
            }
            WordCmd::List(numbered) => {
                let id = ensure_list(doc, numbered)?;
                let pr = prop(prop(target_mut(doc, t)?, "pPr")?, "numPr")?;
                prop(pr, "numId")?.set_attr("w:val", id);
                prop(pr, "ilvl")?.set_attr("w:val", "0");
                Ok(())
            }
            _ => Err(invalid("此操作不适用于当前选区")),
        })?;
        Ok(true)
    }
    pub fn view<'a>(&'a self, p: &'a Preview, ui: &'a UiTheme) -> iced::Element<'a, Message> {
        let heads = self
            .doc
            .body()
            .elements()
            .enumerate()
            .filter_map(|(i, el)| {
                let pr = el.child("w", "pPr")?;
                let heading = pr
                    .child("w", "outlineLvl")
                    .and_then(|v| v.attr("w:val"))
                    .is_some_and(|n| n != "9")
                    || pr
                        .child("w", "pStyle")
                        .and_then(|v| v.attr("w:val"))
                        .is_some_and(|s| s.starts_with("Heading") || s.starts_with("标题"));
                heading.then(|| (i, paragraph_text(el)))
            })
            .collect::<Vec<_>>();
        let mut nav = Column::new()
            .spacing(4)
            .push(ui.label("导航大纲", 14., T::ImportantText));
        if heads.is_empty() {
            nav = nav.push(ui.label("页面", 12., T::SecondaryText));
            for i in 0..p.page_count() {
                nav = nav.push(ui.action(
                    format!("第 {} 页", i + 1),
                    Message::Word(WordEvent::Page(i)),
                    if i == p.current {
                        Button::Active
                    } else {
                        Button::Plain
                    },
                ));
            }
        } else {
            for (block, label) in heads {
                nav = nav.push(ui.action(
                    label,
                    Message::Word(WordEvent::Choose(Target { block, cell: None })),
                    Button::Plain,
                ));
            }
        }
        let surface = widget::responsive(move |s| {
            let Some(page) = p.doc.pages.get(p.current) else {
                return widget::Space::new().into();
            };
            let dims = page.display.page;
            let w = (s.width - 30.) / dims.width as f32;
            let scale = if self.whole_page {
                w.min((s.height - if self.ruler { 28. } else { 6. }) / dims.height as f32)
            } else {
                w
            }
            .clamp(0.1, 96. / 72.)
                * self.zoom;
            let width = (dims.width as f32 * scale).max(16.);
            let height = (dims.height as f32 * scale).max(16.);
            let mut layers = stack![
                widget::mouse_area(
                    image(p.handle.clone())
                        .content_fit(iced::ContentFit::Fill)
                        .width(width)
                        .height(height)
                )
                .on_press(Message::Word(WordEvent::Point(Point::ORIGIN)))
            ];
            let hits = p.doc.word_hits.get(p.current).into_iter().flatten();
            for hit in hits {
                let b = hit.rect;
                let t = hit.target;
                let x = (b.x * scale).min(width - 4.);
                let y = b.y * scale;
                let w = (b.width * scale).clamp(8., (width - x).max(8.));
                let element: iced::Element<_> = if self.target == t && p.entry.is_some() {
                    let Some(entry) = &p.entry else { continue };
                    container(
                        widget::mouse_area(entry.view(ui))
                            .on_right_press(Message::Context(ContextTarget::Word(t))),
                    )
                    .style(move |_| ui.panel(T::Paper, Some(T::FileWord), 0., false))
                    .clip(true)
                    .width(w)
                    .height((b.height * scale).max(14.))
                    .into()
                } else {
                    widget::canvas(TextHit(t))
                        .width(w)
                        .height((b.height * scale).max(14.))
                        .into()
                };
                layers = layers.push(widget::pin(element).position(Point::new(x, y)));
                if t.cell.is_none()
                    && let Some((a, b)) = self.flow
                {
                    let (lo, hi) = (a.min(b), a.max(b));
                    if (lo.0..=hi.0).contains(&t.block)
                        && let Ok(mut mark) = self.entry_for(t)
                    {
                        mark.bounds = Rectangle::new(
                            Point::ORIGIN,
                            iced::Size::new(w, (hit.rect.height * scale).max(14.)),
                        );
                        mark.font = 11. * scale;
                        let value = mark.editor.committed();
                        let from = if t.block == lo.0 { lo.1 } else { 0 };
                        let to = if t.block == hi.0 { hi.1 } else { value.len() };
                        if let (Some(from), Some(to)) = (value.get(..from), value.get(..to)) {
                            mark.editor
                                .select_acp(from.encode_utf16().count()..to.encode_utf16().count());
                            let inset = mark.inset();
                            let rects = mark
                                .scene()
                                .selection
                                .into_iter()
                                .map(|r| Rectangle {
                                    x: r.x + inset.0,
                                    y: r.y + inset.1,
                                    width: r.width,
                                    height: r.height,
                                })
                                .collect();
                            let tint = ui.color(T::Focus).scale_alpha(0.27);
                            layers = layers.push(
                                widget::pin(
                                    widget::canvas(SelectionMarks(rects, tint))
                                        .width(w)
                                        .height(mark.bounds.height),
                                )
                                .position(Point::new(x, y)),
                            );
                        }
                    }
                }
            }
            let ruler = widget::canvas(Ruler {
                ui,
                centimeters: dims.width as f32 * 2.54 / 72.,
            })
            .width(width)
            .height(22);
            let page = if self.ruler {
                Column::new().push(ruler)
            } else {
                Column::new()
            };
            let page = page
                .push(
                    container(layers)
                        .width(width)
                        .height(height)
                        .style(move |_| ui.panel(T::Paper, Some(T::Border), 0., false)),
                )
                .align_x(iced::Alignment::Center);
            container(
                crate::ui::floating_scroll(container(page).center_x(Fill))
                    .id("office-word-page")
                    .width(Fill),
            )
            .width(Fill)
            .height(Fill)
            .style(move |_| ui.panel(T::Canvas, None, 0., false))
            .into()
        });
        let mut body = row![].height(Fill);
        if self.outline {
            body = body.push(
                container(crate::ui::floating_scroll(nav))
                    .width(154)
                    .height(Fill)
                    .padding(9)
                    .style(move |_| ui.panel(T::Sidebar, Some(T::Border), 0., false)),
            );
        }
        body = body.push(surface);
        if self.review {
            body =
                body.push(self.review_drawer(ui, p.entry.as_ref().map(|e| e.editor.selection())));
        }
        body.into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracking_and_resolution_survive_save_for_body_and_cell() -> io::Result<()> {
        let mut d = docx::Document::new();
        d.replace_paragraph_runs(0, &[docx::RunSpec::plain("初稿")], None)?;
        d.insert_table(None, &[vec!["单元格".into()]], None)?;
        let mut bytes = vec![];
        d.write_new(&mut bytes)?;
        let mut w = Word::read(&bytes)?;
        w.cmd(WordCmd::Track, 0..0)?;
        w.write("初稿修订")?;
        w.target = Target {
            block: 1,
            cell: Some(0),
        };
        w.write("表内文字")?;
        let saved = w.bytes(&bytes)?;
        let w = Word::read(&saved)?;
        assert!(Word::tracking(&w.doc));
        assert!(!w.doc.main.descendants("w", "ins").is_empty());
        for (decision, body, cell) in [
            (docx::Decision::Accept, "初稿修订", "表内文字"),
            (docx::Decision::Reject, "初稿", "单元格"),
        ] {
            let mut copy = w.clone();
            copy.cmd(WordCmd::Resolve(decision), 0..0)?;
            let mut reopened = Word::read(&copy.bytes(&saved)?)?;
            assert_eq!(reopened.value()?, body);
            reopened.target = Target {
                block: 1,
                cell: Some(0),
            };
            assert_eq!(reopened.value()?, cell);
            assert!(reopened.doc.main.descendants("w", "ins").is_empty());
        }
        Ok(())
    }
    #[test]
    fn rejecting_a_tracked_paragraph_break_restores_its_original_text() -> io::Result<()> {
        let mut doc = docx::Document::new();
        doc.replace_paragraph_runs(0, &[docx::RunSpec::plain("前后")], None)?;
        let mut bytes = vec![];
        doc.write_new(&mut bytes)?;
        let mut w = Word::read(&bytes)?;
        w.cmd(WordCmd::Track, 0..0)?;
        w.cmd(WordCmd::Paragraph, 3..3)?;
        assert_eq!(w.value()?, "后");
        w.cmd(WordCmd::Resolve(docx::Decision::Reject), 0..0)?;
        assert_eq!(w.value()?, "前后");
        Ok(())
    }
    #[test]
    fn new_empty_cells_and_paragraph_splits_remain_editable() -> io::Result<()> {
        let mut doc = docx::Document::new();
        doc.replace_paragraph_runs(0, &[docx::RunSpec::plain("一二三")], None)?;
        doc.insert_table(
            None,
            &[vec!["".into(), "".into()], vec!["".into(), "".into()]],
            None,
        )?;
        let mut bytes = Vec::new();
        doc.write_new(&mut bytes)?;
        let page = super::super::word::read(Cursor::new(&bytes))?;
        let cells = page
            .word_hits
            .iter()
            .flatten()
            .filter(|h| h.target.cell.is_some())
            .collect::<Vec<_>>();
        assert_eq!(cells.len(), 4);
        assert!(cells.iter().all(|h| h.rect.width > 50.));
        let mut w = Word::read(&bytes)?;
        w.cmd(WordCmd::Paragraph, 3..6)?;
        assert_eq!(w.value()?, "三");
        w.target = Target {
            block: 0,
            cell: None,
        };
        assert_eq!(w.value()?, "一");
        w.target = Target {
            block: 2,
            cell: Some(3),
        };
        w.write("表格输入\n第二段")?;
        assert_eq!(w.value()?, "表格输入\n第二段");
        w.cmd(WordCmd::Bold, "表格输入\n".len().."表格输入\n第二段".len())?;
        let saved = w.bytes(&bytes)?;
        let mut pkg = Package::open(Cursor::new(saved), Default::default())?;
        assert!(
            docx::Document::read(&mut pkg)?
                .try_body()?
                .text()
                .contains("表格输入")
        );
        Ok(())
    }

    #[test]
    fn styled_range_and_merged_table_survive_document_save() -> io::Result<()> {
        let mut d = docx::Document::new();
        d.replace_paragraph_runs(0, &[docx::RunSpec::plain("Hello World")], None)?;
        d.insert_table(
            None,
            &[
                vec!["One".into(), "Two".into()],
                vec!["Alpha".into(), "Beta".into()],
            ],
            Some(&[3200, 3200]),
        )?;
        let mut bytes = vec![];
        d.write_new(&mut bytes)?;
        let mut w = Word::read(&bytes)?;
        w.cmd(WordCmd::Bold, 0..5)?;
        w.write("Hello WenLan")?;
        w.target = Target {
            block: 1,
            cell: Some(1),
        };
        w.write("合计")?;
        let mut pkg = Package::open(Cursor::new(w.bytes(&bytes)?), Default::default())?;
        let stored = docx::Document::read(&mut pkg)?;
        let runs = stored.resolved_runs(target(&stored, Target::default())?)?;
        assert!(runs[0].style.bold);
        assert_eq!(runs[0].text, "Hello");
        assert_eq!(paragraph_text(target(&stored, w.target)?), "合计");
        let preview = Preview::open(FileFormat::Docx, Cursor::new(w.bytes(&bytes)?))?;
        assert!(
            preview
                .doc
                .word_hits
                .iter()
                .flatten()
                .any(|h| h.target.cell == Some(1))
        );
        Ok(())
    }
}
fn ensure_list(doc: &mut docx::Document, numbered: bool) -> io::Result<String> {
    let kind = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
    let mut path = doc
        .parts
        .iter()
        .find(|(_, e)| e.is("w", "numbering"))
        .map(|(p, _)| p.clone());
    if path.is_none() {
        let p = "word/numbering.xml";
        doc.add_xml(kind, p, Element::word("numbering"))?;
        path = Some(p.into());
    }
    let root = doc
        .parts
        .get_mut(&path.ok_or_else(|| invalid("缺少编号定义"))?)
        .ok_or_else(|| invalid("缺少编号部件"))?;
    let fmt = if numbered { "decimal" } else { "bullet" };
    let abstract_id = root
        .children_named("w", "abstractNum")
        .filter_map(|e| e.attr("w:abstractNumId")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    let id = root
        .children_named("w", "num")
        .filter_map(|e| e.attr("w:numId")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    let val = |k: &str, v: &str| Element::word(k).with_attr("w:val", v);
    root.push(
        Element::word("abstractNum")
            .with_attr("w:abstractNumId", abstract_id.to_string())
            .with(
                Element::word("lvl")
                    .with_attr("w:ilvl", "0")
                    .with(val("start", "1"))
                    .with(val("numFmt", fmt))
                    .with(val("lvlText", if numbered { "%1." } else { "•" })),
            ),
    );
    root.push(
        Element::word("num")
            .with_attr("w:numId", id.to_string())
            .with(val("abstractNumId", &abstract_id.to_string())),
    );
    Ok(id.to_string())
}
struct SelectionMarks(Vec<Rectangle>, iced::Color);
impl widget::canvas::Program<Message> for SelectionMarks {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<widget::canvas::Geometry> {
        let mut frame = widget::canvas::Frame::new(renderer, b.size());
        for r in &self.0 {
            if let Some(rect) = r.intersection(&Rectangle::with_size(b.size())) {
                frame.fill_rectangle(rect.position(), rect.size(), self.1);
            }
        }
        vec![frame.into_geometry()]
    }
}
struct TextHit(Target);
impl widget::canvas::Program<Message> for TextHit {
    type State = ();
    fn update(
        &self,
        _: &mut (),
        event: &iced::Event,
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<widget::Action<Message>> {
        if matches!(
            event,
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                iced::mouse::Button::Right
            ))
        ) && cursor.is_over(bounds)
        {
            return Some(
                widget::Action::publish(Message::Context(ContextTarget::Word(self.0)))
                    .and_capture(),
            );
        }
        if matches!(
            event,
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left))
        ) {
            let point = cursor.position_in(bounds)?;
            Some(
                widget::Action::publish(Message::Word(WordEvent::Place(self.0, point, bounds)))
                    .and_capture(),
            )
        } else {
            None
        }
    }
    fn mouse_interaction(
        &self,
        _: &(),
        bounds: Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        if cursor.is_over(bounds) {
            iced::mouse::Interaction::Text
        } else {
            Default::default()
        }
    }
    fn draw(
        &self,
        _: &(),
        _: &iced::Renderer,
        _: &iced::Theme,
        _: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<widget::canvas::Geometry> {
        vec![]
    }
}

struct Ruler<'a> {
    ui: &'a UiTheme,
    centimeters: f32,
}
impl widget::canvas::Program<Message> for Ruler<'_> {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<widget::canvas::Geometry> {
        let mut f = widget::canvas::Frame::new(r, b.size());
        f.fill_rectangle(Point::ORIGIN, b.size(), self.ui.color(T::Toolbar));
        let spacing = b.width / self.centimeters.max(1.);
        let ticks = (self.centimeters * 4.).clamp(1., 1200.) as usize;
        for i in 0..=ticks {
            let x = spacing * i as f32 / 4.;
            let tall = i % 4 == 0;
            f.fill_rectangle(
                Point::new(x, if tall { 13. } else { 17. }),
                iced::Size::new(1., if tall { 8. } else { 4. }),
                self.ui.color(T::StrongBorder),
            );
            if tall && i > 0 && i < ticks {
                f.fill_text(widget::canvas::Text {
                    content: (i / 4).to_string(),
                    position: Point::new(x + 2., 0.),
                    size: 10.into(),
                    color: self.ui.color(T::SecondaryText),
                    ..Default::default()
                });
            }
        }
        vec![f.into_geometry()]
    }
}
