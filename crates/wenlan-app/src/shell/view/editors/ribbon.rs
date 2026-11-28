use super::*;
use PdfMessage as P;
use WritingMsg as W;
use iced::widget::column;
use wenlan_app::ui::floating_scroll;
use wenlan_app::{pdf_view::Zoom, writing::ManuscriptTheme};

impl Shell {
    pub(super) fn ribbon_active(&self, message: &Msg) -> bool {
        match (message, &self.tab().body) {
            (Msg::Act(Act::Outline), _) => {
                if self.width < 760. {
                    self.narrow_outline
                } else {
                    self.outline
                }
            }
            (Msg::EditorMenu(which), _) => which.is_some() && self.editor_menu == *which,
            (Msg::Writing(_, m), Body::Writing(w)) => w.ribbon_active(m),
            (Msg::Command(Command::Find), Body::Writing(w)) => w.ribbon_active(&W::OpenFind),
            (Msg::Command(Command::Goto), Body::Writing(w)) => w.ribbon_active(&W::OpenGoto),
            (Msg::Pdf(_, m), Body::Pdf(p)) => p.ribbon_active(m),
            _ => false,
        }
    }
    fn ribbon_group<'a>(&self, label: &'static str, controls: Row<'a, Msg>) -> E<'a> {
        let divider = self.ui.panel(T::Border, None, 0., false);
        row![
            column![
                container(controls.spacing(3).align_y(Alignment::Center))
                    .height(43)
                    .align_y(Alignment::Center),
                self.ui.label(label, 11., T::SecondaryText)
            ]
            .align_x(Alignment::Center)
            .spacing(2)
            .padding([0, 7]),
            container(Space::new())
                .height(48)
                .width(1)
                .style(move |_| divider)
        ]
        .align_y(Alignment::Center)
        .into()
    }
    fn ribbon_actions<'a>(
        &'a self,
        label: &'static str,
        controls: impl IntoIterator<Item = (&'static str, Msg)>,
    ) -> E<'a> {
        self.ribbon_group(
            label,
            controls.into_iter().fold(Row::new(), |r, (s, m)| {
                let active = self.ribbon_active(&m);
                let (detail, key) = match &m {
                    Msg::Writing(_, W::Mark("**")) => ("加粗", "Ctrl+B"),
                    Msg::Writing(_, W::Mark("*")) => ("斜体", "Ctrl+I"),
                    Msg::Writing(_, W::Mark("<u>")) => ("下划线", "Ctrl+U"),
                    Msg::Writing(_, W::Mark("~~")) => ("删除线", ""),
                    Msg::Writing(_, W::Mark("`")) => ("行内代码", ""),
                    Msg::Writing(_, W::ToggleMode) => ("源代码模式", "Ctrl+/"),
                    Msg::Writing(_, W::Focus) => ("专注模式", "F8"),
                    Msg::Writing(_, W::Typewriter) => ("打字机模式", "F9"),
                    Msg::Command(Command::Find) => (s, "Ctrl+F"),
                    Msg::Command(Command::Goto) => (s, "Ctrl+G"),
                    Msg::Command(Command::Paste) => (s, "Ctrl+V"),
                    Msg::Command(Command::Copy) => (s, "Ctrl+C"),
                    Msg::Command(Command::Cut) => (s, "Ctrl+X"),
                    _ => (s, ""),
                };
                let button = self.small_button(s, m, active).padding([5, 5]);
                r.push(self.smart_tip(button, detail, key))
            }),
        )
    }
    fn writing_groups<'a>(&'a self, w: &Writing) -> Row<'a, Msg> {
        let id = self.active;
        let m = |w| Msg::Writing(id, w);
        let cmd = Msg::Command;
        let clipboard = || {
            self.ribbon_actions(
                "剪贴板",
                [
                    ("粘贴", cmd(Command::Paste)),
                    ("剪切", cmd(Command::Cut)),
                    ("复制", cmd(Command::Copy)),
                ],
            )
        };
        let view = || {
            self.ribbon_actions(
                "视图快捷",
                [("侧栏", Msg::Act(Act::Outline)), ("源码", m(W::ToggleMode))],
            )
        };
        let search = || {
            self.ribbon_actions(
                "查找与定位",
                [
                    ("查找替换", cmd(Command::Find)),
                    ("转到行", cmd(Command::Goto)),
                ],
            )
        };
        let bookmarks = || {
            self.ribbon_actions(
                "书签",
                [
                    ("切换书签", m(W::Bookmark)),
                    ("上一个", m(W::NextBookmark(false))),
                    ("下一个", m(W::NextBookmark(true))),
                ],
            )
        };
        let mut row = Row::new().align_y(Alignment::Center);
        if !w.is_markdown() {
            return match w.ribbon_tab {
                1 => row.push(search()).push(bookmarks()),
                2 => row
                    .push(self.ribbon_actions(
                        "编码与行尾",
                        [
                            (
                                "文本编码",
                                Msg::EditorMenu(Some(EditorMenu::StatusEncoding)),
                            ),
                            ("行尾格式", Msg::EditorMenu(Some(EditorMenu::Endings))),
                        ],
                    ))
                    .push(self.ribbon_actions(
                        "行处理",
                        [
                            ("去尾空白", m(W::Line(LineCommand::TrimEnd))),
                            ("升序", m(W::Line(LineCommand::Sort))),
                            ("去重", m(W::Line(LineCommand::Unique))),
                            ("转大写", m(W::Line(LineCommand::Upper))),
                            ("转小写", m(W::Line(LineCommand::Lower))),
                        ],
                    )),
                _ => row
                    .push(clipboard())
                    .push(self.ribbon_actions(
                        "显示",
                        [
                            ("自动换行", m(W::ToggleWrap)),
                            ("显示换行符", m(W::ToggleEndings)),
                        ],
                    ))
                    .push(search())
                    .push(self.ribbon_actions("书签", [("切换书签", m(W::Bookmark))])),
            };
        }
        match w.ribbon_tab {
            1 => {
                row = row
                    .push(self.ribbon_actions(
                        "结构块",
                        [
                            ("代码块", m(W::InsertBlock(InsertBlock::Code))),
                            ("表格", m(W::InsertBlock(InsertBlock::Table))),
                            ("数学公式", m(W::InsertBlock(InsertBlock::Math))),
                            ("Mermaid", m(W::InsertBlock(InsertBlock::Diagram))),
                        ],
                    ))
                    .push(self.ribbon_actions(
                        "媒体与引用",
                        [
                            ("本地图片", Msg::Act(Act::InsertPicture)),
                            ("脚注", m(W::Footnote)),
                            ("目录", m(W::Toc)),
                        ],
                    ));
                if w.in_table() {
                    row = row.push(self.ribbon_actions(
                        "表格",
                        [
                            ("左对齐", m(W::Align(TableAlignment::Left))),
                            ("居中", m(W::Align(TableAlignment::Center))),
                            ("右对齐", m(W::Align(TableAlignment::Right))),
                            ("插入行", m(W::InsertRow)),
                        ],
                    ));
                }
                row
            }
            2 => {
                let mut cards = Row::new();
                for choice in ManuscriptTheme::ALL {
                    let theme = UiTheme::new(choice.apply(&self.ui.model));
                    let mut style = theme.panel(T::Paper, Some(T::Border), 4., false);
                    if choice == w.theme {
                        style.border.color = self.ui.color(T::FileMarkdown);
                        style.border.width = 2.;
                    }
                    let card = container(
                        row![
                            theme.heading("Aa", 16.),
                            theme.label(choice.label(), 12., T::Text)
                        ]
                        .spacing(5)
                        .align_y(Alignment::Center),
                    )
                    .padding([4, 7])
                    .style(move |_| style);
                    cards = cards.push(
                        button(card)
                            .padding(0)
                            .style(button::text)
                            .on_press(m(W::SetTheme(choice))),
                    );
                }
                row.push(self.ribbon_group("文稿主题", cards))
                    .push(self.ribbon_group(
                        "页面版宽",
                        row![
                            self.small_button("标准 780px", m(W::PageWidth(false)), !w.wide),
                            self.small_button("宽幅 960px", m(W::PageWidth(true)), w.wide)
                        ],
                    ))
            }
            3 => row
                .push(self.ribbon_actions(
                    "沉浸写作",
                    [
                        ("源代码模式", m(W::ToggleMode)),
                        ("专注模式", m(W::Focus)),
                        ("打字机居中", m(W::Typewriter)),
                    ],
                ))
                .push(self.ribbon_actions(
                    "辅助面板",
                    [
                        ("大纲与文件", Msg::Act(Act::Outline)),
                        ("字数统计", Msg::EditorMenu(Some(EditorMenu::Statistics))),
                    ],
                )),
            4 => row
                .push(self.ribbon_actions(
                    "导出与分享",
                    [
                        ("可搜索 PDF", m(W::Export)),
                        ("Word 文档", m(W::ExportWord)),
                        ("复制 HTML", m(W::CopyHtml)),
                    ],
                ))
                .push(
                    self.ribbon_actions(
                        "版本",
                        [("原件历史快照", Msg::Act(Act::Nav(Nav::Backups)))],
                    ),
                ),
            _ => {
                let mut gallery = Row::new();
                for (label, level, size) in [
                    ("正文段落", 0, 12.),
                    ("标题 1", 1, 17.),
                    ("标题 2", 2, 15.),
                    ("标题 3", 3, 13.),
                ] {
                    let style = W::InsertBlock(if level == 0 {
                        InsertBlock::Paragraph
                    } else {
                        InsertBlock::Heading(level)
                    });
                    let mut st = self.ui.panel(T::Paper, Some(T::Border), 3., false);
                    if w.ribbon_active(&style) {
                        st.border.color = self.ui.color(T::FileMarkdown);
                        st.border.width = 2.;
                    }
                    let sample = if level == 0 {
                        self.ui.label(label, size, T::Text)
                    } else {
                        self.ui.heading(label, size)
                    };
                    let card = container(sample)
                        .width(52)
                        .height(34)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center)
                        .style(move |_| st);
                    gallery = gallery.push(
                        button(card)
                            .padding(0)
                            .style(button::text)
                            .on_press(m(style)),
                    );
                }
                row.push(clipboard())
                    .push(self.ribbon_actions(
                        "文本格式",
                        [
                            ("B", m(W::Mark("**"))),
                            ("I", m(W::Mark("*"))),
                            ("U", m(W::Mark("<u>"))),
                            ("S", m(W::Mark("~~"))),
                            ("</>", m(W::Mark("`"))),
                            ("高亮", m(W::Mark("=="))),
                            ("清格式", m(W::ClearFormat)),
                            ("链接", m(W::Link)),
                            ("引用", m(W::InsertBlock(InsertBlock::Quote))),
                        ],
                    ))
                    .push(self.ribbon_group("段落样式", gallery))
                    .push(self.ribbon_actions(
                        "列表",
                        [
                            ("有序", m(W::List(true))),
                            ("无序", m(W::List(false))),
                            ("任务", m(W::InsertBlock(InsertBlock::Task))),
                        ],
                    ))
                    .push(view())
            }
        }
    }
    fn pdf_groups<'a>(&'a self, group: PdfTab) -> Row<'a, Msg> {
        let p = |event| Msg::Pdf(self.active, event);
        let row = Row::new().align_y(Alignment::Center);
        match group {
            PdfTab::Read => row
                .push(self.ribbon_actions(
                    "阅读视图",
                    [
                        ("导航", p(P::ToggleSidebar)),
                        ("适合页宽", p(P::Zoom(Zoom::FitWidth))),
                        ("整页", p(P::Zoom(Zoom::FitPage))),
                    ],
                ))
                .push(self.ribbon_actions(
                    "文本",
                    [("查找", p(P::Find)), ("复制选区", p(P::CopySelection))],
                )),
            PdfTab::Annotate => {
                let colors = [
                    ("黄色", T::HighlightYellow),
                    ("绿色", T::HighlightGreen),
                    ("蓝色", T::HighlightBlue),
                    ("粉色", T::HighlightPink),
                ];
                let mut swatches = Row::new();
                for (label, color) in colors {
                    let style = self.ui.panel(color, Some(T::StrongBorder), 12., false);
                    let swatch = button(
                        container(Space::new())
                            .width(20)
                            .height(20)
                            .style(move |_| style),
                    )
                    .style(button::text)
                    .padding(2)
                    .on_press(p(P::AddHighlight(self.ui.model.color(color))));
                    swatches = swatches.push(self.smart_tip(swatch, label, ""));
                }
                row.push(self.ribbon_group("文本高亮", swatches))
                    .push(self.ribbon_actions(
                        "批注工具",
                        [
                            ("下划线", p(P::Underline)),
                            ("删除线", p(P::Strikeout)),
                            ("便签", p(P::NoteMode)),
                            ("批注列表", p(P::Comments)),
                        ],
                    ))
            }
            PdfTab::Organize => {
                row.push(self.ribbon_actions(
                    "页面方向",
                    [("左旋", p(P::Rotate(-90))), ("右旋", p(P::Rotate(90)))],
                ))
                .push(self.ribbon_actions(
                    "页面顺序",
                    [
                        ("前移", p(P::Move(-1))),
                        ("后移", p(P::Move(1))),
                        ("插入空白页", p(P::InsertBlank)),
                        ("删除页", p(P::Delete)),
                    ],
                ))
                .push(self.ribbon_actions("文档", [("提取", p(P::Extract)), ("合并", p(P::Merge))]))
            }
        }
    }
    fn ribbon_tab<'a>(&self, label: &'static str, active: bool, format: T, message: Msg) -> E<'a> {
        let width = label.chars().count() as f32 * 14. + 18.;
        let bar = self
            .ui
            .panel(if active { format } else { T::Toolbar }, None, 1., false);
        let name = self
            .ui
            .label(label, 13., if active { format } else { T::ImportantText });
        let content = column![
            container(name)
                .width(width)
                .height(28)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
            container(Space::new())
                .width(width - 12.)
                .height(2)
                .style(move |_| bar)
        ]
        .align_x(Alignment::Center);
        let theme = self.ui.clone();
        button(content)
            .on_press(message)
            .padding(0)
            .style(move |_, status| button::Style {
                background: Some(
                    theme
                        .color(
                            if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                                T::Hover
                            } else {
                                T::Toolbar
                            },
                        )
                        .into(),
                ),
                ..Default::default()
            })
            .into()
    }
    pub(in crate::shell::view) fn topbar(&self) -> E<'_> {
        if let Some(pos) = self.ribbon {
            let items = [
                ("打开", Command::Open),
                ("新建", Command::New),
                ("搜索", Command::Search),
                ("保存", Command::Save),
                ("另存为", Command::SaveAs),
            ];
            return self
                .panel(
                    items
                        .into_iter()
                        .enumerate()
                        .fold(Row::new(), |r, (i, (s, c))| {
                            r.push(self.small_button(s, Msg::Command(c), pos == i))
                        }),
                    T::Toolbar,
                    None,
                    0.,
                    false,
                )
                .height(32)
                .width(Fill)
                .align_y(Alignment::Center)
                .into();
        }
        let w = match &self.tab().body {
            Body::Writing(w) => Some(w),
            _ => None,
        };
        let pdf = match &self.tab().body {
            Body::Pdf(p) => Some(p),
            _ => None,
        };
        let base = self.tab().token();
        let hover = match base {
            T::FilePdf => T::FilePdfHover,
            T::FileMarkdown => T::FileMarkdownHover,
            T::FileTxt => T::FileTxtHover,
            _ => base,
        };
        let theme = self.ui.clone();
        let file = button(
            container(self.ui.label("文件", 13., T::OnPrimary))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .width(56)
                .height(32),
        )
        .padding(0)
        .on_press(Msg::EditorMenu(Some(EditorMenu::File)))
        .style(move |_, status| button::Style {
            background: Some(
                theme
                    .color(
                        if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                            hover
                        } else {
                            base
                        },
                    )
                    .into(),
            ),
            text_color: theme.color(T::OnPrimary),
            border: iced::Border::default().rounded(5),
            ..Default::default()
        });
        let mut quick = Row::new().align_y(Alignment::Center).spacing(3).push(file);
        for (glyph, label, chord, c) in [
            ("\u{E74E}", "保存", "Ctrl+S", Command::Save),
            ("\u{E7A7}", "撤销", "Ctrl+Z", Command::Undo),
            ("\u{E7A6}", "重做", "Ctrl+Y", Command::Redo),
            ("\u{E749}", "打印", "Ctrl+P", Command::Print),
        ] {
            if w.is_none() && pdf.is_none() || pdf.is_none() && c == Command::Print {
                continue;
            }
            let enabled = match (pdf, c) {
                (Some(p), Command::Undo | Command::Redo) => p.history_available(c == Command::Redo),
                _ => true,
            };
            let b = button(
                self.ui
                    .label(
                        glyph,
                        14.,
                        if enabled {
                            T::ImportantText
                        } else {
                            T::SecondaryText
                        },
                    )
                    .font(iced::Font::with_name("Segoe MDL2 Assets")),
            )
            .padding([2, 5])
            .style(button::text)
            .on_press_maybe(enabled.then_some(Msg::Command(c)));
            quick = quick.push(self.smart_tip(b, label, chord));
        }
        let mut tabs = Row::new().spacing(3).align_y(Alignment::Center);
        if let Some(w) = w {
            let names: &[&str] = if w.is_markdown() {
                &["开始", "插入", "主题", "视图", "导出"]
            } else {
                &["开始", "搜索与书签", "编码与行工具"]
            };
            for (i, &label) in names.iter().enumerate() {
                tabs = tabs.push(self.ribbon_tab(
                    label,
                    w.ribbon_tab == i,
                    base,
                    Msg::Act(Act::EditorTab(i)),
                ));
            }
        } else if let Some(p) = pdf {
            for (s, g) in [
                ("阅读", PdfTab::Read),
                ("批注", PdfTab::Annotate),
                ("页面组织", PdfTab::Organize),
            ] {
                tabs = tabs.push(self.ribbon_tab(
                    s,
                    p.tab == g,
                    base,
                    Msg::Pdf(self.active, P::Tab(g)),
                ));
            }
        }
        let collapse: E<'_> = if w.is_some() || pdf.is_some() {
            let (glyph, label) = if self.collapsed {
                ("\u{E70D}", "展开功能区")
            } else {
                ("\u{E70E}", "收起功能区")
            };
            let control = button(
                self.ui
                    .label(glyph, 12., T::ImportantText)
                    .font(iced::Font::with_name("Segoe MDL2 Assets")),
            )
            .style(button::text)
            .padding([3, 6])
            .on_press(Msg::Command(Command::Collapse));
            self.smart_tip(control, label, "Ctrl+F1")
        } else {
            Space::new().into()
        };
        let top = row![
            quick,
            Space::new().width(Fill),
            tabs,
            Space::new().width(Fill),
            container(collapse)
                .width(if self.width > 780. { 128. } else { 24. })
                .align_x(iced::alignment::Horizontal::Right)
        ]
        .align_y(Alignment::Center)
        .padding([0, 7]);
        let mut chrome = column![
            self.panel(top, T::Toolbar, None, 0., false)
                .height(32)
                .align_y(Alignment::Center)
                .width(Fill)
        ];
        let height = self.desktop.ribbon_height();
        if height > 0.5
            && let Some(groups) = w
                .map(|w| self.writing_groups(w))
                .or_else(|| pdf.map(|p| self.pdf_groups(p.tab)))
        {
            let strip = floating_scroll(groups).width(Length::Shrink).direction(
                scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new().width(3).scroller_width(3),
                ),
            );
            chrome = chrome.push(
                container(column![
                    self.ui.rule(),
                    container(strip)
                        .width(Fill)
                        .height(73)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                    self.ui.rule()
                ])
                .height(height)
                .clip(true),
            );
        }
        self.panel(chrome, T::Paper, None, 0., false)
            .width(Fill)
            .into()
    }
}
