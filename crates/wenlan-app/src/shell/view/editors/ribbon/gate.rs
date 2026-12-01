use super::*;
mod picker_surface;
use iced::widget::{column, pick_list};
use wenlan_app::office::{
    FindEvent, RibbonEvent as R, RibbonMenu as Menu, SheetCmd as S, SheetEvent, SlideCmd as Ppt,
    SlideEvent, WordCmd as W, WordEvent, workbook::Edges,
};
use wenlan_app::ui::{
    color_picker::{self, ColorPickerMode, SwatchColor},
    popover::popover,
    ribbon_kit::{icon_toggle, ribbon_checkbox, split_button, wps_group},
};
use wenlan_calc::style::{NumberFormat, Vertical};

impl Shell {
    fn gate_button<'a>(&'a self, icon: U, label: &'static str, msg: Msg) -> E<'a> {
        let b = icon_toggle(
            &self.ui,
            icon,
            self.ribbon_active(&msg),
            self.tab().token(),
            true,
            msg,
        );
        self.smart_tip(b, label, "")
    }
    fn menu_anchor<'a>(&'a self, p: &Preview, kind: Menu, anchor: E<'a>, body: E<'a>) -> E<'a> {
        popover(
            &self.ui,
            anchor,
            body,
            p.ribbon.menu == Some(kind),
            Msg::Office(self.active, O::Ribbon(R::Close)),
        )
        .gap(4.)
        .ime_composing(self.composing)
        .into()
    }
    fn color_control<'a>(&'a self, p: &'a Preview, kind: Menu) -> E<'a> {
        let id = self.active;
        let send = move |e| Msg::Office(id, O::Ribbon(e));
        let opened = p.ribbon.menu == Some(kind);
        let fill = matches!(kind, Menu::Fill | Menu::SlideBackground);
        let color = p.current_swatch(kind);
        let icon = match kind {
            Menu::SlideBackground => U::SlideTheme,
            Menu::Fill if p.format() == FileFormat::Docx => U::Highlight,
            Menu::Fill => U::FillColor,
            Menu::Font if p.format() == FileFormat::Pptx => U::BorderAll,
            _ => U::FontColor,
        };
        let last = p.repeat_color(kind);
        let anchor = split_button(
            &self.ui,
            icon,
            last.preview_rgb(),
            opened,
            self.tab().token(),
            send(R::Repeat(kind)),
            send(R::Open(kind)),
        );
        let body = if opened {
            let name = match color {
                SwatchColor::Auto => "自动".into(),
                SwatchColor::None => "无填充".into(),
                SwatchColor::Rgb([r, g, b]) => format!("RGB #{r:02X}{g:02X}{b:02X}"),
                SwatchColor::Theme {
                    slot, tint_milli, ..
                } => format!(
                    "主题色 {} · 色阶 {:+.0}%",
                    slot + 1,
                    f64::from(tint_milli) / 10.
                ),
            };
            // 5A accepts RGB for selection decoration. For duplicate previews show the exact identity
            // in the header and focus the correct semantic swatch when the picker opens.
            let rgb = color.preview_rgb().filter(|rgb| {
                (0..color_picker::TOTAL_SWATCHES)
                    .filter_map(|i| p.ribbon.palette.swatch_at_index(i))
                    .filter(|s| s.preview_rgb() == Some(*rgb))
                    .take(2)
                    .count()
                    == 1
            });
            column![
                container(
                    self.ui
                        .label(format!("当前 · {name}"), 11., T::SecondaryText)
                )
                .padding([4, 10]),
                picker_surface::surface(color_picker::view(
                    &self.ui,
                    if fill {
                        ColorPickerMode::Fill
                    } else {
                        ColorPickerMode::Font
                    },
                    &p.ribbon.palette,
                    rgb,
                    p.ribbon.focus,
                    &p.ribbon.hex,
                    move |c| send(R::Pick(kind, c)),
                    move |h| send(R::Hex(h)),
                    send(R::ApplyHex)
                ))
            ]
            .into()
        } else {
            Space::new().into()
        };
        self.menu_anchor(p, kind, anchor, body)
    }
    fn border_control<'a>(&'a self, p: &Preview) -> E<'a> {
        let id = self.active;
        let open = p.ribbon.menu == Some(Menu::Borders);
        let send = move |c| Msg::Office(id, O::Sheet(SheetEvent::Cmd(S::Edges(c))));
        let anchor = split_button(
            &self.ui,
            U::BorderAll,
            None,
            open,
            self.tab().token(),
            send(Edges::All),
            Msg::Office(id, O::Ribbon(R::Open(Menu::Borders))),
        );
        let mut options = column![].padding(5).spacing(2);
        for (label, edges) in [
            ("外侧框线", Edges::Outline),
            ("所有框线", Edges::All),
            ("下框线", Edges::Bottom),
            ("双底线", Edges::DoubleBottom),
            ("无框线", Edges::None),
        ] {
            options = options.push(
                self.ui
                    .action(label, send(edges), wenlan_app::ui::Button::Plain)
                    .width(Fill),
            );
        }
        self.menu_anchor(
            p,
            Menu::Borders,
            anchor,
            container(options).width(124).into(),
        )
    }
    pub(super) fn excel_home<'a>(&'a self, p: &'a Preview) -> Row<'a, Msg> {
        let id = self.active;
        let ui = &self.ui;
        let send = move |c| Msg::Office(id, O::Sheet(SheetEvent::Cmd(c)));
        let b = |icon, label, c| self.gate_button(icon, label, send(c));
        let styled = p.sheet_style();
        let fonts = [
            "宋体",
            "微软雅黑",
            "等线",
            "黑体",
            "仿宋",
            "Calibri",
            "Arial",
            "Aptos",
        ];
        let font = styled
            .and_then(|x| x.style.font.as_deref())
            .unwrap_or("等线");
        let size = styled.and_then(|x| x.style.size).unwrap_or(11.);
        let font_name = pick_list(
            fonts,
            fonts.iter().copied().find(|&f| f == font),
            move |v| send(S::Font(v)),
        )
        .placeholder(font)
        .text_size(11)
        .padding([2, 3])
        .width(90);
        let sizes = [
            8u16, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 48, 72,
        ];
        let font_size = pick_list(
            sizes,
            sizes.iter().copied().find(|&s| f64::from(s) == size),
            move |s| send(S::Size(s)),
        )
        .placeholder(size.to_string())
        .text_size(11)
        .padding([2, 3])
        .width(53);
        let num = [
            ("常规", NumberFormat::General),
            ("数值", NumberFormat::Number),
            ("货币", NumberFormat::Currency),
            ("百分比", NumberFormat::Percent),
            ("千分位", NumberFormat::GroupedDecimal),
            ("科学记数", NumberFormat::Scientific),
        ];
        let unit = styled
            .and_then(|x| x.style.number)
            .unwrap_or(NumberFormat::General);
        let formats = pick_list(
            num.map(|(n, _)| n),
            num.iter().find(|(_, u)| *u == unit).map(|(s, _)| *s),
            move |s| {
                send(S::Number(
                    num.iter()
                        .find(|(n, _)| *n == s)
                        .map_or(NumberFormat::General, |v| v.1),
                ))
            },
        )
        .placeholder("自定义")
        .text_size(11)
        .padding([2, 4])
        .width(101);
        Row::new()
            .align_y(Alignment::Center)
            .push(wps_group(
                ui,
                "剪贴板",
                column![
                    row![
                        self.gate_button(U::Paste, "粘贴", Msg::Command(Command::Paste)),
                        b(U::FormatPainter, "格式刷，再次激活可连续使用", S::Painter)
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
                        font_name,
                        font_size,
                        b(U::FontIncrease, "增大字号", S::Grow(true)),
                        b(U::FontDecrease, "减小字号", S::Grow(false))
                    ]
                    .spacing(2),
                    row![
                        b(U::Bold, "加粗", S::Bold),
                        b(U::Italic, "倾斜", S::Italic),
                        b(U::Underline, "下划线", S::Underline),
                        b(U::Strikethrough, "删除线", S::Strike),
                        self.border_control(p),
                        self.color_control(p, Menu::Fill),
                        self.color_control(p, Menu::Font),
                        b(U::ClearFormat, "清除格式", S::ClearStyle)
                    ]
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "对齐",
                column![
                    row![
                        b(U::AlignTop, "顶端对齐", S::Vertical(Vertical::Top)),
                        b(U::AlignMiddle, "垂直居中", S::Vertical(Vertical::Center)),
                        b(U::AlignBottom, "底端对齐", S::Vertical(Vertical::Bottom)),
                        b(U::IndentDecrease, "减少缩进", S::Indent(false)),
                        b(U::IndentIncrease, "增加缩进", S::Indent(true))
                    ],
                    row![
                        b(U::AlignLeft, "左对齐", S::Left),
                        b(U::AlignCenter, "居中", S::Center),
                        b(U::AlignRight, "右对齐", S::Right),
                        b(U::Wrap, "自动换行", S::Wrap),
                        b(U::MergeCells, "合并居中", S::Merge)
                    ]
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "数字",
                column![
                    formats,
                    row![
                        b(U::Currency, "货币", S::Currency),
                        b(U::Percent, "百分比", S::Percent),
                        b(
                            U::ThousandsSep,
                            "千分位",
                            S::Number(NumberFormat::GroupedDecimal)
                        ),
                        b(U::DecimalIncrease, "增加小数位", S::MoreDecimal),
                        b(U::DecimalDecrease, "减少小数位", S::LessDecimal)
                    ]
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "编辑与视图",
                column![
                    row![
                        b(U::AutoSum, "自动求和", S::Sum),
                        b(U::SortAscending, "升序", S::SortUp),
                        b(U::SortDescending, "降序", S::SortDown),
                        b(U::Filter, "筛选", S::Filter),
                        b(U::FreezeRow, "冻结首行", S::FreezeRow)
                    ],
                    row![
                        b(U::Spotlight, "聚光灯 · 高亮行列", S::Spotlight),
                        self.gate_button(
                            U::Find,
                            "查找",
                            Msg::Office(id, O::Find(FindEvent::Open(false)))
                        ),
                        self.gate_button(
                            U::Replace,
                            "替换",
                            Msg::Office(id, O::Find(FindEvent::Open(true)))
                        )
                    ]
                ],
                false,
            ))
    }
    pub(in crate::shell) fn narrow_review(&self) -> bool {
        self.width < 960.
            && matches!(&self.tab().body,Body::Office(p) if p.editable() && p.format()==FileFormat::Docx && p.ribbon_tab==4)
    }
    pub(in crate::shell) fn review_access_key(&self, key: &iced::keyboard::Key) -> Option<Msg> {
        use iced::keyboard::{Key, key::Named};
        let Body::Office(p) = &self.tab().body else {
            return None;
        };
        if !self.narrow_review() {
            return None;
        }
        match (key.as_ref(), p.ribbon.menu) {
            (Key::Named(Named::Alt), None) => Some(Msg::Office(
                self.active,
                O::Ribbon(R::Open(Menu::ReviewMore)),
            )),
            (Key::Named(Named::Enter) | Key::Character("a" | "A"), Some(Menu::ReviewMore)) => Some(
                Msg::Office(self.active, O::Word(WordEvent::Cmd(W::AcceptNext))),
            ),
            _ => None,
        }
    }
    fn accept_next_control<'a>(&'a self, p: &Preview) -> E<'a> {
        let action = Msg::Office(self.active, O::Word(WordEvent::Cmd(W::AcceptNext)));
        if !self.narrow_review() {
            return self.ribbon_button(U::AcceptNext, "接受并转到下一条", action, true);
        }
        let anchor = self.ribbon_button(
            U::OverflowMore,
            "更多",
            Msg::Office(self.active, O::Ribbon(R::Open(Menu::ReviewMore))),
            true,
        );
        let item = self.ui.action(
            "接受并转到下一条  (A)",
            action,
            wenlan_app::ui::Button::Plain,
        );
        self.menu_anchor(
            p,
            Menu::ReviewMore,
            anchor,
            container(item).padding(6).into(),
        )
    }
    pub(super) fn word_review_strip<'a>(&'a self, p: &'a Preview) -> Row<'a, Msg> {
        let id = self.active;
        let send = move |cmd| Msg::Office(id, O::Word(WordEvent::Cmd(cmd)));
        let cmd = |icon, label, c| self.gate_button(icon, label, send(c));
        let ui = &self.ui;
        Row::new()
            .align_y(Alignment::Center)
            .push(wps_group(
                ui,
                "批注",
                row![
                    self.ribbon_button(U::CommentAdd, "新建批注", send(W::Comment(None)), true),
                    self.ribbon_button(U::Comments, "批注窗格", send(W::Review), true)
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "修订",
                column![
                    ribbon_checkbox(
                        ui,
                        "跟踪修订",
                        p.ribbon_active(&O::Word(WordEvent::Cmd(W::Track))),
                        self.tab().token(),
                        send(W::Track)
                    ),
                    ribbon_checkbox(
                        ui,
                        "显示标记",
                        p.ribbon_active(&O::Word(WordEvent::Cmd(W::Markup))),
                        self.tab().token(),
                        send(W::Markup)
                    )
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "更改",
                row![
                    self.accept_next_control(p),
                    self.ribbon_button(
                        U::AcceptChange,
                        "全部接受",
                        send(W::Resolve(wenlan_ooxml::docx::Decision::Accept)),
                        true
                    ),
                    self.ribbon_button(
                        U::RejectChange,
                        "全部拒绝",
                        send(W::Resolve(wenlan_ooxml::docx::Decision::Reject)),
                        true
                    )
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "文字",
                column![
                    row![
                        cmd(U::Bold, "加粗", W::Bold),
                        cmd(U::Italic, "倾斜", W::Italic),
                        cmd(U::Underline, "下划线", W::Underline)
                    ],
                    row![
                        self.color_control(p, Menu::Font),
                        self.color_control(p, Menu::Fill)
                    ]
                ],
                true,
            ))
            .push(wps_group(
                ui,
                "查找",
                row![
                    self.ribbon_button(
                        U::Find,
                        "查找",
                        Msg::Office(id, O::Find(FindEvent::Open(false))),
                        true
                    ),
                    self.ribbon_button(
                        U::Replace,
                        "替换",
                        Msg::Office(id, O::Find(FindEvent::Open(true))),
                        true
                    )
                ],
                false,
            ))
    }

    pub(super) fn slide_shape_gallery<'a>(&'a self, p: &'a Preview) -> E<'a> {
        let id = self.active;
        let open = p.ribbon.menu == Some(Menu::SlideShapes);
        let presets = wenlan_ooxml::pptx::WPS_SHAPE_PRESETS;
        let send =
            move |preset| Msg::Office(id, O::Slide(SlideEvent::Cmd(Ppt::InsertPreset(preset))));
        let anchor = split_button(
            &self.ui,
            U::Shape,
            None,
            open,
            self.tab().token(),
            send(&presets[0]),
            Msg::Office(id, O::Ribbon(R::Open(Menu::SlideShapes))),
        );
        let body: E<'_> = if open {
            let mut list = column![].padding(8).spacing(6);
            for cat in ["基本形状", "箭头与流程", "星形与标注"] {
                list = list.push(self.ui.label(cat, 11., T::SecondaryText));
                let items: Vec<_> = presets.iter().filter(|s| s.category == cat).collect();
                for chunk in items.chunks(4) {
                    let mut grid_row = Row::new().spacing(4);
                    for preset in chunk {
                        grid_row = grid_row.push(
                            self.ui
                                .action(preset.label, send(preset), wenlan_app::ui::Button::Outline)
                                .padding([3, 6]),
                        );
                    }
                    list = list.push(grid_row);
                }
            }
            container(list).width(310).into()
        } else {
            Space::new().into()
        };
        self.menu_anchor(p, Menu::SlideShapes, anchor, body)
    }

    pub(super) fn slide_wps_home<'a>(&'a self, p: &'a Preview) -> Row<'a, Msg> {
        let id = self.active;
        let ui = &self.ui;
        let send = move |c| Msg::Office(id, O::Slide(SlideEvent::Cmd(c)));
        let b = |icon, label, c| self.gate_button(icon, label, send(c));
        Row::new()
            .align_y(Alignment::Center)
            .push(wps_group(
                ui,
                "幻灯片",
                row![
                    self.ribbon_button(U::SlideNew, "新建页", send(Ppt::New), true),
                    column![
                        row![
                            b(U::SlideDuplicate, "复制当前页", Ppt::Duplicate),
                            b(U::SlideDelete, "删除当前页", Ppt::Delete)
                        ],
                        row![
                            b(U::MovePrevious, "上移一页", Ppt::Up),
                            b(U::MoveNext, "下移一页", Ppt::Down)
                        ]
                    ]
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                true,
            ))
            .push(wps_group(
                ui,
                "插入与形状",
                row![
                    self.ribbon_button(U::TextBox, "文本框", send(Ppt::TextBox), true),
                    column![
                        row![
                            self.smart_tip(
                                self.slide_shape_gallery(p),
                                "插入形状库 (20 种 WPS 形状)",
                                ""
                            ),
                            b(U::Table, "插入表格", Ppt::Table)
                        ]
                        .spacing(2),
                        row![
                            b(U::DeletePage, "删除选中对象", Ppt::RemoveShape),
                            b(U::SpeakerNotes, "演讲者备注", Ppt::Notes)
                        ]
                        .spacing(2)
                    ]
                    .spacing(2)
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                true,
            ))
            .push(wps_group(
                ui,
                "形状样式",
                column![
                    row![
                        self.smart_tip(
                            self.color_control(p, Menu::Fill),
                            "形状填充 (70 色主题矩阵)",
                            ""
                        ),
                        self.smart_tip(
                            self.color_control(p, Menu::Font),
                            "形状轮廓 (70 色主题矩阵)",
                            ""
                        )
                    ]
                    .spacing(4),
                    row![self.smart_tip(
                        self.color_control(p, Menu::SlideBackground),
                        "幻灯片背景 (70 色主题矩阵)",
                        ""
                    )]
                ]
                .spacing(2),
                true,
            ))
            .push(wps_group(
                ui,
                "视图与放映",
                row![
                    self.ribbon_button(U::SlideShow, "从头放映", send(Ppt::Show(true)), true),
                    column![
                        ribbon_checkbox(
                            ui,
                            "参考线",
                            p.ribbon_active(&O::Slide(SlideEvent::Cmd(Ppt::ToggleGuides))),
                            self.tab().token(),
                            send(Ppt::ToggleGuides)
                        ),
                        ribbon_checkbox(
                            ui,
                            "演讲者备注",
                            p.ribbon_active(&O::Slide(SlideEvent::Cmd(Ppt::Notes))),
                            self.tab().token(),
                            send(Ppt::Notes)
                        )
                    ]
                    .spacing(2)
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                false,
            ))
    }

    pub(super) fn slide_wps_design<'a>(&'a self, p: &'a Preview) -> Row<'a, Msg> {
        let id = self.active;
        let ui = &self.ui;
        let send = move |c| Msg::Office(id, O::Slide(SlideEvent::Cmd(c)));
        let mut quick_bg = Row::new().spacing(4).align_y(Alignment::Center);
        for (name, rgb) in wenlan_app::office::slide_edit::SLIDE_BACKGROUNDS {
            quick_bg =
                quick_bg.push(self.ribbon_button(U::SlideTheme, name, send(Ppt::Theme(rgb)), true));
        }
        Row::new()
            .align_y(Alignment::Center)
            .push(self.slide_palettes())
            .push(wps_group(
                ui,
                "语义背景",
                row![
                    quick_bg,
                    self.smart_tip(
                        self.color_control(p, Menu::SlideBackground),
                        "自定义 70 色主题背景",
                        ""
                    )
                ]
                .spacing(6)
                .align_y(Alignment::Center),
                true,
            ))
            .push(wps_group(
                ui,
                "对齐辅助",
                ribbon_checkbox(
                    ui,
                    "显示参考线",
                    p.ribbon_active(&O::Slide(SlideEvent::Cmd(Ppt::ToggleGuides))),
                    self.tab().token(),
                    send(Ppt::ToggleGuides),
                ),
                false,
            ))
    }
}
