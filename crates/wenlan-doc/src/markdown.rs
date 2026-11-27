//! Source-backed Markdown editing. All public offsets address original UTF-8 bytes,
//! including both bytes of a CRLF. Projections and syntax caches are disposable.
mod commands;
mod editing;
mod highlight;
mod index;
mod inline;
pub mod languages;
mod layout;
mod table_layout;
pub use commands::{Alignment, resolve_resource};
pub use editing::{InsertBlock, SourceLine};
use highlight::Cache;
pub use highlight::{GrammarCoverage, HighlightSpan, grammar_coverage};
pub use index::{Block, BlockKind};
use index::{Line, index, lines};
pub use inline::{InlineKind, InlineMark, OutlineEntry, Piece, Projection, Reference, Statistics};
pub use layout::{LayoutBlock, LayoutLink};
use std::{
    collections::{HashMap, HashSet},
    io,
    ops::Range,
};

pub const DISK_SOURCE_THRESHOLD: usize = 262_144;
pub fn initial_mode(source: &str, disk: bool) -> Mode {
    if disk && source.len() >= DISK_SOURCE_THRESHOLD {
        Mode::Source
    } else {
        Mode::Preview
    }
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    Source,
    #[default]
    Preview,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub mode: Mode,
    pub anchor: usize,
    pub head: usize,
    pub scroll_byte: usize,
    pub soft_wrap: bool,
    pub typewriter: bool,
    pub focus: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    pub range: Range<usize>,
    pub text: String,
}
#[derive(Clone, Debug)]
struct Undo {
    forward: Vec<Patch>,
    inverse: Vec<Patch>,
    before: View,
    after: View,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Structural edits may affect headings, references or statistics outside the edited block.
    pub reindexed: bool,
    pub highlighted_lines: usize,
    pub blocks: Vec<usize>,
}

pub struct Document {
    source: String,
    blocks: Vec<Block>,
    lines: Vec<Line>,
    refs: std::sync::Arc<HashMap<String, Reference>>,
    caches: HashMap<usize, Cache>,
    images: HashMap<String, (wenlan_model::id::AssetId, f64, f64)>,
    folded: HashSet<usize>,
    pub view: View,
    undo: Vec<Undo>,
    redo: Vec<Undo>,
    pub last_work: Work,
    pub revision: u64,
}

