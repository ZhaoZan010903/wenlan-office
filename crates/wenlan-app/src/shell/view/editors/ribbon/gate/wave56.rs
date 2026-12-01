use super::*;
use iced::widget::column;
use wenlan_app::{
    office::{
        SlideAlign,
        workbook::{Tool, ViewFlag as V, WorkAction as A},
    },
    ui::wps_menus as menus,
};
use wenlan_ooxml::{objects::ChartKind as C, pptx::SlideChartKind as P, xlsx::SparklineKind as K};

impl Shell {
    fn sheet_msg(&self, c: S) -> Msg {
        Msg::Office(self.active, O::Sheet(SheetEvent::Cmd(c)))
    }
    fn act_sheet(&self, a: A) -> Msg {
        self.sheet_msg(S::Work(a))
    }
    fn word_msg(&self, c: W) -> Msg {
        Msg::Office(self.active, O::Word(WordEvent::Cmd(c)))
    }
    fn slide_msg(&self, c: Ppt) -> Msg {
        Msg::Office(self.active, O::Slide(SlideEvent::Cmd(c)))
    }
    fn tight_group<'a>(
        &'a self,
        label: &'static str,
        items: impl IntoIterator<Item = (U, &'static str, Msg)>,
    ) -> E<'a> {
        let items = items.into_iter().collect::<Vec<_>>();
        let mut r = Row::new().spacing(3);
        for pair in items.chunks(2) {
            let mut col = iced::widget::Column::new().spacing(1);
            for (icon, name, msg) in pair {
                col = col.push(self.ribbon_button(*icon, name, msg.clone(), false));
            }
            r = r.push(col);
        }
        wps_group(&self.ui, label, r, true)
    }
    fn dropdown<'a>(
        &'a self,
        p: &Preview,
        kind: Menu,
        icon: U,
        label: &'static str,
        body: impl FnOnce() -> E<'a>,
    ) -> E<'a> {
        let anchor = self.ribbon_button(
            icon,
            label,
            Msg::Office(self.active, O::Ribbon(R::Open(kind))),
            false,
        );
        let content = if p.ribbon.menu == Some(kind) {
            body()
        } else {
            Space::new().into()
        };
        self.menu_anchor(p, kind, anchor, content)
    }
    fn options<'a>(&'a self, items: impl IntoIterator<Item = (&'static str, Msg)>) -> E<'a> {
        let mut c = iced::widget::Column::new().padding(6).spacing(2);
        for (name, msg) in items {
            c = c.push(
                self.ui
                    .action(name, msg, wenlan_app::ui::Button::Plain)
                    .width(Fill),
            );
        }
        c.width(148).into()
    }
    fn check56<'a>(&'a self, label: &'static str, msg: Msg) -> E<'a> {
        ribbon_checkbox(
            &self.ui,
            label,
            self.ribbon_active(&msg),
            self.tab().token(),
            msg,
        )
    }
    fn eye_check(&self) -> E<'_> {
        use crate::shell::desktop::{AppTheme, Preference};
        let on = self.desktop.prefs.app_theme == AppTheme::Warm;
        ribbon_checkbox(
            &self.ui,
            "护眼模式",
            on,
            self.tab().token(),
            Msg::Preference(Preference::Theme(if on {
                AppTheme::Light
            } else {
                AppTheme::Warm
            })),
        )
    }
    pub(super) fn excel_home_tail<'a>(
        &'a self,
        p: &'a Preview,
        core: Row<'a, Msg>,
        editing: E<'a>,
    ) -> Row<'a, Msg> {
        let id = self.active;
        let row_opts = || {
            self.options([
                (
                    "插入行",
                    self.sheet_msg(S::Axis {
                        column: false,
                        insert: true,
                    }),
                ),
                (
                    "删除行",
                    self.sheet_msg(S::Axis {
                        column: false,
                        insert: false,
                    }),
                ),
                (
                    "插入列",
                    self.sheet_msg(S::Axis {
                        column: true,
                        insert: true,
                    }),
                ),
                (
                    "删除列",
                    self.sheet_msg(S::Axis {
                        column: true,
                        insert: false,
                    }),
                ),
                ("最适列宽", self.act_sheet(A::AutoWidth)),
            ])
        };
        let sheets = || {
            self.options([
                ("新建工作表", self.sheet_msg(S::Add)),
                ("复制工作表", self.act_sheet(A::Duplicate)),
                ("重命名工作表", self.sheet_msg(S::Rename)),
                ("删除工作表", self.sheet_msg(S::Delete)),
            ])
        };
        let styles = || {
            menus::cell_style_picker(&self.ui, move |preset| {
                let i = menus::CELL_STYLE_PRESETS
                    .iter()
                    .position(|s| s.id == preset.id)
                    .unwrap_or(0);
                Msg::Office(id, O::Sheet(SheetEvent::Cmd(S::Preset(i))))
            })
        };
        if self.width < 960. {
            let tail = self.dropdown(p, Menu::ExtraHome, U::OverflowMore, "更多", || {
                column![
                    editing,
                    row![row_opts(), sheets()],
                    self.ribbon_button(
                        U::ConditionalFormat,
                        "负数条件格式",
                        self.act_sheet(A::Condition),
                        false
                    ),
                    widget_scroll(styles())
                ]
                .spacing(3)
                .into()
            });
            return core.push(wps_group(&self.ui, "更多", tail, false));
        }
        core.push(wps_group(
            &self.ui,
            "单元格",
            column![
                self.dropdown(p, Menu::Cells, U::InsertRow, "行和列", row_opts),
                self.dropdown(p, Menu::Sheets, U::SheetAdd, "工作表", sheets)
            ],
            true,
        ))
        .push(wps_group(
            &self.ui,
            "样式",
            column![
                self.dropdown(p, Menu::Styles, U::CellStyles, "单元格样式", styles),
                self.ribbon_button(
                    U::ConditionalFormat,
                    "负数条件格式",
                    self.act_sheet(A::Condition),
                    false
                )
            ],
            true,
        ))
        .push(editing)
    }
    fn dimensions56<'a>(&'a self, p: &Preview, word: bool) -> E<'a> {
        let id = self.active;
        let margins = self.dropdown(p, Menu::Margins, U::Margins, "页边距", || {
            menus::choice_menu(
                &self.ui,
                menus::MARGIN_PRESET_CHOICES,
                None,
                222.,
                move |(v, h)| {
                    Msg::Office(
                        id,
                        if word {
                            O::Word(WordEvent::Cmd(W::MarginsMm(v, h)))
                        } else {
                            O::Sheet(SheetEvent::Cmd(S::Work(A::Margins(v, h))))
                        },
                    )
                },
            )
        });
        let paper = self.dropdown(p, Menu::Paper, U::PageSize, "纸张大小", || {
            menus::choice_menu(
                &self.ui,
                menus::PAPER_SIZE_CHOICES,
                None,
                206.,
                move |(w, h)| {
                    Msg::Office(
                        id,
                        if word {
                            O::Word(WordEvent::Cmd(W::PaperMm(w, h)))
                        } else {
                            O::Sheet(SheetEvent::Cmd(S::Work(A::Paper(w, h))))
                        },
                    )
                },
            )
        });
        wps_group(
            &self.ui,
            "页面设置",
            row![
                column![margins, paper],
                column![
                    self.ribbon_button(
                        U::Orientation,
                        "纵向",
                        if word {
                            self.word_msg(W::Landscape(false))
                        } else {
                            self.act_sheet(A::Landscape(false))
                        },
                        false
                    ),
                    self.ribbon_button(
                        U::WidePage,
                        "横向",
                        if word {
                            self.word_msg(W::Landscape(true))
                        } else {
                            self.act_sheet(A::Landscape(true))
                        },
                        false
                    )
                ]
            ]
            .spacing(4),
            true,
        )
    }
    pub(in crate::shell::view::editors::ribbon) fn sheet_workspace<'a>(
        &'a self,
        p: &'a Preview,
    ) -> Row<'a, Msg> {
        let id = self.active;
        let ui = &self.ui;
        let row = Row::new().align_y(Alignment::Center);
        let a = |c| self.act_sheet(c);
        match p.ribbon_tab {
            1 => row
                .push(self.tight_group(
                    "图表",
                    [
                        (U::ChartBar, "柱形图", a(A::Chart(C::Column))),
                        (U::ChartBar, "条形图", a(A::Chart(C::Bar))),
                        (U::ChartLine, "折线图", a(A::Chart(C::Line))),
                        (U::ChartPie, "饼图", a(A::Chart(C::Pie))),
                    ],
                ))
                .push(self.tight_group(
                    "迷你图",
                    [
                        (U::Sparkline, "折线迷你图", a(A::Open(Tool::Spark(K::Line)))),
                        (
                            U::Sparkline,
                            "柱形迷你图",
                            a(A::Open(Tool::Spark(K::Column))),
                        ),
                    ],
                ))
                .push(self.tight_group(
                    "表格与链接",
                    [
                        (U::Table, "表格", a(A::Table)),
                        (U::PivotTable, "数据透视表", a(A::Open(Tool::Pivot))),
                        (U::Link, "超链接", a(A::Open(Tool::Link))),
                    ],
                )),
            2 => row
                .push(wps_group(
                    ui,
                    "主题",
                    self.dropdown(
                        p,
                        Menu::ThemeScheme,
                        U::SlideTheme,
                        "主题色方案",
                        || {
                            menus::theme_scheme_menu(ui, p.workbook_theme(), move |t| {
                                let n = menus::WORKBOOK_THEME_PRESETS
                                    .iter()
                                    .position(|v| v.id == t.id)
                                    .unwrap_or(0);
                                Msg::Office(id, O::Sheet(SheetEvent::Cmd(S::Work(A::Theme(n)))))
                            })
                        },
                    ),
                    true,
                ))
                .push(self.dimensions56(p, false))
                .push(self.tight_group(
                    "打印范围",
                    [
                        (U::PrintArea, "设置打印区域", a(A::PrintArea(true))),
                        (U::ClearFormat, "清除打印区域", a(A::PrintArea(false))),
                        (U::FitOnePage, "缩放到一页", a(A::Fit)),
                    ],
                ))
                .push(wps_group(
                    ui,
                    "打印选项",
                    column![
                        self.check56("打印网格线", a(A::PrintLines)),
                        self.check56("打印行号列标", a(A::PrintHeaders))
                    ],
                    true,
                ))
                .push(self.tight_group(
                    "输出",
                    [
                        (U::Print, "打印", Msg::Command(Command::Print)),
                        (U::ExportPdf, "导出 PDF", Msg::Office(id, O::ExportPdf)),
                    ],
                )),
            3 => {
                let mut cat = Row::new().spacing(3);
                for (pair, chunk) in menus::FUNCTION_CATEGORIES.chunks(2).enumerate() {
                    let mut col = iced::widget::Column::new();
                    for (offset, c) in chunk.iter().enumerate() {
                        let i = pair * 2 + offset;
                        col = col.push(self.dropdown(
                            p,
                            Menu::Category(i),
                            U::FunctionLibrary,
                            c.label,
                            || {
                                menus::function_category_menu(ui, c, move |entry| {
                                    Msg::Office(id, O::Sheet(SheetEvent::Template(entry.template)))
                                })
                            },
                        ));
                    }
                    cat = cat.push(col);
                }
                row.push(wps_group(ui, "函数分类", cat, true))
                    .push(self.tight_group(
                        "名称与计算",
                        [
                            (U::NameManager, "名称管理器", a(A::Open(Tool::Name))),
                            (U::ShowFormulas, "显示公式", a(A::View(V::Formulas))),
                            (U::Recalculate, "立即重算", self.sheet_msg(S::Recalculate)),
                        ],
                    ))
            }
            4 => row
                .push(self.tight_group(
                    "排序与筛选",
                    [
                        (U::SortAscending, "自定义排序", a(A::Open(Tool::Sort))),
                        (U::Filter, "启用筛选", a(A::AutoFilter)),
                        (U::ChevronDown, "列值筛选", a(A::FilterList)),
                    ],
                ))
                .push(self.tight_group(
                    "数据工具",
                    [
                        (
                            U::RemoveDuplicates,
                            "删除重复项",
                            a(A::Open(Tool::Deduplicate)),
                        ),
                        (U::TextToColumns, "分列", a(A::Open(Tool::Split))),
                        (
                            U::DataValidation,
                            "数据有效性",
                            a(A::Open(Tool::Validation)),
                        ),
                    ],
                ))
                .push(self.tight_group(
                    "数据分析",
                    [
                        (U::PivotTable, "数据透视表", a(A::Open(Tool::Pivot))),
                        (U::Statistics, "分析窗格", self.sheet_msg(S::Inspect)),
                    ],
                ))
                .push(self.tight_group(
                    "数据交换",
                    [
                        (U::ImportCsv, "导入 CSV", Msg::Office(id, O::ImportCsv)),
                        (
                            U::ExportCsv,
                            "导出 CSV",
                            Msg::Office(id, O::ExportCsv(true)),
                        ),
                    ],
                )),
            5 => row
                .push(self.tight_group(
                    "批注",
                    [
                        (U::CommentAdd, "新建或编辑批注", a(A::Open(Tool::Note))),
                        (U::CommentDelete, "删除批注", a(A::DeleteNote)),
                        (U::Previous, "上一条批注", a(A::NextNote(false))),
                        (U::Next, "下一条批注", a(A::NextNote(true))),
                    ],
                ))
                .push(wps_group(
                    ui,
                    "保护",
                    self.check56("保护工作表", a(A::Protect)),
                    false,
                )),
            _ => row
                .push(self.tight_group(
                    "工作簿视图",
                    [
                        (U::Table, "普通", a(A::PagePreview(false))),
                        (U::PageBreakPreview, "分页预览", a(A::PagePreview(true))),
                    ],
                ))
                .push(wps_group(
                    ui,
                    "显示",
                    row![
                        column![
                            self.check56("编辑栏", a(A::View(V::FormulaBar))),
                            self.check56("网格线", a(A::View(V::Gridlines)))
                        ],
                        column![
                            self.check56("行号列标", a(A::View(V::Headings))),
                            self.check56("显示分页符", a(A::View(V::Breaks)))
                        ]
                    ]
                    .spacing(8),
                    true,
                ))
                .push(wps_group(
                    ui,
                    "阅读",
                    column![
                        self.eye_check(),
                        self.check56("聚光灯", self.sheet_msg(S::Spotlight))
                    ],
                    true,
                ))
                .push(self.tight_group(
                    "窗口",
                    [
                        (U::FreezeRow, "冻结首行", self.sheet_msg(S::FreezeRow)),
                        (U::FreezeColumn, "冻结首列", self.sheet_msg(S::FreezeColumn)),
                        (U::FreezePane, "冻结至当前格", a(A::FreezeHere)),
                        (U::ZoomIn, "100%", a(A::Zoom100)),
                    ],
                )),
        }
    }
    pub(in crate::shell::view::editors::ribbon) fn word_workspace<'a>(
        &'a self,
        p: &'a Preview,
    ) -> Row<'a, Msg> {
        let row = Row::new().align_y(Alignment::Center);
        let ui = &self.ui;
        let id = self.active;
        let msg = |c| self.word_msg(c);
        if p.ribbon_tab == 1 {
            return row.push(self.tight_group(
                "插入",
                [
                    (U::Table, "表格", msg(W::Table)),
                    (U::Image, "图片", msg(W::Picture)),
                    (U::HeaderFooter, "页眉页脚", msg(W::HeaderFooter)),
                    (U::PageBreak, "分页符", msg(W::PageBreak)),
                    (U::Formula, "公式", msg(W::Equation)),
                ],
            ));
        }
        if p.ribbon_tab == 2 {
            return row.push(self.dimensions56(p, true)).push(wps_group(
                ui,
                "页面布局",
                self.dropdown(p, Menu::Columns, U::ColumnsLayout, "分栏", || {
                    self.options([("单栏", msg(W::Columns(1))), ("双栏", msg(W::Columns(2)))])
                }),
                true,
            ));
        }
        if p.ribbon_tab == 3 {
            return row
                .push(wps_group(
                    ui,
                    "显示",
                    column![
                        self.check56("标尺", msg(W::Ruler)),
                        self.check56("导航大纲", msg(W::Outline))
                    ],
                    true,
                ))
                .push(wps_group(ui, "阅读", self.eye_check(), true))
                .push(self.tight_group(
                    "缩放",
                    [
                        (U::PageWidth, "页宽", msg(W::FitPage(false))),
                        (U::FitPage, "整页", msg(W::FitPage(true))),
                    ],
                ))
                .push(self.tight_group(
                    "输出",
                    [
                        (U::Print, "打印", Msg::Command(Command::Print)),
                        (U::ExportPdf, "导出 PDF", Msg::Office(id, O::ExportPdf)),
                    ],
                ));
        }
        let b = |i, l, c| self.gate_button(i, l, msg(c));
        let fonts = ["微软雅黑", "宋体", "等线", "黑体", "仿宋", "Arial", "Aptos"];
        let current = p.word_font();
        let font = pick_list(
            fonts,
            current
                .as_ref()
                .and_then(|(f, _)| fonts.iter().copied().find(|v| *v == f)),
            move |v| Msg::Office(id, O::Word(WordEvent::Cmd(W::Font(v.into())))),
        )
        .placeholder("字体")
        .width(82)
        .text_size(11)
        .padding([2, 3]);
        let sizes = pick_list(
            [9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 36],
            current.map(|(_, n)| n),
            move |n| Msg::Office(id, O::Word(WordEvent::Cmd(W::Size(n)))),
        )
        .placeholder("字号")
        .width(57)
        .text_size(11)
        .padding([2, 3]);
        let row = row
            .push(wps_group(
                ui,
                "剪贴板",
                column![
                    row![
                        self.gate_button(U::Paste, "粘贴", Msg::Command(Command::Paste)),
                        b(U::FormatPainter, "格式刷", W::Painter)
                    ],
                    row![
                        self.gate_button(U::Cut, "剪切", Msg::Command(Command::Cut)),
                        self.gate_button(U::Copy, "复制", Msg::Command(Command::Copy))
                    ]
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "字体",
                column![
                    row![
                        font,
                        sizes,
                        b(U::FontIncrease, "增大字号", W::Grow(true)),
                        b(U::FontDecrease, "减小字号", W::Grow(false))
                    ],
                    row![
                        b(U::Bold, "加粗", W::Bold),
                        b(U::Italic, "斜体", W::Italic),
                        b(U::Underline, "下划线", W::Underline),
                        b(U::Strikethrough, "删除线", W::Strike),
                        self.color_control(p, Menu::Font),
                        self.color_control(p, Menu::Fill),
                        b(U::ClearFormat, "清除格式", W::ClearStyle)
                    ]
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "段落",
                column![
                    row![
                        b(U::AlignLeft, "左对齐", W::Align("left")),
                        b(U::AlignCenter, "居中", W::Align("center")),
                        b(U::AlignRight, "右对齐", W::Align("right")),
                        b(U::Justify, "两端对齐", W::Align("both")),
                        self.dropdown(p, Menu::Spacing, U::LineSpacing, "行距", || {
                            menus::choice_menu(
                                ui,
                                menus::LINE_SPACING_CHOICES,
                                None,
                                184.,
                                move |v| {
                                    Msg::Office(
                                        id,
                                        O::Word(WordEvent::Cmd(W::LineSpacing(
                                            (u32::from(v) * 240 / 100) as u16,
                                        ))),
                                    )
                                },
                            )
                        })
                    ],
                    row![
                        b(U::IndentDecrease, "减少缩进", W::Indent(false)),
                        b(U::IndentIncrease, "增加缩进", W::Indent(true)),
                        b(U::OrderedList, "编号", W::List(true)),
                        b(U::UnorderedList, "项目符号", W::List(false))
                    ]
                ],
                true,
            ));
        let styles = || {
            menus::word_style_strip(ui, p.word_style_id(), T::FileWord, move |s| {
                let n = menus::WORD_STYLE_PRESETS
                    .iter()
                    .position(|v| v.id == s.id)
                    .unwrap_or(0);
                Msg::Office(id, O::Word(WordEvent::Cmd(W::Style(n as u8))))
            })
        };
        let find = || {
            self.tight_group(
                "编辑",
                [
                    (
                        U::Find,
                        "查找",
                        Msg::Office(id, O::Find(FindEvent::Open(false))),
                    ),
                    (
                        U::Replace,
                        "替换",
                        Msg::Office(id, O::Find(FindEvent::Open(true))),
                    ),
                ],
            )
        };
        let row = if self.width < 960. {
            row.push(wps_group(
                ui,
                "更多",
                self.dropdown(p, Menu::ExtraHome, U::OverflowMore, "更多", || {
                    column![styles(), find()].into()
                }),
                false,
            ))
        } else {
            row.push(wps_group(ui, "样式", styles(), true)).push(find())
        };
        if p.in_table() {
            row.push(self.tight_group(
                "表格工具",
                [
                    (U::InsertRow, "插入行", msg(W::TableRow(true))),
                    (U::InsertColumn, "插入列", msg(W::TableColumn(true))),
                    (U::DeleteRow, "删除行", msg(W::TableRow(false))),
                    (U::DeleteColumn, "删除列", msg(W::TableColumn(false))),
                ],
            ))
        } else {
            row
        }
    }
    pub(in crate::shell::view::editors::ribbon) fn slides_workspace<'a>(
        &'a self,
        p: &'a Preview,
    ) -> Row<'a, Msg> {
        let send = |c| self.slide_msg(c);
        let r = Row::new().align_y(Alignment::Center);
        match p.ribbon_tab {
            0 | 1 => {
                let row = if p.ribbon_tab == 0 {
                    self.slide_wps_home(p)
                } else {
                    r.push(self.tight_group(
                        "插入",
                        [
                            (U::SlideNew, "新幻灯片", send(Ppt::New)),
                            (U::Table, "表格", send(Ppt::Table)),
                            (U::TextBox, "文本框", send(Ppt::TextBox)),
                        ],
                    ))
                    .push(wps_group(
                        &self.ui,
                        "形状库",
                        self.slide_shape_gallery(p),
                        true,
                    ))
                };
                row.push(self.tight_group(
                    "图表",
                    [
                        (U::ChartBar, "柱形图", send(Ppt::InsertChart(P::Column))),
                        (U::ChartLine, "折线图", send(Ppt::InsertChart(P::Line))),
                        (U::ChartPie, "饼图", send(Ppt::InsertChart(P::Pie))),
                    ],
                ))
                .push(wps_group(
                    &self.ui,
                    "排列",
                    row![
                        self.dropdown(p, Menu::AlignObjects, U::AlignObjects, "对齐", || self
                            .options(
                                [
                                    ("左对齐", SlideAlign::Left),
                                    ("水平居中", SlideAlign::CenterH),
                                    ("右对齐", SlideAlign::Right),
                                    ("顶端对齐", SlideAlign::Top),
                                    ("垂直居中", SlideAlign::MiddleV),
                                    ("底端对齐", SlideAlign::Bottom)
                                ]
                                .map(|(n, a)| (n, send(Ppt::Align(a))))
                            )),
                        column![
                            self.ribbon_button(
                                U::BringFront,
                                "置于顶层",
                                send(Ppt::ZOrder(true)),
                                false
                            ),
                            self.ribbon_button(
                                U::SendBack,
                                "置于底层",
                                send(Ppt::ZOrder(false)),
                                false
                            )
                        ]
                    ],
                    false,
                ))
            }
            3 => r.push(self.tight_group(
                "切换效果",
                [
                    (
                        U::Transition,
                        "直接切换",
                        send(Ppt::Transition(false, None)),
                    ),
                    (U::Transition, "淡入", send(Ppt::Transition(true, None))),
                    (U::Next, "5 秒换页", send(Ppt::Transition(true, Some(5000)))),
                ],
            )),
            4 => {
                use wenlan_app::office::Animation as Anim;
                r.push(self.tight_group(
                    "对象动画",
                    [
                        (U::Animation, "出现", send(Ppt::Animate(Some(Anim::Appear)))),
                        (U::Animation, "淡入", send(Ppt::Animate(Some(Anim::Fade)))),
                        (U::MoveNext, "飞入", send(Ppt::Animate(Some(Anim::FlyIn)))),
                        (U::ClearFormat, "清除动画", send(Ppt::Animate(None))),
                    ],
                ))
            }
            _ => r.push(self.tight_group(
                "开始放映",
                [
                    (U::SlideShow, "从头开始", send(Ppt::Show(true))),
                    (U::SlideShowCurrent, "从当前页", send(Ppt::Show(false))),
                    (U::SpeakerNotes, "演讲者备注", send(Ppt::Notes)),
                ],
            )),
        }
    }
}
fn widget_scroll(e: E<'_>) -> E<'_> {
    iced::widget::scrollable(e).height(220).into()
}
