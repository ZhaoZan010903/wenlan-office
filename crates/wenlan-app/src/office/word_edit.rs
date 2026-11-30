use super::*;
use crate::ui::Button;
use iced::{
    Point, Rectangle,
    widget::{self, Column, column, row, stack},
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
    Font(String),
    Size(u16),
    Align(&'static str),
    List(bool),
    Style(u8),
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
    Comment(Option<i64>),
    SaveComment(Option<i64>, String),
    DeleteComment(i64),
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
            Self::Color(_) => "color",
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
    Place(Target, Point, Rectangle),
    Point(Point),
    Cmd(WordCmd),
    Page(usize),
}
#[derive(Clone)]
pub struct Word {
    doc: Arc<docx::Document>,
    past: VecDeque<Arc<docx::Document>>,
    future: Vec<Arc<docx::Document>>,
    pub target: Target,
    pub outline: bool,
    pub review: bool,
    pub zoom: f32,
    typing: Option<TypingFormat>,
}
#[derive(Clone)]
struct TypingFormat {
    target: Target,
    byte: usize,
    properties: BTreeMap<&'static str, (WordCmd, bool)>,
}
fn paragraph_text(e: &Element) -> String {
    e.descendants("w", "t")
        .into_iter()
        .map(Element::text)
        .collect()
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
fn write_cell(cell: &mut Element, value: &str) {
    let old: Vec<_> = cell.children_named("w", "p").map(paragraph_text).collect();
    let lines: Vec<_> = value.split('\n').collect();
    let prefix = old.iter().zip(&lines).take_while(|(a, b)| a == b).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(lines[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let positions: Vec<_> = cell
        .children
        .iter()
        .enumerate()
        .filter_map(|(i, node)| {
            node.as_element()
                .is_some_and(|e| e.is("w", "p"))
                .then_some(i)
        })
        .collect();
    let old_mid = &positions[prefix..positions.len() - suffix];
    let new_mid = &lines[prefix..lines.len() - suffix];
    for (&i, text) in old_mid.iter().zip(new_mid) {
        if let Some(p) = cell.children[i].as_element_mut() {
            replace_text(p, text);
        }
    }
    if new_mid.len() > old_mid.len() {
        let at = positions
            .get(positions.len() - suffix)
            .copied()
            .unwrap_or(cell.children.len());
        cell.children.splice(
            at..at,
            new_mid[old_mid.len()..]
                .iter()
                .map(|line| Content::Element(docx::paragraph(line))),
        );
    } else {
        for &i in old_mid[new_mid.len()..].iter().rev() {
            cell.children.remove(i);
        }
    }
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
fn replace_text(p: &mut Element, text: &str) {
    let old = paragraph_text(p);
    if old == text {
        return;
    }
    let (range, inserted_range) = changed_text(&old, text);
    splice_text(p, range, &text[inserted_range]);
}
fn splice_text(p: &mut Element, range: Range<usize>, replacement: &str) {
    fn visit(
        e: &mut Element,
        at: &mut usize,
        range: &Range<usize>,
        replacement: &str,
        inserted: &mut bool,
    ) {
        if e.is("w", "t") {
            let original = e.text();
            let start = *at;
            *at += original.len();
            if (range.is_empty() && start <= range.start && range.start <= *at)
                || (start < range.end && *at > range.start)
            {
                let a = range.start.saturating_sub(start).min(original.len());
                let b = range.end.saturating_sub(start).min(original.len());
                let insert = if !*inserted {
                    *inserted = true;
                    replacement
                } else {
                    ""
                };
                let result = format!("{}{insert}{}", &original[..a], &original[b..]);
                if result != original {
                    e.set_text(result);
                    e.set_attr("xml:space", "preserve");
                }
            }
        } else {
            for c in e.elements_mut() {
                visit(c, at, range, replacement, inserted);
            }
        }
    }
    let mut inserted = false;
    visit(p, &mut 0, &range, replacement, &mut inserted);
    if !inserted {
        p.push(docx::run(replacement));
    }
}
fn divide_paragraph(before: &mut Element, after: &mut Element, cut: Range<usize>) {
    fn divide(e: &mut Element, tail: &mut Element, at: &mut usize, cut: &Range<usize>) {
        let mut left = Vec::new();
        let mut right = Vec::new();
        for item in std::mem::take(&mut e.children) {
            match item {
                Content::Element(mut el) if el.is("w", "t") => {
                    let original = el.text();
                    let a = cut.start.saturating_sub(*at).min(original.len());
                    let b = cut.end.saturating_sub(*at).min(original.len());
                    *at += original.len();
                    if a != 0 {
                        let mut first = el.clone();
                        first.set_text(&original[..a]);
                        first.set_attr("xml:space", "preserve");
                        left.push(Content::Element(first));
                    }
                    if b < original.len() {
                        el.set_text(&original[b..]);
                        el.set_attr("xml:space", "preserve");
                        right.push(Content::Element(el));
                    }
                }
                Content::Element(el) if el.is("w", "pPr") || el.is("w", "rPr") => {
                    left.push(Content::Element(el.clone()));
                    right.push(Content::Element(el));
                }
                Content::Element(mut el) if !el.descendants("w", "t").is_empty() => {
                    let mut rest = el.clone();
                    divide(&mut el, &mut rest, at, cut);
                    if el.elements().any(|c| !c.is("w", "rPr")) {
                        left.push(Content::Element(el));
                    }
                    if rest.elements().any(|c| !c.is("w", "rPr")) {
                        right.push(Content::Element(rest));
                    }
                }
                other if *at < cut.start => left.push(other),
                other => right.push(other),
            }
        }
        e.children = left;
        tail.children = right;
    }
    divide(before, after, &mut 0, &cut);
}

fn set_style(r: &mut Element, cmd: &WordCmd, enabled: bool) -> io::Result<()> {
    let pr = prop(r, "rPr")?;
    let (key, val) = match cmd {
        WordCmd::Bold => ("b", None),
        WordCmd::Italic => ("i", None),
        WordCmd::Underline => ("u", Some("single".to_string())),
        WordCmd::Strike => ("strike", None),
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
    let mut at = 0;
    let mut applied = false;
    fn visit(
        p: &mut Element,
        at: &mut usize,
        sel: &Range<usize>,
        cmd: &WordCmd,
        enabled: bool,
        applied: &mut bool,
    ) -> io::Result<()> {
        let mut out = Vec::new();
        for mut item in std::mem::take(&mut p.children) {
            if let Some(r) = item.as_element_mut() {
                if r.is("w", "r") {
                    let text = paragraph_text(r);
                    let start = *at;
                    *at += text.len();
                    let relevant = if sel.is_empty() {
                        start <= sel.start && sel.start <= *at && !*applied
                    } else {
                        start < sel.end && *at > sel.start
                    };
                    if relevant {
                        *applied = true;
                        let a = sel.start.saturating_sub(start).min(text.len());
                        let b = sel.end.saturating_sub(start).min(text.len());
                        if !sel.is_empty()
                            && (a > 0 || b < text.len())
                            && r.elements().all(|e| e.is("w", "t") || e.is("w", "rPr"))
                        {
                            for (part, style) in [
                                (&text[..a], false),
                                (&text[a..b], true),
                                (&text[b..], false),
                            ] {
                                if part.is_empty() {
                                    continue;
                                }
                                let mut piece = r.clone();
                                replace_text(&mut piece, part);
                                if style {
                                    set_style(&mut piece, cmd, enabled)?;
                                }
                                out.push(Content::Element(piece));
                            }
                            continue;
                        }
                        set_style(r, cmd, enabled)?;
                    }
                } else if !r.is("w", "pPr") {
                    visit(r, at, sel, cmd, enabled, applied)?;
                }
            }
            out.push(item);
        }
        p.children = out;
        Ok(())
    }
    visit(p, &mut at, &sel, cmd, enabled, &mut applied)?;
    if !applied {
        let mut r = docx::run("");
        set_style(&mut r, cmd, enabled)?;
        p.push(r);
    }
    Ok(())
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
        let doc = docx::Document::read(&mut pkg)?;
        doc.check_editable()?;
        let target = first_target(&doc);
        Ok(Self {
            doc: Arc::new(doc),
            past: VecDeque::new(),
            future: vec![],
            target,
            outline: true,
            review: false,
            zoom: 1.,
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
        self.past.push_back(self.doc.clone());
        if self.past.len() > 40 {
            self.past.pop_front();
        }
        self.future.clear();
        self.doc = Arc::new(d);
        Ok(())
    }
    pub fn undo(&mut self, redo: bool) -> bool {
        let next = if redo {
            self.future
                .pop()
                .inspect(|_| self.past.push_back(self.doc.clone()))
        } else {
            self.past
                .pop_back()
                .inspect(|_| self.future.push(self.doc.clone()))
        };
        if let Some(s) = next {
            self.doc = s;
            self.typing = None;
            if target_content(&self.doc, self.target).is_err() {
                self.target = first_target(&self.doc);
            }
            true
        } else {
            false
        }
    }
    pub(super) fn active(&self, cmd: &WordCmd, byte: usize) -> bool {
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
    // The bulk kernel rebuilds each matching paragraph as one run. Rich or tracked stories
    // need the range-based edit below to preserve run formatting, anchors and revision IDs.
    pub(super) fn plain_replace_all(
        &mut self,
        query: &str,
        replacement: &str,
        case: bool,
    ) -> io::Result<bool> {
        if self.doc.is_tracking()
            || !self
                .doc
                .body()
                .elements()
                .filter(|e| !e.is("w", "sectPr"))
                .all(|p| {
                    p.is("w", "p")
                        && p.elements().all(|e| e.is("w", "pPr") || e.is("w", "r"))
                        && p.children_named("w", "r").count() <= 1
                        && p.children_named("w", "r").all(|r| {
                            r.elements().all(|e| e.is("w", "t") || e.is("w", "rPr"))
                                && r.children_named("w", "t").count() <= 1
                        })
                        && (case
                            || paragraph_text(p)
                                .chars()
                                .all(|c| c.to_lowercase().count() == 1))
                })
            || (!case && !query.chars().all(|c| c.to_lowercase().count() == 1))
        {
            return Ok(false);
        }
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
                splice_text(e, removed, replacement);
            } else if !old[removed.clone()].contains('\n') && !replacement.contains('\n') {
                let prefix = &old[..removed.start];
                let local = prefix.rsplit('\n').next().map_or(0, str::len);
                let index = prefix.bytes().filter(|b| *b == b'\n').count();
                if let Some(p) = e.elements_mut().filter(|p| p.is("w", "p")).nth(index) {
                    splice_text(p, local..local + removed.len(), replacement);
                } else if index == 0 && old.is_empty() {
                    e.push(docx::paragraph(replacement));
                } else {
                    return Err(invalid("单元格段落已改变"));
                }
            } else {
                let mut value = old.to_string();
                value.replace_range(removed, replacement);
                write_cell(e, &value);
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
        let position = |byte| {
            let prefix = &old[..byte];
            docx::Position {
                paragraph: base + prefix.bytes().filter(|b| *b == b'\n').count(),
                character: prefix
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .count(),
            }
        };
        let next = doc.next_revision_id()?;
        let container = if t.cell.is_some() {
            target_content_mut(doc, t)?
        } else {
            doc.body_mut()
        };
        docx::track_in_container(
            container,
            position(removed.start),
            position(removed.end),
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
    pub(super) fn entry(&self) -> io::Result<entry::Entry> {
        let content = target_content(&self.doc, self.target)?;
        let paragraphs = if self.target.cell.is_some() {
            content.children_named("w", "p").collect::<Vec<_>>()
        } else {
            vec![content]
        };
        let mut styles = Vec::new();
        let mut offset = 0;
        for p in paragraphs {
            for run in p.descendants("w", "r") {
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
            .filter(|f| f.target == self.target)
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
        let source = self.value()?;
        let mut entry = entry::Entry::new(source.clone(), self.zoom * (11. * 4. / 3.));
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
        self.edit(|doc| {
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
        if let Some(key) = cmd.character_property() {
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
            self.edit(|doc| style_target(doc, t, selection, &cmd, enabled))?;
            self.typing = None;
            return Ok(true);
        }
        match cmd {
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
                self.edit(|doc| {
                    if Self::tracking(doc) {
                        return Self::splice_target(doc, t, &value, selection, "\n");
                    }
                    let p = target_mut(doc, t)?;
                    let mut after = p.clone();
                    // Retain paragraph/run properties. Nontext objects are moved exactly once.
                    divide_paragraph(p, &mut after, selection);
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
            WordCmd::Landscape(v) => doc.set_page_layout(None, Some(v)),
            WordCmd::Align(a) => {
                prop(prop(target_mut(doc, t)?, "pPr")?, "jc")?.set_attr("w:val", a);
                Ok(())
            }
            WordCmd::Style(level) => {
                let p = target_mut(doc, t)?;
                let pr = prop(p, "pPr")?;
                prop(pr, "pStyle")?.set_attr(
                    "w:val",
                    if level == 0 {
                        "Normal".into()
                    } else {
                        format!("Heading{level}")
                    },
                );
                prop(pr, "outlineLvl")?
                    .set_attr("w:val", if level == 0 { 9 } else { level - 1 }.to_string());
                style_range(
                    p,
                    0..paragraph_text(p).len(),
                    &WordCmd::Size(match level {
                        1 => 22,
                        2 => 16,
                        _ => 11,
                    }),
                    true,
                )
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
            let scale = ((s.width - 30.) / dims.width as f32).clamp(0.1, 96. / 72.) * self.zoom;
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
            }
            let ruler = widget::canvas(Ruler {
                ui,
                centimeters: dims.width as f32 * 2.54 / 72.,
            })
            .width(width)
            .height(22);
            let page = column![
                ruler,
                container(layers)
                    .width(width)
                    .height(height)
                    .style(move |_| ui.panel(T::Paper, Some(T::Border), 0., false))
            ]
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
            body = body.push(self.review_drawer(ui));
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
