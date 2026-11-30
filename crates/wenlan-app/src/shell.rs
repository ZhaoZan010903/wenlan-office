//! Local desktop workbench. Tab identities survive reordering and scope asynchronous replies.
mod actions;
mod capture;
mod center;
mod commands;
mod context;
mod desktop;
mod dialogs;
mod editor_dialog;
mod files;
mod input;
mod region;
#[cfg(test)]
mod tests;
mod view;
use anyhow::{Context, Result, bail};
use iced::{
    Element, Event, Point, Rectangle, Size, Subscription, Task, clipboard, keyboard, mouse, window,
};
use std::{
    fmt,
    io::{Read, Seek},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use wenlan_app::{
    local::{
        BackupRow, Dialogs, DirectoryRow, DiskBinding, Local, NativeDialogs, PageRow, SearchRow,
        TrashRow,
    },
    pdf_view::{PdfEffect, PdfMessage, PdfView},
    platform,
    render::Frame,
    ui::{Button, UiTheme},
    writing::{self, InputWindow, Writing, WritingMsg},
};
use wenlan_doc::text::{EncodingPreview, TextEncoding};
use wenlan_model::{
    drawing::ColorToken as T,
    files::FileFormat,
    id::{DocumentId, FileId},
};

use commands::Command;
struct PdfExport {
    label: &'static str,
    cancel: Arc<AtomicBool>,
    percent: Arc<std::sync::atomic::AtomicUsize>,
}
type TabId = u64;
type JobResult<T> = Result<T, String>;
pub struct Delivery<T>(Arc<Mutex<Option<T>>>);
impl<T> Clone for Delivery<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> fmt::Debug for Delivery<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("worker result")
    }
}
impl<T> Delivery<T> {
    fn new(v: T) -> Self {
        Self(Arc::new(Mutex::new(Some(v))))
    }
    fn take(&self) -> Option<T> {
        self.0.lock().ok()?.take()
    }
}
enum Body {
    Home,
    Writing(Box<Writing>),
    Pdf(Box<PdfView>),
    Office(Box<wenlan_app::office::Preview>),
}
#[derive(Clone)]
enum Origin {
    Home,
    Disk(DiskBinding),
    Untitled {
        format: FileFormat,
        saving_to: Option<PathBuf>,
    },
    Note {
        id: DocumentId,
        db_revision: u64,
    },
}
struct Tab {
    id: TabId,
    title: String,
    origin: Origin,
    body: Body,
    space: Option<[u8; 16]>,
    checkpoint: u64,
    working: bool,
    publish_after: bool,
    close_after: bool,
}
impl Tab {
    fn home() -> Self {
        Self {
            id: 0,
            title: "首页".into(),
            body: Body::Home,
            origin: Origin::Home,
            working: false,
            publish_after: false,
            space: None,
            checkpoint: 0,
            close_after: false,
        }
    }

