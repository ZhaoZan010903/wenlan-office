use super::*;
use PdfMessage as P;
use WritingMsg as W;
use iced::widget::column;
use wenlan_app::office::{Message as O, Preview};
use wenlan_app::ui::{UiIcon as U, floating_scroll};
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
            (Msg::Office(_, m), Body::Office(p)) => p.ribbon_active(m),
            _ => false,
        }
    }
    fn ribbon_group<'a>(&self, label: &'static str, controls: Row<'a, Msg>) -> E<'a> {
        let divider = self.ui.panel(T::Border, None, 0., false);
        row![
            column![
                container(controls.spacing(3).align_y(Alignment::Center))
                    .height(50)
                    .align_y(Alignment::Center),
                self.ui.label(label, 11., T::SecondaryText)
            ]
            .align_x(Alignment::Center)
            .spacing(2)
            .padding([0, 7]),
            container(Space::new())
                .height(58)
                .width(1)
                .style(move |_| divider)
        ]
        .align_y(Alignment::Center)
        .into()
    }
    fn ribbon_button<'a>(
        &'a self,
        icon: U,
        label: &'static str,
        message: Msg,
        large: bool,
    ) -> E<'a> {
        let active = self.ribbon_active(&message);
        let accent = self.tab().token();
        let enabled = !matches!((&message, &self.tab().body),
            (Msg::Office(_, O::Page(page)), Body::Office(p)) if *page == p.requested());
        let fg = if !enabled {
            T::SecondaryText
        } else if active {
            accent
        } else {
            T::ImportantText
        };
        let (detail, key) = match &message {
            Msg::Writing(_, W::Mark("**")) => ("加粗", "Ctrl+B"),
            Msg::Writing(_, W::Mark("*")) => ("斜体", "Ctrl+I"),
            Msg::Writing(_, W::Mark("<u>")) => ("下划线", "Ctrl+U"),
            Msg::Writing(_, W::Mark("~~")) => ("删除线", ""),
            Msg::Writing(_, W::Mark("`")) => ("行内代码", ""),
            Msg::Writing(_, W::InsertBlock(InsertBlock::Code)) => (label, "Ctrl+Shift+K"),
            Msg::Writing(_, W::InsertBlock(InsertBlock::Table)) => (label, "Ctrl+T"),
            Msg::Writing(_, W::InsertBlock(InsertBlock::Math)) => (label, "Ctrl+Shift+M"),
            Msg::Writing(_, W::ClearFormat) => (label, "Ctrl+\\"),
            Msg::Pdf(_, P::Rotate(90)) => (label, "Ctrl+Shift+R"),
            Msg::Command(Command::SaveAs) => (label, "Ctrl+Shift+S"),
            Msg::Writing(_, W::ToggleMode) => ("源代码模式", "Ctrl+/"),
            Msg::Writing(_, W::Focus) => ("专注模式", "F8"),
            Msg::Writing(_, W::Typewriter) => ("打字机模式", "F9"),
            Msg::Command(Command::Find) => (label, "Ctrl+F"),
            Msg::Command(Command::Goto) => (label, "Ctrl+G"),
            Msg::Command(Command::Paste) => (label, "Ctrl+V"),
            Msg::Command(Command::Copy) => (label, "Ctrl+C"),
            Msg::Command(Command::Cut) => (label, "Ctrl+X"),
            Msg::Writing(_, W::Bookmark) => (label, "Ctrl+F2"),
            Msg::Office(_, O::Find(wenlan_app::office::FindEvent::Open(replace))) => {
                (label, if *replace { "Ctrl+H" } else { "Ctrl+F" })
            }
            Msg::Office(_, O::Word(wenlan_app::office::WordEvent::Cmd(cmd))) => (
                label,
                match cmd {
                    wenlan_app::office::WordCmd::Bold => "Ctrl+B",
                    wenlan_app::office::WordCmd::Italic => "Ctrl+I",
                    wenlan_app::office::WordCmd::Underline => "Ctrl+U",
                    _ => "",
                },
            ),
            Msg::Office(
                _,
                O::Sheet(wenlan_app::office::SheetEvent::Cmd(wenlan_app::office::SheetCmd::Bold)),
            ) => (label, "Ctrl+B"),
            Msg::Office(
                _,
                O::Slide(wenlan_app::office::SlideEvent::Cmd(wenlan_app::office::SlideCmd::Show(
                    first,
                ))),
            ) => (label, if *first { "F5" } else { "Shift+F5" }),
            Msg::Pdf(_, P::Underline) => (label, "U"),
            Msg::Pdf(_, P::Strikeout) => (label, "S"),
            Msg::Pdf(_, P::Find) => (label, "Ctrl+F"),
            Msg::Pdf(_, P::CopySelection) => (label, "Ctrl+C"),
            Msg::Pdf(_, P::AddHighlight(_)) => (label, "Alt+H"),
            Msg::Pdf(_, P::NoteMode) => (label, "Alt+N"),
            _ => (label, ""),
        };
        let graphic = icon.view(if large { 20. } else { 14. }, self.ui.color(fg));
        let title = self.ui.label(label, 11., fg);
        let content: E<'_> = if large {
            column![graphic, title]
                .align_x(Alignment::Center)
                .spacing(3)
                .into()
        } else if matches!(
            &message,
            Msg::Writing(_, W::Mark("**" | "*" | "<u>" | "~~" | "`"))
        ) {
            container(graphic).center_x(21).into()
        } else {
            row![graphic, title]
                .spacing(4)
                .align_y(Alignment::Center)
                .into()
        };
        let ui = self.ui.clone();
        let control = button(container(content).center_y(if large { 47 } else { 21 }))
            .on_press_maybe(enabled.then_some(message))
            .padding([0, if large { 7 } else { 4 }])
            .style(move |_, status| {
                let bg = match status {
                    button::Status::Pressed => Some(T::Selected),
                    button::Status::Hovered => Some(T::SurfaceMuted),
                    _ if active => Some(T::Selected),
                    _ => None,
                };
                button::Style {
                    background: bg.map(|t| ui.color(t).into()),
                    text_color: ui.color(fg),
                    border: iced::Border {
                        color: ui.color(accent),
                        width: if active { 1. } else { 0. },
                        radius: 6.into(),
                    },
                    ..Default::default()
                }
            });
        self.smart_tip(control, detail, key)
    }

    fn ribbon_actions<'a>(
        &'a self,
        label: &'static str,
        controls: impl IntoIterator<Item = (U, &'static str, Msg)>,
    ) -> E<'a> {
        let mut group = Row::new();
        let mut compact = Vec::new();
        for (icon, name, msg) in controls {
            if matches!(
                icon,
                U::Paste
                    | U::CodeBlock
                    | U::Table
                    | U::Formula
                    | U::Mermaid
                    | U::Image
                    | U::ExportPdf
                    | U::ExportWord
                    | U::RotateLeft
                    | U::RotateRight
                    | U::Note
                    | U::Source
                    | U::Focus
                    | U::Typewriter
                    | U::Outline
                    | U::Find
                    | U::Encoding
                    | U::Bookmark
                    | U::AutoSum
                    | U::FreezeRow
                    | U::SlideNew
                    | U::SlideShow
                    | U::SlideTheme
                    | U::Styles
                    | U::Margins
                    | U::FunctionLibrary
            ) {
                group = group.push(self.ribbon_button(icon, name, msg, true));
            } else {
                compact.push(self.ribbon_button(icon, name, msg, false));
            }
        }
        if !compact.is_empty() {
            let lower = compact.split_off(compact.len().div_ceil(2));
            group = group.push(
                column![
                    Row::with_children(compact).spacing(2),
                    Row::with_children(lower).spacing(2)
                ]
                .spacing(2),
            );
        }
        self.ribbon_group(label, group)
    }
    fn writing_groups<'a>(&'a self, w: &Writing) -> Row<'a, Msg> {
        let id = self.active;
        let m = |w| Msg::Writing(id, w);
        let cmd = Msg::Command;
        let clipboard = || {
            self.ribbon_actions(
                "剪贴板",
                [
                    (U::Paste, "粘贴", cmd(Command::Paste)),
                    (U::Cut, "剪切", cmd(Command::Cut)),
                    (U::Copy, "复制", cmd(Command::Copy)),
                ],
            )
        };
        let view = || {
            self.ribbon_actions(
                "视图快捷",
                [
                    (U::Outline, "大纲", Msg::Act(Act::Outline)),
                    (U::Source, "源码", m(W::ToggleMode)),
                ],
            )
        };
        let search = || {
            self.ribbon_actions(
                "查找与定位",
                [
                    (U::Find, "查找替换", cmd(Command::Find)),
                    (U::GoTo, "转到行", cmd(Command::Goto)),
                ],
            )
        };
        let bookmarks = || {
            self.ribbon_actions(
                "书签",
                [
                    (U::Bookmark, "切换书签", m(W::Bookmark)),
                    (U::Previous, "上一个", m(W::NextBookmark(false))),
                    (U::Next, "下一个", m(W::NextBookmark(true))),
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
                                U::Encoding,
                                "文本编码",
                                Msg::EditorMenu(Some(EditorMenu::StatusEncoding)),
                            ),
                            (
                                U::LineEnding,
                                "行尾格式",
                                Msg::EditorMenu(Some(EditorMenu::Endings)),
                            ),
                        ],
                    ))
                    .push(self.ribbon_actions(
                        "行处理",
                        [
                            (U::Trim, "去尾空白", m(W::Line(LineCommand::TrimEnd))),
                            (U::SortAscending, "升序", m(W::Line(LineCommand::Sort))),
                            (U::RemoveDuplicates, "去重", m(W::Line(LineCommand::Unique))),
                            (U::Uppercase, "转大写", m(W::Line(LineCommand::Upper))),
                            (U::Lowercase, "转小写", m(W::Line(LineCommand::Lower))),
                        ],
                    )),
                _ => row
                    .push(clipboard())
                    .push(self.ribbon_actions(
                        "显示",
                        [
                            (U::Wrap, "自动换行", m(W::ToggleWrap)),
                            (U::LineEnding, "显示换行符", m(W::ToggleEndings)),
                        ],
                    ))
                    .push(search())
                    .push(self.ribbon_actions("书签", [(U::Bookmark, "切换书签", m(W::Bookmark))])),
            };
        }
        match w.ribbon_tab {
            1 => {
                row = row
                    .push(self.ribbon_actions(
                        "结构块",
                        [
                            (U::CodeBlock, "代码块", m(W::InsertBlock(InsertBlock::Code))),
                            (U::Table, "表格", m(W::InsertBlock(InsertBlock::Table))),
                            (U::Formula, "数学公式", m(W::InsertBlock(InsertBlock::Math))),
                            (
                                U::Mermaid,
                                "Mermaid",
                                m(W::InsertBlock(InsertBlock::Diagram)),
                            ),
                        ],
                    ))
                    .push(self.ribbon_actions(
                        "媒体与引用",
                        [
                            (U::Image, "本地图片", Msg::Act(Act::InsertPicture)),
                            (U::Footnote, "脚注", m(W::Footnote)),
                            (U::Toc, "目录", m(W::Toc)),
                        ],
                    ));
                if w.in_table() {
                    row = row.push(self.ribbon_actions(
                        "表格",
                        [
                            (U::AlignLeft, "左对齐", m(W::Align(TableAlignment::Left))),
                            (U::AlignCenter, "居中", m(W::Align(TableAlignment::Center))),
                            (U::AlignRight, "右对齐", m(W::Align(TableAlignment::Right))),
                            (U::InsertRow, "插入行", m(W::InsertRow)),
                        ],
                    ));
                }
                row
            }
            2 => {
                let mut cards = Row::new();
                for choice in ManuscriptTheme::ALL {
                    let theme = UiTheme::new(choice.apply(&self.ui.model));
                    let mut style = theme.panel(T::Paper, Some(T::Border), 8., false);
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
                    .push(self.ribbon_actions(
                        "页面版宽",
                        [
                            (U::PageWidth, "标准 780px", m(W::PageWidth(false))),
                            (U::WidePage, "宽幅 960px", m(W::PageWidth(true))),
                        ],
                    ))
            }
            3 => row
                .push(self.ribbon_actions(
                    "沉浸写作",
                    [
                        (U::Source, "源代码模式", m(W::ToggleMode)),
                        (U::Focus, "专注模式", m(W::Focus)),
                        (U::Typewriter, "打字机居中", m(W::Typewriter)),
                    ],
                ))
                .push(self.ribbon_actions(
                    "辅助面板",
                    [
                        (U::Outline, "大纲与文件", Msg::Act(Act::Outline)),
                        (
                            U::Statistics,
                            "字数统计",
                            Msg::EditorMenu(Some(EditorMenu::Statistics)),
                        ),
                    ],
                )),
            4 => row.push(self.ribbon_actions(
                "导出与分享",
                [
                    (U::ExportPdf, "可搜索 PDF", m(W::Export)),
                    (U::ExportWord, "Word 文档", m(W::ExportWord)),
                    (U::CopyHtml, "复制 HTML", m(W::CopyHtml)),
                    (U::History, "原件历史快照", Msg::Act(Act::Nav(Nav::Backups))),
                ],
            )),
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
                    let mut st = self.ui.panel(T::Paper, Some(T::Border), 8., false);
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
                            (U::Bold, "B", m(W::Mark("**"))),
                            (U::Italic, "I", m(W::Mark("*"))),
                            (U::Underline, "U", m(W::Mark("<u>"))),
                            (U::Strikethrough, "S", m(W::Mark("~~"))),
                            (U::InlineCode, "</>", m(W::Mark("`"))),
                            (U::Highlight, "高亮", m(W::Mark("=="))),
                            (U::ClearFormat, "清格式", m(W::ClearFormat)),
                            (U::Link, "链接", m(W::Link)),
                            (U::Quote, "引用", m(W::InsertBlock(InsertBlock::Quote))),
                        ],
                    ))
                    .push(self.ribbon_group("段落样式", gallery))
                    .push(self.ribbon_actions(
                        "列表",
                        [
                            (U::OrderedList, "有序", m(W::List(true))),
                            (U::UnorderedList, "无序", m(W::List(false))),
                            (U::TaskList, "任务", m(W::InsertBlock(InsertBlock::Task))),
                        ],
                    ))
                    .push(view())
            }
        }
    }
    fn office_colors<'a>(&'a self, word: bool) -> E<'a> {
        use wenlan_app::office::{OfficeColor, SheetCmd, SheetEvent, WordCmd, WordEvent};
        let id = self.active;
        let picker = |label, icon: U, ink| {
            let choices =
                iced::widget::pick_list(OfficeColor::ALL, None::<OfficeColor>, move |color| {
                    let event = if word {
                        O::Word(WordEvent::Cmd(if ink {
                            WordCmd::Color(color)
                        } else {
                            WordCmd::Highlight(color)
                        }))
                    } else {
                        O::Sheet(SheetEvent::Cmd(if ink {
                            SheetCmd::FontColor(color)
                        } else {
                            SheetCmd::Fill(color)
                        }))
                    };
                    Msg::Office(id, event)
                })
                .placeholder(label)
                .text_size(11)
                .padding([1, 5]);
            row![icon.view(14., self.ui.color(T::ImportantText)), choices]
                .spacing(3)
                .align_y(Alignment::Center)
        };
        self.ribbon_group(
            "颜色",
            row![
                column![
                    picker("字色", U::FontColor, true),
                    picker(
                        if word { "高亮" } else { "填充" },
                        if word { U::Highlight } else { U::FillColor },
                        false
                    )
                ]
                .spacing(2)
            ],
        )
    }
    fn slide_palettes(&self) -> E<'_> {
        use wenlan_app::office::{SlideCmd, SlideEvent};
        let mut swatches = Row::new().spacing(4);
        for palette in wenlan_ooxml::pptx::ThemePalette::presets() {
            let mut chips = Row::new();
            for hex in [
                palette.accent1,
                palette.accent2,
                palette.accent3,
                palette.accent4,
            ] {
                if let Ok(rgb) = u32::from_str_radix(hex, 16) {
                    let [_, r, g, b] = rgb.to_be_bytes();
                    chips = chips.push(container(Space::new()).width(12).height(13).style(
                        move |_| {
                            widget::container::Style::default()
                                .background(iced::Color::from_rgb8(r, g, b))
                        },
                    ));
                }
            }
            let name = palette
                .name
                .split('·')
                .next()
                .unwrap_or(palette.name)
                .trim();
            let control = button(
                column![chips, self.ui.label(name, 11., T::ImportantText)]
                    .align_x(Alignment::Center)
                    .spacing(3),
            )
            .padding(3)
            .style(button::text)
            .on_press(Msg::Office(
                self.active,
                O::Slide(SlideEvent::Cmd(SlideCmd::Palette(palette))),
            ));
            swatches = swatches.push(self.smart_tip(control, palette.name, ""));
        }
        self.ribbon_group("演示文稿主题", swatches)
    }
    fn suite_groups<'a>(&'a self, p: &Preview) -> Row<'a, Msg> {
        use wenlan_app::office::{SheetCmd as S, SheetEvent as E, workbook::Analysis};
        let id = self.active;
        let search = || {
            self.ribbon_actions(
                "查找与替换",
                [
                    (
                        U::Find,
                        "查找",
                        Msg::Office(id, O::Find(wenlan_app::office::FindEvent::Open(false))),
                    ),
                    (
                        U::Replace,
                        "替换",
                        Msg::Office(id, O::Find(wenlan_app::office::FindEvent::Open(true))),
                    ),
                ],
            )
        };
        if p.format() == FileFormat::Pptx {
            use wenlan_app::office::{SlideCmd as C, SlideEvent};
            let group = |name, items: Vec<(U, &'static str, C)>| {
                self.ribbon_actions(
                    name,
                    items.into_iter().map(move |(u, n, c)| {
                        (u, n, Msg::Office(id, O::Slide(SlideEvent::Cmd(c))))
                    }),
                )
            };
            let row = Row::new().align_y(Alignment::Center);
            return match p.ribbon_tab {
                0 => row
                    .push(group(
                        "幻灯片",
                        vec![
                            (U::SlideNew, "新建", C::New),
                            (U::SlideDuplicate, "复制页", C::Duplicate),
                            (U::SlideDelete, "删除页", C::Delete),
                        ],
                    ))
                    .push(group(
                        "顺序",
                        vec![
                            (U::MovePrevious, "上移", C::Up),
                            (U::MoveNext, "下移", C::Down),
                        ],
                    ))
                    .push(group(
                        "对象",
                        vec![
                            (U::TextBox, "文本框", C::TextBox),
                            (U::Shape, "形状", C::Shape),
                            (U::DeletePage, "删除对象", C::RemoveShape),
                        ],
                    )),
                1 => row.push(group(
                    "插入",
                    vec![
                        (U::TextBox, "文本框", C::TextBox),
                        (U::Shape, "矩形", C::Shape),
                        (U::Table, "表格", C::Table),
                        (U::SlideNew, "新幻灯片", C::New),
                    ],
                )),
                2 => row.push(self.slide_palettes()).push(group(
                    "背景",
                    wenlan_app::office::slide_edit::SLIDE_BACKGROUNDS
                        .into_iter()
                        .map(|(name, rgb)| (U::SlideTheme, name, C::Theme(rgb)))
                        .collect(),
                )),
                3 => row.push(group(
                    "切换效果",
                    vec![
                        (U::Transition, "直接切换", C::Transition(false, None)),
                        (U::Transition, "淡入", C::Transition(true, None)),
                        (
                            U::Next,
                            "淡入 · 5 秒后换页",
                            C::Transition(true, Some(5000)),
                        ),
                    ],
                )),
                4 => row.push(group(
                    "选中对象的入场动画",
                    vec![
                        (
                            U::Animation,
                            "出现",
                            C::Animate(Some(wenlan_app::office::Animation::Appear)),
                        ),
                        (
                            U::Animation,
                            "淡入",
                            C::Animate(Some(wenlan_app::office::Animation::Fade)),
                        ),
                        (
                            U::MoveNext,
                            "飞入",
                            C::Animate(Some(wenlan_app::office::Animation::FlyIn)),
                        ),
                        (U::DeletePage, "清除对象动画", C::Animate(None)),
                    ],
                )),
                _ => row.push(group(
                    "放映",
                    vec![
                        (U::SlideShow, "从头开始", C::Show(true)),
                        (U::SlideShowCurrent, "从当前页", C::Show(false)),
                        (U::SpeakerNotes, "演讲者备注", C::Notes),
                    ],
                )),
            };
        }
        if p.format() == FileFormat::Docx {
            use wenlan_app::office::{WordCmd as W, WordEvent};
            let send = move |c| Msg::Office(id, O::Word(WordEvent::Cmd(c)));
            let group = |label, items: Vec<(U, &'static str, W)>| {
                self.ribbon_actions(label, items.into_iter().map(|(u, n, c)| (u, n, send(c))))
            };
            let row = Row::new().align_y(Alignment::Center);
            let row = if p.in_table() {
                row.push(group(
                    "表格工具",
                    vec![
                        (U::InsertRow, "下方插入行", W::TableRow(true)),
                        (U::DeleteRow, "删除行", W::TableRow(false)),
                        (U::InsertColumn, "右侧插入列", W::TableColumn(true)),
                        (U::DeleteColumn, "删除列", W::TableColumn(false)),
                        (U::AlignLeft, "单元格左对齐", W::Align("left")),
                        (U::AlignCenter, "单元格居中", W::Align("center")),
                        (U::AlignRight, "单元格右对齐", W::Align("right")),
                    ],
                ))
            } else {
                row
            };
            return match p.ribbon_tab {
                0 => row
                    .push(self.ribbon_actions(
                        "剪贴板",
                        [
                            (U::Paste, "粘贴", Msg::Command(Command::Paste)),
                            (U::Cut, "剪切", Msg::Command(Command::Cut)),
                            (U::Copy, "复制", Msg::Command(Command::Copy)),
                        ],
                    ))
                    .push(self.ribbon_group(
                        "字体字号",
                        row![column![
                                iced::widget::pick_list(
                                    ["微软雅黑", "宋体", "等线", "Arial"],
                                    None::<&str>,
                                    move |s| send(W::Font(s.to_string()))
                                )
                                .placeholder("字体")
                                .text_size(11),
                                iced::widget::pick_list(
                                    [9u16, 10, 11, 12, 14, 16, 18, 22, 28, 36],
                                    None::<u16>,
                                    move |n| send(W::Size(n))
                                )
                                .placeholder("字号")
                                .text_size(11)
                            ]],
                    ))
                    .push(group(
                        "文字",
                        vec![
                            (U::Bold, "加粗", W::Bold),
                            (U::Italic, "斜体", W::Italic),
                            (U::Underline, "下划线", W::Underline),
                            (U::Strikethrough, "删除线", W::Strike),
                        ],
                    ))
                    .push(self.office_colors(true))
                    .push(group(
                        "段落",
                        vec![
                            (U::AlignLeft, "左对齐", W::Align("left")),
                            (U::AlignCenter, "居中", W::Align("center")),
                            (U::AlignRight, "右对齐", W::Align("right")),
                            (U::Justify, "两端对齐", W::Align("both")),
                            (U::OrderedList, "编号", W::List(true)),
                            (U::UnorderedList, "项目符号", W::List(false)),
                        ],
                    ))
                    .push(group(
                        "样式",
                        vec![
                            (U::Styles, "正文", W::Style(0)),
                            (U::Styles, "标题 1", W::Style(1)),
                            (U::Styles, "标题 2", W::Style(2)),
                        ],
                    ))
                    .push(search()),
                1 => row.push(group(
                    "插入",
                    vec![
                        (U::Table, "表格", W::Table),
                        (U::Image, "图片", W::Picture),
                        (U::HeaderFooter, "页眉页脚", W::HeaderFooter),
                        (U::PageBreak, "分页符", W::PageBreak),
                        (U::Formula, "公式", W::Equation),
                    ],
                )),
                2 => row
                    .push(group(
                        "页边距",
                        vec![
                            (U::Margins, "普通", W::Margins(false)),
                            (U::Margins, "窄", W::Margins(true)),
                        ],
                    ))
                    .push(group(
                        "纸张方向",
                        vec![
                            (U::Orientation, "纵向", W::Landscape(false)),
                            (U::HeaderFooter, "页眉页脚", W::HeaderFooter),
                            (U::Orientation, "横向", W::Landscape(true)),
                        ],
                    )),
                4 => row
                    .push(group(
                        "审阅",
                        vec![
                            (U::Comments, "批注与修订", W::Review),
                            (U::CommentAdd, "添加批注", W::Comment(None)),
                            (U::TrackChanges, "跟踪修订", W::Track),
                            (
                                U::AcceptChange,
                                "全部接受",
                                W::Resolve(wenlan_ooxml::docx::Decision::Accept),
                            ),
                            (
                                U::RejectChange,
                                "全部拒绝",
                                W::Resolve(wenlan_ooxml::docx::Decision::Reject),
                            ),
                        ],
                    ))
                    .push(search()),
                _ => row
                    .push(group(
                        "显示",
                        vec![
                            (U::Outline, "导航大纲", W::Outline),
                            (U::ZoomIn, "放大", W::Zoom(true)),
                            (U::ZoomOut, "缩小", W::Zoom(false)),
                        ],
                    ))
                    .push(self.ribbon_actions(
                        "输出",
                        [
                            (U::ExportPdf, "导出 PDF", Msg::Office(id, O::ExportPdf)),
                            (U::Print, "打印", Msg::Command(Command::Print)),
                        ],
                    )),
            };
        }
        let group = |label, items: &[(U, &'static str, S)]| {
            self.ribbon_actions(
                label,
                items
                    .iter()
                    .copied()
                    .map(|(icon, name, c)| (icon, name, Msg::Office(id, O::Sheet(E::Cmd(c))))),
            )
        };
        let row = Row::new().align_y(Alignment::Center);
        match p.ribbon_tab {
            0 => row
                .push(self.ribbon_actions(
                    "剪贴板",
                    [
                        (U::Paste, "粘贴", Msg::Command(Command::Paste)),
                        (U::Cut, "剪切", Msg::Command(Command::Cut)),
                        (U::Copy, "复制", Msg::Command(Command::Copy)),
                    ],
                ))
                .push(group("字体", &[(U::Bold, "加粗", S::Bold)]))
                .push(self.office_colors(false))
                .push(group(
                    "对齐",
                    &[
                        (U::AlignLeft, "左对齐", S::Left),
                        (U::AlignCenter, "居中", S::Center),
                        (U::AlignRight, "右对齐", S::Right),
                        (U::MergeCells, "合并", S::Merge),
                    ],
                ))
                .push(group(
                    "数字",
                    &[
                        (U::Currency, "货币", S::Currency),
                        (U::Percent, "百分比", S::Percent),
                        (U::DecimalIncrease, "增加小数位", S::MoreDecimal),
                        (U::DecimalDecrease, "减少小数位", S::LessDecimal),
                    ],
                ))
                .push(search()),
            1 => row.push(group(
                "函数",
                &[
                    (U::AutoSum, "自动求和", S::Sum),
                    (U::FunctionLibrary, "函数库", S::Functions),
                    (U::Statistics, "平均值", S::Average),
                    (U::Statistics, "计数", S::Count),
                ],
            )),
            2 => row
                .push(group(
                    "分析",
                    &[
                        (U::ChartBar, "图表", S::Analysis(Analysis::Charts)),
                        (U::PivotTable, "透视表", S::Analysis(Analysis::Pivots)),
                        (
                            U::ConditionalFormat,
                            "条件格式",
                            S::Analysis(Analysis::Conditions),
                        ),
                        (
                            U::DataValidation,
                            "数据验证",
                            S::Analysis(Analysis::Validations),
                        ),
                        (U::Statistics, "全部分析", S::Inspect),
                    ],
                ))
                .push(self.ribbon_actions(
                    "CSV",
                    [
                        (U::ImportCsv, "导入新表", Msg::Office(id, O::ImportCsv)),
                        (
                            U::ExportCsv,
                            "导出 UTF-8",
                            Msg::Office(id, O::ExportCsv(false)),
                        ),
                        (
                            U::ExportCsv,
                            "导出带 BOM",
                            Msg::Office(id, O::ExportCsv(true)),
                        ),
                    ],
                ))
                .push(group(
                    "排序和筛选",
                    &[
                        (U::SortAscending, "升序", S::SortUp),
                        (U::SortDescending, "降序", S::SortDown),
                        (U::Filter, "按选中值筛选", S::Filter),
                    ],
                ))
                .push(group(
                    "工作表",
                    &[
                        (U::SheetAdd, "新建", S::Add),
                        (U::SheetRename, "重命名", S::Rename),
                        (U::SheetDelete, "删除", S::Delete),
                    ],
                )),
            _ => row
                .push(group(
                    "冻结窗格",
                    &[
                        (U::FreezeRow, "冻结首行", S::FreezeRow),
                        (U::FreezeColumn, "冻结首列", S::FreezeColumn),
                    ],
                ))
                .push(group(
                    "缩放",
                    &[
                        (U::ZoomIn, "放大", S::ZoomIn),
                        (U::ZoomOut, "缩小", S::ZoomOut),
                    ],
                )),
        }
    }
    fn office_groups<'a>(&'a self, preview: &'a Preview) -> Row<'a, Msg> {
        let id = self.active;
        if preview.editable() {
            return self.suite_groups(preview);
        }
        let page = preview.requested();
        let send = move |m| Msg::Office(id, m);
        Row::new()
            .align_y(Alignment::Center)
            .push(self.ribbon_group("跳到页面", row![preview.page_selector().map(send)]))
            .push(self.ribbon_actions(
                "翻页",
                [
                    (U::Previous, "上一页", send(O::Page(page.saturating_sub(1)))),
                    (
                        U::Next,
                        "下一页",
                        send(O::Page(
                            (page + 1).min(preview.page_count().saturating_sub(1)),
                        )),
                    ),
                ],
            ))
            .push(self.ribbon_actions(
                "预览比例",
                [
                    (U::FitPage, "适合窗口", send(O::Zoom(false))),
                    (U::PageWidth, "实际大小", send(O::Zoom(true))),
                ],
            ))
            .push(self.ribbon_actions(
                "文件",
                [
                    (U::ExportPdf, "导出 PDF", send(O::ExportPdf)),
                    (U::Save, "另存为", Msg::Command(Command::SaveAs)),
                ],
            ))
    }
    fn pdf_groups<'a>(&'a self, group: PdfTab) -> Row<'a, Msg> {
        let p = |event| Msg::Pdf(self.active, event);
        let row = Row::new().align_y(Alignment::Center);
        let toolkit = || {
            self.ribbon_actions(
                "文档保护",
                wenlan_app::pdf_view::PdfView::copy_tools().map(|(u, l, m)| (u, l, p(m))),
            )
        };
        match group {
            PdfTab::Read => row
                .push(self.ribbon_actions(
                    "阅读视图",
                    [
                        (U::Outline, "导航", p(P::ToggleSidebar)),
                        (U::FitWidth, "适合页宽", p(P::Zoom(Zoom::FitWidth))),
                        (U::FitPage, "整页", p(P::Zoom(Zoom::FitPage))),
                    ],
                ))
                .push(self.ribbon_actions(
                    "文本",
                    [
                        (U::Find, "查找", p(P::Find)),
                        (U::Copy, "复制选区", p(P::CopySelection)),
                    ],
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
                let highlighter = self.ribbon_button(
                    U::Highlight,
                    "高亮",
                    p(P::AddHighlight(self.ui.model.color(T::HighlightYellow))),
                    true,
                );
                row.push(self.ribbon_group("文本高亮", row![highlighter, swatches]))
                    .push(self.ribbon_actions(
                        "批注工具",
                        [
                            (U::Underline, "下划线", p(P::Underline)),
                            (U::Strikethrough, "删除线", p(P::Strikeout)),
                            (U::Note, "便签", p(P::NoteMode)),
                            (U::Comments, "批注列表", p(P::Comments)),
                        ],
                    ))
                    .push(toolkit())
            }
            PdfTab::Organize => row
                .push(self.ribbon_actions(
                    "页面方向",
                    [
                        (U::RotateLeft, "左旋", p(P::Rotate(-90))),
                        (U::RotateRight, "右旋", p(P::Rotate(90))),
                    ],
                ))
                .push(self.ribbon_actions(
                    "页面顺序",
                    [
                        (U::MovePrevious, "前移", p(P::Move(-1))),
                        (U::MoveNext, "后移", p(P::Move(1))),
                        (U::InsertPage, "插入空白页", p(P::InsertBlank)),
                        (U::DeletePage, "删除页", p(P::Delete)),
                    ],
                ))
                .push(self.ribbon_actions(
                    "文档",
                    [
                        (U::Extract, "提取", p(P::Extract)),
                        (U::Merge, "合并", p(P::Merge)),
                    ],
                ))
                .push(toolkit()),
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
        let office = match &self.tab().body {
            Body::Office(p) => Some(p),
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
            border: iced::Border::default().rounded(6),
            ..Default::default()
        });
        let mut quick = Row::new().align_y(Alignment::Center).spacing(3).push(file);
        for (icon, label, chord, c) in [
            (U::Save, "保存", "Ctrl+S", Command::Save),
            (U::Undo, "撤销", "Ctrl+Z", Command::Undo),
            (U::Redo, "重做", "Ctrl+Y", Command::Redo),
            (U::Print, "打印", "Ctrl+P", Command::Print),
        ] {
            if (office.is_some_and(|p| !p.editable()) && matches!(c, Command::Undo | Command::Redo))
                || (office.is_none() && pdf.is_none() && c == Command::Print)
            {
                continue;
            }
            let enabled = match (pdf, c) {
                (Some(p), Command::Undo | Command::Redo) => p.history_available(c == Command::Redo),
                _ => true,
            };
            let fg = if enabled {
                T::ImportantText
            } else {
                T::SecondaryText
            };
            let b = button(icon.view(14., self.ui.color(fg)))
                .padding([2, 5])
                .style(button::text)
                .on_press_maybe(enabled.then_some(Msg::Command(c)));
            quick = quick.push(self.smart_tip(
                b,
                if office.is_some_and(|p| !p.editable()) && c == Command::Save {
                    "保存副本"
                } else {
                    label
                },
                chord,
            ));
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
        if let Some(p) = office {
            let names: &[&str] = if !p.editable() {
                &["兼容预览"]
            } else if p.format() == FileFormat::Pptx {
                &["开始", "插入", "设计", "切换", "动画", "放映"]
            } else if p.format() == FileFormat::Docx {
                &["开始", "插入", "页面布局", "视图", "审阅"]
            } else {
                &["开始", "公式", "数据", "视图"]
            };
            for (i, &name) in names.iter().enumerate() {
                tabs = tabs.push(self.ribbon_tab(
                    name,
                    p.ribbon_tab == i,
                    base,
                    Msg::Act(Act::EditorTab(i)),
                ));
            }
        }
        let collapse: E<'_> = if w.is_some() || pdf.is_some() || office.is_some() {
            let (icon, label) = if self.collapsed {
                (U::Expand, "展开功能区")
            } else {
                (U::Collapse, "收起功能区")
            };
            let control = button(icon.view(14., self.ui.color(T::ImportantText)))
                .style(button::text)
                .padding([3, 6])
                .on_press(Msg::Command(Command::Collapse));
            self.smart_tip(control, label, "Ctrl+F1")
        } else {
            Space::new().into()
        };
        let wide = self.width >= 660.;
        let top = row![
            container(quick).width(if wide {
                Length::Fixed(168.)
            } else {
                Length::Shrink
            }),
            container(
                scrollable(tabs).direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::new().width(1).scroller_width(1)
                ))
            )
            .center_x(Fill),
            container(row![
                self.smart_tip(
                    button(U::Shortcuts.view(16., self.ui.color(T::ImportantText)))
                        .style(button::text)
                        .padding([3, 4])
                        .on_press(Msg::Command(Command::Shortcuts)),
                    "快捷键速查",
                    "F1"
                ),
                collapse
            ])
            .width(if wide { 63. } else { 47. })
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
                .or_else(|| office.map(|p| self.office_groups(p)))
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
                        .height(82)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                    self.ui.rule()
                ])
                .height(height)
                .clip(true),
            );
        }
        self.panel(chrome, T::Toolbar, None, 0., false)
            .width(Fill)
            .into()
    }
}
