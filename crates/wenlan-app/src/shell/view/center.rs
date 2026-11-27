use super::*;
use iced::widget::column;
fn size(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.1} MiB", b as f64 / 1048576.)
    } else if b >= 1024 {
        format!("{:.0} KiB", b as f64 / 1024.)
    } else {
        format!("{b} B")
    }
}
fn modified(stamp: u64) -> String {
    if stamp == 0 {
        return "—".into();
    }
    let d = (stamp / 86400) as i64 + 719468;
    let era = d.div_euclid(146097);
    let doe = d - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let day = doy - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    format!("{:04}-{:02}-{:02}", y + i64::from(month <= 2), month, day)
}
impl Shell {
    pub(in crate::shell) fn page_tree(&self, trashed: bool) -> Vec<(usize, &PageRow)> {
        use std::collections::{BTreeMap, BTreeSet};
        let mut children: BTreeMap<Option<DocumentId>, Vec<&PageRow>> = BTreeMap::new();
        let ids: BTreeSet<_> = self
            .pages
            .iter()
            .filter(|p| p.trashed == trashed)
            .map(|p| p.id)
            .collect();
        for p in &self.pages {
            if p.trashed == trashed {
                children
                    .entry(p.parent.filter(|id| ids.contains(id)))
                    .or_default()
                    .push(p)
            }
        }
        let mut result = vec![];
        let mut stack = vec![];
        for p in children.remove(&None).into_iter().flatten().rev() {
            stack.push((0, p))
        }
        while let Some((depth, p)) = stack.pop() {
            result.push((depth, p));
            if let Some(n) = children.remove(&Some(p.id)) {
                for child in n.into_iter().rev() {
                    stack.push((depth + 1, child));
                }
            }
        }
        result
    }
    pub(super) fn center(&self) -> E<'_> {
        let title = match self.nav {
            Nav::Home => "首页",
            Nav::Recent | Nav::Folder => "文件",
            Nav::Tree | Nav::Favorites => "澜阁",
            Nav::Backups | Nav::Trash => "备份",
            Nav::Settings => "设置",
        };
        let mut content = Column::new().spacing(16).width(Fill);
        let mut heading =
            row![self.ui.heading(title, 23.), Space::new().width(Fill)].align_y(Alignment::Center);
        if matches!(self.nav, Nav::Home | Nav::Recent | Nav::Folder) {
            heading = heading.push(self.ui.action(
                "打开文件",
                Msg::Act(Act::PickFile),
                Button::Outline,
            ));
        }
        content = content.push(heading);
        let home = self.nav == Nav::Home;
        if home {
            content = content
                .push(self.ui.heading("新建文档", 16.))
                .push(self.cards(&self.file_cards(), self.width - 104.))
                .push(self.ui.heading("澜阁创作", 16.))
                .push(self.cards(&self.creation_cards(), self.width - 104.));
        }
        match self.nav {
            Nav::Home | Nav::Recent | Nav::Folder => {
                let in_folder = self.nav == Nav::Folder;
                if in_folder {
                    content = content.push(self.breadcrumbs());
                    let mut tools =
                        row![self.chip("打开文件夹…", Msg::Act(Act::AddRoot), false)].spacing(5);
                    if self.root.is_some() {
                        tools = tools
                            .push(self.chip(
                                "新建文件夹",
                                Msg::Act(Act::Form(Form::NewFolder)),
                                false,
                            ))
                            .push(self.chip(
                                "+ Markdown",
                                Msg::Act(Act::Form(Form::NewInFolder("md".into()))),
                                false,
                            ))
                            .push(self.chip(
                                "+ TXT",
                                Msg::Act(Act::Form(Form::NewInFolder("txt".into()))),
                                false,
                            ));
                    }
                    content = content.push(tools);
                } else {
                    content = content.push(
                        self.ui
                            .heading(if home { "最近打开" } else { "最近使用" }, 16.),
                    );
                }
                let files = if in_folder {
                    &self.entries
                } else {
                    &self.recent
                };
                let mut table = Column::new();
                let compact = self.width < 850.;
                let mut header = row![
                    self.ui
                        .label("名称", 12., T::SecondaryText)
                        .width(Length::FillPortion(4))
                ]
                .spacing(10);
                if !compact {
                    header = header
                        .push(
                            self.ui
                                .label(
                                    if in_folder { "大小" } else { "位置" },
                                    12.,
                                    T::SecondaryText,
                                )
                                .width(Length::FillPortion(3)),
                        )
                        .push(self.ui.label("修改日期", 12., T::SecondaryText).width(90));
                }
                if in_folder {
                    header = header.push(Space::new().width(44));
                }
                table = table.push(
                    self.panel(header.padding([6, 10]), T::Sidebar, None, 0., false)
                        .width(Fill),
                );
                for f in files.iter().take(if home { 12 } else { usize::MAX }) {
                    let name = f.path.file_name().unwrap_or_default().to_string_lossy();
                    let relative = self
                        .root
                        .as_ref()
                        .and_then(|p| f.path.strip_prefix(p).ok())
                        .map(|p| p.to_string_lossy().replace('\\', "/"));
                    let msg = Msg::Act(if f.directory {
                        Act::Folder(relative.clone().unwrap_or_default())
                    } else {
                        Act::Open(f.path.clone())
                    });
                    let name = shorten(&name, if compact { 23 } else { 45 });
                    let leading = if f.directory {
                        button(
                            row![
                                self.glyph('\u{E8B7}', 20., T::Primary),
                                self.ui.label(name, 13., T::Text)
                            ]
                            .align_y(Alignment::Center)
                            .spacing(7),
                        )
                        .on_press(msg)
                        .padding([4, 5])
                        .style(button::text)
                        .into()
                    } else {
                        self.named(Icon::path(&f.path), name, msg, 22.)
                    };
                    let mut line = row![container(leading).width(Length::FillPortion(4))]
                        .align_y(Alignment::Center)
                        .spacing(10);
                    if !compact {
                        let location = if in_folder {
                            if f.directory {
                                "—".into()
                            } else {
                                size(f.bytes)
                            }
                        } else {
                            display_path(f.path.parent().unwrap_or(Path::new("")), 52)
                        };
                        line = line
                            .push(
                                self.ui
                                    .label(location, 12., T::SecondaryText)
                                    .width(Length::FillPortion(3)),
                            )
                            .push(
                                self.ui
                                    .label(modified(f.modified), 12., T::SecondaryText)
                                    .width(90),
                            );
                    }
                    if in_folder && let Some(rel) = relative {
                        line = line.push(self.chip(
                            "更多",
                            Msg::Act(Act::FileMenu(rel, f.directory)),
                            false,
                        ));
                    }
                    table = table.push(line.padding([2, 10]));
                    table = table.push(self.ui.rule());
                }
                if home {
                    for page in self.recent_pages.iter().take(8) {
                        let line = row![
                            container(self.named(
                                Icon::manuscript(&page.kind),
                                &page.title,
                                Msg::Act(Act::Note(page.id)),
                                22.
                            ))
                            .width(Length::FillPortion(4)),
                            self.ui
                                .label("澜阁", 12., T::SecondaryText)
                                .width(Length::FillPortion(3)),
                            Space::new().width(90)
                        ]
                        .align_y(Alignment::Center)
                        .padding([2, 10]);
                        table = table.push(line).push(self.ui.rule());
                    }
                }
                if files.is_empty() && (!home || self.recent_pages.is_empty()) {
                    table = table.push(self.empty(if in_folder {
                        "此文件夹为空"
                    } else {
                        "暂无最近打开的文件"
                    }));
                }
                content = content.push(
                    self.panel(table, T::Paper, Some(T::Border), 4., false)
                        .width(Fill),
                );
            }
            Nav::Tree | Nav::Favorites => {
                content = content.push(self.space_controls());
                if self.nav == Nav::Tree {
                    content = content.push(self.cards(
                        &self.creation_cards(),
                        self.width - if self.width < 750. { 104. } else { 295. },
                    ));
                }
                let mut tree = Column::new().spacing(2);
                let mut count = 0;
                for (depth, p) in self.page_tree(false) {
                    if self.nav == Nav::Favorites && !p.favorite {
                        continue;
                    }
                    let mut line = row![
                        Space::new().width((depth.min(8) * 14) as f32),
                        container(self.named(
                            Icon::manuscript(&p.kind),
                            shorten(&p.title, 36),
                            Msg::Act(Act::Note(p.id)),
                            22.
                        ))
                        .width(Fill),
                        self.chip(
                            if p.favorite { "取消置顶" } else { "置顶" },
                            Msg::Act(Act::Favorite(p.id, !p.favorite)),
                            false
                        ),
                        self.chip("更多", Msg::Act(Act::PageMenu(p.id)), false)
                    ]
                    .align_y(Alignment::Center)
                    .spacing(5);
                    if self.width > 850. {
                        line = line.push(self.chip(
                            "+ 子页",
                            Msg::Act(Act::NewNote(Some(p.id))),
                            false,
                        ));
                    }
                    tree = tree.push(line.padding([3, 5])).push(self.ui.rule());
                    count += 1;
                }
                if count == 0 {
                    tree = tree.push(self.empty(if self.nav == Nav::Favorites {
                        "还没有置顶文稿"
                    } else {
                        "这里还没有文稿"
                    }));
                }
                content = content
                    .push(self.ui.heading(
                        if self.nav == Nav::Favorites {
                            "常用置顶"
                        } else {
                            "知识目录"
                        },
                        16.,
                    ))
                    .push(tree);
            }
            Nav::Backups | Nav::Trash => {
                content = content.push(
                    row![
                        self.chip(
                            "历史备份",
                            Msg::Act(Act::Nav(Nav::Backups)),
                            self.nav == Nav::Backups
                        ),
                        self.chip(
                            "回收站",
                            Msg::Act(Act::Nav(Nav::Trash)),
                            self.nav == Nav::Trash
                        )
                    ]
                    .spacing(5),
                );
                let mut list = Column::new();
                let mut count = 0;
                if self.nav == Nav::Backups {
                    for b in &self.backups {
                        let name = b.path.file_name().unwrap_or_default().to_string_lossy();
                        list = list
                            .push(
                                row![
                                    Icon::path(&b.path).view(22.),
                                    self.ui.label(shorten(&name, 32), 13., T::Text).width(Fill),
                                    self.ui.label(
                                        format!(
                                            "{} · {}",
                                            if b.latest {
                                                "最近备份"
                                            } else {
                                                "历史备份"
                                            },
                                            size(b.bytes)
                                        ),
                                        12.,
                                        T::SecondaryText
                                    ),
                                    self.chip(
                                        "导出",
                                        Msg::Act(Act::ExportBackup(b.id, b.digest)),
                                        false
                                    ),
                                    self.chip(
                                        "恢复",
                                        Msg::Act(Act::RestoreBackup(b.id, b.digest)),
                                        false
                                    )
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center)
                                .padding(6),
                            )
                            .push(self.ui.rule());
                        count += 1;
                    }
                } else {
                    for (depth, p) in self.page_tree(true) {
                        if depth > 0 {
                            continue;
                        }
                        list = list
                            .push(
                                row![
                                    Icon::manuscript(&p.kind).view(22.),
                                    self.ui.label(&p.title, 13., T::Text).width(Fill),
                                    self.chip("恢复", Msg::Act(Act::TrashNote(p.id, false)), false)
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center)
                                .padding(6),
                            )
                            .push(self.ui.rule());
                        count += 1;
                    }
                    for f in &self.trash {
                        list = list
                            .push(
                                row![
                                    Icon::path(&f.original).view(22.),
                                    self.ui
                                        .label(display_path(&f.original, 64), 13., T::Text)
                                        .width(Fill),
                                    self.chip("恢复", Msg::Act(Act::Restore(f.key.clone())), false)
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center)
                                .padding(6),
                            )
                            .push(self.ui.rule());
                        count += 1;
                    }
                }
                if count == 0 {
                    list = list.push(self.empty(if self.nav == Nav::Backups {
                        "暂无历史备份"
                    } else {
                        "回收站为空"
                    }));
                }
                content = content.push(list);
            }
            Nav::Settings => {
                content = content
                    .push(self.ui.heading("文件与文稿", 16.))
                    .push(self.ui.label("常用文件夹", 13., T::ImportantText));
                for root in &self.roots {
                    content = content.push(
                        row![
                            self.ui
                                .label(display_path(root, 56), 13., T::Text)
                                .width(Fill),
                            self.chip("移除", Msg::Act(Act::RemoveRoot(root.clone())), false)
                        ]
                        .align_y(Alignment::Center),
                    );
                }
                content = content.push(self.ui.action(
                    "添加文件夹…",
                    Msg::Act(Act::AddRoot),
                    Button::Outline,
                ));
                if Local::legacy_path().is_some() {
                    content = content.push(self.ui.action(
                        "迁入旧版文稿…",
                        Msg::Act(Act::Migrate),
                        Button::Outline,
                    ));
                }
            }
        }
        let main = scrollable(content.padding(if self.width < 800. { 12 } else { 24 }))
            .width(Fill)
            .height(Fill);
        if matches!(
            self.nav,
            Nav::Recent | Nav::Folder | Nav::Tree | Nav::Favorites
        ) {
            let navigator = self.channel_navigation();
            if self.width < 750. {
                column![container(navigator).max_height(115), main].into()
            } else {
                row![container(navigator).width(185).height(Fill), main].into()
            }
        } else {
            main.into()
        }
    }
    pub(super) fn file_cards(&self) -> [(&'static str, Icon, Act); 6] {
        [
            ("Word 文档", Icon::Word, Act::NewFile("docx".into())),
            ("Excel 表格", Icon::Excel, Act::NewFile("xlsx".into())),
            ("PPT 演示", Icon::Ppt, Act::NewFile("pptx".into())),
            ("PDF 文档", Icon::Pdf, Act::NewFile("pdf".into())),
            ("Markdown", Icon::Markdown, Act::NewFile("md".into())),
            ("TXT 文本", Icon::Txt, Act::NewFile("txt".into())),
        ]
    }
    pub(super) fn creation_cards(&self) -> [(&'static str, Icon, Act); 5] {
        [
            "document",
            "spreadsheet",
            "database",
            "presentation",
            "board",
        ]
        .map(|kind| {
            (
                manuscript_label(kind),
                Icon::manuscript(kind),
                Act::Form(Form::NewPage(kind)),
            )
        })
    }
    fn space_controls(&self) -> E<'_> {
        let current = self.local.as_ref().map(Local::workspace_id);
        let mut row = Row::new().spacing(5).align_y(Alignment::Center);
        for space in &self.spaces {
            row = row.push(self.chip(
                shorten(&space.title, 18),
                Msg::Act(Act::Space(space.id)),
                current == Some(space.id),
            ));
        }
        row = row.push(self.chip("+ 新建空间", Msg::Act(Act::Form(Form::NewSpace)), false));
        scrollable(row)
            .direction(widget::scrollable::Direction::Horizontal(Default::default()))
            .into()
    }
    fn empty<'a>(&self, label: &str) -> E<'a> {
        container(self.ui.label(label, 13., T::SecondaryText))
            .padding(18)
            .width(Fill)
            .into()
    }
    pub(super) fn cards<'a>(&self, cards: &[(&str, Icon, Act)], available: f32) -> E<'a> {
        let cols = ((available / 133.).floor() as usize).clamp(2, cards.len());
        let mut out = Column::new().spacing(7);
        for group in cards.chunks(cols) {
            let mut group_row = Row::new().spacing(8);
            for (label, icon, act) in group {
                let card = row![icon.view(34.), self.ui.heading(*label, 13.)]
                    .spacing(8)
                    .align_y(Alignment::Center);
                let ui = self.ui.clone();
                group_row = group_row.push(
                    button(card)
                        .on_press(Msg::Act(act.clone()))
                        .width(Fill)
                        .padding([10, 8])
                        .style(move |_, status| {
                            let style = ui.panel(
                                if matches!(
                                    status,
                                    button::Status::Hovered | button::Status::Pressed
                                ) {
                                    T::Hover
                                } else {
                                    T::Card
                                },
                                Some(T::Border),
                                5.,
                                false,
                            );
                            button::Style {
                                background: style.background,
                                border: style.border,
                                ..Default::default()
                            }
                        }),
                );
            }
            for _ in group.len()..cols {
                group_row = group_row.push(Space::new().width(Fill));
            }
            out = out.push(group_row);
        }
        out.into()
    }
    fn breadcrumbs(&self) -> E<'_> {
        let mut crumbs =
            row![self.chip("此电脑", Msg::Act(Act::AddRoot), false)].align_y(Alignment::Center);
        if let Some(root) = &self.root {
            let name = root
                .file_name()
                .unwrap_or(root.as_os_str())
                .to_string_lossy();
            crumbs = crumbs
                .push(self.ui.label("›", 13., T::SecondaryText))
                .push(self.chip(name, Msg::Act(Act::Folder(String::new())), false));
            let mut path = PathBuf::new();
            for component in Path::new(&self.relative).components() {
                path.push(component);
                crumbs = crumbs
                    .push(self.ui.label("›", 13., T::SecondaryText))
                    .push(self.chip(
                        component.as_os_str().to_string_lossy(),
                        Msg::Act(Act::Folder(path.to_string_lossy().replace('\\', "/"))),
                        false,
                    ));
            }
            if !self.relative.is_empty() {
                crumbs = crumbs.push(self.chip("上一级", Msg::Act(Act::Up), false));
            }
        }
        scrollable(crumbs)
            .direction(widget::scrollable::Direction::Horizontal(Default::default()))
            .into()
    }
    fn folder_branch<'a>(&self, relative: &Path, depth: usize, active: bool) -> E<'a> {
        let name = relative.file_name().unwrap_or_default().to_string_lossy();
        let indent = depth.min(5) * 7;
        row![
            Space::new().width(indent as f32),
            self.chip(
                format!("› {}", shorten(&name, 15 - depth.min(5))),
                Msg::Act(Act::Folder(relative.to_string_lossy().replace('\\', "/"))),
                active
            )
        ]
        .into()
    }
    fn channel_navigation(&self) -> E<'_> {
        let mut list = Column::new().spacing(4);
        if matches!(self.nav, Nav::Tree | Nav::Favorites) {
            list = list.push(self.ui.heading("我的澜阁", 14.));
            for (label, nav) in [("知识目录", Nav::Tree), ("常用置顶", Nav::Favorites)] {
                list = list.push(self.chip(label, Msg::Act(Act::Nav(nav)), self.nav == nav));
            }
        } else {
            list = list.push(self.ui.heading("快速访问", 14.)).push(self.chip(
                "最近使用",
                Msg::Act(Act::Nav(Nav::Recent)),
                self.nav == Nav::Recent,
            ));
            for (name, folder) in [("桌面", "Desktop"), ("我的文档", "Documents")] {
                list = list.push(self.chip(name, Msg::Act(Act::KnownFolder(folder)), false));
            }
            list = list
                .push(self.ui.rule())
                .push(self.ui.heading("此电脑", 14.));
            for root in &self.roots {
                let name = root
                    .file_name()
                    .unwrap_or(root.as_os_str())
                    .to_string_lossy();
                let selected_root = self.nav == Nav::Folder && self.root.as_ref() == Some(root);
                list = list.push(self.chip(
                    shorten(&name, 16),
                    Msg::Act(Act::SelectRoot(root.clone())),
                    selected_root && self.relative.is_empty(),
                ));
                if selected_root {
                    let mut branch = PathBuf::new();
                    let mut depth = 0;
                    for component in Path::new(&self.relative).components() {
                        branch.push(component);
                        depth += 1;
                        list = list.push(self.folder_branch(
                            &branch,
                            depth,
                            branch == Path::new(&self.relative),
                        ));
                    }
                    for folder in self.entries.iter().filter(|f| f.directory) {
                        if let Ok(relative) = folder.path.strip_prefix(root) {
                            list = list.push(self.folder_branch(relative, depth + 1, false));
                        }
                    }
                }
            }
            list = list.push(self.chip("打开文件夹…", Msg::Act(Act::AddRoot), false));
        }
        self.panel(
            scrollable(list.padding(12)).height(Fill),
            T::Paper,
            None,
            0.,
            false,
        )
        .width(Fill)
        .height(Fill)
        .into()
    }
}
fn display_path(path: &Path, budget: usize) -> String {
    let path = path.to_string_lossy();
    let value = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let length = value.chars().count();
    if length <= budget {
        return value.into();
    }
    let head = (budget - 1) / 3;
    format!(
        "{}…{}",
        value.chars().take(head).collect::<String>(),
        value
            .chars()
            .skip(length - (budget - 1 - head))
            .collect::<String>()
    )
}