    fn revision(&self) -> u64 {
        match &self.body {
            Body::Writing(w) => w.revision(),
            Body::Pdf(p) => p.revision(),
            Body::Office(p) => p.revision(),
            _ => 0,
        }
    }
    fn pending(&self) -> bool {
        self.revision() != self.checkpoint
    }
    fn needs_autosave(&self) -> bool {
        self.pending()
            && !self.working
            && matches!(self.body, Body::Writing(_))
            && !matches!(self.origin, Origin::Untitled { .. })
    }
    fn disk_dirty(&self) -> bool {
        matches!(&self.origin,Origin::Disk(b) if b.dirty) || self.pending()
    }
    fn token(&self) -> T {
        match &self.body {
            Body::Home => T::Primary,
            Body::Writing(w) if w.is_markdown() => T::FileMarkdown,
            Body::Writing(_) => T::FileTxt,
            Body::Pdf(_) => T::FilePdf,
            Body::Office(p) => format_token(p.format()),
        }
    }
    fn state(&self) -> &'static str {
        if self.working {
            "正在保存"
        } else if self.disk_dirty() || matches!(self.origin, Origin::Untitled { .. }) {
            "未保存"
        } else {
            "已保存"
        }
    }
}
fn manuscript_label(kind: &str) -> &'static str {
    match kind {
        "spreadsheet" => "电子表格",
        "database" => "多维表格",
        "presentation" => "演示稿",
        "board" => "文澜画板",
        _ => "电子文档",
    }
}
fn format_token(f: FileFormat) -> T {
    use FileFormat::*;
    match f {
        Md => T::FileMarkdown,
        Txt => T::FileTxt,
        Pdf => T::FilePdf,
        Docx | Doc | Odt | Rtf => T::FileWord,
        Xlsx | Xlsm | Csv | Xls | Ods => T::FileExcel,
        Pptx | Ppt | Odp => T::FilePpt,
    }
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Nav {
    Home,
    Settings,
    Recent,
    Tree,
    Favorites,
    Backups,
    Trash,
    Folder,
}
#[derive(Clone, Debug)]
enum Form {
    NewSpace,
    NewPage(&'static str),
    NewNote(Option<DocumentId>),
    RenameNote(DocumentId),
    MoveNote(DocumentId),
    NewFolder,
    RenameFile(String),
    NewInFolder(String),
}
#[derive(Clone, Debug)]
enum Act {
    Nav(Nav),
    Outline,
    MarkdownFiles(bool),
    MarkdownDirectory,
    InsertPicture,
    EditorTab(usize),
    SelectRoot(PathBuf),
    RemoveRoot(PathBuf),
    AddRoot,
    KnownFolder(&'static str),
    Space([u8; 16]),
    PageMenu(DocumentId),
    Folder(String),
    Open(PathBuf),
    PickFile,
    NewFile(String),
    NewNote(Option<DocumentId>),
    Note(DocumentId),
    Favorite(DocumentId, bool),
    TrashNote(DocumentId, bool),
    Form(Form),
    Recycle(String),
    Restore(String),
    ExportBackup(FileId, [u8; 32]),
    RestoreBackup(FileId, [u8; 32]),
    ExportNote(DocumentId),
    Migrate,
    Up,
}
enum Modal {
    Editor(editor_dialog::Form),
    Shortcuts(String),
    PdfPassword {
        path: PathBuf,
        value: String,
        wrong: bool,
    },
    PageMenu(DocumentId),
    Search {
        query: String,
        rows: Vec<SearchRow>,
    },
    Form {
        form: Form,
        value: String,
    },
    Confirm {
        title: String,
        detail: String,
        action: Confirm,
    },
    Encoding {
        path: PathBuf,
        preview: EncodingPreview,
        choices: Vec<TextEncoding>,
        chosen: TextEncoding,
    },
    Info {
        title: String,
        detail: String,
    },
}
#[derive(Clone, Debug)]
enum Confirm {
    DeleteSheet(TabId, usize),
    ReplaceNew(String, wenlan_app::local::SaveTarget),
    Purge(String),
    SaveCopy(TabId),
    Print(TabId),
    Close(TabId),
    RestoreBackup(FileId, [u8; 32]),
    Migrate,
}
#[derive(Clone, Debug)]
enum Msg {
    DialogFinished(Delivery<JobResult<Option<wenlan_app::local::Selection>>>),
    ConfirmNew(String, JobResult<wenlan_app::local::SaveTarget>),
    Center(center::Action),
    Desktop(desktop::Interaction),
    Preference(desktop::Preference),
    RestoreLoaded(Delivery<JobResult<files::Loaded>>),
    Context(context::Event),
    Event(window::Id, Event, iced::event::Status),
    Handle(JobResult<isize>),
    Dpi(f32),
    Wake,
    Region(Rectangle, bool),
    Command(Command),
    EditorMenu(Option<view::EditorMenu>),
    Act(Act),
    Select(TabId),
    ReorderTab(TabId, TabId),
    Close(TabId),
    Writing(TabId, WritingMsg),
    Office(TabId, wenlan_app::office::Message),
    ExportDone(JobResult<String>),
    Pdf(TabId, PdfMessage),
    Loaded(Delivery<JobResult<files::Loaded>>),
    Saved(Delivery<files::Completion>),
    FirstSaved(TabId, u64, Delivery<JobResult<DiskBinding>>),
    Search(String),
    SearchRows([u8; 16], String, Delivery<JobResult<Vec<SearchRow>>>),
    SearchHit(DocumentId, usize),
    FormText(String),
    EditorField(usize, Delivery<String>),
    ShortcutFilter(String),
    Confirm,
    Cancel,
    ChooseEncoding(TextEncoding),
    Tick,
    Minimize,
    Maximize,
    Exit,
    Drag,
    NewMenu,
    NewInFolderMenu,
    SystemMenu,
    CopyFromSystem(TabId, Option<String>),
    PdfCopied(Delivery<(TabId, u64, bool, JobResult<Option<String>>)>),
    CancelPdfCopy(TabId),
    PrintDone(JobResult<()>),
    CaptureReady,
    Shot(window::Screenshot, Option<iced::Size>),
}
struct Shell {
    center_state: center::CenterState,
    desktop: desktop::Desktop,
    interactions: context::Interactions,
    profile: PathBuf,
    local: Option<Local>,
    dialogs: Box<dyn Dialogs>,
    on_selection: Option<dialogs::OnSelection>,
    ui: UiTheme,
    tabs: Vec<Tab>,
    home_fallback: std::cell::OnceCell<Tab>,
    active: TabId,
    next: TabId,
    nav: Nav,
    print_dir: Option<tempfile::TempDir>,
    editor_menu: Option<view::EditorMenu>,
    markdown_files: bool,
    siblings: Vec<PathBuf>,
    markdown_directory: Option<PathBuf>,
    narrow_outline: bool,
    outline: bool,
    collapsed: bool,
    ribbon: Option<usize>,
    menu: bool,
    menu_in_folder: bool,
    roots: Vec<PathBuf>,
    root: Option<PathBuf>,
    relative: String,
    entries: Vec<DirectoryRow>,
    recent: Vec<DirectoryRow>,
    pages: Vec<PageRow>,
    spaces: Vec<wenlan_app::local::SpaceRow>,
    recent_pages: Vec<PageRow>,
    backups: Vec<BackupRow>,
    trash: Vec<TrashRow>,
    modal: Option<Modal>,
    save_errors: std::collections::VecDeque<Modal>,
    notice: String,
    window: Option<window::Id>,
    width: f32,
    height: f32,
    region: Rectangle,
    renderer_cpu: bool,
    cpu: bool,
    dpi: f32,
    frame: Option<Frame>,
    bitmap: Option<iced::widget::image::Handle>,
    attached: bool,
    window_focus: bool,
    text_focus: bool,
    dragging: bool,
    shift: bool,
    mouse: Option<Point>,
    ime: Option<InputWindow>,
    composing: bool,
    debouncing: bool,
    closing: bool,
    capture: Option<capture::Capture>,
    external_busy: usize,
    pdf_exports: std::collections::BTreeMap<TabId, PdfExport>,
}
pub fn run() -> Result<()> {
    let config = capture::Launch::read()?;
    let profile = config.profile.clone();
    let args = config.clone();
    let session =
        if config.capture.is_none() && desktop::Preferences::read(&profile).remember_session {
            desktop::Session::read(&profile)
        } else {
            desktop::Session::default()
        };
    let (position, size) = session.geometry();
    iced::application(
        move || Shell::boot(&profile, args.clone()),
        Shell::update,
        Shell::view,
    )
    .title("文澜 WenLan · 本地办公")
    .window(window::Settings {
        size,
        min_size: Some(Size::new(510., 390.)),
        position,
        decorations: false,
        exit_on_close_request: false,
        ..Default::default()
    })
    .default_font(iced::Font::with_name("Microsoft YaHei UI"))
    .theme(|s: &Shell| s.ui.iced())
    .subscription(|s: &Shell| {
        Subscription::batch([
            iced::event::listen_with(|e, status, id| Some(Msg::Event(id, e, status))),
            Subscription::run(wenlan_app::wake_events).map(|_| Msg::Wake),
            if s.desktop.now < s.desktop.until
                || s.pdf_exports.contains_key(&s.active)
                || matches!(&s.tab().body, Body::Writing(w) if w.job_progress().is_some())
                || matches!(&s.tab().body, Body::Office(p) if p.waiting_for_word_layout())
            {
                window::frames().map(|at| Msg::Desktop(desktop::Interaction::Frame(at)))
            } else {
                Subscription::none()
            },
        ])
    })
    .run()?;
    Ok(())
}
impl Shell {
    fn boot(profile: &Path, config: capture::Launch) -> (Self, Task<Msg>) {
        let db = Local::open(profile);
        let notice = db
            .as_ref()
            .err()
            .map(|e| format!("无法打开个人资料 · {e:#}"))
            .unwrap_or_default();
        let desktop = desktop::Desktop::new(profile);
        let mut ui = UiTheme::new(desktop.prefs.app_theme.model());
        ui.software = config.software;
        let mut s = Self {
            center_state: Default::default(),
            desktop,
            interactions: context::Interactions::default(),
            profile: profile.into(),
            local: db.ok(),
            dialogs: Box::new(NativeDialogs),
            on_selection: None,
            ui,
            tabs: vec![Tab::home()],
            home_fallback: std::cell::OnceCell::new(),
            active: 0,
            next: 1,
            nav: Nav::Home,
            print_dir: None,
            editor_menu: None,
            markdown_files: false,
            siblings: vec![],
            markdown_directory: None,
            narrow_outline: false,
            outline: true,
            collapsed: false,
            ribbon: None,
            menu: false,
            menu_in_folder: false,
            roots: vec![],
            root: None,
            relative: String::new(),
            entries: vec![],
            recent: vec![],
            pages: vec![],
            spaces: vec![],
            recent_pages: vec![],
            backups: vec![],
            trash: vec![],
            modal: None,
            save_errors: Default::default(),
            notice,
            window: None,
            width: 1380.,
            height: 832.,
            region: Rectangle::default(),
            renderer_cpu: false,
            cpu: config.software,
            dpi: 1.,
            frame: None,
            bitmap: None,
            attached: false,
            window_focus: true,
            text_focus: false,
            dragging: false,
            shift: false,
            mouse: None,
            ime: None,
            composing: false,
            debouncing: false,
            closing: false,
            capture: config.capture.clone(),
            external_busy: 0,
            pdf_exports: Default::default(),
        };
        let initial = s.start(config);
        let t = s.finish(initial);
        (s, t)
    }
    fn start(&mut self, c: capture::Launch) -> Result<Task<Msg>> {
        self.refresh()?;
        if let Some(proof) = c.capture {
            return self.capture_start(&proof);
        }
        self.start_session(c.open)
    }
    fn db(&self) -> Result<&Local> {
        self.local.as_ref().context("无法读取个人资料")
    }
    fn db_mut(&mut self) -> Result<&mut Local> {
        self.local.as_mut().context("无法读取个人资料")
    }
    fn refresh(&mut self) -> Result<()> {
        let db = self.db()?;
        let roots = db.roots()?;
        let backup_before_save = db.backup_history_enabled()?;
        let pins = db.pinned_files()?;
        let root = db.root()?;
        let pages = db.tree()?;
        let spaces = db.spaces()?;
        let recent_pages = db.recent_pages()?;
        let recent = db.recent()?;
        let backups = db.backups()?;
        let trash = db.trash_entries()?;
        let entries = if self.nav == Nav::Folder && root.is_some() {
            db.list(&self.relative)?
        } else {
            vec![]
        };
        self.desktop.prefs.backup_before_save = backup_before_save;
        self.center_state.pins = pins;
        self.roots = roots;
        self.root = root;
        self.pages = pages;
        self.spaces = spaces;
        self.recent_pages = recent_pages;
        self.recent = recent;
        self.backups = backups;
        self.trash = trash;
        self.entries = entries;
        Ok(())
    }
    fn index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }
    fn tab(&self) -> &Tab {
        self.tabs
            .iter()
            .find(|tab| tab.id == self.active)
            .or_else(|| self.tabs.first())
            .unwrap_or_else(|| self.home_fallback.get_or_init(Tab::home))
    }
    fn writer(&mut self) -> Option<&mut Writing> {
        let i = self.index(self.active)?;
        match &mut self.tabs[i].body {
            Body::Writing(w) => Some(w),
            _ => None,
        }
    }
    fn finish(&mut self, r: Result<Task<Msg>>) -> Task<Msg> {
        match r {
            Ok(t) => t,
            Err(e) => {
                self.closing = false;
                self.report_error(format!("{e:#}"));
                Task::none()
            }
        }
    }
    fn report_error(&mut self, detail: String) {
        if matches!(&self.modal, Some(Modal::Info { detail: shown, .. }) if shown == &detail) {
            return;
        }
        self.notice.clone_from(&detail);
        let modal = Modal::Info {
            title: "操作未完成".into(),
            detail,
        };
        if let Some(previous) = self.modal.replace(modal) {
            self.save_errors.push_front(previous);
        }
        self.menu = false;
        self.editor_menu = None;
        self.interactions.menu = None;
        let _ = self.focus(false);
    }
    fn update(&mut self, msg: Msg) -> Task<Msg> {
        let r = self.dispatch(msg);
        self.sync_desktop();
        self.finish(r)
    }
    fn dispatch(&mut self, msg: Msg) -> Result<Task<Msg>> {
        if self.index(self.active).is_none() {
            if self.tabs.is_empty() {
                self.tabs.push(Tab::home());
            }
            self.active = self.tab().id;
        }
        let resume = self.desktop.restore_waiting
            && matches!(msg, Msg::Cancel)
            && matches!(
                self.modal,
                Some(Modal::Encoding { .. } | Modal::PdfPassword { .. })
            );
        let task = self.handle(msg)?;
        if resume {
            self.desktop.restore_waiting = false;
            return Ok(Task::batch([task, self.next_restore()?]));
        }
        if self.modal.is_none()
            && let Some(report) = self.save_errors.pop_front()
        {
            return Ok(Task::batch([task, self.show_modal(report)?]));
        }
        Ok(task)
    }
    fn handle(&mut self, msg: Msg) -> Result<Task<Msg>> {
        if self.desktop.read_system_change() {
            self.reframe()?;
        }
        if self.attached {
            self.drain_input()?
        }
        if wenlan_app::render::take_device_loss().is_some() {
            self.cpu = true;
            self.ui.software = true;
            self.notice = "图形设备已重建 · 使用软件绘制".into();
            self.reframe()?
        }
        if matches!(
            msg,
            Msg::Act(_)
                | Msg::Command(_)
                | Msg::Writing(_, _)
                | Msg::Cancel
                | Msg::NewMenu
                | Msg::NewInFolderMenu
                | Msg::Pdf(_, _)
        ) {
            // Background jobs keep their state even while an editor menu is open.
            if !matches!(
                msg,
                Msg::Writing(_, WritingMsg::Job(_))
                    | Msg::Pdf(
                        _,
                        PdfMessage::Rendered(..) | PdfMessage::Found(..) | PdfMessage::Size(..)
                    )
            ) && self.editor_menu.take().is_some()
            {
                self.focus(self.writer_present())?;
            }
        }
        match msg {
            Msg::DialogFinished(value) => self.dialog_finished(value),
            Msg::ConfirmNew(ext, target) => {
                let target = target.map_err(anyhow::Error::msg)?;
                self.show_modal(Modal::Confirm {
                    title: "替换同名文件？".into(),
                    detail: format!(
                        "「{}」已存在。确认后将用新建文档替换它的内容。",
                        target.path().display()
                    ),
                    action: Confirm::ReplaceNew(ext, target),
                })
            }
            Msg::Context(event) => self.context_event(event),
            Msg::Desktop(interaction) => {
                let frame = matches!(interaction, desktop::Interaction::Frame(_));
                self.desktop.interaction(interaction, self.mouse);
                if frame && matches!(&self.tab().body,Body::Writing(w) if w.animation_due()) {
                    self.reframe()?;
                }
                if frame
                    && let Some(i) = self.index(self.active)
                    && let Body::Office(p) = &mut self.tabs[i].body
                    && let Some(job) = p.take_word_layout(self.desktop.now)
                {
                    let id = self.active;
                    return Ok(Task::perform(async move { job.run() }, move |m| {
                        Msg::Office(id, m)
                    }));
                }
                Ok(Task::none())
            }
            Msg::Preference(change) => self.set_preference(change),
            Msg::RestoreLoaded(data) => self.restore_loaded(data),
            Msg::Event(id, e, st) => self.event(id, e, st),
            Msg::Dpi(d) => {
                self.dpi = d;
                self.reframe()?;
                if matches!(self.tab().body, Body::Pdf(_)) {
                    self.pdf_msg(self.active, PdfMessage::ScaleFactor(f64::from(d)))
                } else {
                    Ok(Task::none())
                }
            }
            Msg::Region(r, cpu) => {
                self.region = r;
                self.renderer_cpu = cpu;
                self.ui.software |= cpu;
                self.cpu |= cpu;
                self.reframe()?;
                Ok(Task::none())
            }
            Msg::Wake => {
                self.sync_input()?;
                Ok(self.debounce())
            }
            Msg::Handle(result) => {
                #[cfg(windows)]
                {
                    let hwnd = result.map_err(anyhow::Error::msg)?;
                    platform::attach_caption(hwnd)?;
                    platform::set_caption_dark(
                        hwnd,
                        self.desktop.prefs.app_theme == desktop::AppTheme::Dark,
                    );
                    self.desktop.hwnd = Some(hwnd);
                    if self.capture.is_none() && self.desktop.prefs.remember_session {
                        let saved = desktop::Session::read(&self.profile);
                        platform::restore_placement(hwnd, saved.placement, saved.maximized)?;
                    }
                    platform::attach(hwnd).map_err(anyhow::Error::msg)?;
                    self.attached = true;
                    self.focus(self.text_focus)?;
                }
                #[cfg(not(windows))]
                let _ = result;
                Ok(Task::none())
            }
            Msg::ShortcutFilter(query) => {
                if let Some(Modal::Shortcuts(text)) = &mut self.modal {
                    *text = query;
                }
                Ok(Task::none())
            }
            Msg::EditorMenu(menu) => {
                self.interactions.modal_index = None;
                self.editor_menu = menu.filter(|menu| self.editor_menu != Some(*menu));
                self.focus(self.editor_menu.is_none() && self.writer_present())?;
                Ok(Task::none())
            }
            Msg::Act(a) => self.action(a),
            Msg::Command(c) => self.command(c),
            Msg::ReorderTab(a, b) => {
                if a != 0
                    && b != 0
                    && let (Some(from), Some(to)) = (self.index(a), self.index(b))
                {
                    let tab = self.tabs.remove(from);
                    self.tabs.insert(to, tab);
                    return Ok(self.reveal_tab(to));
                }
                Ok(Task::none())
            }
            Msg::Select(id) => {
                self.center_state.reset_search();
                self.select(id)
            }
            Msg::Close(id) => self.request_close(id),
            Msg::Writing(id, m) => self.write_msg(id, m),
            Msg::Office(id, m) => self.office_action(id, m),
            Msg::ExportDone(result) => {
                self.external_busy = self.external_busy.saturating_sub(1);
                self.notice = result.map_err(anyhow::Error::msg)?;
                Ok(Task::none())
            }
            Msg::Pdf(id, m) => self.pdf_msg(id, m),
            Msg::Loaded(data) => {
                if let Some(r) = data.take() {
                    self.loaded(r.map_err(anyhow::Error::msg)?)
                } else {
                    Ok(Task::none())
                }
            }
            Msg::FirstSaved(id, revision, reply) => match reply.take() {
                Some(result) => self.first_saved(id, revision, result),
                None => Ok(Task::none()),
            },
            Msg::Saved(data) => {
                if let Some(c) = data.take() {
                    self.saved(c)
                } else {
                    Ok(Task::none())
                }
            }
            Msg::Center(a) => self.center_action(a),
            Msg::Search(q) => self.search(q),
            Msg::SearchRows(space, key, rows) => {
                if self.db()?.workspace_id() != space {
                    return Ok(Task::none());
                }
                if let Some(Modal::Search {
                    query,
                    rows: visible,
                }) = &mut self.modal
                    && *query == key
                    && let Some(result) = rows.take()
                {
                    *visible = result.map_err(anyhow::Error::msg)?
                }
                Ok(Task::none())
            }
            Msg::SearchHit(id, offset) => self.hit_search(id, offset),
            Msg::EditorField(i, s) => {
                if let Some(Modal::Editor(form)) = &mut self.modal
                    && let Some(field) = form.fields.get_mut(i)
                    && let Some(value) = s.take()
                {
                    *field = value;
                    form.error = None;
                    self.interactions.modal_index = Some(i);
                }
                Ok(Task::none())
            }
            Msg::FormText(s) => {
                if let Some(Modal::Form { value, .. } | Modal::PdfPassword { value, .. }) =
                    &mut self.modal
                {
                    *value = s
                }
                Ok(Task::none())
            }
            Msg::Confirm => self.accept_modal(),
            Msg::Cancel => {
                self.center_state.reset_search();
                self.interactions.reload_encoding = None;
                self.interactions.modal_index = None;
                self.interactions.menu = None;
                self.interactions.close_queue.clear();
                self.closing = false;
                self.modal = None;
                self.menu = false;
                self.focus(self.writer_present())?;
                Ok(iced::widget::operation::focus("wenlan-writing-surface"))
            }
            Msg::ChooseEncoding(enc) => {
                if let Some(Modal::Encoding { chosen, .. }) = &mut self.modal {
                    *chosen = enc
                }
                Ok(Task::none())
            }
            Msg::Tick => self.tick(),
            Msg::Minimize => Ok(self
                .window
                .map(|id| window::minimize(id, true))
                .unwrap_or_default()),
            Msg::Maximize => Ok(self.window.map(window::toggle_maximize).unwrap_or_default()),
            Msg::Drag => Ok(self.window.map(window::drag).unwrap_or_default()),
            Msg::Exit => self.exit_request(),
            Msg::SystemMenu => Ok(self
                .window
                .map(window::show_system_menu)
                .unwrap_or_default()),
            Msg::NewMenu | Msg::NewInFolderMenu => {
                let in_folder = matches!(msg, Msg::NewInFolderMenu);
                self.menu = !self.menu || self.menu_in_folder != in_folder;
                self.menu_in_folder = in_folder;
                self.interactions.modal_index = None;
                self.focus(!self.menu && self.writer_present())?;
                Ok(Task::none())
            }
            Msg::CopyFromSystem(id, text) => {
                if let Some(v) = text {
                    self.write_msg(id, WritingMsg::Paste(v))
                } else {
                    Ok(Task::none())
                }
            }
            Msg::CancelPdfCopy(id) => {
                if let Some(job) = self.pdf_exports.get(&id) {
                    job.cancel.store(true, std::sync::atomic::Ordering::Release);
                }
                Ok(Task::none())
            }
            Msg::PdfCopied(d) => {
                if let Some((id, rev, close, s)) = d.take() {
                    self.external_busy = self.external_busy.saturating_sub(1);
                    self.pdf_exports.remove(&id);
                    self.notice = match s {
                        Ok(Some(message)) => message,
                        Ok(None) => {
                            self.closing = false;
                            self.notice = "已取消 PDF 导出".into();
                            return Ok(Task::none());
                        }
                        Err(error) => {
                            self.closing = false;
                            return Err(anyhow::Error::msg(error));
                        }
                    };
                    if close
                        && let Some(i) = self.index(id)
                        && self.tabs[i].revision() == rev
                    {
                        self.tabs[i].checkpoint = rev;
                        return self.close_now(id);
                    }
                }
                Ok(Task::none())
            }
            Msg::PrintDone(result) => {
                self.external_busy = self.external_busy.saturating_sub(1);
                result.map_err(anyhow::Error::msg)?;
                self.notice = "已交给系统打印程序".into();
                Ok(Task::none())
            }
            Msg::CaptureReady => self.capture_ready(),
            Msg::Shot(s, monitor) => self.capture_frame(s, monitor),
        }
    }
    fn writer_present(&self) -> bool {
        matches!(self.tab().body, Body::Writing(_))
    }
}
impl Drop for Shell {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.attached {
            platform::detach();
        }
    }
}
