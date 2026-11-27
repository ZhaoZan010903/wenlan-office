//! Local desktop workbench. Tab identities survive reordering and scope asynchronous replies.
mod actions;
mod capture;
mod commands;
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
    Office,
}
enum Origin {
    Home,
    Disk(DiskBinding),
    Note { id: DocumentId, db_revision: u64 },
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
    fn revision(&self) -> u64 {
        match &self.body {
            Body::Writing(w) => w.revision(),
            Body::Pdf(p) => p.revision(),
            _ => 0,
        }
    }
    fn pending(&self) -> bool {
        self.revision() != self.checkpoint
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
            Body::Office => match &self.origin {
                Origin::Disk(b) => format_token(b.file.format),
                _ => T::Text,
            },
        }
    }
    fn state(&self) -> &'static str {
        if self.working {
            "正在保存"
        } else if self.disk_dirty() {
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
    MoveFile(String),
    NewInFolder(String),
}
#[derive(Clone, Debug)]
enum Act {
    Nav(Nav),
    Outline,
    MarkdownFiles(bool),
    MarkdownDirectory,
    WritingTheme(bool),
    SelectRoot(PathBuf),
    RemoveRoot(PathBuf),
    AddRoot,
    KnownFolder(&'static str),
    Space([u8; 16]),
    FileMenu(String, bool),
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
    Import(TabId),
    ExportNote(DocumentId),
    Migrate,
    Up,
}
enum Modal {
    FileMenu(String, bool),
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
    SaveCopy(TabId),
    Print(TabId),
    Close(TabId),
    RestoreBackup(FileId, [u8; 32]),
    Migrate,
}
#[derive(Clone, Debug)]
enum Msg {
    Event(window::Id, Event, iced::event::Status),
    Handle(JobResult<isize>),
    Dpi(f32),
    Wake,
    Region(Rectangle, bool),
    Command(Command),
    EditorMenu(Option<view::EditorMenu>),
    Act(Act),
    Select(TabId),
    Close(TabId),
    Writing(TabId, WritingMsg),
    Pdf(TabId, PdfMessage),
    Loaded(Delivery<JobResult<files::Loaded>>),
    Saved(Delivery<files::Completion>),
    Search(String),
    SearchRows([u8; 16], String, Delivery<JobResult<Vec<SearchRow>>>),
    SearchHit(DocumentId, usize),
    FormText(String),
    Confirm,
    Cancel,
    ChooseEncoding(TextEncoding),
    Tick,
    Minimize,
    Maximize,
    Exit,
    Drag,
    NewMenu,
    SystemMenu,
    CopyFromSystem(TabId, Option<String>),
    PdfCopied(Delivery<(TabId, u64, bool, JobResult<String>)>),
    PrintDone(JobResult<()>),
    CaptureReady,
    Shot(window::Screenshot),
}
struct Shell {
    profile: PathBuf,
    local: Option<Local>,
    dialogs: Box<dyn Dialogs>,
    ui: UiTheme,
    tabs: Vec<Tab>,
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
}
pub fn run() -> Result<()> {
    let config = capture::Launch::read()?;
    let profile = config.profile.clone();
    let args = config.clone();
    iced::application(
        move || Shell::boot(&profile, args.clone()),
        Shell::update,
        Shell::view,
    )
    .title("文澜 WenLan · 本地办公")
    .window(window::Settings {
        size: Size::new(1380., 832.),
        min_size: Some(Size::new(510., 390.)),
        position: window::Position::Centered,
        decorations: false,
        exit_on_close_request: false,
        ..Default::default()
    })
    .default_font(iced::Font::with_name("Microsoft YaHei UI"))
    .theme(|s: &Shell| s.ui.iced())
    .subscription(|_: &Shell| {
        Subscription::batch([
            iced::event::listen_with(|e, status, id| Some(Msg::Event(id, e, status))),
            Subscription::run(wenlan_app::wake_events).map(|_| Msg::Wake),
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
            .map(|e| format!("本地工作区打开失败 · {e:#}"))
            .unwrap_or_default();
        let mut s = Self {
            profile: profile.into(),
            local: db.ok(),
            dialogs: Box::new(NativeDialogs),
            ui: {
                let mut ui = UiTheme::default();
                ui.software = config.software;
                ui
            },
            tabs: vec![Tab {
                id: 0,
                title: "首页".into(),
                body: Body::Home,
                origin: Origin::Home,
                working: false,
                publish_after: false,
                space: None,
                checkpoint: 0,
                close_after: false,
            }],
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
        if let Some(path) = c.open {
            return self.open_file(path, None);
        }
        Ok(Task::none())
    }
    fn db(&self) -> Result<&Local> {
        self.local.as_ref().context("本地工作区不可用")
    }
    fn db_mut(&mut self) -> Result<&mut Local> {
        self.local.as_mut().context("本地工作区不可用")
    }
    fn refresh(&mut self) -> Result<()> {
        let db = self.db()?;
        let roots = db.roots()?;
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
        &self.tabs[self.index(self.active).expect("active tab exists")]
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
                self.notice = format!("{e:#}");
                self.closing = false;
                Task::none()
            }
        }
    }
    fn update(&mut self, msg: Msg) -> Task<Msg> {
        let r = self.dispatch(msg);
        self.finish(r)
    }
    fn dispatch(&mut self, msg: Msg) -> Result<Task<Msg>> {
        let task = self.handle(msg)?;
        if self.modal.is_none()
            && let Some(report) = self.save_errors.pop_front()
        {
            return Ok(Task::batch([task, self.show_modal(report)?]));
        }
        Ok(task)
    }
    fn handle(&mut self, msg: Msg) -> Result<Task<Msg>> {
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
                    platform::attach(hwnd).map_err(anyhow::Error::msg)?;
                    self.attached = true;
                    self.focus(self.text_focus)?;
                }
                #[cfg(not(windows))]
                let _ = result;
                Ok(Task::none())
            }
            Msg::EditorMenu(menu) => {
                self.editor_menu = menu.filter(|menu| self.editor_menu != Some(*menu));
                self.focus(self.editor_menu.is_none() && self.writer_present())?;
                Ok(Task::none())
            }
            Msg::Act(a) => self.action(a),
            Msg::Command(c) => self.command(c),
            Msg::Select(id) => self.select(id),
            Msg::Close(id) => self.request_close(id),
            Msg::Writing(id, m) => self.write_msg(id, m),
            Msg::Pdf(id, m) => self.pdf_msg(id, m),
            Msg::Loaded(data) => {
                if let Some(r) = data.take() {
                    self.loaded(r.map_err(anyhow::Error::msg)?)
                } else {
                    Ok(Task::none())
                }
            }
            Msg::Saved(data) => {
                if let Some(c) = data.take() {
                    self.saved(c)
                } else {
                    Ok(Task::none())
                }
            }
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
            Msg::FormText(s) => {
                if let Some(Modal::Form { value, .. }) = &mut self.modal {
                    *value = s
                }
                Ok(Task::none())
            }
            Msg::Confirm => self.accept_modal(),
            Msg::Cancel => {
                self.closing = false;
                self.modal = None;
                self.menu = false;
                self.focus(self.writer_present())?;
                Ok(Task::none())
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
            Msg::NewMenu => {
                self.menu = !self.menu;
                self.focus(false)?;
                Ok(Task::none())
            }
            Msg::CopyFromSystem(id, text) => {
                if let Some(v) = text {
                    self.write_msg(id, WritingMsg::Paste(v))
                } else {
                    Ok(Task::none())
                }
            }
            Msg::PdfCopied(d) => {
                self.external_busy = self.external_busy.saturating_sub(1);
                if let Some((id, rev, close, s)) = d.take() {
                    self.notice = s.map_err(anyhow::Error::msg)?;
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
            Msg::Shot(s) => self.capture_frame(s),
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
