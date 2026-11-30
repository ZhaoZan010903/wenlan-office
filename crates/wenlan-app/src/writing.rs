//! Window-independent editing state for local Markdown and TXT tabs.
//! Markdown positions address original UTF-8 bytes; TXT positions address its
//! persistent LF projection in UTF-16. Only a bounded neighborhood crosses TSF.
mod commands;
mod input;
pub use wenlan_model::drawing::ManuscriptTheme;
mod jobs;
mod scene;
#[cfg(test)]
mod tests;
mod views;
mod word_export;

use crate::{
    platform::Snapshot,
    render::{Assets, Frame},
};
use iced::{Task, keyboard};
use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, Write},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use unicode_segmentation::UnicodeSegmentation;
use wenlan_doc::{
    markdown::{self, Alignment, BlockKind, Mode},
    shaping::Shaper,
    text::{LineCommand, LineEnding, TextDocument, TextEncoding},
};
use wenlan_model::{
    drawing::{Rect, Theme},
    id::AssetId,
};

#[derive(Clone, Debug)]
pub enum WritingMsg {
    ToggleMode,
    Undo,
    Redo,
    Copy,
    Paste(String),
    CopyCode,
    CopyExpired(std::time::Instant),
    CopyHtml,
    CopyPlain,
    PastePlain(String),
    ClearFormat,
    Link,
    Footnote,
    Toc,
    List(bool),
    PageWidth(bool),
    SetTheme(ManuscriptTheme),
    ToggleEndings,
    ExportWord,
    ToggleCase,
    ToggleRegex,
    ToggleFold,
    ToggleWrap,
    Focus,
    Typewriter,
    LanguagePicker,
    LanguageQuery(String),
    Language(String),
    JumpHeading(usize),
    JumpRef(String, Option<usize>),
    Align(Alignment),
    InsertRow,
    InsertBlock(markdown::InsertBlock),
    Mark(&'static str),
    ToggleTask(usize),
    Bookmark,
    BookmarkLine(usize),
    NextBookmark(bool),
    Line(LineCommand),
    Encoding(TextEncoding),
    FormatEncoding(TextEncoding, bool),
    Ending(LineEnding),
    Bom,
    OpenFind,
    OpenGoto,
    ClosePanel,
    Query(String),
    Replacement(String),
    Search,
    ReplaceOne,
    ReplaceAll,
    Goto(String),
    Go,
    HitResult(usize),
    Export,
    CancelJob,
    Job(JobResult),
}
pub enum Effect {
    None,
    FocusLanguage,
    Copy(String),
    CopyRich {
        source: String,
        plain: String,
        html: String,
    },
    ExportPdf,
    ExportWord,
    Task(Task<WritingMsg>),
}
pub enum WritingSnapshot {
    Markdown { source: String, bom: bool },
    Text(TextDocument),
}
impl WritingSnapshot {
    pub fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Markdown { source, bom } => {
                if *bom {
                    w.write_all(b"\xef\xbb\xbf")?;
                }
                w.write_all(source.as_bytes())
            }
            Self::Text(doc) => doc.write_to(w, &AtomicBool::new(false)).map_err(invalid),
        }
    }
}
#[derive(Clone, Debug)]
pub enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    Enter,
    Tab,
    InsertRow,
    SelectAll,
}
#[derive(Clone, Debug)]
pub struct InputWindow {
    pub text: String,
    pub origin: usize,
    pub anchor: usize,
    pub head: usize,
    revision: u64,
    original: (usize, usize),
    truncated: bool,
}
pub(crate) enum Body {
    Markdown {
        doc: markdown::Document,
        bom: bool,
    },
    Text {
        doc: TextDocument,
        anchor: usize,
        head: usize,
    },
}
#[derive(Clone, Debug)]
pub struct JobResult {
    generation: u64,
    value: Arc<Mutex<Option<Outcome>>>,
}
enum Outcome {
    Found(Vec<Range<usize>>, bool),
    Replaced(TextDocument, usize),
    Exported(PathBuf),
    Printed,
    Cancelled,
    Failed(String),
}
impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("completed writing operation")
    }
}
#[derive(Default)]
struct Panel {
    find: bool,
    goto: bool,
    languages: bool,
    query: String,
    replacement: String,
    number: String,
    language: String,
    case_sensitive: bool,
    regex: bool,
    hits: Vec<Range<usize>>,
    limit: bool,
}
pub struct Writing {
    body: Body,
    pub theme: ManuscriptTheme,
    pub wide: bool,
    pub text_wrap: bool,
    wrap_start: usize,
    visual_rows: Vec<(usize, usize)>,
    flash: Option<(usize, std::time::Instant)>,
    pub motion_enabled: bool,
    hover_block: Option<usize>,
    focus_opacity: BTreeMap<usize, crate::ui::motion::Tween>,
    focus_transition: Option<std::time::Instant>,
    typewriter_line: Option<usize>,
    block_regions: Vec<(Range<f64>, usize)>,
    pub caret_blink: bool,
    caret_visible: bool,
    last_animation: std::time::Instant,
    caret_epoch: std::time::Instant,
    typewriter_tween: Option<(std::time::Instant, f64)>,
    fold_tween: Option<(usize, std::time::Instant, bool)>,
    pub show_endings: bool,
    pub ribbon_tab: usize,
    inline_styles: Vec<markdown::InlineKind>,
    style_selection: Option<(u64, Range<usize>)>,
    copied_fence: Option<(usize, std::time::Instant)>,
    version: Arc<AtomicU64>,
    shaper: Option<Shaper>,
    pub(crate) top: usize,
    left: usize,
    screen_height: f32,
    screen_width: f32,
    caret: Rect,
    boxes: Vec<scene::HitBox>,
    draft_boxes: Vec<scene::HitBox>,
    gutter: Vec<(Range<f64>, usize, bool)>,
    tools: Vec<(Rect, usize, WritingMsg)>,
    preedit: Option<(String, Option<(usize, usize)>)>,
    panel: Panel,
    message: String,
    stats: markdown::Statistics,
    markdown_ending: &'static str,
    hovered_fence: Option<usize>,
    fence_regions: Vec<(Rect, usize)>,
    headings: Vec<markdown::OutlineEntry>,
    references: BTreeMap<String, markdown::Reference>,
    assets: Assets,
    image_bytes: BTreeMap<AssetId, Arc<Vec<u8>>>,
    image_refs: BTreeMap<String, (AssetId, f64, f64)>,
    txt_undo: Vec<(usize, usize)>,
    txt_redo: Vec<(usize, usize)>,
    generation: u64,
    job: Option<Arc<AtomicBool>>,
    progress: Arc<AtomicU64>,
    pub(crate) visible_rows: usize,
    spare_rows: usize,
    active_fence: Option<usize>,
    resource_location: Option<(PathBuf, Vec<PathBuf>)>,
    last_images: Option<Vec<String>>,
    images_dirty: bool,
    fence_edits: std::collections::VecDeque<std::time::Duration>,
}
fn invalid(s: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, s.to_string())
}
fn markdown_inset(width: f64) -> f64 {
    ((width - 780.) / 2.).max(if width > 620. { 40. } else { 20. })
}

