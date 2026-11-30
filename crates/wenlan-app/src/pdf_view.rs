//! Offline PDF desk. Every overlay and annotation stays in original PDF coordinates.
mod controls;
mod document;
mod jobs;
mod layout;
mod sample;
#[cfg(test)]
mod tests;
mod viewport;
use crate::ui::UiTheme;
use crate::ui::text_input;
use document::{Change, History, Mark, Original, invalid};
pub use document::{CopyTool, PdfSnapshot};
use iced::{Element, Task};
use jobs::{RenderJob, Scene, SearchResult};
use layout::Layout;
pub use layout::Zoom;
pub use sample::demo_pdf;
use std::{
    io::{self, Read, Seek},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use wenlan_model::drawing::Rgba;
use wenlan_pdf::{
    Point,
    navigation::{Destination, DestinationView},
    text_layer::{PageTextKind, TextHit},
    tiles::TileRenderer,
};
#[derive(Clone, Debug)]
pub enum PdfEffect {
    EditTool(bool),
    ToolCopy(CopyTool),
    ContextMenu,
    ThumbnailMenu,
    SaveCopy,
    WriteOriginal,
    PickMerge,
    Extract(Vec<usize>),
    CopyText(String),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PdfTab {
    Read,
    Annotate,
    Organize,
}

#[derive(Clone, Debug)]
pub enum PdfMessage {
    Rendered(u64, Result<Arc<Scene>, String>),
    Found(u64, Result<Arc<SearchResult>, String>),
    Size(f64, f64),
    ScaleFactor(f64),
    Scroll(f64, f64),
    Goto(usize),
    RevealText(TextHit),
    GoDestination(Destination),
    Zoom(Zoom),
    Down(f64, f64),
    Drag(f64, f64),
    Up(f64, f64),
    Find,
    SearchText(String),
    Search,
    AllPages(bool),
    NextHit(bool),
    CopySelection,
    Tab(PdfTab),
    Comments,
    ToggleSidebar,
    ThumbnailViewport(f32, f32),
    ShowOutlines(bool),
    OutlineOffset(usize),
    Rotate(i32),
    Move(i32),
    Reorder(usize, usize),
    Delete,
    ConfirmDelete(bool),
    Range(String),
    Extract,
    Merge,
    ContextPage(usize),
    ContextThumbnail(usize),
    Underline,
    Strikeout,
    InsertBlank,
    AddHighlight(Rgba),
    NoteMode,
    NoteText(String),
    ApplyNote,
    CancelNote,
    Undo,
    Redo,
    WriteOriginal,
    SaveCopy,
    RequestOriginal,
    Watermark,
    EncryptedCopy,
    ApplyTool(CopyTool),
    CancelCopy,
    ConfirmCopy,
    PageNumber(String),
    JumpPage,
}
pub struct PdfView {
    pub motion_enabled: bool,
    history: History,
    layout: Layout,
    zoom: Zoom,
    page: usize,
    dpi: f64,
    active: bool,
    cache: Arc<Mutex<TileRenderer>>,
    scene: Arc<Scene>,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    search_epoch: u64,
    search_cancel: Arc<AtomicBool>,
    hits: Arc<SearchResult>,
    hit: usize,
    query: String,
    all_pages: bool,
    searching: bool,
    reveal_first_hit: bool,
    selection: Option<(usize, TextHit)>,
    arrival: Option<std::time::Instant>,
    drag: Option<(usize, Point)>,
    pub status: String,
    show_find: bool,
    pub tab: PdfTab,
    comments: bool,
    sidebar: bool,
    thumbnail_offset: f32,
    thumbnail_height: f32,
    unlocked: bool,
    outlines: bool,
    outline_offset: usize,
    note_mode: bool,
    note_position: Option<(usize, Point)>,
    note: String,
    opened_note: Option<String>,
    range: String,
    jump: String,
    delete_confirm: bool,
    original_confirm: bool,
    copy_confirm: Option<PdfEffect>,
    rendering: bool,
}
impl PdfView {
    pub fn ribbon_active(&self, message: &PdfMessage) -> bool {
        use PdfMessage as P;
        match message {
            P::ToggleSidebar => self.sidebar,
            P::ShowOutlines(on) => self.sidebar && self.outlines == *on,
            P::Find => self.show_find,
            P::Tab(tab) => self.tab == *tab,
            P::Comments => self.comments,
            P::NoteMode => self.note_mode,
            P::Zoom(zoom) => self.zoom == *zoom,
            _ => false,
        }
    }
    pub fn has_selection(&self) -> bool {
        self.drag.is_none()
            && self
                .selection
                .as_ref()
                .is_some_and(|(_, h)| !h.bytes.is_empty())
    }
    pub fn history_available(&self, redo: bool) -> bool {
        self.history.available(redo)
    }
    pub fn open(source: impl Read + Seek) -> io::Result<Self> {
        let history = History::new(Original::open(source)?);
        let mut layout = Layout::default();
        layout.arrange(&history.sheets, [800., 600.], Zoom::FitPage)?;
        Ok(Self {
            motion_enabled: false,
            history,
            layout,
            zoom: Zoom::FitPage,
            page: 0,
            dpi: 1.,
            active: false,
            cache: Default::default(),
            scene: Default::default(),
            epoch: 0,
            cancel: Default::default(),
            search_epoch: 0,
            search_cancel: Default::default(),
            hits: Arc::new(SearchResult {
                hits: vec![],
                more: false,
            }),
            hit: 0,
            query: String::new(),
            all_pages: true,
            searching: false,
            reveal_first_hit: false,
            selection: None,
            arrival: None,
            drag: None,
            status: "就绪".into(),
            show_find: false,
            tab: PdfTab::Read,
            comments: false,
            sidebar: true,
            thumbnail_offset: 0.,
            thumbnail_height: 560.,
            unlocked: false,
            outlines: false,
            outline_offset: 0,
            note_mode: false,
            note_position: None,
            note: String::new(),
            opened_note: None,
            range: "1".into(),
            jump: "1".into(),
            delete_confirm: false,
            original_confirm: false,
            copy_confirm: None,
            rendering: false,
        })
    }
    pub fn dirty(&self) -> bool {
        self.history.dirty()
    }
    pub fn revision(&self) -> u64 {
        self.history.revision()
    }
    pub fn open_unlocked(source: impl Read + Seek, password: &str) -> io::Result<Self> {
        let bytes = wenlan_pdf::PdfDocument::decrypt_bytes(
            source,
            password,
            Default::default(),
            &AtomicBool::new(false),
        )?;
        let mut p = Self::open(std::io::Cursor::new(bytes))?;
        p.unlocked = true;
        p.status = "已解锁 · 可另存解密副本".into();
        Ok(p)
    }
    fn thumbnail_range(&self) -> std::ops::Range<usize> {
        let n = self.page_count();
        if !self.sidebar || self.outlines || n == 0 {
            return 0..0;
        }
        let first = ((self.thumbnail_offset / 122.).floor() as usize).min(n - 1);
        first.saturating_sub(1)..(first + (self.thumbnail_height / 122.).ceil() as usize + 2).min(n)
    }
    pub fn signed(&self) -> bool {
        self.history.signed()
    }
    pub fn copy_only(&self) -> bool {
        self.unlocked || self.history.copy_only()
    }
    pub fn snapshot(&self) -> PdfSnapshot {
        self.history.snapshot()
    }
    pub fn mark_saved(&mut self, rev: u64, digest: [u8; 32]) {
        self.history.saved(rev, digest)
    }
    pub fn page_count(&self) -> usize {
        self.history.sheets.len()
    }
    pub fn visible_page(&self) -> usize {
        self.page + 1
    }
    pub fn thumbnail_loaded(&self, page: usize) -> bool {
        self.scene.thumbs.iter().any(|(i, _)| *i == page)
    }
    pub fn loaded(&self) -> bool {
        !self.scene.tiles.is_empty() && !self.rendering
    }
    /// Native inputs own clipboard and editing shortcuts whenever they have keyboard focus.
    pub fn keyboard_command(&self, message: PdfMessage) -> Task<PdfMessage> {
        let mut task = Task::done(message);
        for (visible, id) in [
            (true, "wenlan-pdf-page"),
            (self.tab == PdfTab::Organize, "wenlan-pdf-range"),
            (self.show_find, "wenlan-pdf-find"),
            (self.note_position.is_some(), "wenlan-pdf-note"),
        ] {
            if visible {
                task = task.then(move |message| {
                    iced::widget::operation::is_focused(id).then(move |focused| {
                        if focused {
                            Task::none()
                        } else {
                            Task::done(message.clone())
                        }
                    })
                });
            }
        }
        task
    }
    pub fn view<'a>(&'a self, theme: &'a UiTheme) -> Element<'a, PdfMessage> {
        self.controls(
            theme,
            if self.sidebar { 142. } else { 0. },
            if self.comments { 180. } else { 0. },
        )
    }
    pub fn sidebar_visible(&self) -> bool {
        self.sidebar
    }
    pub fn comments_visible(&self) -> bool {
        self.comments
    }
    pub fn view_with_panels<'a>(
        &'a self,
        theme: &'a UiTheme,
        sidebar: f32,
        drawer: f32,
    ) -> Element<'a, PdfMessage> {
        self.controls(theme, sidebar, drawer)
    }
    pub fn activate(&mut self) -> Task<PdfMessage> {
        self.active = true;
        self.refresh()
    }
    pub fn suspend(&mut self) {
        self.active = false;
        self.epoch += 1;
        self.cancel.store(true, Ordering::Release);
        self.search_epoch += 1;
        self.search_cancel.store(true, Ordering::Release);
        self.cache = Default::default();
        self.scene = Default::default();
        self.selection = None;
        self.drag = None;
        self.searching = false;
        self.clear_hits();
    }
    pub fn append(&mut self, source: impl Read + Seek) -> io::Result<Task<PdfMessage>> {
        let old = self.page_count();
        self.history
            .change(Change::Append(Original::open(source)?))?;
        self.page = old;
        self.changed("已合并，另存为独立 PDF 副本")
    }
    fn clear_hits(&mut self) {
        self.hits = Arc::new(SearchResult {
            hits: vec![],
            more: false,
        });
        self.hit = 0;
    }
    fn changed(&mut self, s: &str) -> io::Result<Task<PdfMessage>> {
        self.selection = None;
        self.drag = None;
        self.note_position = None;
        self.opened_note = None;
        self.clear_hits();
        self.search_epoch += 1;
        self.search_cancel.store(true, Ordering::Release);
        self.searching = false;
        self.status = s.into();
        self.page = self.page.min(self.page_count().saturating_sub(1));
        self.jump = (self.page + 1).to_string();
        self.layout
            .arrange(&self.history.sheets, self.layout.viewport, self.zoom)?;
        self.layout.goto(self.page);
        self.scene = Default::default();
        Ok(self.refresh())
    }
    fn refresh(&mut self) -> Task<PdfMessage> {
        if !self.active {
            return Task::none();
        }
        self.cancel.store(true, Ordering::Release);
        self.epoch += 1;
        let epoch = self.epoch;
        self.cancel = Arc::new(AtomicBool::new(false));
        let token = self.cancel.clone();
        self.rendering = true;
        let job = RenderJob::new(
            &self.history.sheets,
            &self.layout,
            self.thumbnail_range(),
            self.dpi,
            &self.scene,
            self.cache.clone(),
        );
        Task::perform(
            async move { job.run(&token).map(Arc::new).map_err(|e| e.to_string()) },
            move |result| PdfMessage::Rendered(epoch, result),
        )
    }
    fn find(&mut self, reveal: bool) -> Task<PdfMessage> {
        self.reveal_first_hit = reveal;
        self.search_epoch += 1;
        self.search_cancel.store(true, Ordering::Release);
        self.search_cancel = Default::default();
        self.clear_hits();
        self.searching = !self.query.is_empty();
        if !self.searching {
            return Task::none();
        }
        let epoch = self.search_epoch;
        let sheets = self.history.sheets.clone();
        let token = self.search_cancel.clone();
        let needle = self.query.clone();
        let only = (!self.all_pages).then_some(self.page);
        Task::perform(
            async move {
                jobs::search(sheets, needle, only, &token)
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            },
            move |r| PdfMessage::Found(epoch, r),
        )
    }
    fn jump_to(&mut self, page: usize, pt: Option<Point>) -> Task<PdfMessage> {
        let previous = self.page;
        self.page = page.min(self.page_count().saturating_sub(1));
        self.jump = (self.page + 1).to_string();
        self.layout.goto(self.page);
        if let Some(pt) = pt
            && let Ok(v) = self.layout.transform(&self.history.sheets, self.page)
        {
            let v = v.to_view(pt);
            self.layout.scroll(
                v.x - self.layout.viewport[0] * 0.4,
                v.y - self.layout.viewport[1] * 0.2,
            );
        }
        self.refresh_after_navigation(previous)
    }
    fn refresh_after_navigation(&mut self, previous: usize) -> Task<PdfMessage> {
        let tiles = self.refresh();
        if self.page != previous && self.show_find && !self.all_pages && !self.query.is_empty() {
            Task::batch([tiles, self.find(false)])
        } else {
            tiles
        }
    }
    fn show_hit(&mut self) -> Task<PdfMessage> {
        if let Some((i, h)) = self.hits.hits.get(self.hit) {
            let point = h.quads.first().map(|q| q.points[0]);
            self.jump_to(*i, point)
        } else {
            Task::none()
        }
    }
    fn destination(&mut self, d: Destination) -> io::Result<Task<PdfMessage>> {
        let (index, sheet) = self
            .history
            .sheets
            .iter()
            .enumerate()
            .find(|(_, s)| s.id() == Some(d.page))
            .ok_or_else(|| invalid("目录目标页面已删除"))?;
        let crop = sheet
            .source
            .pdf
            .page(sheet.index)?
            .geometry
            .effective_crop()?;
        let default = Point {
            x: crop.x,
            y: crop.y + crop.height,
        };
        let (point, zoom) = match d.view {
            DestinationView::Xyz { left, top, zoom } => (
                Some(Point {
                    x: left.unwrap_or(default.x),
                    y: top.unwrap_or(default.y),
                }),
                zoom.filter(|z| *z > 0.)
                    .map(|z| Zoom::Percent((z * 100.).round().clamp(50., 400.) as u16)),
            ),
            DestinationView::FitH(y) | DestinationView::FitBH(y) => {
                (y.map(|y| Point { x: default.x, y }), Some(Zoom::FitWidth))
            }
            DestinationView::FitV(x) | DestinationView::FitBV(x) => {
                (x.map(|x| Point { x, y: default.y }), Some(Zoom::FitPage))
            }
            DestinationView::FitR([x, _, _, y]) => (Some(Point { x, y }), None),
            _ => (None, Some(Zoom::FitPage)),
        };
        if let Some(zoom) = zoom {
            self.zoom = zoom;
            self.layout
                .arrange(&self.history.sheets, self.layout.viewport, self.zoom)?;
        }
        Ok(self.jump_to(index, point))
    }
    fn point(&self, x: f64, y: f64) -> Option<(usize, Point)> {
        let i = self.layout.at(x, y)?;
        Some((
            i,
            self.layout
                .transform(&self.history.sheets, i)
                .ok()?
                .to_pdf(Point { x, y }),
        ))
    }
    fn select(&mut self, x: f64, y: f64) -> io::Result<()> {
        if let Some((i, a)) = self.drag
            && let Some(l) = self.scene.layers.get(&i)
        {
            let p = self
                .layout
                .transform(&self.history.sheets, i)?
                .to_pdf(Point { x, y });
            if let Some(hit) = l.select_between(a, p)? {
                self.selection = Some((i, hit))
            }
        }
        Ok(())
    }
    fn request_copy(&mut self, e: PdfEffect) -> Option<PdfEffect> {
        if self.signed()
            && (self.dirty() || matches!(e, PdfEffect::Extract(_) | PdfEffect::ToolCopy(_)))
        {
            self.copy_confirm = Some(e);
            None
        } else {
            Some(e)
        }
    }
    pub fn update(&mut self, m: PdfMessage) -> (Task<PdfMessage>, Option<PdfEffect>) {
        match self.handle(m) {
            Ok(v) => v,
            Err(e) => {
                self.status = e.to_string();
                (Task::none(), None)
            }
        }
    }
    fn handle(&mut self, m: PdfMessage) -> io::Result<(Task<PdfMessage>, Option<PdfEffect>)> {
        let mut fx = None;
        let mut task = Task::none();
        use PdfMessage::*;
        match m {
            Rendered(epoch, r) => {
                if epoch == self.epoch && self.active {
                    self.rendering = false;
                    match r {
                        Ok(mut scene) => {
                            const MISSING_FONT: &str =
                                "部分文字缺少东亚字体，安装相应语言字体后可重新打开";
                            if scene.missing_cid_font {
                                self.status = MISSING_FONT.into();
                            } else if self.status == MISSING_FONT {
                                self.status = "本地 PDF".into();
                            }
                            let now = std::time::Instant::now();
                            for tile in &mut Arc::make_mut(&mut scene).tiles {
                                tile.appeared.get_or_insert(now);
                            }
                            self.scene = scene;
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
            Found(epoch, r) => {
                if epoch == self.search_epoch && self.active {
                    self.searching = false;
                    match r {
                        Ok(result) => {
                            self.hits = result;
                            self.hit = 0;
                            if self.reveal_first_hit {
                                task = self.show_hit();
                            }
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
            Size(w, h) => {
                self.thumbnail_height = (h as f32 - 36.).max(122.);
                if [w, h] != self.layout.viewport && w >= 32. && h >= 32. {
                    let page = self.page;
                    self.layout
                        .arrange(&self.history.sheets, [w, h], self.zoom)?;
                    task = self.jump_to(page, None)
                }
            }
            ScaleFactor(n) => {
                if n.is_finite() && (n.clamp(0.5, 4.) - self.dpi).abs() > 1e-6 {
                    self.dpi = n.clamp(0.5, 4.);
                    task = self.refresh();
                }
            }
            Scroll(x, y) => {
                let old = self.layout.offset;
                self.layout.scroll(x, y);
                if old != self.layout.offset {
                    let previous = self.page;
                    self.page = self.layout.center_page();
                    self.jump = (self.page + 1).to_string();
                    task = self.refresh_after_navigation(previous)
                }
            }
            Goto(p) => task = self.jump_to(p, None),
            RevealText(hit) => {
                if let Some(page) = self.history.sheets.iter().position(|s| {
                    s.id() == Some(hit.page) && s.source.pdf.revision() == hit.revision
                }) {
                    let point = hit.quads.first().map(|q| q.points[0]);
                    self.selection = Some((page, hit));
                    self.arrival = Some(std::time::Instant::now());
                    task = self.jump_to(page, point);
                } else {
                    self.status = "原文件已更改，请重新搜索".into();
                }
            }
            GoDestination(d) => task = self.destination(d)?,
            Zoom(z) => {
                self.zoom = z;
                self.layout
                    .arrange(&self.history.sheets, self.layout.viewport, z)?;
                task = self.jump_to(self.page, None);
            }
            Down(x, y) => {
                if let Some((i, p)) = self.point(x, y) {
                    self.page = i;
                    self.jump = (i + 1).to_string();
                    if self.note_mode {
                        self.note_position = Some((i, p));
                        self.note_mode = false;
                        self.note.clear();
                        task = iced::widget::operation::focus("wenlan-pdf-note");
                    } else {
                        self.drag = None;
                        self.selection = None;
                        if let Some(layer) = self.scene.layers.get(&i)
                            && layer.kind == PageTextKind::Text
                            && layer.hit_test(p).is_some()
                        {
                            self.drag = Some((i, p));
                            self.select(x, y)?
                        }
                        if let Some(notes) = self.scene.notes.get(&i) {
                            for a in notes.iter() {
                                if let wenlan_pdf::annotations::Annotation::Note { rect, contents } =
                                    a
                                    && p.x >= rect.x
                                    && p.x <= rect.x + rect.width
                                    && p.y >= rect.y
                                    && p.y <= rect.y + rect.height
                                {
                                    self.opened_note = Some(contents.clone());
                                }
                            }
                        }
                        for a in self
                            .history
                            .sheets
                            .get(i)
                            .into_iter()
                            .flat_map(|s| &s.marks)
                        {
                            if let Mark::Note(at, s) = a
                                && p.x >= at.x
                                && p.x <= at.x + 18.
                                && p.y >= at.y
                                && p.y <= at.y + 18.
                            {
                                self.opened_note = Some(s.clone());
                            }
                        }
                    }
                }
            }
            Drag(x, y) => self.select(x, y)?,
            Up(x, y) => {
                self.select(x, y)?;
                self.drag = None;
            }
            Find => {
                self.show_find = !self.show_find;
                if self.show_find {
                    task = iced::widget::operation::focus("wenlan-pdf-find");
                }
            }
            SearchText(s) => {
                self.query = s;
                task = self.find(true);
            }
            Search => task = self.find(true),
            AllPages(enabled) => {
                self.all_pages = enabled;
                task = self.find(true);
            }
            NextHit(next) => {
                if !self.hits.hits.is_empty() {
                    let n = self.hits.hits.len();
                    self.hit = (self.hit + if next { 1 } else { n - 1 }) % n;
                    task = self.show_hit();
                }
            }
            CopySelection => {
                if let Some((i, h)) = &self.selection
                    && let Some(l) = self.scene.layers.get(i)
                    && let Some(text) = l.text.get(h.bytes.clone())
                {
                    fx = Some(PdfEffect::CopyText(text.into()))
                }
            }
            Tab(tab) => self.tab = tab,
            Comments => self.comments = !self.comments,
            ToggleSidebar => {
                self.sidebar = !self.sidebar;
                task = self.refresh();
            }
            ThumbnailViewport(offset, height) => {
                let old = self.thumbnail_range();
                self.thumbnail_offset = offset.max(0.);
                self.thumbnail_height = height.max(1.);
                if old != self.thumbnail_range() {
                    task = self.refresh();
                }
            }
            ShowOutlines(b) => {
                self.outlines = b;
                self.outline_offset = 0;
                task = self.refresh();
            }
            OutlineOffset(start) => self.outline_offset = start,
            Rotate(d) => {
                self.history.change(Change::Rotate(self.page, d))?;
                task = self.changed("已旋转页面")?
            }
            Reorder(from, to) if from < self.page_count() && to < self.page_count() => {
                self.page = from;
                return self.handle(PdfMessage::Move(to as i32 - from as i32));
            }
            Reorder(_, _) => {}
            Move(d) => {
                let to = self
                    .page
                    .saturating_add_signed(d as isize)
                    .min(self.page_count().saturating_sub(1));
                if self.page != to {
                    self.history.change(Change::Move(self.page, to))?;
                    self.page = to;
                    task = self.changed("页序已更新")?
                }
            }
            Delete if self.page_count() <= 1 => {
                self.status = "请至少保留一页".into();
                self.delete_confirm = false;
            }
            Delete => {
                self.delete_confirm = true;
            }
            ConfirmDelete(yes) => {
                self.delete_confirm = false;
                if yes && self.page_count() <= 1 {
                    self.status = "请至少保留一页".into();
                } else if yes {
                    self.history.change(Change::Delete(self.page))?;
                    task = self.changed("已移除页面，可撤销")?;
                }
            }
            Range(s) => self.range = s,
            Extract => {
                let pages = wenlan_pdf::pages::parse_page_range(&self.range, self.page_count())?;
                fx = self.request_copy(PdfEffect::Extract(pages))
            }
            Merge => fx = Some(PdfEffect::PickMerge),
            ContextThumbnail(i) if i < self.page_count() => {
                self.selection = None;
                task = self.jump_to(i, None);
                fx = Some(PdfEffect::ThumbnailMenu);
            }
            ContextThumbnail(_) => {}
            ContextPage(i) => {
                if i < self.page_count() {
                    self.page = i;
                    self.jump = (i + 1).to_string();
                    if self.selection.as_ref().is_some_and(|s| s.0 != i) {
                        self.selection = None;
                    }
                    fx = Some(PdfEffect::ContextMenu);
                }
            }
            InsertBlank => {
                let sheet = self
                    .history
                    .sheets
                    .get(self.page)
                    .ok_or_else(|| invalid("页面不可用"))?;
                let geometry = sheet.source.pdf.page(sheet.index)?.geometry.media;
                let bytes = wenlan_pdf::pages::blank_page(geometry.width, geometry.height)?;
                let i = self.page + 1;
                self.history.change(Change::InsertBlank(
                    i,
                    Original::open(std::io::Cursor::new(bytes))?,
                ))?;
                self.page = i;
                task = self.changed("已插入空白页")?;
            }
            Underline | Strikeout => {
                let (i, hit) = self
                    .selection
                    .as_ref()
                    .ok_or_else(|| invalid("请先拖选文字"))?;
                let color = wenlan_model::drawing::Theme::corporate_clean_light()
                    .color(wenlan_model::drawing::ColorToken::FilePdf);
                self.history.change(Change::TextLine(
                    *i,
                    hit.quads.clone().into(),
                    color,
                    matches!(m, Strikeout),
                ))?;
                task = self.changed("已添加文字批注")?;
            }
            AddHighlight(color) => {
                let (i, hit) = self
                    .selection
                    .as_ref()
                    .ok_or_else(|| invalid("先在文字层拖选文字"))?;
                self.history
                    .change(Change::Highlight(*i, hit.quads.clone().into(), color))?;
                task = self.changed("已添加高亮批注")?;
            }
            NoteMode => {
                self.note_position = None;
                self.note_mode = !self.note_mode;
                if self.note_mode {
                    self.status = "单击页面放置便签".into();
                }
            }
            NoteText(s) => self.note = s,
            ApplyNote => {
                if let Some((i, p)) = self.note_position
                    && !self.note.trim().is_empty()
                {
                    self.history.change(Change::Note(i, p, self.note.clone()))?;
                    task = self.changed("已添加便签")?
                }
            }
            CancelNote => {
                self.opened_note = None;
                self.note_mode = false;
                self.note_position = None;
            }
            Undo | Redo => {
                if self.history.undo(matches!(m, Redo)) {
                    task = self.changed("已更新页面")?
                }
            }
            RequestOriginal => {
                if self.copy_only() {
                    return Err(invalid("此文件仅支持另存独立副本"));
                }
                self.original_confirm = true
            }
            WriteOriginal => {
                self.original_confirm = false;
                if self.copy_only() {
                    return Err(invalid("此文件仅支持另存独立副本"));
                }
                fx = Some(PdfEffect::WriteOriginal)
            }
            Watermark | EncryptedCopy => fx = Some(PdfEffect::EditTool(matches!(m, EncryptedCopy))),
            ApplyTool(tool) => fx = self.request_copy(PdfEffect::ToolCopy(tool)),
            SaveCopy => fx = self.request_copy(PdfEffect::SaveCopy),
            ConfirmCopy => fx = self.copy_confirm.take(),
            CancelCopy => {
                self.original_confirm = false;
                self.copy_confirm = None;
            }
            PageNumber(s) => self.jump = s,
            JumpPage => {
                let p = self
                    .jump
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| invalid("请输入有效页码"))?;
                if p == 0 || p > self.page_count() {
                    return Err(invalid("页码超出范围"));
                }
                task = self.jump_to(p - 1, None);
            }
        }
        Ok((task, fx))
    }
}
impl Drop for PdfView {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.search_cancel.store(true, Ordering::Release);
    }
}
