use super::*;
mod office;
use commands::Scope;
use iced::keyboard::{Key, Modifiers, key::Named};
use std::collections::VecDeque;
use wenlan_app::office::ContextTarget;
use wenlan_app::pdf_view::Zoom;
use wenlan_app::ui::floating_scroll;
use wenlan_doc::{markdown::InsertBlock as Block, text::LineCommand};

#[derive(Clone, Debug)]
pub(super) enum Target {
    Tab(TabId),
    File(PathBuf, bool),
    Editor(TabId),
    Office(TabId, ContextTarget),
    PdfThumb(TabId),
    Workspace,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Group {
    CopyAs,
    Paragraph,
    Insert,
    Mode,
    Lines,
    Pages,
    Zoom,
    Table,
    Review,
    Sort,
    GridStructure,
}
#[derive(Clone, Debug)]
pub(super) enum Event {
    Open(Target),
    FilePress(PathBuf, bool),
    Branch(Option<Group>),
    Hover(usize, Option<Group>),
    Run(Box<Msg>),
    CloseTabs(TabId, bool),
    CopyPath(PathBuf),
    Reveal(PathBuf),
    FileOp(PathBuf, bool, Command),
    Move(PathBuf),
    Discard(TabId),
    DiskVersion(TabId),
    ToastUndo,
    ToastElapsed,
    PastePlain(TabId, Option<String>),
}
#[derive(Clone)]
pub(super) struct Menu {
    target: Target,
    anchor: Point,
    pub(super) branch: Option<Group>,
    cursor: usize,
    in_branch: bool,
    parent_cursor: usize,
}
#[derive(Default)]
pub(super) struct Interactions {
    pub menu: Option<Menu>,
    pub selection_anchor: Option<(TabId, Point)>,
    pub sheet_clipboard: Option<(String, String)>,
    pub selected: Option<(PathBuf, bool)>,
    pub close_queue: VecDeque<TabId>,
    pub discard_after: Option<TabId>,
    pub reload_encoding: Option<TabId>,
    pub toast: Option<Toast>,
    toast_until: Option<std::time::Instant>,
    pub modal_index: Option<usize>,
}
pub(super) enum Toast {
    Recycle(String),
    Lines(TabId, u64),
}

#[derive(Clone)]
pub(super) struct Item {
    pub label: &'static str,
    pub key: &'static str,
    pub icon: char,
    pub msg: Msg,
}
impl Item {
    fn new(label: &'static str, key: &'static str, icon: char, msg: Msg) -> Self {
        Self {
            label,
            key,
            icon,
            msg,
        }
    }
    fn sub(label: &'static str, icon: char, group: Group) -> Self {
        Self::new(label, "›", icon, Msg::Context(Event::Branch(Some(group))))
    }
}
impl Shell {
    pub(super) fn show_toast(&mut self, toast: Toast) -> Task<Msg> {
        use std::time::{Duration, Instant};
        self.interactions.toast = Some(toast);
        let until = Instant::now() + Duration::from_secs(5);
        if self.interactions.toast_until.replace(until).is_some() {
            return Task::none();
        }
        toast_timer(until)
    }
    pub(super) fn scope(&self) -> Scope {
        match &self.tab().body {
            Body::Home if matches!(self.nav, Nav::Folder | Nav::Recent | Nav::Home) => Scope::Files,
            Body::Writing(w) if w.is_markdown() => Scope::Markdown,
            Body::Writing(_) => Scope::Text,
            Body::Pdf(_) => Scope::Pdf,
            Body::Office(p) if p.editable() => match p.format() {
                FileFormat::Docx => Scope::Word,
                FileFormat::Pptx => Scope::Slides,
                FileFormat::Xlsx | FileFormat::Xlsm => Scope::Sheet,
                _ => Scope::Preview,
            },
            _ => Scope::Preview,
        }
    }
    pub(super) fn context_event(&mut self, event: Event) -> Result<Task<Msg>> {
        match event {
            Event::Open(target) => {
                if self.modal.is_some() {
                    return Ok(Task::none());
                }
                if let Target::File(path, directory) = &target {
                    self.interactions.selected = Some((path.clone(), *directory));
                }
                if matches!(target,Target::Editor(id) if id==self.active)
                    && let Some(point) = self.mouse.filter(|p| self.region.contains(*p))
                {
                    let bounds = self.region;
                    if let Some(w) = self.writer() {
                        let selection = w.input_window()?;
                        if selection.anchor == selection.head {
                            w.hit(point.x - bounds.x, point.y - bounds.y, false)?;
                            self.reframe()?;
                        }
                    }
                }
                self.focus(false)?;
                self.editor_menu = None;
                self.menu = false;
                let anchor = self.mouse.unwrap_or(Point::new(60., 55.));
                self.interactions.menu = Some(Menu {
                    target,
                    anchor,
                    branch: None,
                    cursor: 0,
                    in_branch: false,
                    parent_cursor: 0,
                });
                Ok(Task::none())
            }
            Event::FilePress(path, dir) => {
                if self.nav == Nav::Folder {
                    self.interactions.selected = Some((path, dir));
                    Ok(Task::none())
                } else {
                    self.open_file(path, None)
                }
            }
            Event::Hover(index, group) => {
                if let Some(m) = &mut self.interactions.menu {
                    m.branch = group;
                    m.cursor = index;
                    m.parent_cursor = index;
                    m.in_branch = false;
                }
                Ok(Task::none())
            }
            Event::Branch(group) => {
                if let Some(m) = &mut self.interactions.menu {
                    m.branch = group;
                    m.in_branch = group.is_some();
                    m.cursor = if m.in_branch { 0 } else { m.parent_cursor };
                }
                Ok(Task::none())
            }
            Event::Run(msg) => {
                self.interactions.selection_anchor = None;
                self.interactions.menu = None;
                self.focus(self.writer_present())?;
                self.dispatch(*msg)
            }
            Event::CloseTabs(id, right) => {
                let i = self.index(id).context("标签已关闭")?;
                self.interactions.close_queue = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(index, t)| t.id != 0 && t.id != id && (!right || *index > i))
                    .map(|(_, t)| t.id)
                    .collect();
                self.next_close()
            }
            Event::CopyPath(path) => Ok(clipboard::write(path.to_string_lossy().into_owned())),
            Event::Reveal(path) => {
                #[cfg(windows)]
                std::process::Command::new("explorer.exe")
                    .arg(format!("/select,{}", path.display()))
                    .spawn()?;
                Ok(Task::none())
            }
            Event::Move(path) => self.move_selected_file(path),
            Event::FileOp(path, dir, c) => self.file_command(path, dir, c),
            Event::Discard(id) => self.discard_tab(id),
            Event::DiskVersion(id) => self.reload_disk(id, None),
            Event::PastePlain(id, text) => match text {
                Some(s) => self.write_msg(id, WritingMsg::PastePlain(s)),
                None => Ok(Task::none()),
            },
            Event::ToastElapsed => {
                let Some(until) = self.interactions.toast_until else {
                    return Ok(Task::none());
                };
                if self.interactions.toast.is_some() && until > std::time::Instant::now() {
                    return Ok(toast_timer(until));
                }
                self.interactions.toast = None;
                self.interactions.toast_until = None;
                Ok(Task::none())
            }
            Event::ToastUndo => match self.interactions.toast.take() {
                Some(Toast::Recycle(key)) => self.action(Act::Restore(key)),
                Some(Toast::Lines(id, rev))
                    if self
                        .index(id)
                        .is_some_and(|i| self.tabs[i].revision() == rev) =>
                {
                    self.write_msg(id, WritingMsg::Undo)
                }
                _ => Ok(Task::none()),
            },
        }
    }
    pub(super) fn next_close(&mut self) -> Result<Task<Msg>> {
        while let Some(id) = self.interactions.close_queue.pop_front() {
            if self.index(id).is_some() {
                return self.request_close(id);
            }
        }
        Ok(Task::none())
    }
    fn file_command(&mut self, path: PathBuf, dir: bool, c: Command) -> Result<Task<Msg>> {
        if c == Command::OpenRow && !dir {
            return self.open_file(path, None);
        }
        self.with_file_root(path, move |s, rel| match c {
            Command::OpenRow => s.action(Act::Folder(rel)),
            Command::Rename => s.action(Act::Form(Form::RenameFile(rel))),
            Command::Recycle => s.action(Act::Recycle(rel)),
            _ => Ok(Task::none()),
        })
    }
    pub(super) fn move_selected_file(&mut self, path: PathBuf) -> Result<Task<Msg>> {
        self.with_file_root(path, |shell, rel| {
            shell.guard_closed_path(&rel)?;
            shell.pick_path(
                wenlan_app::local::DialogKind::Directory,
                move |s, destination| {
                    let root = s.root.as_deref().context("请选择所在文件夹")?;
                    let target = destination
                        .strip_prefix(root)
                        .context("请选择当前目录中的目标文件夹")?;
                    s.db()?
                        .move_file(&rel, &target.to_string_lossy().replace('\\', "/"))?;
                    s.refresh()?;
                    Ok(Task::none())
                },
            )
        })
    }
    fn with_file_root(
        &mut self,
        path: PathBuf,
        action: impl FnOnce(&mut Shell, String) -> Result<Task<Msg>> + 'static,
    ) -> Result<Task<Msg>> {
        if !self
            .root
            .as_ref()
            .is_some_and(|root| path.starts_with(root))
        {
            let root = match self
                .roots
                .iter()
                .filter(|r| path.starts_with(r))
                .max_by_key(|r| r.components().count())
            {
                Some(root) => root.clone(),
                None => {
                    return self.pick_path(
                        wenlan_app::local::DialogKind::Directory,
                        move |s, root| {
                            anyhow::ensure!(path.starts_with(&root), "请选择该文件所在的文件夹");
                            s.db()?.browse_root(&root)?;
                            s.center_state.place = Some(center::FolderPlace::Picked);
                            s.relative.clear();
                            s.refresh()?;
                            let rel = path
                                .strip_prefix(&root)?
                                .to_string_lossy()
                                .replace('\\', "/");
                            action(s, rel)
                        },
                    );
                }
            };
            self.db()?.browse_root(&root)?;
            self.center_state.place = Some(center::FolderPlace::Picked);
            self.relative.clear();
            self.refresh()?;
        }
        let rel = path
            .strip_prefix(self.root.as_ref().context("找不到所在文件夹")?)?
            .to_string_lossy()
            .replace('\\', "/");
        action(self, rel)
    }
    pub(super) fn context_key(&mut self, key: &Key, mods: Modifiers) -> Result<Task<Msg>> {
        let Some(menu) = self.interactions.menu.clone() else {
            return Ok(Task::none());
        };
        let items = self.context_items(
            &menu.target,
            if menu.in_branch { menu.branch } else { None },
        );
        let len = items.len().max(1);
        let Some(m) = self.interactions.menu.as_mut() else {
            return Ok(Task::none());
        };
        match key.as_ref() {
            Key::Named(Named::Escape) if m.branch.is_none() => return self.dispatch(Msg::Cancel),
            Key::Named(Named::ArrowLeft | Named::Escape) => {
                m.branch = None;
                m.in_branch = false;
                m.cursor = m.parent_cursor;
                return Ok(Task::none());
            }
            Key::Named(Named::ArrowUp) => m.cursor = (m.cursor + len - 1) % len,
            Key::Named(Named::ArrowDown) => m.cursor = (m.cursor + 1) % len,
            Key::Named(Named::Tab) => {
                m.cursor = (m.cursor + if mods.shift() { len - 1 } else { 1 }) % len
            }
            Key::Named(Named::Home) => m.cursor = 0,
            Key::Named(Named::End) => m.cursor = len - 1,
            Key::Named(Named::ArrowRight | Named::Enter | Named::Space) => {
                if let Some(item) = items.get(menu.cursor) {
                    if let Msg::Context(Event::Branch(Some(b))) = item.msg {
                        m.branch = Some(b);
                        m.parent_cursor = m.cursor;
                        m.in_branch = true;
                        m.cursor = 0;
                    } else if key != &Key::Named(Named::ArrowRight) {
                        return self.context_event(Event::Run(Box::new(item.msg.clone())));
                    }
                }
            }
            _ => {}
        }
        if !m.in_branch {
            m.parent_cursor = m.cursor;
            m.branch = None;
        }
        let scroll_id = if m.in_branch {
            "context-children"
        } else {
            "context-root"
        };
        Ok(iced::widget::operation::snap_to(
            scroll_id,
            iced::widget::scrollable::RelativeOffset {
                x: 0.,
                y: m.cursor as f32 / len.saturating_sub(1).max(1) as f32,
            },
        ))
    }
    pub(super) fn context_items(&self, target: &Target, group: Option<Group>) -> Vec<Item> {
        let id = match target {
            Target::Editor(id) | Target::Tab(id) | Target::Office(id, _) | Target::PdfThumb(id) => {
                *id
            }
            _ => self.active,
        };
        let cmd = |l, k, i, c| Item::new(l, k, i, Msg::Command(c));
        let w = |l, k, i, m| Item::new(l, k, i, Msg::Writing(id, m));
        let p = |l, k, i, m| Item::new(l, k, i, Msg::Pdf(id, m));
        let ctx = |l, k, i, m| Item::new(l, k, i, Msg::Context(m));
        use Item as I;
        use PdfMessage as P;
        use WritingMsg as W;
        if matches!(target, Target::Office(..))
            || matches!(target, Target::Editor(_))
                && matches!(self.scope(), Scope::Word | Scope::Sheet | Scope::Slides)
        {
            return self.office_context_items(target, group, id);
        }
        if let Some(group) = group {
            return match group {
                Group::Review | Group::Table | Group::Sort | Group::GridStructure => vec![],
                Group::CopyAs => vec![
                    w("纯文本", "", glyph::TEXT, W::CopyPlain),
                    w("Markdown", "", glyph::DOCUMENT, W::Copy),
                    w("HTML", "", glyph::CODE, W::CopyHtml),
                ],
                Group::Paragraph => vec![
                    w(
                        "一级标题",
                        "Ctrl+1",
                        glyph::PARAGRAPH,
                        W::InsertBlock(Block::Heading(1)),
                    ),
                    w(
                        "二级标题",
                        "Ctrl+2",
                        glyph::PARAGRAPH,
                        W::InsertBlock(Block::Heading(2)),
                    ),
                    w(
                        "三级标题",
                        "Ctrl+3",
                        glyph::PARAGRAPH,
                        W::InsertBlock(Block::Heading(3)),
                    ),
                    w(
                        "普通段落",
                        "Ctrl+0",
                        glyph::PARAGRAPH,
                        W::InsertBlock(Block::Paragraph),
                    ),
                    w("引用", "", glyph::QUOTE, W::InsertBlock(Block::Quote)),
                    w("任务清单", "", glyph::CHECK, W::InsertBlock(Block::Task)),
                ],
                Group::Insert => vec![
                    w(
                        "代码块",
                        "Ctrl+Shift+K",
                        glyph::CODE,
                        W::InsertBlock(Block::Code),
                    ),
                    w("表格", "Ctrl+T", glyph::TABLE, W::InsertBlock(Block::Table)),
                    w(
                        "公式",
                        "Ctrl+Shift+M",
                        glyph::INSERT,
                        W::InsertBlock(Block::Math),
                    ),
                    w(
                        "Mermaid",
                        "",
                        glyph::DIAGRAM,
                        W::InsertBlock(Block::Diagram),
                    ),
                    I::new("图片", "", glyph::IMAGE, Msg::Act(Act::InsertPicture)),
                    w("脚注", "", glyph::FOOTNOTE, W::Footnote),
                ],
                Group::Mode => {
                    use writing::ManuscriptTheme as M;
                    vec![
                        w("源码", "Ctrl+/", glyph::CODE, W::ToggleMode),
                        w("专注", "F8", glyph::FOCUS, W::Focus),
                        w("打字机", "F9", glyph::TYPE, W::Typewriter),
                        w(M::Clear.label(), "", glyph::STYLE, W::SetTheme(M::Clear)),
                        w(M::Paper.label(), "", glyph::PASTE, W::SetTheme(M::Paper)),
                        w(
                            M::Academic.label(),
                            "",
                            glyph::PARAGRAPH,
                            W::SetTheme(M::Academic),
                        ),
                        w(M::Night.label(), "", glyph::STYLE, W::SetTheme(M::Night)),
                    ]
                }
                Group::Lines => [
                    ("去尾空白", LineCommand::TrimEnd),
                    ("升序排列", LineCommand::Sort),
                    ("去除重复行", LineCommand::Unique),
                    ("转为大写", LineCommand::Upper),
                    ("转为小写", LineCommand::Lower),
                ]
                .into_iter()
                .map(|(l, c)| w(l, "", glyph::PARAGRAPH, W::Line(c)))
                .collect(),
                Group::Pages => vec![
                    p("顺时针旋转", "Ctrl+Shift+R", glyph::ROTATE, P::Rotate(90)),
                    p("逆时针旋转", "", glyph::ROTATE, P::Rotate(-90)),
                    p("提取页面", "", glyph::MOVE, P::Extract),
                    p("插入空白页", "", glyph::INSERT, P::InsertBlank),
                    p("删除页面", "", glyph::DELETE, P::Delete),
                ],
                Group::Zoom => vec![
                    p("适合页宽", "", glyph::FIT, P::Zoom(Zoom::FitWidth)),
                    p("整页", "", glyph::NOTE, P::Zoom(Zoom::FitPage)),
                    p(
                        "实际大小",
                        "100%",
                        glyph::FOCUS,
                        P::Zoom(Zoom::Percent(100)),
                    ),
                ],
            };
        }
        match target {
            Target::Office(..) => vec![],
            Target::Workspace => vec![
                I::new("新建文档", "Ctrl+N", glyph::INSERT, Msg::NewMenu),
                cmd("打开文件", "Ctrl+O", glyph::OPEN, Command::Open),
                cmd("搜索文件", "Ctrl+K", glyph::FIND, Command::Search),
                cmd("刷新", "F5", glyph::HISTORY, Command::Refresh),
                I::new("设置", "", glyph::STYLE, Msg::Act(Act::Nav(Nav::Settings))),
                cmd("快捷键速查", "F1", glyph::NOTE, Command::Shortcuts),
            ],
            Target::PdfThumb(_) => vec![
                p("前移一页", "", glyph::MOVE, P::Move(-1)),
                p("后移一页", "", glyph::MOVE, P::Move(1)),
                p("顺时针旋转", "Ctrl+Shift+R", glyph::ROTATE, P::Rotate(90)),
                I::sub("页面操作", glyph::DOCUMENT, Group::Pages),
            ],
            Target::Tab(id) => {
                let mut items = vec![];
                if *id != 0 {
                    items.push(I::new(
                        "关闭当前标签",
                        "Ctrl+W",
                        glyph::DELETE,
                        Msg::Close(*id),
                    ));
                }
                items.extend([
                    ctx(
                        "关闭其他标签",
                        "",
                        glyph::CLOSE,
                        Event::CloseTabs(*id, false),
                    ),
                    ctx("关闭右侧标签", "", glyph::MOVE, Event::CloseTabs(*id, true)),
                ]);
                if let Some(Origin::Disk(b)) = self.index(*id).map(|i| &self.tabs[i].origin) {
                    items.extend([
                        ctx(
                            "复制完整路径",
                            "",
                            glyph::COPY,
                            Event::CopyPath(b.file.path.clone()),
                        ),
                        ctx(
                            "在资源管理器中显示",
                            "",
                            glyph::OPEN,
                            Event::Reveal(b.file.path.clone()),
                        ),
                    ]);
                }
                items
            }
            Target::File(path, dir) => {
                let f = |l, k, i, c| ctx(l, k, i, Event::FileOp(path.clone(), *dir, c));
                let supported = *dir
                    || wenlan_app::office::legacy::import_extension(path)
                    || path
                        .extension()
                        .and_then(|e| e.to_str())
                        .and_then(FileFormat::from_extension)
                        .is_some();
                let mut items = vec![f(
                    if supported {
                        "打开"
                    } else {
                        "暂不支持预览此格式"
                    },
                    "Enter",
                    glyph::OPEN,
                    Command::OpenRow,
                )];
                if !dir {
                    items.push(I::new(
                        if self.center_state.pins.contains(path) {
                            "取消置顶"
                        } else {
                            "置顶"
                        },
                        "",
                        glyph::PIN,
                        Msg::Center(crate::shell::center::Action::Pin(path.clone())),
                    ));
                }
                items.extend([
                    f("重命名", "F2", glyph::EDIT, Command::Rename),
                    ctx("移动到文件夹", "", glyph::MOVE, Event::Move(path.clone())),
                    ctx("复制路径", "", glyph::COPY, Event::CopyPath(path.clone())),
                ]);
                if !dir {
                    items.push(I::new(
                        "历史备份",
                        "",
                        glyph::HISTORY,
                        Msg::Center(crate::shell::center::Action::History(path.clone())),
                    ));
                }
                items.extend([
                    ctx(
                        "在资源管理器中显示",
                        "",
                        glyph::OPEN,
                        Event::Reveal(path.clone()),
                    ),
                    f("移入回收站", "Del", glyph::DELETE, Command::Recycle),
                ]);
                items
            }
            Target::Editor(_) => match self.scope() {
                Scope::Markdown => vec![
                    cmd("剪切", "Ctrl+X", glyph::CUT, Command::Cut),
                    cmd("复制", "Ctrl+C", glyph::COPY, Command::Copy),
                    I::sub("复制为", glyph::COPY, Group::CopyAs),
                    I::sub("段落与标题", glyph::PARAGRAPH, Group::Paragraph),
                    I::sub("插入块", glyph::INSERT, Group::Insert),
                    I::sub("写作模式与主题", glyph::FOCUS, Group::Mode),
                ],
                Scope::Text => vec![
                    cmd("剪切", "Ctrl+X", glyph::CUT, Command::Cut),
                    cmd("复制", "Ctrl+C", glyph::COPY, Command::Copy),
                    cmd("粘贴", "Ctrl+V", glyph::PASTE, Command::Paste),
                    cmd("查找和替换", "Ctrl+H", glyph::FIND, Command::Find),
                    cmd("跳到行", "Ctrl+G", glyph::MOVE, Command::Goto),
                    w("切换书签", "Ctrl+F2", glyph::BOOKMARK, W::Bookmark),
                    I::sub("行处理工具", glyph::PARAGRAPH, Group::Lines),
                ],
                Scope::Pdf => vec![
                    p("复制选中文字", "Ctrl+C", glyph::COPY, P::CopySelection),
                    cmd("高亮", "Alt+H", glyph::HIGHLIGHT, Command::Highlight),
                    p("下划线", "U", glyph::EDIT, P::Underline),
                    p("删除线", "S", glyph::PARAGRAPH, P::Strikeout),
                    p("添加便签", "Alt+N", glyph::NOTE, P::NoteMode),
                    I::sub("页面操作", glyph::PASTE, Group::Pages),
                    I::sub("视图缩放", glyph::ZOOM, Group::Zoom),
                    p("另存副本", "Ctrl+S", glyph::SAVE, P::SaveCopy),
                ],
                _ => {
                    if let Origin::Disk(b) = &self.tab().origin {
                        vec![
                            cmd("另存副本", "Ctrl+Shift+S", glyph::SAVE, Command::SaveAs),
                            ctx(
                                "复制完整路径",
                                "",
                                glyph::COPY,
                                Event::CopyPath(b.file.path.clone()),
                            ),
                            ctx(
                                "在资源管理器中显示",
                                "",
                                glyph::OPEN,
                                Event::Reveal(b.file.path.clone()),
                            ),
                        ]
                    } else {
                        vec![]
                    }
                }
            },
        }
    }
}
fn toast_timer(until: std::time::Instant) -> Task<Msg> {
    let (send, receive) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(until.saturating_duration_since(std::time::Instant::now()));
        let _ = send.send(());
    });
    Task::perform(
        async {
            let _ = receive.await;
        },
        |_| Msg::Context(Event::ToastElapsed),
    )
}
impl Shell {
    pub(super) fn extra_command(&mut self, c: Command) -> Result<Option<Task<Msg>>> {
        use Command::*;
        let id = self.active;
        Ok(Some(match c {
            Shortcuts => self.show_modal(Modal::Shortcuts(String::new()))?,
            NextTab(forward) => {
                let n = self.tabs.len();
                if n == 0 {
                    return Ok(Some(Task::none()));
                }
                let i = self.index(id).unwrap_or(0);
                self.select(self.tabs[(i + if forward { 1 } else { n - 1 }) % n].id)?
            }
            Sidebar => match self.scope() {
                Scope::Files if matches!(self.nav, Nav::Folder | Nav::Recent) => {
                    self.dispatch(Msg::Desktop(desktop::Interaction::ToggleFiles))?
                }
                Scope::Markdown => self.action(Act::Outline)?,
                Scope::Pdf => self.pdf_msg(id, PdfMessage::ToggleSidebar)?,
                _ => Task::none(),
            },
            OpenRow | Rename | Recycle => {
                let files = if self.nav == Nav::Folder {
                    &self.entries
                } else {
                    &self.recent
                };
                let visible = self.center_state.visible(files, self.nav == Nav::Folder);
                if let Some((path, dir)) = self.interactions.selected.clone()
                    && visible.iter().any(|row| row.path == path)
                {
                    self.file_command(path, dir, c)?
                } else {
                    Task::none()
                }
            }
            Up => self.action(Act::Up)?,
            NewFolder => {
                if self.nav != Nav::Folder || self.root.is_none() {
                    return self
                        .pick_path(wenlan_app::local::DialogKind::Directory, |s, path| {
                            s.db()?.select_root(&path)?;
                            s.relative.clear();
                            s.nav = Nav::Folder;
                            s.refresh()?;
                            s.action(Act::Form(Form::NewFolder))
                        })
                        .map(Some);
                }
                self.action(Act::Form(Form::NewFolder))?
            }
            Refresh => {
                self.refresh()?;
                Task::none()
            }
            SelectRow(forward) => {
                let files = if self.nav == Nav::Folder {
                    &self.entries
                } else {
                    &self.recent
                };
                let files = self.center_state.visible(files, self.nav == Nav::Folder);
                if !files.is_empty() {
                    let n = files.len();
                    let pos = self
                        .interactions
                        .selected
                        .as_ref()
                        .and_then(|(path, _)| files.iter().position(|f| &f.path == path));
                    let pos = pos
                        .map(|i| (i + if forward { 1 } else { n - 1 }) % n)
                        .unwrap_or(if forward { 0 } else { n - 1 });
                    self.interactions.selected =
                        Some((files[pos].path.clone(), files[pos].directory));
                }
                Task::none()
            }
            PastePlain => clipboard::read().map(move |v| Msg::Context(Event::PastePlain(id, v))),
            Bold => self.write_msg(id, WritingMsg::Mark("**"))?,
            Italic => self.write_msg(id, WritingMsg::Mark("*"))?,
            Underline => self.write_msg(id, WritingMsg::Mark("<u>"))?,
            Heading(0) => self.write_msg(id, WritingMsg::InsertBlock(Block::Paragraph))?,
            Heading(n) => self.write_msg(id, WritingMsg::InsertBlock(Block::Heading(n)))?,
            Code => self.write_msg(id, WritingMsg::InsertBlock(Block::Code))?,
            Table => self.write_msg(id, WritingMsg::InsertBlock(Block::Table))?,
            Formula => self.write_msg(id, WritingMsg::InsertBlock(Block::Math))?,
            ClearFormat => self.write_msg(id, WritingMsg::ClearFormat)?,
            Bookmark => self.write_msg(id, WritingMsg::Bookmark)?,
            NextBookmark => self.write_msg(id, WritingMsg::NextBookmark(true))?,
            PdfUnderline => self.pdf_msg(id, PdfMessage::Underline)?,
            PdfStrike => self.pdf_msg(id, PdfMessage::Strikeout)?,
            Highlight => self.pdf_msg(
                id,
                PdfMessage::AddHighlight(self.ui.model.color(T::HighlightYellow)),
            )?,
            Note => self.pdf_msg(id, PdfMessage::NoteMode)?,
            Rotate => self.pdf_msg(id, PdfMessage::Rotate(90))?,
            Goto if self.scope() == Scope::Pdf => iced::widget::operation::focus("wenlan-pdf-page"),
            _ => return Ok(None),
        }))
    }
    fn quick_bar(&self, target: &Target, compact: bool) -> Option<iced::Element<'_, Msg>> {
        use iced::widget::{Row, button, container, row};
        let id = match *target {
            Target::Editor(id) | Target::Office(id, ContextTarget::Word(_)) => id,
            _ => return None,
        };
        let run = |msg| Msg::Context(Event::Run(Box::new(msg)));
        let action = |label, tip, chord, msg: Msg| {
            self.smart_tip(
                self.ui
                    .action(label, run(msg), wenlan_app::ui::Button::Plain)
                    .padding([3, 4]),
                tip,
                chord,
            )
        };
        let mut bar = Row::new().spacing(1).align_y(iced::Alignment::Center);
        match self.scope() {
            Scope::Markdown => {
                if !compact {
                    bar = bar.push(
                        self.smart_tip(
                            self.ui
                                .action(
                                    "段落 ▾",
                                    Msg::Context(Event::Branch(Some(Group::Paragraph))),
                                    wenlan_app::ui::Button::Plain,
                                )
                                .padding([3, 4]),
                            "段落样式",
                            "",
                        ),
                    );
                }
                for (name, tip, chord, mark) in [
                    ("B", "加粗", "Ctrl+B", "**"),
                    ("I", "斜体", "Ctrl+I", "*"),
                    ("U", "下划线", "Ctrl+U", "<u>"),
                    ("S", "删除线", "", "~~"),
                    ("</>", "行内代码", "", "`"),
                ] {
                    if compact && matches!(mark, "~~" | "`") {
                        continue;
                    }
                    bar = bar.push(action(
                        name,
                        tip,
                        chord,
                        Msg::Writing(id, WritingMsg::Mark(mark)),
                    ));
                }
                for (label, icon, msg) in [
                    ("高亮", '\u{e7e6}', WritingMsg::Mark("==")),
                    ("链接", '\u{e71b}', WritingMsg::Link),
                    ("引用", '\u{e9b0}', WritingMsg::InsertBlock(Block::Quote)),
                ] {
                    if compact && label != "高亮" {
                        continue;
                    }
                    let glyph = self
                        .ui
                        .label(icon.to_string(), 13., T::Text)
                        .font(iced::Font::with_name("Segoe MDL2 Assets"));
                    bar = bar.push(
                        self.smart_tip(
                            button(glyph)
                                .padding([3, 4])
                                .style(button::text)
                                .on_press(run(Msg::Writing(id, msg))),
                            label,
                            "",
                        ),
                    );
                }
            }
            Scope::Word => {
                use wenlan_app::office::{Message as O, OfficeColor, WordCmd as C, WordEvent as E};
                for (label, tip, chord, cmd) in [
                    ("B", "加粗", "Ctrl+B", C::Bold),
                    ("I", "斜体", "Ctrl+I", C::Italic),
                    ("U", "下划线", "Ctrl+U", C::Underline),
                    ("高亮", "文本高亮", "", C::Highlight(OfficeColor::Yellow)),
                    ("批注", "添加批注", "", C::Comment(None)),
                ] {
                    bar = bar.push(action(
                        label,
                        tip,
                        chord,
                        Msg::Office(id, O::Word(E::Cmd(cmd))),
                    ));
                }
                bar = bar.push(action(
                    "复制",
                    "复制",
                    "Ctrl+C",
                    Msg::Command(Command::Copy),
                ));
            }
            Scope::Pdf => {
                for (role, label) in [
                    (T::HighlightYellow, "黄色高亮"),
                    (T::HighlightGreen, "绿色高亮"),
                    (T::HighlightBlue, "蓝色高亮"),
                    (T::HighlightPink, "粉色高亮"),
                ] {
                    if compact && role != T::HighlightYellow {
                        continue;
                    }
                    let mark = self.ui.model.color(role);
                    bar = bar.push(
                        self.smart_tip(
                            button(self.ui.label("●", 20., role))
                                .padding([0, 3])
                                .style(button::text)
                                .on_press(run(Msg::Pdf(id, PdfMessage::AddHighlight(mark)))),
                            label,
                            "",
                        ),
                    );
                }
                bar = bar
                    .push(action(
                        "U",
                        "下划线",
                        "U",
                        Msg::Pdf(id, PdfMessage::Underline),
                    ))
                    .push(action(
                        "S",
                        "删除线",
                        "S",
                        Msg::Pdf(id, PdfMessage::Strikeout),
                    ))
                    .push(action(
                        "便签",
                        "添加便签",
                        "Alt+N",
                        Msg::Pdf(id, PdfMessage::NoteMode),
                    ));
            }
            _ => return None,
        }
        if compact && self.scope() == Scope::Markdown {
            bar = bar.push(action(
                "脚注",
                "插入脚注",
                "",
                Msg::Writing(id, WritingMsg::Footnote),
            ));
        }
        if matches!(self.scope(), Scope::Pdf | Scope::Markdown) {
            bar = bar.push(action(
                "复制",
                "复制",
                "Ctrl+C",
                Msg::Command(Command::Copy),
            ));
        }
        let style = self.ui.panel(T::Popover, Some(T::Border), 8., true);
        Some(container(row![bar].padding(3)).style(move |_| style).into())
    }
    pub(super) fn selection_bar(&self) -> Option<Element<'_, Msg>> {
        let (id, anchor) = self.interactions.selection_anchor?;
        if id != self.active
            || self.modal.is_some()
            || self.editor_menu.is_some()
            || self.menu
            || self.dragging
            || !self.window_focus
        {
            return None;
        }
        let selected = match &self.tab().body {
            Body::Writing(w) => w.is_markdown() && w.has_selection() && !w.panel_open(),
            Body::Office(p) => p.has_word_selection(),
            Body::Pdf(p) => p.has_selection(),
            _ => false,
        };
        if !selected {
            return None;
        }
        let width = 220.;
        let x = anchor.x.clamp(4., (self.width - width - 4.).max(4.));
        let y = if anchor.y >= 52. {
            anchor.y - 46.
        } else {
            anchor.y + 14.
        };
        let y = y.clamp(3., (self.height - 40.).max(3.));
        Some(
            iced::widget::pin(iced::widget::opaque(
                self.quick_bar(&Target::Editor(id), true)?,
            ))
            .position(Point::new(x, y))
            .into(),
        )
    }
    pub(super) fn context_layer<'a>(&'a self, menu: &Menu) -> iced::Element<'a, Msg> {
        use iced::{
            Fill,
            widget::{self, Column, Space, button, container, mouse_area, pin, row},
        };
        let width = (self.width - 8.).clamp(1., 230.);
        let root = self.context_items(&menu.target, None);
        let branch_row = menu
            .branch
            .and_then(|group| {
                root.iter().position(
                    |row| matches!(row.msg,Msg::Context(Event::Branch(Some(g))) if g==group),
                )
            })
            .unwrap_or(0);
        let children = menu
            .branch
            .map(|b| self.context_items(&menu.target, Some(b)));
        let quick = self.quick_bar(&menu.target, false);
        let has_quick = quick.is_some();
        let markdown = matches!(menu.target, Target::Editor(_)) && self.scope() == Scope::Markdown;
        let height = (root.len() as f32 * 31.
            + 12.
            + if quick.is_some() { 44. } else { 0. }
            + if markdown { 34. } else { 0. })
        .min(self.height - 12.);
        let child_height = children
            .as_ref()
            .map_or(0., |v| (v.len() as f32 * 31. + 12.).min(self.height - 12.));
        let x = menu.anchor.x.clamp(4., (self.width - width - 4.).max(4.));
        let child_left = x + width * 2. + 4. > self.width && x >= width + 4.;
        let y = menu.anchor.y.clamp(4., (self.height - height - 4.).max(4.));
        let style = self.ui.panel(T::Popover, Some(T::Border), 8., true);
        let list = |items: Vec<Item>, child: bool| {
            let mut col = Column::new();
            for (i, entry) in items.into_iter().enumerate() {
                let branch = match &entry.msg {
                    Msg::Context(Event::Branch(b)) => *b,
                    _ => None,
                };
                let active = (child == menu.in_branch && i == menu.cursor)
                    || (!child && branch.is_some() && branch == menu.branch);
                let role = if active { T::Selected } else { T::Popover };
                let action = if branch.is_some() {
                    entry.msg
                } else {
                    Msg::Context(Event::Run(Box::new(entry.msg)))
                };
                let icon = self
                    .ui
                    .label(entry.icon.to_string(), 13., T::SecondaryText)
                    .font(iced::Font::with_name("Segoe MDL2 Assets"))
                    .width(20);
                let item = button(
                    row![
                        icon,
                        self.ui.label(entry.label, 13., T::Text),
                        Space::new().width(Fill),
                        self.ui.label(entry.key, 11., T::SecondaryText)
                    ]
                    .align_y(iced::Alignment::Center)
                    .spacing(4),
                )
                .width(Fill)
                .height(31)
                .padding([4, 7])
                .style(move |theme, status| button::Style {
                    background: Some(
                        self.ui
                            .color(if status == button::Status::Hovered {
                                T::Hover
                            } else {
                                role
                            })
                            .into(),
                    ),
                    ..button::text(theme, status)
                })
                .on_press(action);
                if child {
                    col = col.push(item);
                } else {
                    col =
                        col.push(mouse_area(item).on_enter(Msg::Context(Event::Hover(i, branch))));
                }
            }
            container(
                floating_scroll(col)
                    .id(if child {
                        "context-children"
                    } else {
                        "context-root"
                    })
                    .height(iced::Length::Shrink),
            )
            .padding(4)
            .width(width)
            .max_height(if child {
                child_height
            } else {
                (height - if has_quick { 44. } else { 0. } - if markdown { 34. } else { 0. })
                    .max(32.)
            })
            .style(move |_| style)
        };
        let mut root_content = Column::new().spacing(3);
        if let Some(bar) = quick {
            root_content = root_content.push(bar);
        }
        if markdown {
            let run = |c| Msg::Context(Event::Run(Box::new(Msg::Command(c))));
            let paste = |label, icon: char, c| {
                button(
                    row![
                        self.ui
                            .label(icon.to_string(), 13., T::SecondaryText)
                            .font(iced::Font::with_name("Segoe MDL2 Assets")),
                        self.ui.label(label, 12., T::Text),
                    ]
                    .spacing(4)
                    .align_y(iced::Alignment::Center),
                )
                .padding([3, 5])
                .style(button::text)
                .on_press(run(c))
            };
            root_content = root_content.push(
                container(
                    row![
                        self.ui.label("粘贴", 11., T::SecondaryText),
                        paste("保留 Markdown", '\u{e77f}', Command::Paste),
                        paste("纯文本", '\u{e8e9}', Command::PastePlain)
                    ]
                    .spacing(3)
                    .align_y(iced::Alignment::Center),
                )
                .padding([1, 5])
                .style(move |_| style),
            );
        }
        root_content = root_content.push(list(root, false));
        let backdrop = mouse_area(Space::new().width(Fill).height(Fill))
            .on_press(Msg::Cancel)
            .on_right_press(Msg::Cancel);
        let mut layers = widget::stack![
            backdrop,
            pin(widget::opaque(self.popover(root_content.into()))).position(Point::new(x, y))
        ];
        if let Some(items) = children {
            let sx = if child_left {
                x - width
            } else {
                (x + width).min(self.width - width - 4.)
            }
            .max(4.);
            let offset = if has_quick { 44. } else { 0. } + if markdown { 34. } else { 0. };
            let sy = (y + offset + branch_row as f32 * 31.)
                .min(self.height - child_height - 4.)
                .max(4.);
            layers = layers.push(
                pin(widget::opaque(self.popover(list(items, true).into())))
                    .position(Point::new(sx, sy)),
            );
        }
        layers.into()
    }
}
mod glyph {
    pub const DELETE: char = '\u{e74d}';
    pub const CUT: char = '\u{e8c6}';
    pub const COPY: char = '\u{e8c8}';
    pub const PASTE: char = '\u{e77f}';
    pub const OPEN: char = '\u{e8a7}';
    pub const EDIT: char = '\u{e8ac}';
    pub const PIN: char = '\u{e718}';
    pub const BOOKMARK: char = '\u{e734}';
    pub const FIND: char = '\u{e721}';
    pub const ZOOM: char = '\u{e8a3}';
    pub const HISTORY: char = '\u{e81c}';
    pub const ROTATE: char = '\u{e7ad}';
    pub const MOVE: char = '\u{e8ab}';
    pub const INSERT: char = '\u{e710}';
    pub const TABLE: char = '\u{e80a}';
    pub const IMAGE: char = '\u{eb9f}';
    pub const DIAGRAM: char = '\u{e8b1}';
    pub const HIGHLIGHT: char = '\u{e7e6}';
    pub const NOTE: char = '\u{e90a}';
    pub const CODE: char = '\u{e943}';
    pub const SAVE: char = '\u{e792}';
    pub const PARAGRAPH: char = '\u{e8e4}';
    pub const CHECK: char = '\u{e73a}';
    pub const TEXT: char = '\u{e8d2}';
    pub const DOCUMENT: char = '\u{e8a5}';
    pub const FOOTNOTE: char = '\u{e70b}'; // QuickNote in Segoe MDL2 Assets.
    pub const FOCUS: char = '\u{e81e}';
    pub const STYLE: char = '\u{e790}';
    pub const TYPE: char = '\u{e765}';
    pub const QUOTE: char = '\u{e9b0}';
    pub const FIT: char = '\u{e9a6}';
    pub const CLOSE: char = '\u{e8bb}';
}

