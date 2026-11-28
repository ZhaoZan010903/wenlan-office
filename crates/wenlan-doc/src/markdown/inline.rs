use super::{BlockKind, Document, HighlightSpan, Mode, invalid};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{collections::HashMap, io, ops::Range};
use wenlan_canvas::mermaid::{self, Diagram};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineKind {
    Strong,
    Emphasis,
    Strike,
    Underline,
    Highlight,
    Task(bool),
    Code,
    Link(String),
    Image(String),
    Math,
    Footnote(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineMark {
    pub kind: InlineKind,
    pub range: Range<usize>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub source: Range<usize>,
    pub marks: Vec<InlineKind>,
    pub object: bool,
}
#[derive(Clone, Debug)]
pub struct Projection {
    pub block: usize,
    pub range: Range<usize>,
    pub kind: BlockKind,
    pub text: String,
    pub pieces: Vec<Piece>,
    pub marks: Vec<InlineMark>,
    pub highlights: Vec<HighlightSpan>,
    pub diagram: Option<Diagram>,
    pub math: Option<String>,
    pub diagnostic: Option<(Range<usize>, String)>,
    pub show_source: bool,
    pub folded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub label: String,
    pub definition: Range<usize>,
    pub target: String,
    pub uses: Vec<Range<usize>>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineEntry {
    pub level: u8,
    pub parent: Option<usize>,
    pub block: usize,
    pub title: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Statistics {
    pub chinese: usize,
    pub words: usize,
    pub code_lines: usize,
    pub done: usize,
    pub tasks: usize,
    pub minutes: usize,
}

fn within(r: &Range<usize>, p: usize) -> bool {
    r.start <= p && p < r.end
}

fn inline(
    source: &str,
    offset: usize,
    refs: &HashMap<String, Reference>,
) -> (Vec<InlineMark>, Vec<Piece>) {
    let mut marks = Vec::new();
    let mut pieces = Vec::new();
    let options = Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_OLD_FOOTNOTES;
    let resolver = |link: pulldown_cmark::BrokenLink<'_>| {
        refs.get(&link.reference.to_lowercase())
            .map(|r| (r.target.clone().into(), "".into()))
    };
    let mut stack: Vec<InlineKind> = Vec::new();
    let mut underlines = Vec::new();
    let mut images = Vec::new();
    for (ev, local) in
        Parser::new_with_broken_link_callback(source, options, Some(resolver)).into_offset_iter()
    {
        let range = local.start + offset..local.end + offset;
        let mut emit = |text: String, kind: Option<InlineKind>, object: bool| {
            let mut styles = stack.clone();
            if let Some(k) = kind {
                marks.push(InlineMark {
                    range: range.clone(),
                    kind: k.clone(),
                });
                styles.push(k);
            }
            pieces.push(Piece {
                text,
                source: range.clone(),
                marks: styles,
                object,
            });
        };
        match ev {
            Event::Start(tag) => {
                let kind = match tag {
                    Tag::Strong => InlineKind::Strong,
                    Tag::Emphasis => InlineKind::Emphasis,
                    Tag::Strikethrough => InlineKind::Strike,
                    Tag::Link { dest_url, .. } => InlineKind::Link(dest_url.into_string()),
                    Tag::Image { dest_url, .. } => InlineKind::Image(dest_url.into_string()),
                    _ => continue,
                };
                if matches!(kind, InlineKind::Image(_)) {
                    images.push((pieces.len(), range.clone()));
                }
                marks.push(InlineMark {
                    range,
                    kind: kind.clone(),
                });
                stack.push(kind);
            }
            Event::End(
                TagEnd::Strong | TagEnd::Emphasis | TagEnd::Strikethrough | TagEnd::Link,
            ) => {
                stack.pop();
            }
            Event::End(TagEnd::Image) => {
                if let Some((start, source)) = images.pop() {
                    let alt = pieces.drain(start..).map(|p| p.text).collect();
                    pieces.push(Piece {
                        text: alt,
                        source,
                        marks: stack.clone(),
                        object: true,
                    });
                }
                stack.pop();
            }
            Event::Text(t) => emit(
                t.into_string(),
                None,
                stack.iter().any(|k| matches!(k, InlineKind::Image(_))),
            ),
            Event::Code(t) => emit(t.into_string(), Some(InlineKind::Code), false),
            Event::InlineMath(t) | Event::DisplayMath(t) => {
                let raw = &source[local.clone()];
                if t.starts_with(|c: char| c.is_ascii_digit()) && t.ends_with(char::is_whitespace) {
                    emit(raw.to_owned(), None, false)
                } else {
                    emit(t.into_string(), Some(InlineKind::Math), true)
                }
            }
            Event::FootnoteReference(t) => emit(
                t.to_string(),
                Some(InlineKind::Footnote(t.into_string())),
                true,
            ),
            Event::SoftBreak | Event::HardBreak => emit("\n".into(), None, false),
            Event::InlineHtml(t) if t.eq_ignore_ascii_case("<u>") => {
                underlines.push(range.start);
                stack.push(InlineKind::Underline);
            }
            Event::InlineHtml(t)
                if t.eq_ignore_ascii_case("</u>")
                    && stack.last() == Some(&InlineKind::Underline) =>
            {
                stack.pop();
                if let Some(start) = underlines.pop() {
                    marks.push(InlineMark {
                        kind: InlineKind::Underline,
                        range: start..range.end,
                    });
                }
            }
            Event::Html(t) | Event::InlineHtml(t) => emit(t.into_string(), None, true),
            Event::TaskListMarker(done) => emit(
                if done { "☑" } else { "☐" }.into(),
                Some(InlineKind::Task(done)),
                true,
            ),
            _ => {}
        }
    }
    let mut styled = vec![];
    for piece in pieces {
        if !piece.text.contains("==")
            || piece.object
            || piece.marks.contains(&InlineKind::Code)
            || source.get(piece.source.start - offset..piece.source.end - offset)
                != Some(piece.text.as_str())
        {
            styled.push(piece);
            continue;
        }
        let mut cursor = 0;
        while let Some(a) = piece.text[cursor..].find("==").map(|i| i + cursor) {
            let Some(b) = piece.text[a + 2..].find("==").map(|i| i + a + 2) else {
                break;
            };
            if a == b - 2 {
                break;
            }
            if a > cursor {
                styled.push(Piece {
                    text: piece.text[cursor..a].into(),
                    source: piece.source.start + cursor..piece.source.start + a,
                    ..piece.clone()
                });
            }
            let mut attrs = piece.marks.clone();
            attrs.push(InlineKind::Highlight);
            marks.push(InlineMark {
                kind: InlineKind::Highlight,
                range: piece.source.start + a..piece.source.start + b + 2,
            });
            styled.push(Piece {
                text: piece.text[a + 2..b].into(),
                source: piece.source.start + a + 2..piece.source.start + b,
                marks: attrs,
                object: false,
            });
            cursor = b + 2;
        }
        if cursor < piece.text.len() {
            styled.push(Piece {
                text: piece.text[cursor..].into(),
                source: piece.source.start + cursor..piece.source.end,
                ..piece
            });
        }
    }
    (marks, styled)
}

pub(super) fn definitions(source: &str, blocks: &[super::Block]) -> HashMap<String, Reference> {
    blocks
        .iter()
        .filter(|b| b.kind == BlockKind::Definition)
        .filter_map(|b| {
            let raw = source[b.body.clone()].trim_start();
            let (label, tail) = raw.strip_prefix('[')?.split_once("]:")?;
            let label = label.to_lowercase();
            let rest = tail.trim();
            let target = if label.starts_with('^') {
                rest
            } else if let Some(bracketed) = rest.strip_prefix('<') {
                bracketed.split_once('>').map_or(bracketed, |(url, _)| url)
            } else {
                rest.split_whitespace().next().unwrap_or("")
            }
            .to_owned();
            Some((
                label.clone(),
                Reference {
                    label,
                    definition: b.range.clone(),
                    target,
                    uses: vec![],
                },
            ))
        })
        .collect()
}
impl Document {
    /// Inline formatting shared by every position in the current source selection.
    pub fn selection_styles(&self) -> Vec<InlineKind> {
        let a = self.view.anchor.min(self.view.head);
        let b = self.view.anchor.max(self.view.head);
        let Some(block) = self.blocks.get(self.block_at(a)) else {
            return vec![];
        };
        if b > block.body.end
            || !matches!(
                block.kind,
                BlockKind::Paragraph
                    | BlockKind::Heading(_)
                    | BlockKind::List
                    | BlockKind::Quote
                    | BlockKind::Table
            )
        {
            return vec![];
        }
        let (marks, _) = inline(
            &self.source[block.body.clone()],
            block.body.start,
            &self.refs,
        );
        marks
            .into_iter()
            .filter(|m| {
                if a == b {
                    m.range.start < a && a < m.range.end
                } else {
                    m.range.start <= a && b <= m.range.end
                }
            })
            .map(|m| m.kind)
            .collect()
    }
    /// Source-only constructs in the legacy interchange contract remain editable in raw projection.
    pub fn contains_source_only_constructs(&self) -> bool {
        self.blocks.iter().any(|b| match b.kind {
            BlockKind::Frontmatter | BlockKind::Html | BlockKind::Math => true,
            BlockKind::Fence { .. } => false,
            _ => {
                self.source[b.body.clone()].trim_start().starts_with(":::")
                    || self.source[b.body.clone()].contains("<!--")
            }
        })
    }
    pub fn references(&self) -> HashMap<String, Reference> {
        let mut refs = (*self.refs).clone();
        for b in &self.blocks {
            if !matches!(
                b.kind,
                BlockKind::Paragraph
                    | BlockKind::List
                    | BlockKind::Quote
                    | BlockKind::Heading(_)
                    | BlockKind::Table
            ) {
                continue;
            }
            let (marks, _) = inline(&self.source[b.body.clone()], b.body.start, &refs);
            for m in marks {
                let raw = &self.source[m.range.clone()];
                let label = match m.kind {
                    InlineKind::Footnote(l) => format!("^{l}"),
                    InlineKind::Link(_) | InlineKind::Image(_) if raw.ends_with(']') => {
                        let last = raw
                            .rsplit_once('[')
                            .map(|(_, t)| t.trim_end_matches(']'))
                            .unwrap_or_default();
                        if last.is_empty() {
                            raw.trim_start_matches(['!', '['])
                                .split(']')
                                .next()
                                .unwrap_or_default()
                                .to_owned()
                        } else {
                            last.to_owned()
                        }
                    }
                    _ => continue,
                };
                if let Some(r) = refs.get_mut(&label.to_lowercase()) {
                    r.uses.push(m.range)
                }
            }
        }
        refs
    }
    fn project(
        &mut self,
        i: usize,
        refs: &HashMap<String, Reference>,
        hit: Option<usize>,
    ) -> io::Result<Projection> {
        let b = self.blocks[i].clone();
        let body = &self.source[b.body.clone()];
        let editing = hit.is_some_and(|pos| within(&b.range, pos));
        let mut p = Projection {
            block: i,
            range: b.range.clone(),
            kind: b.kind.clone(),
            text: String::new(),
            pieces: vec![],
            marks: vec![],
            highlights: vec![],
            diagram: None,
            math: None,
            diagnostic: None,
            show_source: false,
            folded: hit.is_some() && self.view.mode == Mode::Preview && self.folded.contains(&i),
        };
        let mut literal = false;
        match &b.kind {
            BlockKind::Fence { language, .. } if p.folded => {
                p.text = format!(
                    "{} · {} 行",
                    super::languages::display_name(language),
                    super::index::lines(body)
                        .iter()
                        .filter(|l| l.start < l.next)
                        .count()
                );
                return Ok(p);
            }
            BlockKind::Fence { language, .. }
                if matches!(language.as_str(), "mermaid" | "flow" | "sequence") =>
            {
                match mermaid::parse(language, body) {
                    Ok(diagram) => p.diagram = Some(diagram),
                    Err(d) => {
                        p.diagnostic = Some((
                            b.body.start + d.range.start..b.body.start + d.range.end,
                            d.message,
                        ))
                    }
                }
                literal = true;
                p.show_source = editing || p.diagnostic.is_some()
            }
            BlockKind::Math => {
                p.math = Some(body.trim_end_matches(['\r', '\n']).into());
                literal = true;
                p.show_source = editing
            }
            BlockKind::Fence { language, .. } if matches!(language.as_str(), "latex" | "math") => {
                p.math = Some(body.trim_end_matches(['\r', '\n']).into());
                literal = true;
                p.show_source = editing
            }
            BlockKind::Fence { .. } => {
                literal = true;
                match self.highlight(i) {
                    Ok(spans) => p.highlights = spans,
                    Err(e) => p.diagnostic = Some((b.body.clone(), e.to_string())),
                }
            }
            BlockKind::Frontmatter | BlockKind::Definition | BlockKind::Html => literal = true,
            _ => {}
        }
        let source_view = self.view.mode == Mode::Source && hit.is_some();
        if literal || source_view {
            let r = if p.show_source || source_view {
                b.range.clone()
            } else {
                b.body.clone()
            };
            p.text = self.source[r.clone()].into();
            p.pieces.push(Piece {
                text: p.text.clone(),
                source: r,
                marks: vec![],
                object: false,
            });
        } else {
            let (marks, pieces) = inline(&self.source[b.body.clone()], b.body.start, refs);
            let active = hit.and_then(|pos| {
                marks
                    .iter()
                    .filter(|m| within(&m.range, pos))
                    .min_by_key(|m| m.range.len())
            });
            if let Some(active) = active {
                let mut inserted = false;
                for piece in pieces {
                    if piece.source.start >= active.range.start
                        && piece.source.end <= active.range.end
                    {
                        if !inserted {
                            p.pieces.push(Piece {
                                text: self.source[active.range.clone()].into(),
                                source: active.range.clone(),
                                marks: vec![],
                                object: false,
                            });
                            inserted = true;
                        }
                    } else {
                        p.pieces.push(piece)
                    }
                }
            } else {
                p.pieces = pieces
            }
            p.marks = marks;
            p.text = p.pieces.iter().map(|r| r.text.as_str()).collect();
        }
        Ok(p)
    }

    pub fn visible(&mut self, range: Range<usize>) -> io::Result<Vec<Projection>> {
        self.project_many(range, Some(self.view.head))
    }
    pub fn print_blocks(&mut self, range: Range<usize>) -> io::Result<Vec<Projection>> {
        self.project_many(range, None)
    }
    fn project_many(&mut self, r: Range<usize>, hit: Option<usize>) -> io::Result<Vec<Projection>> {
        if r.end > self.blocks.len() || r.start > r.end {
            return Err(invalid("invalid block interval"));
        }
        let refs = self.refs.clone();
        let mut result = Vec::new();
        let mut hide_until = None;
        let use_folds = hit.is_some() && self.view.mode == Mode::Preview;
        let start = if !use_folds || self.folded.is_empty() {
            r.start
        } else {
            0
        };
        for i in start..r.end {
            if let Some(level) = hide_until {
                if matches!(self.blocks[i].kind,BlockKind::Heading(n) if n<=level) {
                    hide_until = None
                } else {
                    continue;
                }
            }
            if use_folds
                && self.folded.contains(&i)
                && let BlockKind::Heading(h) = self.blocks[i].kind
            {
                hide_until = Some(h)
            }
            if i >= r.start {
                result.push(self.project(i, &refs, hit)?)
            }
        }
        Ok(result)
    }
    pub fn outline(&self) -> Vec<OutlineEntry> {
        let mut out = Vec::new();
        let mut parents = Vec::<(u8, usize)>::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if let BlockKind::Heading(level) = b.kind {
                while parents.last().is_some_and(|(v, _)| *v >= level) {
                    parents.pop();
                }
                let title = self.source[b.body.clone()]
                    .trim()
                    .trim_matches('#')
                    .trim()
                    .to_owned();
                out.push(OutlineEntry {
                    level,
                    parent: parents.last().map(|(_, n)| *n),
                    block: i,
                    title,
                });
                parents.push((level, out.len() - 1));
            }
        }
        out
    }
    pub fn active_heading(&self) -> Option<usize> {
        self.outline()
            .iter()
            .rposition(|h| self.blocks[h.block].range.start <= self.view.head)
    }
    pub fn statistics(&self) -> Statistics {
        let mut s = Statistics::default();
        let refs = self.refs.clone();
        for b in &self.blocks {
            let raw = &self.source[b.body.clone()];
            if matches!(b.kind, BlockKind::Fence { .. }) {
                s.code_lines += super::index::lines(raw)
                    .iter()
                    .filter(|l| l.start < l.next)
                    .count();
                continue;
            }
            if b.kind == BlockKind::List
                && let Some((prefix, _)) = super::index::list_prefix(raw)
                && prefix.contains('[')
            {
                s.tasks += 1;
                s.done += usize::from(prefix.to_ascii_lowercase().contains("[x]"))
            }
            if matches!(
                b.kind,
                BlockKind::Frontmatter | BlockKind::Html | BlockKind::Definition
            ) {
                continue;
            }
            let (_, pieces) = inline(raw, b.body.start, &refs);
            let joined: String = pieces.iter().map(|p| p.text.as_str()).collect();
            s.chinese += joined
                .chars()
                .filter(|c| matches!(*c,'\u{3400}'..='\u{9fff}'|'\u{20000}'..='\u{323af}'))
                .count();
            s.words += joined
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '\'')
                .filter(|w| w.chars().any(|c| c.is_ascii_alphanumeric()))
                .count();
        }
        s.minutes = (s.chinese + s.words * 2).div_ceil(400);
        s
    }
    /// Search a stream of presented characters; object and paragraph boundaries terminate a match.
    pub fn search(&self, q: &str, case_sensitive: bool) -> Vec<Range<usize>> {
        if q.is_empty() {
            return vec![];
        }
        let refs = self.refs.clone();
        let mut hits = Vec::new();
        let needle = if case_sensitive {
            q.into()
        } else {
            q.to_lowercase()
        };
        for b in &self.blocks {
            let raw = &self.source[b.body.clone()];
            let pieces = if matches!(
                b.kind,
                BlockKind::Fence { .. }
                    | BlockKind::Definition
                    | BlockKind::Html
                    | BlockKind::Frontmatter
            ) {
                vec![Piece {
                    text: raw.into(),
                    source: b.body.clone(),
                    object: false,
                    marks: vec![],
                }]
            } else {
                inline(raw, b.body.start, &refs).1
            };
            let mut hay = String::new();
            let mut map = Vec::new();
            let flush =
                |hay: &mut String, map: &mut Vec<Range<usize>>, hits: &mut Vec<Range<usize>>| {
                    for (i, _) in hay.match_indices(&needle) {
                        if hits.len() >= 10001 {
                            break;
                        }
                        hits.push(map[i].start..map[i + needle.len() - 1].end);
                    }
                    hay.clear();
                    map.clear();
                };
            for p in pieces {
                if p.object {
                    flush(&mut hay, &mut map, &mut hits);
                    continue;
                }
                let exact = self.source[p.source.clone()] == p.text;
                for (off, c) in p.text.char_indices() {
                    let r = if exact {
                        p.source.start + off..p.source.start + off + c.len_utf8()
                    } else {
                        p.source.clone()
                    };
                    let start = hay.len();
                    if case_sensitive {
                        hay.push(c)
                    } else {
                        hay.extend(c.to_lowercase())
                    }
                    map.extend(std::iter::repeat_n(r, hay.len() - start));
                }
            }
            flush(&mut hay, &mut map, &mut hits);
            if hits.len() >= 10001 {
                break;
            }
        }
        hits
    }
}
