use super::*;
use iced::widget::column;
use wenlan_app::{pdf_view::PdfTab, ui::Icon};
use wenlan_doc::{
    markdown::{Alignment as TableAlignment, InsertBlock},
    text::{LineCommand, LineEnding},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EditorMenu {
    File,
    Edit,
    Paragraph,
    Format,
    View,
    Theme,
    Search,
    Encoding,
    Lines,
    Bookmarks,
    StatusEncoding,
    Endings,
    Statistics,
}

impl EditorMenu {
    fn width(self) -> f32 {
        if self == Self::Lines { 62. } else { 48. }
    }

    fn label(self) -> &'static str {
        use EditorMenu::*;
        match self {
            File => "文件",
            Edit => "编辑",
            Paragraph => "段落",
            Format => "格式",
            View => "视图",
            Theme => "主题",
            Search => "搜索",
            Encoding | StatusEncoding => "编码",
            Lines => "行工具",
            Bookmarks => "书签",
            Endings => "行尾",
            Statistics => "字数统计",
        }
    }
}

impl Shell {
    fn editor_dropdown(&self, menu: EditorMenu) -> E<'_> {
        use EditorMenu::*;
        let id = self.active;
        let tab = self.tab();
        let write = |m| Msg::Writing(id, m);
        let cmd = Msg::Command;
        let mut items: Vec<(String, Msg)> = Vec::new();
        let mut add = |s: &str, m: Msg| items.push((s.into(), m));
        match menu {
            File => {
                add("新建 Markdown", Msg::Act(Act::NewFile("md".into())));
                add("新建纯文本", Msg::Act(Act::NewFile("txt".into())));
                add("打开…    Ctrl+O", cmd(Command::Open));
                add(
                    if matches!(tab.body, Body::Pdf(_)) {
                        "保存副本…    Ctrl+S"
                    } else {
                        "保存    Ctrl+S"
                    },
                    cmd(Command::Save),
                );
                add("另存为…    Ctrl+Shift+S", cmd(Command::SaveAs));
                if matches!(&tab.body,Body::Writing(w) if w.is_markdown()) {
                    add("导出 PDF…", write(WritingMsg::Export));
                }
                if let Body::Pdf(p) = &tab.body
                    && !p.copy_only()
                {
                    add("保存到原文件…", Msg::Pdf(id, PdfMessage::RequestOriginal));
                }
                if !matches!(tab.body, Body::Office) {
                    add("打印…    Ctrl+P", cmd(Command::Print));
                }
                add("原件备份", Msg::Act(Act::Nav(Nav::Backups)));
                if matches!(tab.origin, Origin::Disk(_)) && self.writer_present() {
                    add("导入澜阁", Msg::Act(Act::Import(id)));
                }
                add("关闭文稿    Ctrl+W", cmd(Command::Close));
            }
            Edit => {
                for (label, c) in [
                    ("撤销    Ctrl+Z", Command::Undo),
                    ("重做    Ctrl+Y", Command::Redo),
                    ("剪切    Ctrl+X", Command::Cut),
                    ("复制    Ctrl+C", Command::Copy),
                    ("粘贴    Ctrl+V", Command::Paste),
                    ("查找和替换    Ctrl+F", Command::Find),
                ] {
                    add(label, cmd(c));
                }
            }
            Paragraph => {
                for (label, block) in [
                    ("一级标题", InsertBlock::Heading(1)),
                    ("二级标题", InsertBlock::Heading(2)),
                    ("三级标题", InsertBlock::Heading(3)),
                    ("正文", InsertBlock::Paragraph),
                    ("引用", InsertBlock::Quote),
                    ("待办", InsertBlock::Task),
                    ("代码块", InsertBlock::Code),
                    ("表格", InsertBlock::Table),
                    ("公式", InsertBlock::Math),
                    ("图表", InsertBlock::Diagram),
                ] {
                    add(label, write(WritingMsg::InsertBlock(block)));
                }
            }
            Format => {
                for (label, mark) in [
                    ("粗体", "**"),
                    ("斜体", "*"),
                    ("删除线", "~~"),
                    ("行内代码", "`"),
                ] {
                    add(label, write(WritingMsg::Mark(mark)));
                }
                if let Body::Writing(w) = &tab.body
                    && w.in_table()
                {
                    for (label, align) in [
                        ("表格左对齐", TableAlignment::Left),
                        ("表格居中", TableAlignment::Center),
                        ("表格右对齐", TableAlignment::Right),
                    ] {
                        add(label, write(WritingMsg::Align(align)));
                    }
                    add("插入表格行", write(WritingMsg::InsertRow));
                }
            }
            View => {
                add("侧栏", Msg::Act(Act::Outline));
                add("源代码模式    Ctrl+/", write(WritingMsg::ToggleMode));
                add("专注模式    F8", write(WritingMsg::Focus));
                add("打字机模式    F9", write(WritingMsg::Typewriter));
                if let Body::Writing(w) = &tab.body {
                    for (label, reference) in w.references().iter().take(80) {
                        add(
                            &format!("引用 · {label}"),
                            write(WritingMsg::JumpRef(label.clone(), None)),
                        );
                        for i in 0..reference.uses.len().min(4) {
                            add(
                                &format!("    {label} · 第 {} 处", i + 1),
                                write(WritingMsg::JumpRef(label.clone(), Some(i))),
                            );
                        }
                    }
                }
            }
            Theme => {
                add("明亮", Msg::Act(Act::WritingTheme(false)));
                add("柔和", Msg::Act(Act::WritingTheme(true)));
            }
            Search => {
                add("查找和替换    Ctrl+F", cmd(Command::Find));
                add("转到行    Ctrl+G", cmd(Command::Goto));
            }
            Encoding | StatusEncoding => {
                for (label, enc, bom) in [
                    ("UTF-8", TextEncoding::Utf8, false),
                    ("UTF-8 BOM", TextEncoding::Utf8, true),
                    ("UTF-16LE BOM", TextEncoding::Utf16Le, true),
                    ("UTF-16BE BOM", TextEncoding::Utf16Be, true),
                    ("UTF-16LE", TextEncoding::Utf16Le, false),
                    ("UTF-16BE", TextEncoding::Utf16Be, false),
                    ("GBK", TextEncoding::Gbk, false),
                    ("GB18030", TextEncoding::Gb18030, false),
                ] {
                    add(label, write(WritingMsg::FormatEncoding(enc, bom)));
                }
            }
            Endings => {
                for (label, e) in [
                    ("Windows · CRLF", LineEnding::CrLf),
                    ("Unix · LF", LineEnding::Lf),
                    ("经典 Mac · CR", LineEnding::Cr),
                ] {
                    add(label, write(WritingMsg::Ending(e)));
                }
            }
            Lines => {
                for (label, action) in [
                    ("复制行", LineCommand::Duplicate),
                    ("去除行尾空白", LineCommand::TrimEnd),
                    ("上移行", LineCommand::MoveUp),
                    ("下移行", LineCommand::MoveDown),
                    ("排序", LineCommand::Sort),
                    ("去重", LineCommand::Unique),
                    ("转为大写", LineCommand::Upper),
                    ("转为小写", LineCommand::Lower),
                ] {
                    add(label, write(WritingMsg::Line(action)));
                }
            }
            Bookmarks => {
                add("切换行书签", write(WritingMsg::Bookmark));
                add("上一书签", write(WritingMsg::NextBookmark(false)));
                add("下一书签", write(WritingMsg::NextBookmark(true)));
                if let Body::Writing(w) = &tab.body {
                    for n in w.bookmark_lines() {
                        add(&format!("第 {n} 行"), write(WritingMsg::BookmarkLine(n)));
                    }
                }
            }
            Statistics => {}
        }
        let mut c = Column::new().spacing(1);
        if menu == Statistics
            && let Body::Writing(w) = &tab.body
        {
            let stats = w.stats();
            c = c.push(self.ui.heading("文稿统计", 14.));
            for (label, n) in [
                ("中文字", stats.chinese),
                ("英文词", stats.words),
                ("代码行", stats.code_lines),
                ("已完成待办", stats.done),
                ("全部待办", stats.tasks),
                ("预计阅读分钟", stats.minutes),
            ] {
                c = c.push(
                    row![
                        self.ui.label(label, 13., T::SecondaryText),
                        Space::new().width(Fill),
                        self.ui.label(n.to_string(), 13., T::Text)
                    ]
                    .padding([3, 4]),
                );
            }
        }
        for (label, message) in items {
            c = c.push(
                self.ui
                    .action(label, message, Button::Plain)
                    .width(Fill)
                    .padding([4, 10]),
            );
        }
        let popup = self
            .panel(
                scrollable(c).height(Length::Shrink),
                T::Popover,
                Some(T::Border),
                4.,
                true,
            )
            .width(218)
            .max_height((self.height - 108.).max(160.))
            .padding(5);
        widget::opaque(popup).into()
    }
}

