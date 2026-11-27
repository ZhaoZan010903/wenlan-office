use super::*;
use crate::ui::{Button, UiTheme};
use iced::{
    Element, Length,
    widget::{Column, Row, Space, column, container, row, scrollable, text_input},
};
use wenlan_model::drawing::ColorToken as T;
type E<'a> = Element<'a, WritingMsg>;
fn card<'a>(ui: &UiTheme, content: Column<'a, WritingMsg>) -> E<'a> {
    let s = ui.panel(T::Card, Some(T::Border), 7., true);
    container(content.spacing(7))
        .padding(11)
        .width(Length::Fill)
        .style(move |_| s)
        .into()
}
fn metric<'a>(ui: &UiTheme, value: impl Into<String>, label: &str) -> E<'a> {
    let s = ui.panel(T::AppShell, None, 4., false);
    container(
        column![
            ui.heading(value, 18.),
            ui.label(label, 11., T::SecondaryText)
        ]
        .spacing(3),
    )
    .width(Length::Fill)
    .padding(7)
    .style(move |_| s)
    .into()
}
impl Writing {
    pub fn toolbar<'a>(&'a self, ui: &'a UiTheme) -> E<'a> {
        let plain = Button::Plain;
        let active = |enabled| if enabled { Button::Active } else { plain };
        let narrow = self.screen_width < 570.;
        let mut tools = Row::new().spacing(3).align_y(iced::Alignment::Center);
        match &self.body {
            Body::Markdown { doc, .. } => {
                let preview = doc.view.mode == Mode::Preview;
                tools = tools.push(ui.action(
                    if preview {
                        "即时预览"
                    } else {
                        "源码视图"
                    },
                    WritingMsg::ToggleMode,
                    Button::Active,
                ));
                if !narrow {
                    tools = tools
                        .push(ui.action(
                            "H1",
                            WritingMsg::InsertBlock(markdown::InsertBlock::Heading(1)),
                            plain,
                        ))
                        .push(ui.action("B", WritingMsg::Mark("**"), plain))
                        .push(ui.action("I", WritingMsg::Mark("*"), plain))
                        .push(ui.action(
                            "代码块",
                            WritingMsg::InsertBlock(markdown::InsertBlock::Code),
                            plain,
                        ))
                        .push(ui.action(
                            "表格",
                            WritingMsg::InsertBlock(markdown::InsertBlock::Table),
                            plain,
                        ))
                        .push(ui.action(
                            "公式",
                            WritingMsg::InsertBlock(markdown::InsertBlock::Math),
                            plain,
                        ))
                        .push(ui.action(
                            "图形",
                            WritingMsg::InsertBlock(markdown::InsertBlock::Diagram),
                            plain,
                        ));
                }
                tools = tools
                    .push(ui.action("专注", WritingMsg::Focus, active(doc.view.focus)))
                    .push(ui.action(
                        "打字机",
                        WritingMsg::Typewriter,
                        active(doc.view.typewriter),
                    ))
                    .push(Space::new().width(Length::Fill))
                    .push(ui.action("导出 PDF", WritingMsg::Export, Button::Outline));
            }
            Body::Text { .. } => {
                tools = tools
                    .push(ui.action("查找替换", WritingMsg::OpenFind, active(self.panel.find)))
                    .push(ui.action("跳行", WritingMsg::OpenGoto, active(self.panel.goto)))
                    .push(ui.action("书签", WritingMsg::Bookmark, plain));
                if !narrow {
                    tools = tools
                        .push(ui.action("上一书签", WritingMsg::NextBookmark(false), plain))
                        .push(ui.action("下一书签", WritingMsg::NextBookmark(true), plain));
                }
            }
        }
        let mut out = column![tools].spacing(4);
        if self.panel.find {
            let mut find = row![
                text_input("查找", &self.panel.query)
                    .id("writing-find")
                    .on_input(WritingMsg::Query)
                    .on_submit(WritingMsg::Search)
                    .width(Length::FillPortion(2)),
                ui.action("查找", WritingMsg::Search, Button::Outline),
                text_input("替换为", &self.panel.replacement)
                    .on_input(WritingMsg::Replacement)
                    .width(Length::FillPortion(2)),
                ui.action("替换", WritingMsg::ReplaceOne, plain),
                ui.action("全部", WritingMsg::ReplaceAll, plain)
            ]
            .spacing(4);
            if !self.panel.hits.is_empty() {
                let next = self
                    .panel
                    .hits
                    .iter()
                    .position(|r| r.start >= self.selected().end)
                    .unwrap_or(0);
                find = find.push(ui.action("下一处", WritingMsg::HitResult(next), plain));
            }
            out = out.push(find.push(ui.action("×", WritingMsg::ClosePanel, plain)));
        }
        if self.panel.goto {
            out = out.push(
                row![
                    text_input("输入行号", &self.panel.number)
                        .id("writing-goto")
                        .on_input(WritingMsg::Goto)
                        .on_submit(WritingMsg::Go)
                        .width(130),
                    ui.action("转到", WritingMsg::Go, Button::Primary),
                    ui.action("关闭", WritingMsg::ClosePanel, plain)
                ]
                .spacing(5),
            );
        }
        if self.job.is_some() {
            out = out.push(
                row![
                    ui.label(self.message.clone(), 12., T::SecondaryText),
                    ui.action("取消", WritingMsg::CancelJob, plain)
                ]
                .spacing(6),
            );
        }
        container(out).width(Length::Fill).padding([4, 6]).into()
    }
    pub fn outline<'a>(&'a self, ui: &'a UiTheme) -> E<'a> {
        let mut out = Column::new().spacing(2);
        match &self.body {
            Body::Markdown { doc, .. } => {
                out = out.push(ui.label("大纲  OUTLINE", 11., T::ImportantText));
                let current = self
                    .headings
                    .iter()
                    .rposition(|h| doc.blocks()[h.block].range.start <= doc.view.head);
                for (idx, h) in self.headings.iter().enumerate() {
                    out = out.push(
                        ui.action(
                            format!(
                                "{}{}",
                                "  ".repeat(h.level.saturating_sub(1).min(4) as usize),
                                h.title
                            ),
                            WritingMsg::JumpHeading(h.block),
                            if current == Some(idx) {
                                Button::Active
                            } else {
                                Button::Plain
                            },
                        )
                        .width(Length::Fill),
                    );
                }
            }
            Body::Text { doc, .. } => {
                out = out.push(ui.label("行书签", 12., T::ImportantText));
                for pos in doc.bookmarks().take(512) {
                    let n = doc.line_at_utf16(pos).unwrap_or(0) + 1;
                    out = out.push(ui.action(
                        format!("第 {n} 行"),
                        WritingMsg::BookmarkLine(n),
                        Button::Plain,
                    ));
                }
            }
        }
        scrollable(out).height(Length::Shrink).into()
    }
    pub fn inspector<'a>(&'a self, ui: &'a UiTheme) -> E<'a> {
        let mut out = Column::new().spacing(12);
        match &self.body {
            Body::Markdown { doc, .. } => {
                let s = &self.stats;
                out = out.push(ui.heading("文档与代码块检查器", 14.)).push(card(
                    ui,
                    column![
                        ui.heading("实时文档统计", 13.),
                        row![
                            metric(ui, s.chinese.to_string(), "中文字数"),
                            metric(ui, s.words.to_string(), "英文词数")
                        ]
                        .spacing(5),
                        row![
                            metric(ui, s.code_lines.to_string(), "代码行数"),
                            metric(ui, format!("{} / {}", s.done, s.tasks), "待办完成 / 总数")
                        ]
                        .spacing(5)
                    ],
                ));
                if let Some(i) = self.fence() {
                    let lang = match &doc.blocks()[i].kind {
                        BlockKind::Fence { language, .. } => language,
                        _ => unreachable!(),
                    };
                    let mut code = column![
                        ui.heading("当前代码块", 13.),
                        ui.action(
                            format!("语言 · {}", if lang.is_empty() { "纯文本" } else { lang }),
                            WritingMsg::LanguagePicker,
                            Button::Outline
                        )
                    ];
                    if self.panel.languages {
                        code = code.push(
                            text_input("搜索 192 种语言", &self.panel.language)
                                .id("writing-language")
                                .on_input(WritingMsg::LanguageQuery),
                        );
                        let mut options = Column::new();
                        for l in markdown::languages::suggestions(&self.panel.language) {
                            options = options.push(
                                ui.action(
                                    l,
                                    WritingMsg::Language(l.into()),
                                    if l == lang {
                                        Button::Active
                                    } else {
                                        Button::Plain
                                    },
                                )
                                .width(Length::Fill),
                            );
                        }
                        code = code.push(scrollable(options).height(145));
                    }
                    code = code
                        .push(
                            row![
                                ui.action(
                                    "软换行",
                                    WritingMsg::ToggleWrap,
                                    if doc.view.soft_wrap {
                                        Button::Active
                                    } else {
                                        Button::Outline
                                    }
                                ),
                                ui.action(
                                    if doc.is_folded(i) { "展开" } else { "折叠" },
                                    WritingMsg::ToggleFold,
                                    Button::Outline
                                )
                            ]
                            .spacing(4),
                        )
                        .push(ui.action("复制纯代码", WritingMsg::CopyCode, Button::Outline));
                    if doc.last_work.highlighted_lines > 0 {
                        code = code.push(ui.label(
                            format!("本次重算 {} 行", doc.last_work.highlighted_lines),
                            11.,
                            T::ImportantText,
                        ));
                    }
                    if let Some(ms) = self.fence_latency() {
                        code = code.push(ui.label(
                            format!("单字编辑 P95 · {ms:.2} ms"),
                            11.,
                            T::ImportantText,
                        ));
                    }
                    out = out.push(card(ui, code));
                }
                if matches!(
                    doc.blocks()
                        .get(doc.block_at(doc.view.head))
                        .map(|b| &b.kind),
                    Some(BlockKind::Table)
                ) {
                    out = out.push(card(
                        ui,
                        column![
                            ui.heading("表格", 13.),
                            row![
                                ui.action(
                                    "左",
                                    WritingMsg::Align(Alignment::Left),
                                    Button::Outline
                                ),
                                ui.action(
                                    "居中",
                                    WritingMsg::Align(Alignment::Center),
                                    Button::Outline
                                ),
                                ui.action(
                                    "右",
                                    WritingMsg::Align(Alignment::Right),
                                    Button::Outline
                                )
                            ]
                            .spacing(3),
                            ui.action("插入行", WritingMsg::InsertRow, Button::Outline)
                        ],
                    ));
                }
                if !self.references.is_empty() {
                    let mut refs = column![ui.heading("引用与脚注", 13.)];
                    for (label, r) in self.references.iter().take(80) {
                        refs = refs.push(ui.action(
                            format!("[{label}] · {} 处", r.uses.len()),
                            WritingMsg::JumpRef(label.clone(), None),
                            Button::Plain,
                        ));
                        let mut uses = Row::new().spacing(3);
                        for idx in 0..r.uses.len().min(4) {
                            uses = uses.push(ui.action(
                                format!("↩ {}", idx + 1),
                                WritingMsg::JumpRef(label.clone(), Some(idx)),
                                Button::Outline,
                            ));
                        }
                        refs = refs.push(uses);
                    }
                    out = out.push(card(ui, refs));
                }
            }
            Body::Text { doc, .. } => {
                let f = doc.format();
                out = out.push(ui.heading("文本检查器", 14.));
                let mut formats = column![ui.heading("文本编码", 13.)];
                let mut encs = Row::new().spacing(3);
                for (i, enc) in [
                    TextEncoding::Utf8,
                    TextEncoding::Gbk,
                    TextEncoding::Gb18030,
                    TextEncoding::Utf16Le,
                    TextEncoding::Utf16Be,
                ]
                .into_iter()
                .enumerate()
                {
                    encs = encs.push(ui.action(
                        encoding_name(enc),
                        WritingMsg::Encoding(enc),
                        if enc == f.encoding {
                            Button::Active
                        } else {
                            Button::Plain
                        },
                    ));
                    if i == 1 || i == 2 {
                        formats = formats.push(encs);
                        encs = Row::new().spacing(3);
                    }
                }
                formats = formats.push(encs).push(ui.action(
                    format!("BOM · {}", if f.bom { "有" } else { "无" }),
                    WritingMsg::Bom,
                    Button::Outline,
                ));
                out = out.push(card(ui, formats));
                let mut ends = Row::new().spacing(3);
                for e in [LineEnding::CrLf, LineEnding::Lf, LineEnding::Cr] {
                    ends = ends.push(ui.action(
                        ending_name(e),
                        WritingMsg::Ending(e),
                        if !f.mixed_endings && f.preferred_ending == e {
                            Button::Active
                        } else {
                            Button::Plain
                        },
                    ));
                }
                out = out.push(card(
                    ui,
                    column![
                        ui.heading("统一行尾", 13.),
                        ui.label(
                            if f.mixed_endings {
                                "当前为混合行尾"
                            } else {
                                "当前为统一行尾"
                            },
                            12.,
                            T::SecondaryText
                        ),
                        ends
                    ],
                ));
                let mut lines = column![ui.heading("行处理", 13.)];
                for pairs in [
                    [
                        ("复制行", LineCommand::Duplicate),
                        ("去尾空白", LineCommand::TrimEnd),
                    ],
                    [
                        ("上移", LineCommand::MoveUp),
                        ("下移", LineCommand::MoveDown),
                    ],
                    [("排序", LineCommand::Sort), ("去重", LineCommand::Unique)],
                    [("大写", LineCommand::Upper), ("小写", LineCommand::Lower)],
                ] {
                    let mut actions = Row::new().spacing(3);
                    for (label, cmd) in pairs {
                        actions =
                            actions.push(ui.action(label, WritingMsg::Line(cmd), Button::Outline));
                    }
                    lines = lines.push(actions);
                }
                out = out.push(card(ui, lines));
            }
        }
        scrollable(container(out).padding(9).width(Length::Fill)).into()
    }
}
