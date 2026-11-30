mod center;
mod file_list;
use wenlan_app::ui::Icon;
use wenlan_app::ui::{floating_scroll, text_input};
mod editors;
use super::*;
pub(super) use editors::EditorMenu;
use iced::{
    Alignment, ContentFit, Fill, Length,
    widget::{self, Column, Row, Space, button, column, container, image, row, scrollable},
};
type E<'a> = Element<'a, Msg>;
impl Shell {
    fn chip<'a>(&self, s: impl Into<String>, msg: Msg, active: bool) -> E<'a> {
        self.ui
            .action(
                s,
                msg,
                if active {
                    Button::Active
                } else {
                    Button::Plain
                },
            )
            .into()
    }
    fn panel<'a>(
        &self,
        c: impl Into<E<'a>>,
        bg: T,
        edge: Option<T>,
        radius: f32,
        shadow: bool,
    ) -> iced::widget::Container<'a, Msg> {
        let style = self.ui.panel(bg, edge, radius, shadow);
        container(c).style(move |_| style)
    }
    fn glyph<'a>(&self, code: char, size: f32, token: T) -> widget::Text<'a> {
        self.ui
            .label(code.to_string(), size, token)
            .font(iced::Font::with_name("Segoe MDL2 Assets"))
    }
    fn icon_for_tab(&self, tab: &Tab) -> Icon {
        match &tab.origin {
            Origin::Disk(binding) => Icon::file(binding.file.format),
            Origin::Untitled { format, .. } => Icon::file(*format),
            Origin::Note { .. } => Icon::Document,
            Origin::Home => Icon::Logo,
        }
    }
    fn titlebar(&self) -> E<'_> {
        use platform::{CAPTION_BUTTON_WIDTH, CAPTION_HEIGHT, CaptionButton};
        let caption = platform::caption_state();
        let brand = button(
            container(Icon::Logo.view(24.))
                .center_x(56)
                .center_y(CAPTION_HEIGHT),
        )
        .on_press(Msg::Act(Act::Nav(Nav::Home)))
        .padding(0)
        .style(button::text);
        let ink = self
            .desktop
            .focus_color(self.ui.color(T::SecondaryText), self.ui.color(T::Text));
        let background = self
            .desktop
            .focus_color(self.ui.color(T::Sidebar), self.ui.color(T::AppShell));
        let mut tabs = Row::new()
            .spacing(desktop::TAB_GAP)
            .align_y(Alignment::Center);
        let mut keys = Vec::new();
        for (index, tab) in self.tabs.iter().enumerate() {
            let gap = self.desktop.closed_gap(index);
            if gap > 0.5 {
                tabs = tabs.push(Space::new().width(gap));
                keys.push(None);
            }
            let open = self.desktop.tab_progress(tab.id);
            let width = if tab.id == 0 {
                desktop::HOME_TAB_WIDTH
            } else {
                self.desktop
                    .locked_width
                    .unwrap_or_else(|| Self::normal_tab_width(self.width, self.tabs.len()))
            };
            let selected = tab.id == self.active;
            let mut title = Row::new().spacing(5).align_y(Alignment::Center);
            if tab.id == 0 {
                title = title.push(self.glyph('\u{E80F}', 14., T::Primary));
            } else {
                title = title.push(self.icon_for_tab(tab).view(16.));
            }
            let text_width = width
                - 38.
                - if tab.id == 0 { 0. } else { 20. }
                - if tab.disk_dirty() { 14. } else { 0. };
            let label = self
                .ui
                .label(tab_label(&tab.title, text_width), 12., T::Text)
                .color(ink)
                .wrapping(iced::widget::text::Wrapping::None)
                .height(18)
                .align_y(Alignment::Center);
            title = title.push(container(label).width(Fill).clip(true));
            if tab.disk_dirty() {
                title = title.push(self.ui.label("•", 13., T::Warning));
            }
            let activate = if tab.id == 0 {
                Msg::Act(Act::Nav(Nav::Home))
            } else {
                Msg::Select(tab.id)
            };
            let mut contents = row![
                button(title)
                    .width(Fill)
                    .on_press(activate)
                    .style(button::text)
                    .padding([4, 8])
            ]
            .align_y(Alignment::Center);
            if tab.id != 0 {
                contents = contents.push(
                    self.smart_tip(
                        self.ui
                            .action("×", Msg::Close(tab.id), Button::Plain)
                            .padding([0, 4]),
                        "关闭标签",
                        "Ctrl+W",
                    ),
                );
            }
            let face = self
                .panel(
                    contents,
                    if selected { T::Paper } else { T::AppShell },
                    selected.then_some(T::Border),
                    6.,
                    false,
                )
                .width((width * open).max(1.))
                .clip(true);
            keys.push((tab.id != 0).then_some(tab.id));
            tabs = tabs.push(
                widget::mouse_area(self.entrance(face.into(), open, T::AppShell)).on_right_press(
                    Msg::Context(context::Event::Open(context::Target::Tab(tab.id))),
                ),
            );
        }
        let gap = self.desktop.closed_gap(self.tabs.len());
        if gap > 0.5 {
            tabs = tabs.push(Space::new().width(gap));
        }
        let tabs = wenlan_app::ui::reorderable(tabs, keys, Msg::ReorderTab);
        let strip = floating_scroll(container(tabs).center_y(CAPTION_HEIGHT))
            .id(desktop::TAB_STRIP)
            .on_scroll(|viewport| {
                Msg::Desktop(desktop::Interaction::TabScrolled(
                    viewport.absolute_offset().x,
                ))
            })
            .height(CAPTION_HEIGHT)
            .direction(widget::scrollable::Direction::Horizontal(
                widget::scrollable::Scrollbar::new()
                    .width(3)
                    .scroller_width(3),
            ));
        let controls = [
            (CaptionButton::Minimize, '\u{E921}', Msg::Minimize),
            (
                CaptionButton::Maximize,
                if caption.maximized {
                    '\u{E923}'
                } else {
                    '\u{E922}'
                },
                Msg::Maximize,
            ),
            (CaptionButton::Close, '\u{E8BB}', Msg::Exit),
        ];
        let mut bar = row![
            self.smart_tip(brand, "返回首页", ""),
            widget::mouse_area(
                container(strip)
                    .max_width(self.tab_strip_width())
                    .height(CAPTION_HEIGHT)
                    .clip(true)
            )
            .on_enter(Msg::Desktop(desktop::Interaction::TabStrip(true)))
            .on_exit(Msg::Desktop(desktop::Interaction::TabStrip(false))),
            self.smart_tip(
                self.ui.action("+", Msg::NewMenu, Button::Plain),
                "新建文档",
                "Ctrl+N"
            ),
            widget::mouse_area(Space::new().width(Fill).height(CAPTION_HEIGHT))
                .on_press(Msg::Drag)
                .on_double_click(Msg::Maximize)
                .on_right_release(Msg::SystemMenu),
            self.smart_tip(
                row![
                    match self.desktop.prefs.app_theme {
                        desktop::AppTheme::Dark => wenlan_app::ui::UiIcon::ThemeDark,
                        desktop::AppTheme::Warm => wenlan_app::ui::UiIcon::ThemeWarm,
                        desktop::AppTheme::Light => wenlan_app::ui::UiIcon::SlideTheme,
                    }
                    .view(15., self.ui.color(T::ImportantText)),
                    widget::pick_list(
                        desktop::AppTheme::ALL,
                        Some(self.desktop.prefs.app_theme),
                        |v| Msg::Preference(desktop::Preference::Theme(v))
                    )
                    .text_size(12)
                    .padding([2, 5])
                ]
                .align_y(Alignment::Center)
                .spacing(3),
                "切换应用主题",
                ""
            ),
            self.smart_tip(
                self.ui
                    .action(
                        if self.width < 760. {
                            "搜索"
                        } else {
                            "搜索文档或正文  Ctrl+K"
                        },
                        Msg::Command(Command::Search),
                        Button::Outline
                    )
                    .padding([2, 8]),
                "搜索文档或正文",
                "Ctrl+K"
            )
        ]
        .align_y(Alignment::Center);
        for (role, glyph, msg) in controls {
            let hovered = caption.hovered == Some(role);
            let pressed = hovered && caption.pressed == Some(role);
            let closing = role == CaptionButton::Close && (hovered || pressed);
            let bg = if closing {
                Some(T::Danger)
            } else if pressed {
                Some(T::Selected)
            } else if hovered {
                Some(T::Hover)
            } else {
                None
            };
            let bg = bg.map(|t| self.ui.color(t));
            bar = bar.push(
                self.smart_tip(
                    button(
                        container(self.glyph(
                            glyph,
                            10.,
                            if closing {
                                T::OnDanger
                            } else {
                                T::ImportantText
                            },
                        ))
                        .center_x(CAPTION_BUTTON_WIDTH)
                        .center_y(CAPTION_HEIGHT),
                    )
                    .style(move |theme, status| button::Style {
                        background: bg.map(Into::into),
                        ..button::text(theme, status)
                    })
                    .padding(0)
                    .on_press(msg),
                    match role {
                        CaptionButton::Minimize => "最小化",
                        CaptionButton::Maximize if caption.maximized => "还原窗口",
                        CaptionButton::Maximize => "最大化",
                        CaptionButton::Close => "关闭窗口",
                    },
                    if role == CaptionButton::Close {
                        "Alt+F4"
                    } else {
                        ""
                    },
                ),
            );
        }
        container(bar)
            .style(move |_| container::Style {
                background: Some(background.into()),
                ..Default::default()
            })
            .width(Fill)
            .height(CAPTION_HEIGHT)
            .into()
    }
    fn sidebar(&self) -> E<'_> {
        let channel = |name, glyph, nav, active| {
            let color = if active { T::Primary } else { T::ImportantText };
            let contents = column![
                self.glyph(glyph, 18., color),
                self.ui.label(name, 11., color)
            ]
            .spacing(3)
            .align_x(Alignment::Center);
            let style = self.ui.panel(
                if active { T::Selected } else { T::Sidebar },
                None,
                6.,
                false,
            );
            button(container(contents).center_x(48).center_y(49))
                .on_press(Msg::Act(Act::Nav(nav)))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: style.background,
                    border: style.border,
                    ..Default::default()
                })
        };
        let rail = column![
            channel("首页", '\u{E80F}', Nav::Home, self.nav == Nav::Home),
            channel(
                "文件",
                '\u{E8B7}',
                Nav::Recent,
                matches!(self.nav, Nav::Recent | Nav::Folder)
            ),
            Space::new().height(Fill),
            channel(
                "备份",
                '\u{E81C}',
                Nav::Backups,
                matches!(self.nav, Nav::Backups | Nav::Trash)
            ),
            channel("设置", '\u{E713}', Nav::Settings, self.nav == Nav::Settings)
        ]
        .padding([8, 4])
        .spacing(4)
        .height(Fill);
        let mark = self.ui.panel(T::Primary, None, 1.5, false);
        let stripe = container(Space::new().width(3).height(24)).style(move |_| mark);
        let marker = column![
            Space::new().height(self.desktop.indicator_y().max(0.)),
            stripe
        ];
        self.panel(widget::stack![rail, marker], T::Sidebar, None, 0., false)
            .width(56)
            .height(Fill)
            .into()
    }
    fn key_focus_item<'a>(&self, pos: usize, element: E<'a>) -> E<'a> {
        if self.interactions.modal_index == Some(pos) {
            self.panel(element, T::Selected, Some(T::Focus), 6., false)
                .into()
        } else {
            element
        }
    }
    fn named<'a>(&self, icon: Icon, title: impl Into<String>, msg: Msg, size: f32) -> E<'a> {
        button(
            row![icon.view(size), self.ui.label(title, 13., T::Text)]
                .spacing(7)
                .align_y(Alignment::Center),
        )
        .padding([4, 5])
        .style(button::text)
        .on_press(msg)
        .into()
    }
    pub(super) fn view(&self) -> E<'_> {
        if let Body::Office(p) = &self.tab().body
            && p.presenting()
        {
            let id = self.active;
            let slide = p.view(&self.ui).map(move |m| Msg::Office(id, m));
            return self.modal_layer(slide);
        }
        let contents = self.contents();
        if platform::caption_state().maximized {
            return contents;
        }
        let outline = iced::Border {
            width: 1.,
            color: self.ui.color(if self.window_focus {
                T::StrongBorder
            } else {
                T::Border
            }),
            ..Default::default()
        };
        widget::stack![
            contents,
            container(Space::new().width(Fill).height(Fill)).style(move |_| container::Style {
                border: outline,
                ..Default::default()
            })
        ]
        .into()
    }
    fn contents(&self) -> E<'_> {
        let home = matches!(self.tab().body, Body::Home);
        let mut body = Row::new().height(Fill);
        let rail_width = self.desktop.rail_width();
        if rail_width > 0.5 {
            body = body.push(
                container(self.sidebar())
                    .width(rail_width)
                    .clip(true)
                    .height(Fill),
            );
        }
        let target = if home {
            context::Target::Workspace
        } else {
            context::Target::Editor(self.active)
        };
        body = body.push(
            widget::mouse_area(self.editor())
                .on_right_press(Msg::Context(context::Event::Open(target))),
        );
        let mut area = column![self.titlebar(), self.ui.rule()];
        if !home || self.ribbon.is_some() {
            area = area.push(self.topbar()).push(self.ui.rule())
        }
        area = area.push(body);
        if !home || !self.notice.is_empty() {
            area = area.push(self.statusbar());
        }
        let base = self
            .panel(area, T::AppShell, None, 0., false)
            .width(Fill)
            .height(Fill);
        let base: E<'_> = if let Some(toast) = &self.interactions.toast {
            let text = match toast {
                context::Toast::Recycle(_) => "已移入回收站",
                context::Toast::Lines(..) => "已处理选中的行",
            };
            let toast = self.panel(
                row![
                    self.ui.label(text, 13., T::Text),
                    self.ui.action(
                        "撤销",
                        Msg::Context(context::Event::ToastUndo),
                        Button::Plain
                    )
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .padding([4, 10]),
                T::Popover,
                Some(T::Border),
                8.,
                true,
            );
            widget::stack![
                base,
                container(widget::opaque(self.popover(toast.into())))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::End)
                    .width(Fill)
                    .height(Fill)
                    .padding(30)
            ]
            .into()
        } else {
            base.into()
        };
        if let Some(menu) = &self.interactions.menu {
            return widget::stack![context::inert(base), self.context_layer(menu)].into();
        }
        let base: E<'_> = if let Some(bar) = self.selection_bar() {
            widget::stack![base, bar].into()
        } else {
            base
        };
        let base = if let Some(tip) = self.native_caption_tip() {
            widget::stack![base, tip].into()
        } else {
            base
        };
        let base: E<'_> = if self.desktop.dropped {
            widget::stack![base, self.drop_overlay()].into()
        } else {
            base.into()
        };
        self.modal_layer(base)
    }
    fn modal_layer<'a>(&'a self, base: E<'a>) -> E<'a> {
        let modal = if let Some(m) = &self.modal {
            Some(self.dialog(m))
        } else if self.menu {
            Some(self.menu_view())
        } else {
            None
        };
        if let Some(m) = modal {
            let mut shade = self.ui.color(T::Text);
            shade.a *= 0.18;
            let bg = button(Space::new().width(Fill).height(Fill))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(shade.into()),
                    ..Default::default()
                })
                .on_press(Msg::Cancel);
            widget::stack![
                context::inert(base),
                bg,
                container(widget::opaque(self.popover(m)))
                    .center_x(Fill)
                    .center_y(Fill)
            ]
            .into()
        } else {
            base.into()
        }
    }
    fn menu_view(&self) -> E<'_> {
        let width = (self.width - 32.).min(660.);
        let content = column![
            row![
                self.ui.heading("新建文档", 18.),
                Space::new().width(Fill),
                self.key_focus_item(
                    self.file_cards(self.menu_in_folder).len(),
                    self.ui.action("×", Msg::Cancel, Button::Plain).into()
                )
            ]
            .align_y(Alignment::Center),
            self.cards(&self.file_cards(self.menu_in_folder), width - 32.)
        ]
        .spacing(12)
        .padding(16);
        self.panel(
            floating_scroll(content),
            T::Popover,
            Some(T::Border),
            8.,
            true,
        )
        .width(width)
        .max_height(self.height - 30.)
        .into()
    }
    fn dialog(&self, m: &Modal) -> E<'_> {
        let mut c = Column::new().spacing(11);
        match m {
            Modal::Editor(form) => {
                c = c.push(self.ui.heading(form.title(), 20.));
                for (i, (label, value)) in form.labels().iter().zip(&form.fields).enumerate() {
                    c = c.push(self.ui.label(*label, 13., T::ImportantText)).push(
                        text_input("", value)
                            .id(editor_dialog::FIELD_IDS[i])
                            .secure(form.private())
                            .on_input(move |v| Msg::EditorField(i, Delivery::new(v)))
                            .on_submit(Msg::Confirm)
                            .padding(8),
                    );
                }
                if let Some(error) = &form.error {
                    c = c.push(self.ui.label(error, 13., T::Danger));
                }
            }
            Modal::Shortcuts(query) => {
                c = c
                    .push(
                        row![
                            wenlan_app::ui::UiIcon::Shortcuts.view(24., self.ui.color(T::Primary)),
                            self.ui.heading("快捷键速查", 20.)
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                    )
                    .push(
                        text_input("搜索操作、按键或应用", query)
                            .id("wenlan-modal-input")
                            .on_input(Msg::ShortcutFilter),
                    );
                let mut list = Column::new().spacing(3);
                let mut matched = false;
                for (scope, title) in [
                    (commands::Scope::Global, "通用"),
                    (commands::Scope::Files, "文件"),
                    (commands::Scope::Word, "Word"),
                    (commands::Scope::Sheet, "Excel"),
                    (commands::Scope::Slides, "PPT"),
                    (commands::Scope::Markdown, "Markdown"),
                    (commands::Scope::Text, "TXT"),
                    (commands::Scope::Pdf, "PDF"),
                ] {
                    let rows = commands::help_rows(scope, title, query);
                    if rows.is_empty() {
                        continue;
                    }
                    matched = true;
                    list = list.push(self.ui.heading(title, 15.));
                    for (key, action) in rows {
                        list = list.push(
                            row![
                                self.ui.label(action, 13., T::Text),
                                Space::new().width(Fill),
                                self.ui.label(key, 12., T::SecondaryText)
                            ]
                            .padding([2, 5]),
                        );
                    }
                }
                if !matched {
                    list = list.push(self.ui.label("没有匹配的快捷键", 13., T::SecondaryText));
                }
                c = c.push(floating_scroll(list).height((self.height - 195.).clamp(100., 430.)));
            }
            Modal::PageMenu(id) => {
                if let Some(p) = self.pages.iter().find(|p| p.id == *id) {
                    c = c.push(
                        row![
                            Icon::manuscript(&p.kind).view(22.),
                            self.ui.heading(&p.title, 18.)
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                    );
                    for (label, action) in [
                        ("新建子页", Act::NewNote(Some(*id))),
                        ("重命名", Act::Form(Form::RenameNote(*id))),
                        ("移动", Act::Form(Form::MoveNote(*id))),
                        ("移到回收站", Act::TrashNote(*id, true)),
                    ] {
                        c = c.push(self.chip(label, Msg::Act(action), false));
                    }
                    if p.kind == "document" {
                        c = c.push(self.chip("导出", Msg::Act(Act::ExportNote(*id)), false));
                    }
                }
            }
            Modal::Search { query, rows } => {
                c = c.push(self.ui.heading("搜索", 20.)).push(
                    text_input("搜索标题或正文…", query)
                        .on_input(Msg::Search)
                        .on_submit(Msg::Confirm)
                        .id("wenlan-modal-input")
                        .padding(9),
                );
                let mut hits = Column::new().spacing(5);
                let mut focus_pos = 0;
                let mut focus_row = |element| {
                    focus_pos += 1;
                    self.key_focus_item(focus_pos, element)
                };
                for r in rows.iter().take(60) {
                    let icon = self
                        .pages
                        .iter()
                        .find(|p| p.id == r.doc)
                        .map_or(Icon::Document, |p| Icon::manuscript(&p.kind));
                    hits = hits.push(focus_row(self.named(
                        icon,
                        format!("{}   ·   {}", r.title, shorten(&r.snippet, 32)),
                        Msg::SearchHit(r.doc, r.start_byte as usize),
                        21.,
                    )));
                }
                for hit in &self.center_state.hits {
                    let path = hit.name_path();
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    hits = hits.push(focus_row(self.named(
                        Icon::path(path),
                        hit.found.as_ref().map_or_else(
                            || name.to_string(),
                            |found| format!("{name}   ·   {}", shorten(&found.excerpt, 46)),
                        ),
                        Msg::Center(crate::shell::center::Action::Go(hit.clone())),
                        22.,
                    )));
                }
                let disks = self.matching_files(query);
                for file in &disks {
                    hits = hits.push(focus_row(self.named(
                        Icon::path(&file.path),
                        file.path.file_name().unwrap_or_default().to_string_lossy(),
                        Msg::Act(Act::Open(file.path.clone())),
                        21.,
                    )));
                }
                if rows.is_empty() && disks.is_empty() && self.center_state.hits.is_empty() {
                    hits = hits.push(self.ui.label(
                        if query.is_empty() {
                            "输入文件名或正文"
                        } else if self.center_state.searching {
                            "正在查找…"
                        } else {
                            "没有匹配的文稿"
                        },
                        13.,
                        T::SecondaryText,
                    ))
                }
                c = c.push(floating_scroll(hits).height(225));
            }
            Modal::Form { form, value } => {
                let title = match form {
                    Form::NewSpace => "新建空间",
                    Form::NewPage(kind) => manuscript_label(kind),
                    Form::NewNote(_) => "新建电子文档",
                    Form::RenameNote(_) | Form::RenameFile(_) => "重命名",
                    Form::MoveNote(_) => "选择目标父页面",
                    Form::NewFolder => "新建文件夹",
                    Form::NewInFolder(_) => "新建文件",
                };
                c = c.push(self.ui.heading(title, 20.));
                if let Form::MoveNote(id) = form {
                    let mut items = Column::new().push(self.chip(
                        "文稿根目录",
                        Msg::FormText(String::new()),
                        value.is_empty(),
                    ));
                    for (_, p) in self.page_tree(false) {
                        if p.id != *id {
                            items = items.push(self.named(
                                Icon::manuscript(&p.kind),
                                format!(
                                    "{}{}",
                                    if value == &p.id.to_string() {
                                        "✓ "
                                    } else {
                                        ""
                                    },
                                    p.title
                                ),
                                Msg::FormText(p.id.to_string()),
                                20.,
                            ))
                        }
                    }
                    c = c.push(floating_scroll(items).height(210))
                } else {
                    c = c.push(
                        text_input("名称", value)
                            .id("wenlan-modal-input")
                            .on_input(Msg::FormText)
                            .on_submit(Msg::Confirm)
                            .padding(8),
                    )
                }
            }
            Modal::Confirm { title, detail, .. } | Modal::Info { title, detail } => {
                let detail = self.ui.label(detail, 14., T::ImportantText);
                c = c.push(self.ui.heading(title, 20.)).push(
                    container(floating_scroll(detail).height(Length::Shrink))
                        .max_height((self.height - 160.).max(70.)),
                );
            }
            Modal::PdfPassword { path, value, wrong } => {
                c = c.push(self.ui.heading("解锁 PDF", 20.)).push(self.ui.label(
                    path.file_name().unwrap_or_default().to_string_lossy(),
                    14.,
                    T::SecondaryText,
                ));
                if *wrong {
                    c = c.push(self.ui.label("密码不正确，请重新输入。", 13., T::Danger));
                }
                c = c.push(
                    text_input("打开密码", value)
                        .secure(true)
                        .id("wenlan-modal-input")
                        .on_input(Msg::FormText)
                        .on_submit(Msg::Confirm),
                );
            }
            Modal::Encoding {
                path,
                preview,
                choices,
                chosen,
            } => {
                c = c
                    .push(self.ui.heading("选择文本编码", 20.))
                    .push(
                        self.ui
                            .label(path.display().to_string(), 12., T::SecondaryText),
                    );
                let mut opts = Row::new().spacing(6);
                for (i, enc) in choices.iter().enumerate() {
                    opts = opts.push(self.key_focus_item(
                        i,
                        self.chip(
                            writing::encoding_name(*enc),
                            Msg::ChooseEncoding(*enc),
                            enc == chosen,
                        ),
                    ))
                }
                c = c.push(opts).push(
                    self.panel(
                        self.ui.label(
                            preview
                                .text(*chosen)
                                .unwrap_or_else(|e| e.to_string())
                                .chars()
                                .take(360)
                                .collect::<String>(),
                            14.,
                            T::Text,
                        ),
                        T::AppShell,
                        Some(T::Border),
                        6.,
                        false,
                    )
                    .padding(10),
                );
            }
        }
        let choices = self.modal_actions(m);
        let offset = match m {
            Modal::Editor(form) => form.fields.len(),
            Modal::Form { .. } | Modal::PdfPassword { .. } => 1,
            Modal::Search { query, rows } => {
                1 + rows.len().min(60)
                    + self.center_state.hits.len()
                    + self.matching_files(query).len()
            }
            Modal::Encoding { choices, .. } => choices.len(),
            _ => 0,
        };
        let mut buttons = Row::new().spacing(6).push(Space::new().width(Fill));
        for (i, (label, msg)) in choices.into_iter().enumerate() {
            buttons = buttons.push(
                self.ui
                    .action(
                        label,
                        msg,
                        if self.interactions.modal_index == Some(offset + i) {
                            Button::Active
                        } else if i == 0 {
                            Button::Primary
                        } else {
                            Button::Outline
                        },
                    )
                    .padding([6, 9]),
            );
        }
        c = c.push(buttons);
        self.panel(c.padding(20), T::Popover, Some(T::Border), 8., true)
            .width(self.width.min(530.) - 24.)
            .into()
    }
}

fn tab_label(name: &str, width: f32) -> String {
    // The 12-DIP UI font has full-width CJK glyphs and narrower Latin filename characters.
    let advance = |c: char| {
        if c.is_ascii() {
            if c.is_ascii_uppercase() { 8.5 } else { 7. }
        } else {
            12.
        }
    };
    let name = name.replace(['\n', '\r'], " ");
    if name.chars().map(advance).sum::<f32>() <= width {
        return name;
    }
    let mut remaining = (width - 12.).max(0.);
    let mut result = String::new();
    for c in name.chars() {
        if remaining < advance(c) {
            break;
        }
        result.push(c);
        remaining -= advance(c);
    }
    result.push('…');
    result
}
fn shorten(s: &str, budget: usize) -> String {
    let mut chars = s.chars();
    let mut result: String = chars.by_ref().take(budget).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}