fn invalid(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s)
}
fn shift(v: usize, delta: isize) -> usize {
    v.saturating_add_signed(delta)
}
fn offset_after(pos: usize, r: &Range<usize>, new: usize) -> usize {
    if pos < r.start {
        pos
    } else if pos < r.end {
        r.start + (pos - r.start).min(new)
    } else {
        shift(pos, new as isize - r.len() as isize)
    }
}
fn move_range(r: &mut Range<usize>, d: isize) {
    r.start = shift(r.start, d);
    r.end = shift(r.end, d);
}
impl Document {
    pub fn open(source: String) -> io::Result<Self> {
        Self::open_with_disk(source, true)
    }
    pub fn open_with_disk(source: String, disk: bool) -> io::Result<Self> {
        let ls = lines(&source);
        let blocks = index(&source, &ls);
        let refs = std::sync::Arc::new(inline::definitions(&source, &blocks));
        Ok(Self {
            refs,
            view: View {
                soft_wrap: true,
                mode: initial_mode(&source, disk),
                ..View::default()
            },
            source,
            blocks,
            lines: ls,
            caches: HashMap::new(),
            images: HashMap::new(),
            folded: HashSet::new(),
            undo: vec![],
            redo: vec![],
            last_work: Work::default(),
            revision: 0,
        })
    }
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Enumerate resource destinations without shaping or rasterizing hidden blocks.
    pub fn image_references(&self) -> Vec<String> {
        use pulldown_cmark::{Event, Parser, Tag};
        let mut seen = std::collections::BTreeSet::new();
        for event in Parser::new(&self.source) {
            if let Event::Start(Tag::Image { dest_url, .. }) = event {
                seen.insert(dest_url.into_string());
            }
        }
        seen.into_iter().collect()
    }
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
    /// Release only derived, tab-local data when a host hides this editor.
    pub fn release_projection_cache(&mut self) {
        self.caches.clear();
        self.images.clear();
    }
    pub fn clear_image_bindings(&mut self) {
        self.images.clear();
    }
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
    pub fn line_at(&self, byte: usize) -> usize {
        self.lines
            .partition_point(|l| l.start <= byte)
            .saturating_sub(1)
    }
    pub fn block_at(&self, byte: usize) -> usize {
        self.blocks
            .partition_point(|b| b.range.start <= byte)
            .saturating_sub(1)
    }
    pub fn select(&mut self, anchor: usize, head: usize) -> io::Result<()> {
        if !self.source.is_char_boundary(anchor) || !self.source.is_char_boundary(head) {
            return Err(invalid("selection splits UTF-8 or exceeds source"));
        }
        self.view.anchor = anchor;
        self.view.head = head;
        Ok(())
    }
    pub fn toggle_mode(&mut self) {
        self.view.mode = match self.view.mode {
            Mode::Preview => Mode::Source,
            Mode::Source => Mode::Preview,
        };
    }
    pub fn toggle_fold(&mut self, block: usize) -> io::Result<()> {
        if block >= self.blocks.len() {
            return Err(invalid("invalid block"));
        }
        if !self.folded.remove(&block) {
            self.folded.insert(block);
        }
        Ok(())
    }
    pub fn is_folded(&self, block: usize) -> bool {
        self.folded.contains(&block)
    }
    pub fn focus_mask(&self, index: usize) -> bool {
        !self.view.focus || index == self.block_at(self.view.head)
    }
    pub fn scroll_target(&self, caret_y: f64, viewport_height: f64) -> Option<f64> {
        self.view
            .typewriter
            .then(|| (caret_y - viewport_height * 0.5).max(0.0))
    }
    pub fn extract_code(&self, i: usize) -> io::Result<&str> {
        let b = self
            .blocks
            .get(i)
            .filter(|b| matches!(b.kind, BlockKind::Fence { .. }))
            .ok_or_else(|| invalid("expected fenced code block"))?;
        Ok(&self.source[b.body.clone()])
    }
    pub fn set_language(&mut self, i: usize, lang: &str) -> io::Result<()> {
        let lang = languages::normalize(lang);
        if !languages::LANGUAGES.contains(&lang.as_str())
            && !languages::FIGURE_LANGUAGES.contains(&lang.as_str())
        {
            return Err(invalid("unregistered language"));
        }
        let Some(Block {
            kind: BlockKind::Fence { info, .. },
            ..
        }) = self.blocks.get(i)
        else {
            return Err(invalid("expected fence"));
        };
        self.replace(info.clone(), &lang)
    }
    pub fn replace(&mut self, r: Range<usize>, text: &str) -> io::Result<()> {
        let head = r.start + text.len();
        self.transaction(
            vec![Patch {
                range: r,
                text: text.to_owned(),
            }],
            head,
            head,
        )
    }
    /// Source patches refer to the same pre-edit revision. Apply back-to-front as a single undoable command.
    pub fn transaction(
        &mut self,
        mut patches: Vec<Patch>,
        anchor: usize,
        head: usize,
    ) -> io::Result<()> {
        patches.sort_by_key(|p| p.range.start);
        let mut end = 0;
        let mut delta = 0isize;
        let mut inverse = Vec::new();
        for p in &patches {
            if p.range.start < end {
                return Err(invalid("overlapping source patches"));
            }
            let old = self
                .source
                .get(p.range.clone())
                .ok_or_else(|| invalid("invalid source range"))?;
            let start = shift(p.range.start, delta);
            inverse.push(Patch {
                range: start..start + p.text.len(),
                text: old.to_owned(),
            });
            delta += p.text.len() as isize - p.range.len() as isize;
            end = p.range.end;
        }
        // Validate selection in the result without copying the entire document.
        let boundary = |pos: usize| {
            let mut displacement = 0isize;
            for (edit, rev) in patches.iter().zip(&inverse) {
                if pos < rev.range.start {
                    break;
                }
                if pos <= rev.range.end {
                    return edit.text.is_char_boundary(pos - rev.range.start);
                }
                displacement += edit.text.len() as isize - edit.range.len() as isize;
            }
            self.source.is_char_boundary(shift(pos, -displacement))
        };
        if !boundary(anchor) || !boundary(head) {
            return Err(invalid("invalid post-edit selection"));
        }
        let before = self.view.clone();
        self.apply(&patches)?;
        self.select(anchor, head)?;
        self.undo.push(Undo {
            forward: patches,
            inverse,
            before,
            after: self.view.clone(),
        });
        self.redo.clear();
        Ok(())
    }
    fn apply(&mut self, patches: &[Patch]) -> io::Result<()> {
        self.last_work = Work::default();
        for p in patches.iter().rev() {
            let scroll = offset_after(self.view.scroll_byte, &p.range, p.text.len());
            let b = self.block_at(p.range.start);
            let line = self.line_at(p.range.start);
            let delta = p.text.len() as isize - p.range.len() as isize;
            let in_code = matches!(self.blocks[b].kind, BlockKind::Fence { .. })
                && p.range.start >= self.blocks[b].body.start
                && p.range.end <= self.blocks[b].body.end
                && p.range.end <= self.lines[line].end
                && self.lines[line].start < self.blocks[b].body.end
                && !p.text.contains(['\r', '\n']);
            let fast = in_code && {
                let mut new = self.source[self.lines[line].start..self.lines[line].end].to_owned();
                new.replace_range(
                    p.range.start - self.lines[line].start..p.range.end - self.lines[line].start,
                    &p.text,
                );
                index::fence(&new).is_none()
            };
            let old_start = self.blocks[b].range.start;
            self.source.replace_range(p.range.clone(), &p.text);
            if fast {
                self.lines[line].end = shift(self.lines[line].end, delta);
                self.lines[line].next = shift(self.lines[line].next, delta);
                self.blocks[b].range.end = shift(self.blocks[b].range.end, delta);
                self.blocks[b].body.end = shift(self.blocks[b].body.end, delta);
                if delta != 0 {
                    for reference in std::sync::Arc::make_mut(&mut self.refs).values_mut() {
                        if reference.definition.start >= p.range.end {
                            move_range(&mut reference.definition, delta)
                        }
                    }
                    for l in &mut self.lines[line + 1..] {
                        l.start = shift(l.start, delta);
                        l.end = shift(l.end, delta);
                        l.next = shift(l.next, delta)
                    }
                    for other in &mut self.blocks[b + 1..] {
                        move_range(&mut other.range, delta);
                        move_range(&mut other.body, delta);
                        if let BlockKind::Fence { info, .. } = &mut other.kind {
                            move_range(info, delta)
                        }
                    }
                }
            } else {
                self.last_work.reindexed = true;
                let old = std::mem::take(&mut self.blocks);
                self.lines = lines(&self.source);
                self.blocks = index(&self.source, &self.lines);
                self.refs = std::sync::Arc::new(inline::definitions(&self.source, &self.blocks));
                // Reuse unaffected caches/fold state by transformed source position.
                let locate = |k: usize| {
                    let ob = &old[k];
                    let pos = if ob.range.end <= p.range.start {
                        ob.range.start
                    } else if ob.range.start >= p.range.end && k != b {
                        shift(ob.range.start, delta)
                    } else if k == b {
                        old_start
                    } else {
                        return None;
                    };
                    self.blocks
                        .binary_search_by_key(&pos, |v| v.range.start)
                        .ok()
                };
                self.caches = std::mem::take(&mut self.caches)
                    .into_iter()
                    .filter_map(|(k, v)| Some((locate(k)?, v)))
                    .collect();
                self.folded = std::mem::take(&mut self.folded)
                    .into_iter()
                    .filter_map(locate)
                    .collect();
            }
            let new_b = self.block_at(old_start.min(self.source.len()));
            if self.caches.contains_key(&new_b) && self.ensure_highlight(new_b).is_err() {
                // A syntax engine diagnostic must never discard an accepted edit or its undo record.
                self.caches.remove(&new_b);
            }
            self.view.scroll_byte = scroll;
        }
        self.revision += 1;
        Ok(())
    }
    pub fn undo(&mut self) -> io::Result<bool> {
        let Some(action) = self.undo.pop() else {
            return Ok(false);
        };
        let mode = self.view.mode;
        self.apply(&action.inverse)?;
        self.view = action.before.clone();
        self.view.mode = mode;
        self.redo.push(action);
        Ok(true)
    }
    pub fn redo(&mut self) -> io::Result<bool> {
        let Some(action) = self.redo.pop() else {
            return Ok(false);
        };
        let mode = self.view.mode;
        self.apply(&action.forward)?;
        self.view = action.after.clone();
        self.view.mode = mode;
        self.undo.push(action);
        Ok(true)
    }
    fn ensure_highlight(&mut self, i: usize) -> io::Result<()> {
        let b = &self.blocks[i];
        if let BlockKind::Fence { language, .. } = &b.kind {
            let n = self
                .caches
                .entry(i)
                .or_default()
                .update(language, &self.source[b.body.clone()])?;
            if n > 0 {
                self.last_work.highlighted_lines += n;
                if !self.last_work.blocks.contains(&i) {
                    self.last_work.blocks.push(i);
                }
            }
        }
        Ok(())
    }
    pub fn highlight(&mut self, i: usize) -> io::Result<Vec<HighlightSpan>> {
        self.extract_code(i)?;
        self.ensure_highlight(i)?;
        Ok(self.caches[&i].spans(self.blocks[i].body.start))
    }
    pub fn line_range(&self, i: usize) -> Option<Range<usize>> {
        self.lines.get(i).map(|l| l.start..l.end)
    }
    /// Only allocate decorations for the requested viewport. The edit transaction
    /// already updates any initialized cache for the changed fence.
    pub fn highlight_lines(
        &mut self,
        i: usize,
        visible: Range<usize>,
    ) -> io::Result<Vec<HighlightSpan>> {
        self.extract_code(i)?;
        if !self.caches.contains_key(&i) {
            self.ensure_highlight(i)?;
        }
        let block = &self.blocks[i];
        let first = self.line_at(block.body.start);
        let cache = &self.caches[&i];
        let mut spans = Vec::new();
        for line in first.max(visible.start)..visible.end.min(block.lines.end) {
            spans.extend(cache.line_spans(line - first, self.lines[line].start));
        }
        Ok(spans)
    }
    pub fn raw_mark(&self, r: Range<usize>) -> Option<&str> {
        self.source.get(r)
    }
}