impl Writing {
    pub fn copy_feedback(&self) -> Option<std::time::Instant> {
        self.copied_fence.map(|(_, at)| at)
    }
    pub fn animation_remaining_ms(&self) -> u64 {
        if !self.motion_enabled {
            return 0;
        }
        let remaining =
            |at: std::time::Instant, ms: u64| ms.saturating_sub(at.elapsed().as_millis() as u64);
        self.flash
            .map_or(0, |(_, at)| remaining(at, 900))
            .max(self.focus_transition.map_or(0, |at| remaining(at, 230)))
            .max(self.fold_tween.map_or(0, |(_, at, _)| remaining(at, 200)))
            .max(
                self.typewriter_tween
                    .map_or(0, |(at, _)| remaining(at, 200)),
            )
    }
    pub fn animation_due(&self) -> bool {
        self.animation_remaining_ms() > 0 && self.last_animation.elapsed().as_millis() >= 30
    }
    fn new(body: Body) -> Self {
        let mut out = Self {
            body,
            theme: Default::default(),
            wide: false,
            text_wrap: false,
            wrap_start: 0,
            visual_rows: vec![],
            flash: None,
            motion_enabled: false,
            hover_block: None,
            focus_opacity: Default::default(),
            focus_transition: None,
            typewriter_line: None,
            block_regions: vec![],
            caret_blink: false,
            caret_visible: false,
            last_animation: std::time::Instant::now(),
            caret_epoch: std::time::Instant::now(),
            typewriter_tween: None,
            fold_tween: None,
            show_endings: false,
            ribbon_tab: 0,
            inline_styles: Vec::new(),
            style_selection: None,
            copied_fence: None,
            version: Arc::new(AtomicU64::new(0)),
            shaper: None,
            top: 0,
            left: 0,
            screen_height: 600.,
            screen_width: 720.,
            caret: Rect {
                x: 24.,
                y: 24.,
                width: 1.,
                height: 20.,
            },
            boxes: vec![],
            draft_boxes: vec![],
            gutter: vec![],
            tools: vec![],
            preedit: None,
            panel: Panel {
                case_sensitive: true,
                ..Default::default()
            },
            message: String::new(),
            stats: Default::default(),
            markdown_ending: "LF",
            hovered_fence: None,
            fence_regions: vec![],
            headings: vec![],
            references: BTreeMap::new(),
            assets: Default::default(),
            image_bytes: BTreeMap::new(),
            image_refs: BTreeMap::new(),
            txt_undo: vec![],
            txt_redo: vec![],
            generation: 0,
            job: None,
            progress: Default::default(),
            visible_rows: 1,
            spare_rows: 0,
            active_fence: None,
            resource_location: None,
            last_images: None,
            images_dirty: false,
            fence_edits: Default::default(),
        };
        out.metadata();
        out
    }
    pub fn markdown(source: String) -> io::Result<Self> {
        Ok(Self::new(Body::Markdown {
            doc: markdown::Document::open(source)?,
            bom: false,
        }))
    }
    pub fn markdown_bytes(mut bytes: Vec<u8>) -> io::Result<Self> {
        let bom = bytes.starts_with(b"\xef\xbb\xbf");
        if bom {
            bytes.drain(..3);
        }
        let src = String::from_utf8(bytes).map_err(invalid)?;
        Ok(Self::new(Body::Markdown {
            doc: markdown::Document::open(src)?,
            bom,
        }))
    }
    pub fn txt(
        source: &mut (impl Read + Seek),
        encoding: Option<TextEncoding>,
    ) -> Result<Self, wenlan_doc::text::Error> {
        Ok(Self::new(Body::Text {
            doc: TextDocument::open(source, encoding)?,
            anchor: 0,
            head: 0,
        }))
    }
    pub fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        match &self.body {
            Body::Markdown { doc, bom } => {
                if *bom {
                    w.write_all(b"\xef\xbb\xbf")?;
                }
                w.write_all(doc.source().as_bytes())
            }
            Body::Text { doc, .. } => doc.write_to(w, &AtomicBool::new(false)).map_err(invalid),
        }
    }
    pub fn is_markdown(&self) -> bool {
        matches!(self.body, Body::Markdown { .. })
    }
    pub fn file_snapshot(&self) -> WritingSnapshot {
        match &self.body {
            Body::Text { doc, .. } => WritingSnapshot::Text(doc.snapshot()),
            Body::Markdown { doc, bom } => WritingSnapshot::Markdown {
                source: doc.source().into(),
                bom: *bom,
            },
        }
    }
    pub fn source(&self) -> Option<&str> {
        match &self.body {
            Body::Markdown { doc, .. } => Some(doc.source()),
            _ => None,
        }
    }
    pub fn note_text(&self) -> io::Result<String> {
        match &self.body {
            Body::Markdown { doc, .. } => Ok(doc.source().into()),
            Body::Text { doc, .. } => {
                if doc.len_utf8() > 128 << 20 {
                    return Err(invalid("工作区笔记导入目前支持 128 MiB 以内的文本"));
                }
                String::from_utf16(&doc.slice_utf16(0..doc.len_utf16()).map_err(invalid)?)
                    .map_err(invalid)
            }
        }
    }
    pub fn revision(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }
    pub fn deactivate(&mut self) {
        self.shaper = None;
        self.boxes.clear();
        self.draft_boxes.clear();
        self.gutter.clear();
        self.tools.clear();
        self.preedit = None;
        self.assets = Assets::default();
        self.image_refs.clear();
        self.image_bytes.clear();
        self.last_images = None;
        self.images_dirty = self.resource_location.is_some();
        if let Body::Markdown { doc, .. } = &mut self.body {
            doc.release_projection_cache();
        }
    }
    pub fn caret(&self) -> Rect {
        self.caret
    }
    pub fn set_preedit(&mut self, p: Option<(String, Option<(usize, usize)>)>) {
        self.preedit = p;
    }
    pub fn panel_open(&self) -> bool {
        self.panel.find || self.panel.goto || self.panel.languages
    }
    pub fn status(&self) -> String {
        if !self.message.is_empty() {
            return self.message.clone();
        }
        match &self.body {
            Body::Markdown { doc, .. } => format!(
                "{}  ·  行 {} / {}  ·  {} 个待办",
                if doc.view.mode == Mode::Source {
                    "源码"
                } else {
                    "即时预览"
                },
                doc.line_at(doc.view.head) + 1,
                doc.line_count(),
                self.stats.tasks
            ),
            Body::Text { doc, head, .. } => {
                let f = doc.format();
                format!(
                    "{}  ·  {}  ·  {}  ·  行 {} / {}",
                    encoding_name(f.encoding),
                    if f.bom { "BOM" } else { "无 BOM" },
                    if f.mixed_endings {
                        "混合行尾"
                    } else {
                        ending_name(f.preferred_ending)
                    },
                    doc.line_at_utf16(*head).unwrap_or(0) + 1,
                    doc.line_count()
                )
            }
        }
    }
    fn metadata(&mut self) {
        if let Body::Markdown { doc, .. } = &self.body {
            self.stats = doc.statistics();
            self.markdown_ending = match doc
                .source()
                .as_bytes()
                .iter()
                .position(|&b| matches!(b, b'\n' | b'\r'))
            {
                Some(i) if doc.source().as_bytes()[i..].starts_with(b"\r\n") => "CRLF",
                Some(i) if doc.source().as_bytes()[i] == b'\r' => "CR",
                _ => "LF",
            };
            self.headings = doc.outline();
            self.references = doc.references().into_iter().collect();
        }
    }
    fn changed(&mut self) {
        self.caret_epoch = std::time::Instant::now();
        self.cancel_job();
        self.version.fetch_add(1, Ordering::AcqRel);
        self.panel.hits.clear();
        self.message.clear();
        // A single-line fence edit cannot change headings, references, task counts
        // or the number of code lines. Avoid reparsing prose for its inspector.
        if matches!(&self.body,Body::Markdown{doc,..} if doc.last_work.reindexed) {
            self.metadata();
            self.images_dirty = self.resource_location.is_some();
        }
        self.reveal();
    }
    fn selection(&self) -> (usize, usize) {
        match &self.body {
            Body::Markdown { doc, .. } => (doc.view.anchor, doc.view.head),
            Body::Text { anchor, head, .. } => (*anchor, *head),
        }
    }
    pub fn has_selection(&self) -> bool {
        !self.selected().is_empty()
    }
    fn selected(&self) -> Range<usize> {
        let (a, b) = self.selection();
        a.min(b)..a.max(b)
    }
    fn select(&mut self, a: usize, b: usize) -> io::Result<()> {
        match &mut self.body {
            Body::Markdown { doc, .. } => doc.select(a, b)?,
            Body::Text { doc, anchor, head } => {
                if a.max(b) > doc.len_utf16() {
                    return Err(invalid("选区超出文本"));
                }
                *anchor = a;
                *head = b;
            }
        }
        Ok(())
    }
    fn slice(&self, r: Range<usize>) -> io::Result<String> {
        match &self.body {
            Body::Markdown { doc, .. } => Ok(doc
                .source()
                .get(r)
                .ok_or_else(|| invalid("文本边界无效"))?
                .into()),
            Body::Text { doc, .. } => Ok(String::from_utf16_lossy(
                &doc.slice_utf16(r).map_err(invalid)?,
            )),
        }
    }
    fn len(&self) -> usize {
        match &self.body {
            Body::Markdown { doc, .. } => doc.source().len(),
            Body::Text { doc, .. } => doc.len_utf16(),
        }
    }
    fn line_at(&self, b: usize) -> usize {
        match &self.body {
            Body::Markdown { doc, .. } => doc.line_at(b),
            Body::Text { doc, .. } => doc.line_at_utf16(b).unwrap_or(0),
        }
    }
    fn count_lines(&self) -> usize {
        match &self.body {
            Body::Markdown { doc, .. } => doc.line_count(),
            Body::Text { doc, .. } => doc.line_count(),
        }
    }
    fn line(&self, i: usize) -> io::Result<Range<usize>> {
        match &self.body {
            Body::Markdown { doc, .. } => doc.line_range(i).ok_or_else(|| invalid("行号超出范围")),
            Body::Text { doc, .. } => doc.line_range(i).map_err(invalid),
        }
    }
    fn save_txt_cursor(&mut self, sel: (usize, usize)) {
        self.txt_undo.push(sel);
        self.txt_redo.clear();
    }
    fn edited(&mut self, sel: (usize, usize)) {
        if !self.is_markdown() {
            self.save_txt_cursor(sel);
        }
        self.changed();
    }
    fn replace(&mut self, r: Range<usize>, t: &str) -> io::Result<()> {
        let old = self.selection();
        let timed = t.chars().take(2).count() == 1
            && matches!(&self.body, Body::Markdown{doc,..} if matches!(doc.blocks().get(doc.block_at(r.start)).map(|b| &b.kind),Some(BlockKind::Fence{..})));
        let started = timed.then(std::time::Instant::now);
        match &mut self.body {
            Body::Markdown { doc, .. } => {
                // A fence with no physical body line still exposes one editable preview row.
                if !t.is_empty()
                    && r.is_empty()
                    && doc.view.mode == Mode::Preview
                    && let Some(b) = doc.blocks().get(doc.block_at(r.start))
                    && b.body == r
                    && let BlockKind::Fence { closed, .. } = b.kind
                {
                    let eol = commands::markdown_eol(doc);
                    let prefix = if doc.source()[..r.start].ends_with(['\r', '\n']) {
                        ""
                    } else {
                        eol
                    };
                    let caret = r.start + prefix.len() + t.len();
                    let suffix = if closed { eol } else { "" };
                    let text = [prefix, t, suffix].concat();
                    doc.transaction(vec![markdown::Patch { range: r, text }], caret, caret)?;
                } else {
                    doc.replace(r, t)?;
                }
            }
            Body::Text { doc, anchor, head } => {
                let pos = r.start;
                doc.edit(r, t).map_err(invalid)?;
                *head = pos + normalized_len(t);
                *anchor = *head;
            }
        }
        self.edited(old);
        if let Some(started) = started {
            if self.fence_edits.len() == 64 {
                self.fence_edits.pop_front();
            }
            self.fence_edits.push_back(started.elapsed());
        }
        Ok(())
    }
    #[cfg(test)]
    fn fence_latency(&self) -> Option<f64> {
        let mut times: Vec<_> = self.fence_edits.iter().copied().collect();
        times.sort_unstable();
        times
            .get((times.len() * 95).div_ceil(100).checked_sub(1)?)
            .map(|d| d.as_secs_f64() * 1000.)
    }
    pub fn insert(&mut self, t: &str) -> io::Result<()> {
        if t.is_empty() {
            return Ok(());
        }
        self.replace(self.selected(), t)
    }
    pub fn cut_selection(&mut self) -> io::Result<String> {
        let r = self.selected();
        let text = self.slice(r.clone())?;
        if !r.is_empty() {
            self.replace(r, "")?
        }
        Ok(text)
    }
    pub fn jump_hit_utf16(&mut self, range: Range<usize>) -> io::Result<()> {
        let (start, end) = if let Some(source) = self.source() {
            let to_byte = |n: usize| {
                let mut units = 0;
                for (i, c) in source.char_indices() {
                    if units + c.len_utf16() > n {
                        return i;
                    }
                    units += c.len_utf16();
                }
                source.len()
            };
            (to_byte(range.start), to_byte(range.end))
        } else {
            (range.start.min(self.len()), range.end.min(self.len()))
        };
        self.select(start, end)?;
        self.top = self.line_at(start);
        self.reveal();
        self.flash = Some((self.line_at(start), std::time::Instant::now()));
        Ok(())
    }
    pub fn jump_source_byte(&mut self, byte: usize) -> io::Result<()> {
        let at = match &self.body {
            Body::Markdown { doc, .. } => {
                let mut p = byte.min(doc.source().len());
                while !doc.source().is_char_boundary(p) {
                    p -= 1;
                }
                p
            }
            Body::Text { doc, .. } => doc
                .utf16_offset(byte.min(doc.len_utf8()))
                .map_err(invalid)?,
        };
        self.select(at, at)?;
        self.top = self.line_at(at);
        self.flash = Some((self.top, std::time::Instant::now()));
        self.sync_scroll();
        Ok(())
    }
    pub fn toggle_mode(&mut self) {
        if let Body::Markdown { doc, .. } = &mut self.body {
            let offset = doc.view.scroll_byte;
            doc.toggle_mode();
            self.top = doc.line_at(offset);
        }
    }
    fn reveal(&mut self) {
        let (_, h) = self.selection();
        let pos = match &mut self.body {
            Body::Markdown { doc, .. } => {
                let i = doc.block_at(h);
                if matches!(
                    doc.blocks().get(i).map(|b| &b.kind),
                    Some(BlockKind::Fence { .. })
                ) {
                    self.active_fence = Some(i);
                }
                doc.line_at(h)
            }
            Body::Text { doc, .. } => doc.line_at_utf16(h).unwrap_or(0),
        };
        let center = matches!(&self.body,Body::Markdown{doc,..} if doc.view.typewriter);
        let capacity = (self.visible_rows + self.spare_rows).max(1);
        self.top = if center {
            pos.saturating_sub(self.visible_rows / 2)
        } else if pos < self.top {
            pos
        } else if pos >= self.top + capacity {
            pos.saturating_sub(capacity - 1)
        } else {
            self.top
        };
        if !self.is_markdown() {
            if let Ok(line) = self.line(pos) {
                let column = h - line.start;
                let visible = (self.screen_width / 9.).max(8.) as usize;
                if self.text_wrap {
                    if self.top == pos && !self.boxes.iter().any(|b| b.lo <= h && h <= b.hi) {
                        self.wrap_start = column.saturating_sub(visible / 2);
                    }
                    self.left = 0;
                } else if column < self.left {
                    self.left = column;
                } else if column >= self.left + visible {
                    self.left = column.saturating_sub(visible - 2);
                }
            }
        }
        self.sync_scroll();
    }
    fn sync_scroll(&mut self) {
        if let Body::Markdown { doc, .. } = &mut self.body {
            doc.view.scroll_byte = doc
                .line_range(self.top)
                .map(|r| r.start)
                .unwrap_or(doc.source().len())
        }
    }
    pub fn scroll(&mut self, delta_lines: i32) {
        if self.text_wrap {
            let columns = ((self.screen_width - 60.) / 8.).max(1.) as usize;
            if delta_lines >= 0
                && let Some(&(line, offset)) = self.visual_rows.get(delta_lines as usize)
            {
                self.top = line;
                self.wrap_start = offset;
                return;
            }
            if delta_lines < 0 && self.wrap_start > 0 {
                self.wrap_start = self
                    .wrap_start
                    .saturating_sub(columns * delta_lines.unsigned_abs() as usize);
                return;
            }
            self.wrap_start = 0;
        }
        self.top = self
            .top
            .saturating_add_signed(delta_lines as isize)
            .min(self.count_lines().saturating_sub(1));
        self.sync_scroll();
    }
    pub fn scroll_horizontal(&mut self, delta: i32) {
        if !self.text_wrap {
            self.left = self.left.saturating_add_signed(delta as isize);
        }
    }
}
impl Drop for Writing {
    fn drop(&mut self) {
        if let Some(c) = self.job.take() {
            c.store(true, Ordering::Release);
        }
        self.version.fetch_add(1, Ordering::AcqRel);
    }
}
pub fn encoding_name(e: TextEncoding) -> &'static str {
    match e {
        TextEncoding::Utf8 => "UTF-8",
        TextEncoding::Utf16Le => "UTF-16LE",
        TextEncoding::Utf16Be => "UTF-16BE",
        TextEncoding::Gbk => "GBK",
        TextEncoding::Gb18030 => "GB18030",
    }
}
fn ending_name(e: LineEnding) -> &'static str {
    match e {
        LineEnding::Lf => "LF",
        LineEnding::CrLf => "CRLF",
        LineEnding::Cr => "CR",
    }
}
fn normalized_len(t: &str) -> usize {
    let mut cr = false;
    t.chars()
        .map(|c| {
            let n = if cr && c == '\n' { 0 } else { c.len_utf16() };
            cr = c == '\r';
            n
        })
        .sum()
}
