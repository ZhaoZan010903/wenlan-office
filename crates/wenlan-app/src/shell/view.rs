mod center;
use wenlan_app::ui::Icon;
mod editors;
use super::*;
pub(super) use editors::EditorMenu;
use iced::{
    Alignment, ContentFit, Fill, Length,
    widget::{
        self, Column, Row, Space, button, column, container, image, row, scrollable, text_input,
    },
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
            Origin::Note { .. } => Icon::Document,
            Origin::Home => Icon::Logo,
        }
    }
    fn titlebar(&self) -> E<'_> {
        use platform::{CAPTION_BUTTON_WIDTH, CAPTION_HEIGHT, CaptionButton};
        let caption = platform::caption_state();
        let brand = button(container(Icon::Logo.view(24.)).center_x(56).center_y(36))
            .on_press(Msg::Act(Act::Nav(Nav::Home)))
            .padding(0)
            .style(button::text);
        let mut tabs = Row::new().spacing(2).align_y(Alignment::Center);
        for tab in &self.tabs {
            let selected = tab.id == self.active;
            let mut title = Row::new().spacing(5).align_y(Alignment::Center);
            if tab.id == 0 {
                title = title.push(self.glyph('\u{E80F}', 14., T::Primary));
            } else {
                title = title.push(self.icon_for_tab(tab).view(16.));
            }
            title = title.push(self.ui.label(
                shorten(&tab.title, if self.width < 900. { 11 } else { 23 }),
                12.,
                T::Text,
            ));
            if tab.disk_dirty() {
                title = title.push(self.ui.label("•", 13., tab.token()));
            }
            let activate = if tab.id == 0 {
                Msg::Act(Act::Nav(Nav::Home))
            } else {
                Msg::Select(tab.id)
            };
            let mut contents = row![
                button(title)
                    .on_press(activate)
                    .style(button::text)
                    .padding([4, 8])
            ]
            .align_y(Alignment::Center);
            if tab.id != 0 {
                contents = contents.push(
                    self.ui
                        .action("×", Msg::Close(tab.id), Button::Plain)
                        .padding([0, 4]),
                );
            }
            tabs = tabs.push(self.panel(
                contents,
                if selected { T::Paper } else { T::AppShell },
                selected.then_some(T::Border),
                4.,
                false,
            ));
        }
        let strip = scrollable(tabs)
            .direction(widget::scrollable::Direction::Horizontal(Default::default()));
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
            brand,
            container(strip).max_width((self.width - 340.).max(140.)),
            self.ui.action("+", Msg::NewMenu, Button::Plain),
            widget::mouse_area(Space::new().width(Fill).height(35))
                .on_press(Msg::Drag)
                .on_double_click(Msg::Maximize)
                .on_right_release(Msg::SystemMenu),
            self.ui
                .action(
                    "搜索  Ctrl+K",
                    Msg::Command(Command::Search),
                    Button::Outline
                )
                .padding([2, 8])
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
            );
        }
        self.panel(bar, T::AppShell, None, 0., false)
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
                5.,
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
            channel(
                "澜阁",
                '\u{E8F1}',
                Nav::Tree,
                matches!(self.nav, Nav::Tree | Nav::Favorites)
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
        self.panel(rail, T::Sidebar, None, 0., false)
            .width(56)
            .height(Fill)
            .into()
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
        let home = matches!(self.tab().body, Body::Home);
        let mut body = Row::new().height(Fill);
        if home {
            body = body.push(self.sidebar())
        }
        body = body.push(self.editor());
        let mut area = column![self.titlebar(), self.ui.rule()];
        if (!home && !self.collapsed) || self.ribbon.is_some() {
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
                base,
                bg,
                container(widget::opaque(m)).center_x(Fill).center_y(Fill)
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
                self.ui.action("×", Msg::Cancel, Button::Plain)
            ]
            .align_y(Alignment::Center),
            self.cards(&self.file_cards(), width - 32.),
            self.ui.heading("澜阁创作", 16.),
            self.cards(&self.creation_cards(), width - 32.)
        ]
        .spacing(12)
        .padding(16);
        self.panel(scrollable(content), T::Popover, Some(T::Border), 6., true)
            .width(width)
            .max_height(self.height - 30.)
            .into()
    }
    fn dialog(&self, m: &Modal) -> E<'_> {
        let mut c = Column::new().spacing(11);
        match m {
            Modal::FileMenu(relative, directory) => {
                let path = Path::new(relative);
                let icon: E<'_> = if *directory {
                    self.glyph('\u{E8B7}', 20., T::Primary).into()
                } else {
                    Icon::path(path).view(22.)
                };
                c = c.push(
                    row![
                        icon,
                        self.ui
                            .heading(path.file_name().unwrap_or_default().to_string_lossy(), 18.)
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                );
                for (label, action) in [
                    ("重命名", Act::Form(Form::RenameFile(relative.clone()))),
                    ("移动", Act::Form(Form::MoveFile(relative.clone()))),
                    ("移到回收站", Act::Recycle(relative.clone())),
                ] {
                    c = c.push(self.chip(label, Msg::Act(action), false));
                }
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
                for r in rows.iter().take(60) {
                    let icon = self
                        .pages
                        .iter()
                        .find(|p| p.id == r.doc)
                        .map_or(Icon::Document, |p| Icon::manuscript(&p.kind));
                    hits = hits.push(self.named(
                        icon,
                        format!("{}   ·   {}", r.title, shorten(&r.snippet, 32)),
                        Msg::SearchHit(r.doc, r.start_byte as usize),
                        21.,
                    ));
                }
                let disks = self.matching_files(query);
                for file in &disks {
                    hits = hits.push(self.named(
                        Icon::path(&file.path),
                        file.path.file_name().unwrap_or_default().to_string_lossy(),
                        Msg::Act(Act::Open(file.path.clone())),
                        21.,
                    ));
                }
                if rows.is_empty() && disks.is_empty() {
                    hits = hits.push(self.ui.label(
                        if query.is_empty() {
                            "输入文件名、文稿标题或正文"
                        } else {
                            "没有匹配的文稿"
                        },
                        13.,
                        T::SecondaryText,
                    ))
                }
                c = c.push(scrollable(hits).height(225));
            }
            Modal::Form { form, value } => {
                let title = match form {
                    Form::NewSpace => "新建空间",
                    Form::NewPage(kind) => manuscript_label(kind),
                    Form::NewNote(_) => "新建电子文档",
                    Form::RenameNote(_) | Form::RenameFile(_) => "重命名",
                    Form::MoveFile(_) => "移动到文件夹",
                    Form::MoveNote(_) => "选择目标父页面",
                    Form::NewFolder => "新建文件夹",
                    Form::NewInFolder(_) => "新建文件",
                };
                c = c.push(self.ui.heading(title, 20.));
                if let Form::MoveNote(id) = form {
                    let mut items = Column::new().push(self.chip(
                        "澜阁顶层",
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
                    c = c.push(scrollable(items).height(210))
                } else {
                    c = c.push(
                        text_input(
                            if matches!(form, Form::MoveFile(_)) {
                                "目标目录相对路径，留空为根目录"
                            } else {
                                "名称"
                            },
                            value,
                        )
                        .id("wenlan-modal-input")
                        .on_input(Msg::FormText)
                        .on_submit(Msg::Confirm)
                        .padding(8),
                    )
                }
            }
            Modal::Confirm { title, detail, .. } | Modal::Info { title, detail } => {
                c = c.push(self.ui.heading(title, 20.)).push(self.ui.label(
                    detail,
                    14.,
                    T::ImportantText,
                ))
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
                for enc in choices {
                    opts = opts.push(self.chip(
                        writing::encoding_name(*enc),
                        Msg::ChooseEncoding(*enc),
                        enc == chosen,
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
        let save_failure = matches!(
            m,
            Modal::Confirm {
                action: Confirm::SaveCopy(_),
                ..
            }
        );
        c = c.push(
            row![
                Space::new().width(Fill),
                self.ui.action(
                    if save_failure { "关闭" } else { "取消" },
                    Msg::Cancel,
                    Button::Outline
                ),
                self.ui.action(
                    if save_failure {
                        "另存为…"
                    } else {
                        "确定"
                    },
                    Msg::Confirm,
                    Button::Primary
                )
            ]
            .spacing(7),
        );
        self.panel(c.padding(20), T::Popover, Some(T::Border), 8., true)
            .width(self.width.min(530.) - 24.)
            .into()
    }
}

fn shorten(s: &str, budget: usize) -> String {
    let mut chars = s.chars();
    let mut result: String = chars.by_ref().take(budget).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}
