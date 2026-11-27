mod center;
use super::*;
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
    fn titlebar(&self) -> E<'_> {
        let brand = row![
            self.ui.badge("W", T::Primary, T::OnPrimary),
            self.ui.heading("文澜", 15.)
        ]
        .spacing(7)
        .align_y(Alignment::Center);
        let mut tabs = Row::new().spacing(3).align_y(Alignment::Center);
        for tab in &self.tabs {
            let id = tab.id;
            let active = id == self.active;
            let dirty = tab.disk_dirty();
            let text: String = tab
                .title
                .chars()
                .take(if self.width < 880. { 11 } else { 22 })
                .collect();
            let mut head = row![
                self.ui.label("●", 12., tab.token()),
                self.ui.label(
                    format!("{text}{}", if dirty { "  •" } else { "" }),
                    13.,
                    if active { T::Text } else { T::ImportantText }
                )
            ]
            .spacing(5)
            .align_y(Alignment::Center);
            if active && id != 0 {
                head = head.push(
                    self.ui
                        .action("×", Msg::Close(id), Button::Plain)
                        .padding([0, 4]),
                )
            }
            let st = self.ui.panel(
                if active { T::Paper } else { T::AppShell },
                active.then_some(T::Border),
                6.,
                false,
            );
            tabs = tabs.push(
                button(head)
                    .on_press(Msg::Select(id))
                    .padding([5, 9])
                    .style(move |_, _| button::Style {
                        background: st.background,
                        text_color: st.text_color.unwrap_or_default(),
                        border: st.border,
                        ..Default::default()
                    }),
            );
        }
        let strip = scrollable(tabs)
            .direction(widget::scrollable::Direction::Horizontal(Default::default()))
            .width(Length::Shrink);
        let gap = widget::mouse_area(Space::new().width(Fill).height(34))
            .on_press(Msg::Drag)
            .on_double_click(Msg::Maximize);
        self.panel(
            row![
                brand,
                strip,
                self.ui.action("+", Msg::NewMenu, Button::Plain),
                gap,
                self.ui.action("─", Msg::Minimize, Button::Plain),
                self.ui.action("□", Msg::Maximize, Button::Plain),
                self.ui.action("×", Msg::Exit, Button::Plain)
            ]
            .align_y(Alignment::Center)
            .spacing(5)
            .padding([4, 12]),
            T::AppShell,
            None,
            0.,
            false,
        )
        .width(Fill)
        .into()
    }
    fn topbar(&self) -> E<'_> {
        if let Some(pos) = self.ribbon {
            let mut r = Row::new().spacing(6);
            for (n, (s, c)) in [
                ("打开", Command::Open),
                ("新建", Command::New),
                ("检索", Command::Search),
                ("保存", Command::Save),
                ("另存", Command::SaveAs),
            ]
            .into_iter()
            .enumerate()
            {
                r = r.push(self.chip(s, Msg::Command(c), n == pos))
            }
            return self
                .panel(r.padding([6, 12]), T::Toolbar, None, 0., false)
                .width(Fill)
                .into();
        }
        let tab = self.tab();
        let id = tab.id;
        let mut bar = Row::new().spacing(5).align_y(Alignment::Center);
        if matches!(tab.body, Body::Writing(_)) {
            bar = bar.push(self.chip(
                "大纲",
                Msg::Act(Act::Outline),
                if self.width < 760. {
                    self.narrow_outline
                } else {
                    self.outline
                },
            ));
            bar = bar.push(self.chip("检查器", Msg::Act(Act::Inspector), self.inspector));
        }
        if self.width > 1030. {
            bar = bar.push(self.ui.badge(tab.state(), T::Hover, T::ImportantText))
        }
        bar = bar
            .push(self.ui.action(
                if matches!(tab.body, Body::Pdf(_)) {
                    "保存副本"
                } else {
                    "保存"
                },
                Msg::Command(Command::Save),
                Button::Primary,
            ))
            .push(self.ui.action("⋯", Msg::ShowMenu, Button::Outline));
        let content: E<'_> = if let Body::Writing(w) = &tab.body {
            let tools = w.toolbar(&self.ui).map(move |m| Msg::Writing(id, m));
            if self.width < 800. {
                column![tools, bar]
                    .spacing(3)
                    .padding([4, 8])
                    .width(Fill)
                    .into()
            } else {
                row![tools, bar]
                    .spacing(5)
                    .align_y(Alignment::Center)
                    .padding([4, 12])
                    .width(Fill)
                    .into()
            }
        } else {
            bar.padding([5, 12]).into()
        };
        self.panel(content, T::Paper, None, 0., false)
            .width(Fill)
            .into()
    }
    fn sidebar(&self) -> E<'_> {
        let dest = self.tab();
        let home = matches!(dest.body, Body::Home);
        let width = if self.width < 970. { 166. } else { 219. };
        let mut c = Column::new().spacing(6);
        if !home {
            c = c.push(
                row![
                    self.chip(
                        "文件中心",
                        Msg::Act(Act::Sidebar(false)),
                        !self.workspace_side
                    ),
                    self.chip(
                        "工作区树",
                        Msg::Act(Act::Sidebar(true)),
                        self.workspace_side
                    )
                ]
                .spacing(4),
            );
            c = c.push(
                self.ui
                    .action(
                        "⌕  Ctrl+K 检索文稿",
                        Msg::Command(Command::Search),
                        Button::Outline,
                    )
                    .width(Fill),
            );
        }
        if home || !self.workspace_side {
            c = c.push(self.ui.label("本地导航", 11., T::SecondaryText));
            for (label, nav, count) in [
                ("文件中心首页", Nav::Home, None),
                ("最近打开", Nav::Recent, Some(self.recent.len())),
                (
                    "工作区项目树",
                    Nav::Tree,
                    Some(self.pages.iter().filter(|p| !p.trashed).count()),
                ),
                (
                    "收藏文稿",
                    Nav::Favorites,
                    Some(
                        self.pages
                            .iter()
                            .filter(|p| p.favorite && !p.trashed)
                            .count(),
                    ),
                ),
                ("原件备份与恢复", Nav::Backups, Some(self.backups.len())),
                (
                    "回收站",
                    Nav::Trash,
                    Some(self.trash.len() + self.pages.iter().filter(|p| p.trashed).count()),
                ),
            ] {
                let title = match count {
                    Some(n) => format!("{label}   {n}"),
                    None => label.into(),
                };
                c = c.push(
                    self.ui
                        .action(
                            title,
                            Msg::Act(Act::Nav(nav)),
                            if home && self.nav == nav {
                                Button::Active
                            } else {
                                Button::Plain
                            },
                        )
                        .width(Fill),
                )
            }
        } else {
            c = c.push(self.ui.label("工作区文稿", 11., T::SecondaryText));
            for (depth, p) in self.page_tree(false).into_iter().take(200) {
                let selected = matches!(&dest.origin,Origin::Note{id,..} if *id==p.id);
                c = c.push(
                    self.ui
                        .action(
                            format!(
                                "{}{} {}",
                                "  ".repeat(depth.min(7)),
                                if p.favorite { "★" } else { "·" },
                                p.title
                            ),
                            Msg::Act(Act::Note(p.id)),
                            if selected {
                                Button::Active
                            } else {
                                Button::Plain
                            },
                        )
                        .width(Fill),
                );
            }
            c = c.push(self.ui.action(
                "+ 新建工作区文稿",
                Msg::Act(Act::NewNote(None)),
                Button::Plain,
            ));
        }
        if home {
            c = c
                .push(self.ui.rule())
                .push(self.ui.label("已授权本地目录", 11., T::SecondaryText));
            for p in &self.roots {
                let inner = column![
                    self.ui.label(
                        p.file_name().unwrap_or_default().to_string_lossy(),
                        13.,
                        T::Text
                    ),
                    self.ui.label(
                        short_path(p, if width > 200. { 27 } else { 19 }),
                        10.,
                        T::SecondaryText
                    )
                ]
                .spacing(2);
                c = c.push(
                    button(
                        self.panel(inner, T::Card, Some(T::Border), 5., false)
                            .width(Fill)
                            .padding(7),
                    )
                    .padding(0)
                    .on_press(Msg::Act(Act::SelectRoot(p.clone())))
                    .style(button::text),
                );
            }
            c = c.push(
                self.ui
                    .action("+ 授权本地目录", Msg::Act(Act::AddRoot), Button::Outline),
            );
        }
        if self.outline
            && let Body::Writing(w) = &dest.body
        {
            let id = dest.id;
            c = c
                .push(self.ui.rule())
                .push(w.outline(&self.ui).map(move |m| Msg::Writing(id, m)))
        }
        let foot = column![
            self.ui.label("●  本地离线运行", 12., T::ImportantText),
            self.ui
                .label("SQLite WAL · 原件自动备份", 10., T::SecondaryText)
        ]
        .spacing(4);
        self.panel(
            column![
                scrollable(c).height(Fill),
                self.panel(foot, T::Card, Some(T::Border), 6., false)
                    .padding(9)
                    .width(Fill)
            ]
            .spacing(8)
            .padding(12),
            T::Sidebar,
            Some(T::Border),
            0.,
            false,
        )
        .height(Fill)
        .width(width)
        .into()
    }
    fn editor(&self) -> E<'_> {
        let tab = self.tab();
        let id = tab.id;
        match &tab.body {
            Body::Pdf(p) => p.view(&self.ui).map(move |m| Msg::Pdf(id, m)),
            Body::Writing(w) => {
                let scene: E<'_> = if self.cpu
                    && let Some(b) = &self.bitmap
                {
                    image(b.clone())
                        .content_fit(ContentFit::Fill)
                        .width(Fill)
                        .height(Fill)
                        .into()
                } else if let Some(f) = &self.frame {
                    widget::Shader::new(f.primitive(1.))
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
                let paper = self
                    .panel(view, T::Paper, Some(T::Border), 7., true)
                    .padding(1)
                    .width(Fill)
                    .height(Fill);
                let mut row = row![
                    container(paper)
                        .padding(if self.width < 850. { 6 } else { 18 })
                        .width(Fill)
                        .height(Fill)
                ];
                if self.inspector && self.width >= 930. {
                    row = row.push(
                        self.panel(
                            scrollable(w.inspector(&self.ui).map(move |m| Msg::Writing(id, m)))
                                .height(Fill),
                            T::Sidebar,
                            Some(T::Border),
                            0.,
                            false,
                        )
                        .padding(13)
                        .width(if self.width > 1200. { 262. } else { 214. })
                        .height(Fill),
                    )
                }
                if self.width < 930. && self.narrow_inspector {
                    return self
                        .panel(
                            column![
                                self.ui.action(
                                    "返回正文",
                                    Msg::Act(Act::Inspector),
                                    Button::Outline
                                ),
                                w.inspector(&self.ui).map(move |m| Msg::Writing(id, m))
                            ]
                            .padding(10),
                            T::Sidebar,
                            None,
                            0.,
                            false,
                        )
                        .width(Fill)
                        .height(Fill)
                        .into();
                }
                if self.width < 760. && self.narrow_outline {
                    return self
                        .panel(
                            column![
                                self.ui
                                    .action("返回正文", Msg::Act(Act::Outline), Button::Outline),
                                w.outline(&self.ui).map(move |m| Msg::Writing(id, m))
                            ]
                            .padding(10),
                            T::Sidebar,
                            None,
                            0.,
                            false,
                        )
                        .width(Fill)
                        .height(Fill)
                        .into();
                }
                row.into()
            }
            Body::Office => {
                let Origin::Disk(b) = &tab.origin else {
                    unreachable!()
                };
                self.panel(column![self.ui.heading(&tab.title,24.),self.ui.badge(format!("{:?}",b.file.format).to_uppercase(),tab.token(),T::OnPrimary),
      self.ui.label(b.file.path.display().to_string(),14.,T::ImportantText),self.ui.label(format!("{} 字节 · SHA-256 {:02x?}",b.file.bytes,&b.file.sha256[..8]),13.,T::SecondaryText),
      self.ui.label("原件已绑定。电子表格编辑界面位于 Step 7，Word 与演示稿编辑界面位于 Step 8A。",14.,T::Text),
      self.ui.action("另存原件副本",Msg::Command(Command::SaveAs),Button::Outline)].spacing(14).padding(28),T::Paper,None,0.,false).width(Fill).height(Fill).into()
            }
            Body::Home => self.center(),
        }
    }
    fn statusbar(&self) -> E<'_> {
        let t = self.tab();
        let mut r = Row::new().align_y(Alignment::Center).spacing(12);
        let s = match &t.body {
            Body::Home => format!("文澜 WenLan  ·  已授权 {} 个本地目录", self.roots.len()),
            Body::Writing(w) => w.status(),
            Body::Pdf(p) => format!("PDF   第 {} / {} 页", p.visible_page(), p.page_count()),
            Body::Office => "Office 原件预览".into(),
        };
        r = r
            .push(self.ui.label(s, 11., T::ImportantText))
            .push(Space::new().width(Fill));
        if !self.notice.is_empty() {
            r = r.push(
                self.ui.label(
                    self.notice
                        .chars()
                        .take(if self.width < 850. { 28 } else { 78 })
                        .collect::<String>(),
                    11.,
                    T::ImportantText,
                ),
            )
        }
        if self.width >= 930. {
            r = r.push(self.ui.label(
                if self.attached {
                    "Windows TSF"
                } else {
                    "本地输入"
                },
                11.,
                T::SecondaryText,
            ));
        }
        r = r.push(self.ui.label(
            match &t.origin {
                Origin::Note { db_revision, .. } => format!("SQLite WAL · 修订 {db_revision}"),
                Origin::Disk(_) => t.state().into(),
                _ => "SQLite WAL".into(),
            },
            11.,
            T::ImportantText,
        ));
        self.panel(r.padding([4, 12]), T::Toolbar, Some(T::Border), 0., false)
            .width(Fill)
            .into()
    }
    pub(super) fn view(&self) -> E<'_> {
        let home = matches!(self.tab().body, Body::Home);
        let mut body = Row::new().height(Fill);
        if self.width >= 760. && !matches!(self.tab().body, Body::Pdf(_)) {
            body = body.push(self.sidebar())
        }
        body = body.push(self.editor());
        let mut area = column![self.titlebar(), self.ui.rule()];
        if (!home && !self.collapsed) || self.ribbon.is_some() {
            area = area.push(self.topbar()).push(self.ui.rule())
        }
        if self.width < 760. {
            area = area.push(
                scrollable(row![
                    self.chip("文件中心", Msg::Act(Act::Nav(Nav::Home)), false),
                    self.chip("工作区", Msg::Act(Act::Nav(Nav::Tree)), false),
                    self.chip("目录", Msg::Act(Act::Nav(Nav::Folder)), false),
                    self.chip("搜索", Msg::Command(Command::Search), false),
                    self.chip("菜单", Msg::ShowMenu, false)
                ])
                .direction(widget::scrollable::Direction::Horizontal(Default::default())),
            )
        }
        area = area.push(body).push(self.statusbar());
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
        let mut c = column![
            self.ui.heading("文稿操作", 19.),
            self.ui.action(
                "打开磁盘文件   Ctrl+O",
                Msg::Act(Act::PickFile),
                Button::Outline
            ),
            self.ui.action(
                "新建 Markdown",
                Msg::Act(Act::NewFile("md".into())),
                Button::Outline
            ),
            self.ui.action(
                "新建 TXT",
                Msg::Act(Act::NewFile("txt".into())),
                Button::Outline
            ),
            self.ui.action(
                "新建工作区笔记",
                Msg::Act(Act::NewNote(None)),
                Button::Outline
            )
        ]
        .spacing(7);
        if self.active != 0 {
            c = c.push(self.ui.action(
                "另存为   Ctrl+Shift+S",
                Msg::Command(Command::SaveAs),
                Button::Outline,
            ));
            if matches!(self.tab().origin, Origin::Disk(_)) && self.writer_present() {
                c = c.push(self.ui.action(
                    "导入为独立工作区文稿",
                    Msg::Act(Act::Import(self.active)),
                    Button::Outline,
                ));
            }
        }
        for (s, n) in [
            ("文件中心", Nav::Home),
            ("原件备份", Nav::Backups),
            ("回收站", Nav::Trash),
        ] {
            c = c.push(self.chip(s, Msg::Act(Act::Nav(n)), false))
        }
        self.panel(
            c.push(self.ui.action("关闭菜单", Msg::Cancel, Button::Plain))
                .padding(18),
            T::Popover,
            Some(T::Border),
            8.,
            true,
        )
        .width(340)
        .into()
    }
    fn dialog(&self, m: &Modal) -> E<'_> {
        let mut c = Column::new().spacing(11);
        match m {
            Modal::Search { query, rows } => {
                c = c.push(self.ui.heading("检索工作区", 20.)).push(
                    text_input("搜索标题或正文…", query)
                        .on_input(Msg::Search)
                        .on_submit(Msg::Confirm)
                        .id("wenlan-modal-input")
                        .padding(9),
                );
                let mut hits = Column::new().spacing(5);
                for r in rows.iter().take(60) {
                    let text = format!("{}   ·   {}", r.title, r.snippet);
                    hits = hits.push(
                        self.ui
                            .action(
                                text,
                                Msg::SearchHit(r.doc, r.start_byte as usize),
                                Button::Plain,
                            )
                            .width(Fill),
                    )
                }
                if rows.is_empty() {
                    hits = hits.push(self.ui.label(
                        if query.is_empty() {
                            "输入关键词查找本地文稿"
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
                    Form::NewNote(_) => "新建工作区文稿",
                    Form::RenameNote(_) | Form::RenameFile(_) => "重命名",
                    Form::MoveFile(_) => "移入授权根下的目录",
                    Form::MoveNote(_) => "选择目标父页面",
                    Form::NewFolder => "新建文件夹",
                    Form::NewInFolder(_) => "新建磁盘文件",
                };
                c = c.push(self.ui.heading(title, 20.));
                if let Form::MoveNote(id) = form {
                    let mut items = Column::new().push(self.chip(
                        "工作区根目录",
                        Msg::FormText(String::new()),
                        value.is_empty(),
                    ));
                    for (_, p) in self.page_tree(false) {
                        if p.id != *id {
                            items = items.push(self.chip(
                                &p.title,
                                Msg::FormText(p.id.to_string()),
                                value == &p.id.to_string(),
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
        c = c.push(
            row![
                Space::new().width(Fill),
                self.ui.action("取消", Msg::Cancel, Button::Outline),
                self.ui.action("确定", Msg::Confirm, Button::Primary)
            ]
            .spacing(7),
        );
        self.panel(c.padding(20), T::Popover, Some(T::Border), 8., true)
            .width(self.width.min(530.) - 24.)
            .into()
    }
}

fn short_path(path: &Path, budget: usize) -> String {
    let name = path.to_string_lossy();
    let count = name.chars().count();
    if count <= budget {
        return name.into_owned();
    }
    let left = (budget - 1) / 2;
    let right = budget - 1 - left;
    format!(
        "{}…{}",
        name.chars().take(left).collect::<String>(),
        name.chars().skip(count - right).collect::<String>()
    )
}