impl Shell {
    pub(in crate::shell) fn load_markdown_siblings(&mut self) -> Result<()> {
        self.siblings.clear();
        if !self.markdown_files {
            return Ok(());
        }
        if let (Origin::Disk(disk), Body::Writing(w)) = (&self.tab().origin, &self.tab().body)
            && w.is_markdown()
        {
            let path = disk.file.path.clone();
            if let Some(parent) = path.parent()
                && (self.roots.iter().any(|root| parent.starts_with(root))
                    || self
                        .markdown_directory
                        .as_deref()
                        .is_some_and(|dir| parent.starts_with(dir)))
            {
                match self.db()?.markdown_files(parent) {
                    Ok(siblings) => self.siblings = siblings,
                    Err(error) => {
                        self.notice = format!("打开文件夹失败 · {error:#}");
                        self.siblings.push(path);
                    }
                }
            } else {
                self.siblings.push(path);
            }
        }
        Ok(())
    }

    fn menus(&self) -> &'static [EditorMenu] {
        use EditorMenu::*;
        match &self.tab().body {
            Body::Writing(w) if w.is_markdown() => &[File, Edit, Paragraph, Format, View, Theme],
            Body::Writing(_) => &[File, Edit, Search, Encoding, Lines, Bookmarks],
            _ => &[File],
        }
    }

    fn small_button<'a>(
        &self,
        title: impl Into<String>,
        msg: Msg,
        active: bool,
    ) -> widget::Button<'a, Msg> {
        self.ui
            .action(
                title,
                msg,
                if active {
                    Button::Active
                } else {
                    Button::Plain
                },
            )
            .padding([1, 7])
    }

    fn quick<'a>(&self, glyph: &'static str, label: &'static str, cmd: Command) -> E<'a> {
        let icon = button(
            self.ui
                .label(glyph, 13., T::ImportantText)
                .font(iced::Font::with_name("Segoe MDL2 Assets")),
        )
        .on_press(Msg::Command(cmd))
        .padding([2, 5])
        .style(button::text);
        widget::tooltip(
            icon,
            self.ui.label(label, 12., T::Text),
            widget::tooltip::Position::Bottom,
        )
        .style(|theme| {
            container::Style::default().background(theme.extended_palette().background.base.color)
        })
        .into()
    }

    pub(super) fn topbar(&self) -> E<'_> {
        if let Some(pos) = self.ribbon {
            let mut r = Row::new().spacing(4);
            for (n, (s, c)) in [
                ("打开", Command::Open),
                ("新建", Command::New),
                ("搜索", Command::Search),
                ("保存", Command::Save),
                ("另存为", Command::SaveAs),
            ]
            .into_iter()
            .enumerate()
            {
                r = r.push(self.small_button(s, Msg::Command(c), n == pos));
            }
            return self
                .panel(r, T::Toolbar, None, 0., false)
                .height(28)
                .align_y(Alignment::Center)
                .width(Fill)
                .into();
        }
        let pdf = matches!(self.tab().body, Body::Pdf(_));
        let mut bar = Row::new().align_y(Alignment::Center).spacing(1);
        for &menu in self.menus() {
            let mut b = self
                .small_button(
                    menu.label(),
                    Msg::EditorMenu(Some(menu)),
                    self.editor_menu == Some(menu),
                )
                .width(menu.width());
            if pdf && menu == EditorMenu::File {
                let (bg, fg) = (self.ui.color(T::FilePdf), self.ui.color(T::OnPrimary));
                b = b.style(move |_, _| button::Style {
                    background: Some(bg.into()),
                    text_color: fg,
                    ..Default::default()
                });
            }
            bar = bar.push(b);
        }
        if !matches!(self.tab().body, Body::Office) {
            bar = bar.push(self.quick("\u{E74E}", "保存 Ctrl+S", Command::Save));
            if !pdf {
                bar = bar
                    .push(self.quick("\u{E7A7}", "撤销 Ctrl+Z", Command::Undo))
                    .push(self.quick("\u{E7A6}", "重做 Ctrl+Y", Command::Redo));
            }
            bar = bar.push(self.quick("\u{E749}", "打印 Ctrl+P", Command::Print));
        }
        if let Body::Pdf(p) = &self.tab().body {
            bar = bar.push(Space::new().width(Fill));
            for (label, group) in [
                ("阅读", PdfTab::Read),
                ("批注", PdfTab::Annotate),
                ("页面组织", PdfTab::Organize),
            ] {
                bar = bar.push(self.small_button(
                    label,
                    Msg::Pdf(self.active, PdfMessage::Tab(group)),
                    p.tab == group,
                ));
            }
            bar = bar
                .push(Space::new().width(Fill))
                .push(Space::new().width(86));
        }
        self.panel(bar.padding([0, 5]), T::Toolbar, None, 0., false)
            .height(28)
            .align_y(Alignment::Center)
            .width(Fill)
            .into()
    }

    fn writing_side<'a>(&'a self, w: &'a Writing) -> E<'a> {
        let id = self.active;
        let switch = row![
            self.small_button(
                "文件",
                Msg::Act(Act::MarkdownFiles(true)),
                self.markdown_files
            ),
            self.small_button(
                "大纲",
                Msg::Act(Act::MarkdownFiles(false)),
                !self.markdown_files
            ),
            Space::new().width(Fill),
            self.small_button("×", Msg::Act(Act::Outline), false)
        ]
        .align_y(Alignment::Center);
        let content = if self.markdown_files {
            let mut files = Column::new().spacing(2);
            if matches!(self.tab().origin, Origin::Disk(_)) {
                files = files.push(self.small_button(
                    "打开文件夹…",
                    Msg::Act(Act::MarkdownDirectory),
                    false,
                ));
            }
            for path in &self.siblings {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                files = files.push(
                    button(
                        row![
                            Icon::Markdown.view::<Msg>(20.),
                            self.ui.label(name, 13., T::Text)
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .on_press(Msg::Act(Act::Open(path.clone())))
                    .style(button::text)
                    .width(Fill)
                    .padding([4, 5]),
                );
            }
            if self.siblings.is_empty() && matches!(self.tab().origin, Origin::Note { .. }) {
                files = files.push(
                    row![
                        Icon::Document.view::<Msg>(20.),
                        self.ui.label(&self.tab().title, 13., T::Text)
                    ]
                    .spacing(6),
                );
            }
            scrollable(files).height(Fill).into()
        } else {
            w.outline(&self.ui).map(move |m| Msg::Writing(id, m))
        };
        self.panel(
            column![switch, self.ui.rule(), content]
                .padding(8)
                .spacing(8),
            T::Sidebar,
            None,
            0.,
            false,
        )
        .width(232)
        .height(Fill)
        .into()
    }

    fn writing_canvas<'a>(&'a self, w: &'a Writing) -> E<'a> {
        let scene: E<'_> = if self.cpu
            && let Some(bitmap) = &self.bitmap
        {
            image(bitmap.clone())
                .content_fit(ContentFit::Fill)
                .width(Fill)
                .height(Fill)
                .into()
        } else if let Some(frame) = &self.frame {
            widget::Shader::new(frame.primitive(1.))
                .width(Fill)
                .height(Fill)
                .into()
        } else {
            Space::new().width(Fill).height(Fill).into()
        };
        let view = Element::new(region::Region {
            content: scene,
            bounds: self.region,
            cpu: self.renderer_cpu,
            caret: None,
        });
        let id = self.active;
        let paper: E<'_> = self
            .panel(view, T::Paper, None, 0., false)
            .width(Fill)
            .height(Fill)
            .into();
        let paper = if let Some((anchor, picker)) = w.language_picker(&self.ui) {
            let x = (anchor.x as f32).clamp(0., (self.region.width - 192.).max(0.));
            let y = if anchor.y as f32 + 236. < self.region.height {
                anchor.y as f32 + 22.
            } else {
                (anchor.y as f32 - 208.).max(0.)
            };
            let overlay = column![
                Space::new().height(y),
                row![
                    Space::new().width(x),
                    widget::opaque(picker.map(move |m| Msg::Writing(id, m)))
                ]
            ];
            widget::stack![paper, overlay].into()
        } else {
            paper
        };
        let mut r = Row::new().height(Fill);
        if w.is_markdown()
            && if self.width >= 760. {
                self.outline
            } else {
                self.narrow_outline
            }
        {
            r = r.push(self.writing_side(w));
        }
        let mut page = Column::new();
        if let Some(tools) = w.panel_tools(&self.ui) {
            page = page.push(tools.map(move |m| Msg::Writing(id, m)));
        }
        page.push(r.push(paper)).width(Fill).height(Fill).into()
    }

    pub(super) fn editor(&self) -> E<'_> {
        let t = self.tab();
        let id = self.active;
        let body: E<'_> = match &t.body {
            Body::Home => return self.center(),
            Body::Writing(w) => self.writing_canvas(w),
            Body::Pdf(p) => p.view(&self.ui).map(move |m| Msg::Pdf(id, m)),
            Body::Office => {
                let Origin::Disk(b) = &t.origin else {
                    unreachable!()
                };
                self.panel(
                    column![
                        row![
                            Icon::file(b.file.format).view::<Msg>(34.),
                            self.ui.heading(&t.title, 22.)
                        ]
                        .align_y(Alignment::Center)
                        .spacing(10),
                        self.ui
                            .label(b.file.path.display().to_string(), 14., T::SecondaryText),
                        self.ui
                            .label(format!("{} 字节", b.file.bytes), 13., T::SecondaryText),
                        self.ui
                            .action("另存为", Msg::Command(Command::SaveAs), Button::Outline)
                    ]
                    .spacing(14)
                    .padding(28),
                    T::Paper,
                    None,
                    0.,
                    false,
                )
                .width(Fill)
                .height(Fill)
                .into()
            }
        };
        let Some(menu) = self.editor_menu else {
            return body;
        };
        let dismiss = button(Space::new().width(Fill).height(Fill))
            .padding(0)
            .style(button::text)
            .on_press(Msg::EditorMenu(None));
        let popover = self.editor_dropdown(menu);
        let anchored: E<'_> = match menu {
            EditorMenu::Statistics | EditorMenu::StatusEncoding | EditorMenu::Endings => {
                container(popover)
                    .align_bottom(Fill)
                    .align_right(Fill)
                    .padding([2, 8])
                    .into()
            }
            _ => {
                let offset = 5.
                    + self
                        .menus()
                        .iter()
                        .take_while(|m| **m != menu)
                        .map(|m| m.width() + 1.)
                        .sum::<f32>();
                row![Space::new().width(offset), popover].into()
            }
        };
        widget::stack![body, dismiss, anchored].into()
    }

    pub(super) fn statusbar(&self) -> E<'_> {
        let t = self.tab();
        let id = t.id;
        let mut r = Row::new().align_y(Alignment::Center).spacing(5);
        let saved = t.state();
        let state = self.ui.label(
            format!("● {saved}"),
            11.,
            if t.disk_dirty() {
                T::ImportantText
            } else {
                T::SecondaryText
            },
        );
        match &t.body {
            Body::Writing(w) => {
                let markdown = w.is_markdown();
                if markdown {
                    let (src, focus, typewriter) = w.view_modes();
                    for (label, msg, on) in [
                        (
                            "侧栏",
                            Msg::Act(Act::Outline),
                            if self.width < 760. {
                                self.narrow_outline
                            } else {
                                self.outline
                            },
                        ),
                        ("</> 源码", Msg::Writing(id, WritingMsg::ToggleMode), src),
                        ("专注", Msg::Writing(id, WritingMsg::Focus), focus),
                        (
                            "打字机",
                            Msg::Writing(id, WritingMsg::Typewriter),
                            typewriter,
                        ),
                    ] {
                        r = r.push(self.small_button(label, msg, on).padding([0, 4]));
                    }
                } else {
                    r = r.push(self.ui.label(
                        format!("第 {} 行", w.current_line()),
                        12.,
                        T::ImportantText,
                    ));
                }
                r = r.push(Space::new().width(Fill));
                let feedback = if !self.notice.is_empty() {
                    self.notice.as_str()
                } else {
                    w.feedback()
                };
                if !feedback.is_empty() && self.width >= 760. {
                    r = r.push(self.ui.label(
                        feedback.chars().take(45).collect::<String>(),
                        11.,
                        T::SecondaryText,
                    ));
                }
                r = r.push(state);
                if markdown {
                    let stats = w.stats();
                    r = r
                        .push(self.ui.label(
                            format!("{} · {}", w.encoding_label(), w.ending_label()),
                            11.,
                            T::SecondaryText,
                        ))
                        .push(self.small_button(
                            format!("{} 字 ▾", stats.chinese + stats.words),
                            Msg::EditorMenu(Some(EditorMenu::Statistics)),
                            false,
                        ));
                } else {
                    r = r
                        .push(self.small_button(
                            format!("{} ▾", w.encoding_label()),
                            Msg::EditorMenu(Some(EditorMenu::StatusEncoding)),
                            false,
                        ))
                        .push(self.small_button(
                            format!("{} ▾", w.ending_label()),
                            Msg::EditorMenu(Some(EditorMenu::Endings)),
                            false,
                        ));
                }
            }
            Body::Pdf(p) => {
                r = r
                    .push(p.status_controls(&self.ui).map(move |m| Msg::Pdf(id, m)))
                    .push(state);
                if !self.notice.is_empty() {
                    r = r.push(self.ui.label(
                        self.notice.chars().take(30).collect::<String>(),
                        11.,
                        T::ImportantText,
                    ));
                } else if p.status != "本地 PDF" && !p.status.is_empty() {
                    r = r.push(self.ui.label(
                        p.status.chars().take(30).collect::<String>(),
                        11.,
                        T::ImportantText,
                    ));
                }
            }
            _ => {
                r = r.push(self.ui.label(&self.notice, 12., T::ImportantText));
            }
        }
        self.panel(r.padding([0, 8]), T::Toolbar, None, 0., false)
            .height(26)
            .align_y(Alignment::Center)
            .width(Fill)
            .into()
    }
}
