//! Shared timing for desktop navigation, panels, overlay entrances and tab layout.
use super::*;
use std::time::{Duration, Instant};
mod session;
mod transition;
mod widgets;
pub(crate) use session::{AppTheme, Preference, Preferences, Session};

use wenlan_app::ui::motion::{DURATION, Tween, ease};
const SPLITTER_HOVER: Duration = Duration::from_millis(140);
const TIP_DELAY: Duration = Duration::from_millis(380);
pub(super) const TAB_STRIP: &str = "wenlan-title-tabs";
pub(super) const HOME_TAB_WIDTH: f32 = 72.;
pub(super) const TAB_GAP: f32 = 2.;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Pane {
    Files,
    Markdown,
    Pdf,
}
impl Pane {
    fn index(self) -> usize {
        self as usize
    }
    fn default_width(self) -> f32 {
        match self {
            Self::Files => 208.,
            Self::Markdown => 232.,
            Self::Pdf => 142.,
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) enum Interaction {
    Frame(Instant),
    ToggleFiles,
    DividerHover(Pane, bool),
    DragStart(Pane),
    Reset(Pane),
    TipEnter(&'static str),
    TipExit(&'static str),
    TabStrip(bool),
    TabScrolled(f32),
}
#[derive(PartialEq)]
enum PopupKey {
    Modal(std::mem::Discriminant<Modal>),
    New,
    Editor(view::EditorMenu),
    Writing(TabId),
    Context,
    Toast(bool),
}
pub(crate) struct Desktop {
    pub prefs: Preferences,
    pub now: Instant,
    pub until: Instant,
    system_motion: bool,
    settings_serial: u32,
    focus: Tween,
    pub files_visible: bool,
    rail: Tween,
    indicator: Tween,
    ribbon: Tween,
    drawer: Tween,
    sides: [Tween; 3],
    widths: [f32; 3],
    pub popup: f32,
    popup_key: Option<PopupKey>,
    popup_start: Instant,
    hover: Option<(Pane, Instant)>,
    drag: Option<(Pane, f32, f32)>,
    tip: Option<(&'static str, Instant)>,
    tip_warm: Option<Instant>,
    native_hover: Option<(platform::CaptionButton, Instant)>,
    tip_immediate: bool,
    tab_strip: bool,
    tab_offset: f32,
    tab_count: usize,
    pub locked_width: Option<f32>,
    added: Option<(TabId, Instant)>,
    pub closed: Option<(usize, f32, Instant)>,
    pub dropped: bool,
    pub pending_images: Option<(TabId, Vec<PathBuf>)>,
    pub hwnd: Option<isize>,
    pub position: Option<[f32; 2]>,
    pub normal_size: Option<[f32; 2]>,
    pub restore: std::collections::VecDeque<PathBuf>,
    pub restore_active: Option<PathBuf>,
    pub restore_current: Option<PathBuf>,
    restore_errors: Vec<String>,
    pub restore_waiting: bool,
    pub exit_session: Option<Session>,
}
impl Desktop {
    pub fn new(profile: &Path) -> Self {
        let now = Instant::now();
        Self {
            prefs: Preferences::read(profile),
            now,
            until: now,
            system_motion: platform::client_animations(),
            settings_serial: platform::caption_state().settings_serial,
            focus: Tween::fixed(1., now),
            files_visible: true,
            rail: Tween::fixed(56., now),
            indicator: Tween::fixed(20.5, now),
            ribbon: Tween::fixed(84., now),
            drawer: Tween::fixed(0., now),
            sides: [
                Tween::fixed(208., now),
                Tween::fixed(232., now),
                Tween::fixed(142., now),
            ],
            widths: [208., 232., 142.],
            popup: 1.,
            popup_key: None,
            popup_start: now,
            hover: None,
            drag: None,
            tip: None,
            tip_warm: None,
            native_hover: None,
            tip_immediate: false,
            tab_strip: false,
            tab_offset: 0.,
            tab_count: 1,
            locked_width: None,
            added: None,
            closed: None,
            dropped: false,
            pending_images: None,
            hwnd: None,
            position: None,
            normal_size: None,
            restore: Default::default(),
            restore_active: None,
            restore_current: None,
            restore_errors: Vec::new(),
            restore_waiting: false,
            exit_session: None,
        }
    }
    pub fn read_system_change(&mut self) -> bool {
        let serial = platform::caption_state().settings_serial;
        if self.settings_serial == serial {
            return false;
        }
        self.settings_serial = serial;
        let current = platform::client_animations();
        current != std::mem::replace(&mut self.system_motion, current)
    }
    pub fn animate_for(&mut self, ms: u64) {
        self.until = self.until.max(Instant::now() + Duration::from_millis(ms));
    }
    pub fn drawer_width(&self) -> f32 {
        self.drawer.at(self.now)
    }
    pub fn ribbon_height(&self) -> f32 {
        self.ribbon.at(self.now)
    }
    pub fn rail_width(&self) -> f32 {
        self.rail.at(self.now)
    }
    pub fn focus_color(&self, inactive: iced::Color, active: iced::Color) -> iced::Color {
        let t = self.focus.at(self.now);
        let channel = |a: f32, b: f32| a + (b - a) * t;
        iced::Color::from_rgba(
            channel(inactive.r, active.r),
            channel(inactive.g, active.g),
            channel(inactive.b, active.b),
            channel(inactive.a, active.a),
        )
    }
    pub fn indicator_y(&self) -> f32 {
        self.indicator.at(self.now)
    }
    pub fn side_width(&self, p: Pane) -> f32 {
        self.sides[p.index()].at(self.now)
    }
    pub fn tab_progress(&self, id: TabId) -> f32 {
        self.added
            .filter(|(added, _)| *added == id)
            .map_or(1., |(_, at)| {
                ease(self.now.saturating_duration_since(at).as_secs_f32() / DURATION.as_secs_f32())
            })
    }
    pub fn drag_to(&mut self, x: f32, window_width: f32) -> bool {
        let Some((pane, start, original)) = self.drag else {
            return false;
        };
        let w = (original + x - start).clamp(100., (window_width * 0.56).clamp(140., 560.));
        self.widths[pane.index()] = w;
        self.sides[pane.index()] = Tween::fixed(w, Instant::now());
        true
    }
    pub fn closed_gap(&self, index: usize) -> f32 {
        self.closed
            .filter(|(i, _, _)| *i == index)
            .map_or(0., |(_, width, at)| {
                width
                    * (1.
                        - ease(
                            self.now.saturating_duration_since(at).as_secs_f32()
                                / DURATION.as_secs_f32(),
                        ))
            })
    }
    fn divider_active(&self, pane: Pane) -> bool {
        self.drag.is_some_and(|(p, _, _)| p == pane)
            || self.hover.is_some_and(|(p, at)| {
                p == pane && self.now.saturating_duration_since(at) >= SPLITTER_HOVER
            })
    }
    pub fn end_drag(&mut self) -> bool {
        self.drag.take().is_some()
    }
    pub fn interaction(&mut self, i: Interaction, mouse: Option<Point>) {
        self.now = Instant::now();
        match i {
            Interaction::Frame(at) => self.now = self.now.max(at),
            Interaction::ToggleFiles => self.files_visible = !self.files_visible,
            Interaction::DividerHover(p, true) => {
                self.hover = Some((p, self.now));
                self.animate_for(145);
            }
            Interaction::DividerHover(p, false) => {
                if self.hover.is_some_and(|(v, _)| v == p) {
                    self.hover = None;
                }
            }
            Interaction::DragStart(p) => {
                if let Some(point) = mouse {
                    self.drag = Some((p, point.x, self.widths[p.index()]));
                }
            }
            Interaction::Reset(p) => {
                self.widths[p.index()] = p.default_width();
                self.drag = None;
            }
            Interaction::TabScrolled(offset) => self.tab_offset = offset,
            Interaction::TabStrip(inside) => {
                self.tab_strip = inside;
                if !inside {
                    self.locked_width = None;
                }
            }
            Interaction::TipEnter(key) => {
                let was_visible = self.tip.is_some_and(|(_, at)| {
                    self.tip_immediate || self.now.saturating_duration_since(at) >= TIP_DELAY
                });
                self.tip_immediate = was_visible
                    || self.tip_warm.is_some_and(|at| {
                        self.now.saturating_duration_since(at) < Duration::from_millis(120)
                    });
                self.tip = Some((key, self.now));
            }
            Interaction::TipExit(key) => {
                if let Some((prior, at)) = self.tip
                    && key == prior
                {
                    if self.tip_immediate || self.now.saturating_duration_since(at) >= TIP_DELAY {
                        self.tip_warm = Some(self.now);
                    }
                    self.tip = None;
                }
            }
        }
    }
}
impl Shell {
    pub(crate) fn motion_enabled(&self) -> bool {
        self.desktop.prefs.smooth_motion
            && self.desktop.system_motion
            && !self.cpu
            && !self.ui.software
    }
    pub(super) fn sync_desktop(&mut self) {
        let now = Instant::now();
        let motion = self.motion_enabled();
        let home = self.active == 0;
        let md_open = if self.width >= 760. {
            self.outline
        } else {
            self.narrow_outline
        };
        let pdf_open = matches!(&self.tab().body,Body::Pdf(p) if p.sidebar_visible());
        let key = if let Some(m) = &self.modal {
            Some(PopupKey::Modal(std::mem::discriminant(m)))
        } else if self.interactions.menu.is_some() {
            Some(PopupKey::Context)
        } else if self.menu {
            Some(PopupKey::New)
        } else if let Some(menu) = self.editor_menu {
            Some(PopupKey::Editor(menu))
        } else if matches!(&self.tab().body,Body::Writing(w) if w.panel_open()) {
            Some(PopupKey::Writing(self.active))
        } else {
            self.interactions
                .toast
                .as_ref()
                .map(|v| PopupKey::Toast(matches!(v, context::Toast::Recycle(_))))
        };
        let bottom = self.height
            - 39.
            - if !home || !self.notice.is_empty() {
                26.
            } else {
                0.
            }
            - if self.ribbon.is_some() { 33. } else { 0. };
        let y = match self.nav {
            Nav::Home => 20.5,
            Nav::Backups | Nav::Trash => (bottom - 49. - 8. - 53. + 12.5).max(20.5),
            Nav::Settings => (bottom - 49. - 8. + 12.5).max(20.5),
            _ => 73.5,
        };
        let drawer_open = matches!(&self.tab().body,Body::Pdf(p) if p.comments_visible());
        let available_width = self.width;
        let tab_count = self.tabs.len();
        let d = &mut self.desktop;
        d.now = now;
        let hovered = platform::caption_state().hovered;
        if d.native_hover.map(|(role, _)| role) != hovered {
            d.native_hover = hovered.map(|role| (role, now));
            if hovered.is_some() {
                d.animate_for(TIP_DELAY.as_millis() as u64 + 50);
            }
        }
        if !motion {
            d.added = None;
            d.closed = None;
        }
        let mut changing = d.rail.target(if home { 56. } else { 0. }, now, motion);
        changing |= d.indicator.target(y, now, motion);
        changing |= d
            .focus
            .target(if self.window_focus { 1. } else { 0. }, now, motion);
        changing |= d
            .drawer
            .target(if drawer_open { 180. } else { 0. }, now, motion);
        changing |= d
            .ribbon
            .target(if self.collapsed { 0. } else { 84. }, now, motion);
        for (pane, show) in [
            (Pane::Files, d.files_visible),
            (Pane::Markdown, md_open),
            (Pane::Pdf, pdf_open),
        ] {
            let i = pane.index();
            changing |= d.sides[i].target(if show { d.widths[i] } else { 0. }, now, motion);
        }
        if tab_count > d.tab_count && motion {
            d.added = self.tabs.last().map(|tab| (tab.id, now));
            changing = true;
        }
        if tab_count < d.tab_count && d.tab_strip && d.locked_width.is_none() {
            d.locked_width = Some(Self::normal_tab_width(available_width, d.tab_count));
        }
        d.tab_count = tab_count;
        if key != d.popup_key {
            d.popup_key = key;
            d.popup_start = now;
            if d.popup_key.is_some() {
                changing = true;
            }
        }
        d.popup = if motion {
            ease(
                now.saturating_duration_since(d.popup_start).as_secs_f32() / DURATION.as_secs_f32(),
            )
        } else {
            1.
        };
        if changing && motion {
            d.animate_for(190);
        }
    }
    pub(crate) fn normal_tab_width(width: f32, n: usize) -> f32 {
        ((width - 365.).max(120.) / n.max(1) as f32).clamp(83., 175.)
    }
    pub(super) fn tab_strip_width(&self) -> f32 {
        (self.width - 416.).max(56.)
    }
    pub(super) fn reveal_tab(&self, index: usize) -> Task<Msg> {
        use iced::widget::operation::{self, AbsoluteOffset};
        let width = self
            .desktop
            .locked_width
            .unwrap_or_else(|| Self::normal_tab_width(self.width, self.tabs.len()));
        let (start, end) = if index == 0 {
            (0., HOME_TAB_WIDTH)
        } else {
            let left = HOME_TAB_WIDTH + TAB_GAP + (index - 1) as f32 * (width + TAB_GAP);
            (left, left + width)
        };
        let offset = self.desktop.tab_offset;
        let viewport = self.tab_strip_width();
        if start < offset {
            operation::scroll_to(TAB_STRIP, AbsoluteOffset { x: start, y: 0. })
        } else if end > offset + viewport {
            if index + 1 == self.tabs.len() {
                // Keep the last tab visible as its opening animation changes its width.
                operation::snap_to_end(TAB_STRIP)
            } else {
                operation::scroll_to(
                    TAB_STRIP,
                    AbsoluteOffset {
                        x: end - viewport,
                        y: 0.,
                    },
                )
            }
        } else {
            Task::none()
        }
    }
    pub(crate) fn snapshot_session(&self) -> Session {
        let disk_path = |tab: &Tab| match &tab.origin {
            Origin::Disk(b) => Some(b.file.path.clone()),
            _ => None,
        };
        let mut tabs: Vec<_> = self.tabs.iter().filter_map(disk_path).collect();
        for path in self
            .desktop
            .restore_current
            .iter()
            .chain(&self.desktop.restore)
        {
            if !tabs.contains(path) {
                tabs.push(path.clone());
            }
        }
        Session {
            position: self.desktop.position,
            size: self.desktop.normal_size,
            maximized: platform::caption_state().maximized,
            placement: self.desktop.hwnd.and_then(platform::normal_placement),
            tabs,
            active: if self.desktop.restore_current.is_some() {
                self.desktop.restore_active.clone()
            } else {
                disk_path(self.tab())
            },
        }
    }
}

impl Shell {
    pub(super) fn set_preference(&mut self, change: Preference) -> Result<Task<Msg>> {
        if let Preference::BackupBeforeSave(value) = change {
            self.db()?.set_backup_history(value)?;
            self.desktop.prefs.backup_before_save = value;
        } else {
            let apply_theme = matches!(change, Preference::MarkdownTheme(_));
            self.desktop.prefs = Preferences::change(&self.profile, |s| match change {
                Preference::Theme(v) => s.app_theme = v,
                Preference::SmoothMotion(v) => s.smooth_motion = v,
                Preference::RememberSession(v) => s.remember_session = v,
                Preference::MarkdownTheme(v) => s.markdown_theme = v,
                Preference::BackupBeforeSave(_) => {}
            })?;
            let software = self.ui.software;
            self.ui = UiTheme::new(self.desktop.prefs.app_theme.model());
            self.ui.software = software;
            #[cfg(windows)]
            if let Some(hwnd) = self.desktop.hwnd {
                platform::set_caption_dark(hwnd, self.desktop.prefs.app_theme == AppTheme::Dark);
            }
            if apply_theme {
                let theme = self.desktop.prefs.manuscript_theme();
                for tab in &mut self.tabs {
                    if let Body::Writing(w) = &mut tab.body
                        && w.is_markdown()
                    {
                        w.theme = theme;
                    }
                }
            }
            self.desktop.prefs.backup_before_save = self.db()?.backup_history_enabled()?;
            self.reframe()?;
        }
        Ok(Task::none())
    }
    pub(super) fn start_session(&mut self, explicit: Option<PathBuf>) -> Result<Task<Msg>> {
        let saved = if self.desktop.prefs.remember_session {
            Session::read(&self.profile)
        } else {
            Session::default()
        };
        let explicit = explicit.map(|p| std::path::absolute(&p).unwrap_or(p));
        self.desktop.restore_active = explicit.clone().or(saved.active);
        let mut seen = std::collections::BTreeSet::new();
        for path in saved
            .tabs
            .into_iter()
            .filter(|path| path.is_file())
            .chain(explicit)
        {
            if seen.insert(path.clone()) {
                self.desktop.restore.push_back(path);
            }
        }
        self.next_restore()
    }
    pub(super) fn drop_file(&mut self, path: PathBuf) -> Result<Task<Msg>> {
        let path = std::path::absolute(&path).unwrap_or(path);
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
            if matches!(
                self.tab().origin,
                Origin::Untitled {
                    format: FileFormat::Md,
                    ..
                }
            ) {
                let id = self.active;
                if let Some((tab, images)) = &mut self.desktop.pending_images
                    && *tab == id
                {
                    images.push(path);
                    return Ok(Task::none());
                }
                if self.on_selection.is_some() {
                    return Ok(Task::none());
                }
                self.desktop.pending_images = Some((id, vec![path]));
                if self.tab().working {
                    return Ok(Task::none());
                }
                return self.pick_first_save(id, false);
            }
            if let Some(w) = self.writer().filter(|w| w.is_markdown()) {
                w.insert_picture(&path)?;
                self.reframe()?;
                return Ok(self.debounce());
            }
            if matches!(ext.as_str(), "png" | "jpg" | "jpeg")
                && let Body::Office(p) = &self.tab().body
                && p.editable()
                && matches!(p.format(), FileFormat::Pptx | FileFormat::Docx)
            {
                let ppt = p.format() == FileFormat::Pptx;
                let mut bytes = Vec::new();
                self.db()?
                    .import_source(&path)?
                    .take((32 << 20) + 1)
                    .read_to_end(&mut bytes)?;
                anyhow::ensure!(bytes.len() <= 32 << 20, "图片超过 32 MiB");
                use wenlan_app::office::{Message as O, SlideCmd, SlideEvent, WordCmd, WordEvent};
                let msg = if ppt {
                    O::Slide(SlideEvent::Cmd(SlideCmd::Picture(Arc::new(bytes))))
                } else {
                    O::Word(WordEvent::Cmd(WordCmd::PictureData(Arc::new(bytes))))
                };
                return self.office_action(self.active, msg);
            }
        }
        self.desktop.restore_active = Some(path.clone());
        if self.desktop.restore_current.as_ref() != Some(&path)
            && !self.desktop.restore.contains(&path)
        {
            self.desktop.restore.push_back(path);
        }
        if self.desktop.restore_current.is_some() {
            return Ok(Task::none());
        }
        self.next_restore()
    }
    pub(super) fn load_queued(
        &mut self,
        path: PathBuf,
        encoding: Option<TextEncoding>,
    ) -> Task<Msg> {
        let profile = self.profile.clone();
        self.desktop.restore_current = Some(path.clone());
        Task::perform(
            async move {
                Delivery::new(files::load(&profile, &path, encoding).map_err(|e| format!("{e:#}")))
            },
            Msg::RestoreLoaded,
        )
    }
    pub(super) fn next_restore(&mut self) -> Result<Task<Msg>> {
        self.desktop.restore_current = None;
        self.desktop.restore_waiting = false;
        while let Some(path) = self.desktop.restore.pop_front() {
            if !self
                .tabs
                .iter()
                .any(|t| matches!(&t.origin, Origin::Disk(b) if b.file.path==path))
            {
                return Ok(self.load_queued(path, None));
            }
        }
        let id = match self.desktop.restore_active.take() {
            None => 0,
            Some(path) => self
                .tabs
                .iter()
                .find_map(|t| {
                    matches!(&t.origin,Origin::Disk(b) if b.file.path==path).then_some(t.id)
                })
                .unwrap_or(self.active),
        };
        let task = self.select(id)?;
        if !self.desktop.restore_errors.is_empty() {
            let detail = std::mem::take(&mut self.desktop.restore_errors).join("\n");
            self.report_error(detail);
        }
        Ok(task)
    }
    pub(super) fn restore_loaded(
        &mut self,
        data: Delivery<JobResult<files::Loaded>>,
    ) -> Result<Task<Msg>> {
        let task = match data.take() {
            Some(Ok(item)) => {
                // Keep the file center's path spelling after it validates the original selection.
                let path = match &item {
                    files::Loaded::Disk { binding, .. } => &binding.file.path,
                    files::Loaded::Encoding(path, ..)
                    | files::Loaded::Import(path, ..)
                    | files::Loaded::Password(path, _) => path,
                };
                if self.desktop.restore_active == self.desktop.restore_current {
                    self.desktop.restore_active = Some(path.clone());
                }
                self.desktop.restore_current = Some(path.clone());
                self.loaded(item)
            }
            Some(Err(error)) => Err(anyhow::Error::msg(error)),
            None => return Ok(Task::none()),
        }
        .unwrap_or_else(|error| {
            let file = self
                .desktop
                .restore_current
                .as_deref()
                .and_then(Path::file_name)
                .unwrap_or_default();
            self.desktop
                .restore_errors
                .push(format!("无法打开「{}」：{error:#}", file.to_string_lossy()));
            Task::none()
        });
        if matches!(&self.modal,Some(Modal::Encoding{path,..}|Modal::PdfPassword{path,..}) if Some(path)==self.desktop.restore_current.as_ref())
        {
            self.desktop.restore_waiting = true;
            Ok(task)
        } else {
            Ok(Task::batch([task, self.next_restore()?]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interrupted_motion_retains_position_and_reduced_motion_settles_synchronously() {
        let start = Instant::now();
        let halfway = start + Duration::from_millis(90);
        let mut motion = Tween::fixed(0., start);
        assert!(motion.target(180., start, true));
        let at = motion.at(halfway);
        assert!(at > 90. && at < 180.);
        assert!(motion.target(32., halfway, true));
        assert_eq!(motion.at(halfway), at);
        assert_eq!(motion.at(halfway + DURATION), 32.);
        assert!(!motion.target(0., halfway, false));
        assert_eq!(motion.at(halfway), 0.);
        assert_eq!((ease(0.), ease(1.)), (0., 1.));
    }
    #[test]
    fn delayed_divider_hover_drag_reset_and_adjacent_tooltips() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut d = Desktop::new(temp.path());
        let pane = Pane::Markdown;
        d.interaction(Interaction::DividerHover(pane, true), None);
        let at = d.now;
        d.now = at + Duration::from_millis(139);
        assert!(!d.divider_active(pane));
        d.now = at + SPLITTER_HOVER;
        assert!(d.divider_active(pane));
        d.interaction(Interaction::DragStart(pane), Some(Point::new(205., 100.)));
        assert!(d.drag_to(267., 1000.));
        assert_eq!(d.widths[pane.index()], 294.);
        d.interaction(Interaction::Reset(pane), None);
        assert_eq!(d.widths[pane.index()], 232.);
        assert!(!d.end_drag());
        d.interaction(Interaction::TipEnter("保存"), None);
        assert!(!d.tip_immediate);
        d.tip = Some(("保存", Instant::now() - TIP_DELAY));
        d.interaction(Interaction::TipExit("保存"), None);
        d.interaction(Interaction::TipEnter("撤销"), None);
        assert!(d.tip_immediate);
        Ok(())
    }
    #[test]
    fn independent_window_preferences_merge_within_a_profile() -> Result<()> {
        let temp = tempfile::tempdir()?;
        std::thread::scope(|scope| -> Result<()> {
            let one = scope.spawn(|| Preferences::change(temp.path(), |p| p.smooth_motion = false));
            let two = scope
                .spawn(|| Preferences::change(temp.path(), |p| p.markdown_theme = "night".into()));
            one.join().unwrap()?;
            two.join().unwrap()?;
            Ok(())
        })?;
        let p = Preferences::read(temp.path());
        assert!(!p.smooth_motion);
        assert!(p.remember_session);
        assert_eq!(p.markdown_theme, "night");
        Ok(())
    }
}