impl Shell {
    pub(super) fn modal_actions(&self, m: &Modal) -> Vec<(&'static str, Msg)> {
        match m {
            Modal::Confirm {
                action: Confirm::Close(id),
                ..
            } => vec![
                ("保存并关闭 (Y)", Msg::Confirm),
                ("不保存 (N)", Msg::Context(Event::Discard(*id))),
                ("取消 (Esc)", Msg::Cancel),
            ],
            Modal::Confirm {
                action: Confirm::SaveCopy(id),
                ..
            } => vec![
                ("另存副本", Msg::Confirm),
                ("重新打开原件", Msg::Context(Event::DiskVersion(*id))),
                ("继续编辑", Msg::Cancel),
            ],
            Modal::PdfPassword { .. } => vec![("解锁", Msg::Confirm), ("取消", Msg::Cancel)],
            Modal::Info { .. } | Modal::Shortcuts(_) => vec![("关闭", Msg::Cancel)],
            _ => vec![("确定", Msg::Confirm), ("取消", Msg::Cancel)],
        }
    }
    pub(super) fn overlay_key(&mut self, key: &Key, mods: Modifiers) -> Result<Option<Task<Msg>>> {
        if key == &Key::Named(Named::Escape) {
            return Ok(Some(self.dispatch(Msg::Cancel)?));
        }
        let mut input = false;
        let actions: Vec<Msg> = if let Some(menu) = self.editor_menu {
            self.editor_menu_items(menu)
                .into_iter()
                .map(|(_, m)| m)
                .collect()
        } else if let Some(m) = &self.modal {
            if let Modal::Confirm {
                action: Confirm::Close(id),
                ..
            } = m
                && !mods.control()
                && !mods.alt()
                && let Key::Character(c) = key.as_ref()
            {
                if c.eq_ignore_ascii_case("y") {
                    return Ok(Some(self.dispatch(Msg::Confirm)?));
                }
                if c.eq_ignore_ascii_case("n") {
                    return Ok(Some(self.context_event(Event::Discard(*id))?));
                }
            }
            input = matches!(
                m,
                Modal::Form { .. }
                    | Modal::Search { .. }
                    | Modal::PdfPassword { .. }
                    | Modal::Shortcuts(_)
            );
            let mut list = Vec::new();
            if let Modal::Encoding { choices, .. } = m {
                list.extend(choices.iter().map(|e| Msg::ChooseEncoding(*e)));
            }
            if let Modal::Search { query, rows } = m {
                list.extend(
                    rows.iter()
                        .take(60)
                        .map(|r| Msg::SearchHit(r.doc, r.start_byte as usize)),
                );
                list.extend(
                    self.center_state
                        .hits
                        .iter()
                        .cloned()
                        .map(|hit| Msg::Center(crate::shell::center::Action::Go(hit))),
                );
                list.extend(
                    self.matching_files(query)
                        .into_iter()
                        .map(|r| Msg::Act(Act::Open(r.path.clone()))),
                );
            }
            list.extend(self.modal_actions(m).into_iter().map(|(_, m)| m));
            list
        } else if self.menu {
            self.file_cards(self.menu_in_folder)
                .into_iter()
                .map(|(_, _, a)| Msg::Act(a))
                .chain(std::iter::once(Msg::Cancel))
                .collect()
        } else {
            return Ok(None);
        };
        let inputs = match &self.modal {
            Some(Modal::Editor(form)) => form.fields.len(),
            _ => usize::from(input),
        };
        let input = inputs > 0;
        let len = actions.len() + inputs;
        if len == 0 {
            return Ok(Some(Task::none()));
        }
        let pos = self.interactions.modal_index;
        match key.as_ref() {
            Key::Named(Named::Tab | Named::ArrowDown | Named::ArrowUp) => {
                let backward = mods.shift() || key == &Key::Named(Named::ArrowUp);
                let next = pos.map_or(
                    if input {
                        if backward { len - 1 } else { 1 % len }
                    } else if backward {
                        len - 1
                    } else {
                        0
                    },
                    |i| (i + if backward { len - 1 } else { 1 }) % len,
                );
                self.interactions.modal_index = Some(next);
                return Ok(Some(iced::widget::operation::focus(if next < inputs {
                    editor_dialog::FIELD_IDS[next]
                } else {
                    "wenlan-overlay-navigation"
                })));
            }
            Key::Named(Named::Enter | Named::Space)
                if !input || pos.is_some_and(|i| i >= inputs) =>
            {
                if let Some(action) = actions
                    .get(pos.unwrap_or(0).saturating_sub(inputs))
                    .cloned()
                {
                    return Ok(Some(self.dispatch(action)?));
                }
            }
            _ => {}
        }
        Ok(None)
    }
}
/// A visible background has no input or focusable children while a menu is
/// open. Its widget tree still participates in layout and painting.
pub(super) fn inert<'a>(content: Element<'a, Msg>) -> Element<'a, Msg> {
    use iced::{
        Length, Renderer, Theme,
        advanced::{Layout, Widget, layout, renderer, widget::Tree},
    };
    struct Inert<'a>(Element<'a, Msg>);
    impl Widget<Msg, Theme, Renderer> for Inert<'_> {
        fn size(&self) -> Size<Length> {
            self.0.as_widget().size()
        }
        fn children(&self) -> Vec<Tree> {
            vec![Tree::new(&self.0)]
        }
        fn diff(&self, tree: &mut Tree) {
            tree.diff_children(std::slice::from_ref(&self.0));
        }
        fn layout(
            &mut self,
            tree: &mut Tree,
            renderer: &Renderer,
            limits: &layout::Limits,
        ) -> layout::Node {
            self.0
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits)
        }
        fn draw(
            &self,
            tree: &Tree,
            r: &mut Renderer,
            t: &Theme,
            s: &renderer::Style,
            l: Layout<'_>,
            _: mouse::Cursor,
            v: &Rectangle,
        ) {
            self.0
                .as_widget()
                .draw(&tree.children[0], r, t, s, l, mouse::Cursor::Unavailable, v)
        }
    }
    Element::new(Inert(content))
}
