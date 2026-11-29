use super::*;
use iced::widget::column;
use wenlan_app::ui::floating_scroll;
pub(super) fn size(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.1} MiB", b as f64 / 1048576.)
    } else if b >= 1024 {
        format!("{:.0} KiB", b as f64 / 1024.)
    } else {
        format!("{b} B")
    }
}
pub(super) fn modified(stamp: u64) -> String {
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
            Nav::Home => "新建与开始",
            Nav::Recent | Nav::Folder => "文件",
            Nav::Tree => "文稿目录",
            Nav::Favorites => "收藏",
            Nav::Backups | Nav::Trash => "备份",
            Nav::Settings => "设置",
        };
        let mut content = Column::new().spacing(16).width(Fill);
        let mut heading =
            row![self.ui.heading(title, 23.), Space::new().width(Fill)].align_y(Alignment::Center);
        if matches!(self.nav, Nav::Home | Nav::Recent | Nav::Folder) {
            heading = heading.push(self.ui.action(
                "打开电脑文件…",
                Msg::Act(Act::PickFile),
                Button::Primary,
            ));
        }
        content = content.push(heading);
        let home = self.nav == Nav::Home;
        if home {
            content = content.push(self.cards(&self.file_cards(false), self.width - 104.));
        }
        match self.nav {
            Nav::Home | Nav::Recent | Nav::Folder => {
                content = content.push(self.file_listing(home, self.nav == Nav::Folder));
            }
            Nav::Tree | Nav::Favorites => {
                content = content.push(self.space_controls());
                if Local::legacy_path().is_some() {
                    content =
                        content.push(self.chip("迁入旧版文稿", Msg::Act(Act::Migrate), false));
                }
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
                            "原件历史快照",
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
                    if let Some(path) = &self.center_state.history {
                        content = content.push(
                            row![
                                self.ui.label(display_path(path, 64), 13., T::Text),
                                self.chip(
                                    "所有文件",
                                    Msg::Center(crate::shell::center::Action::AllBackups),
                                    false
                                )
                            ]
                            .spacing(8),
                        );
                    }
                    for b in &self.backups {
                        if self
                            .center_state
                            .history
                            .as_ref()
                            .is_some_and(|p| *p != b.path)
                        {
                            continue;
                        }
                        let name = b.path.file_name().unwrap_or_default().to_string_lossy();
                        list = list
                            .push(
                                row![
                                    Icon::path(&b.path).view(26.),
                                    column![
                                        self.ui.label(shorten(&name, 32), 13., T::Text),
                                        self.ui.label(
                                            display_path(&b.path, usize::MAX),
                                            12.,
                                            T::SecondaryText
                                        ),
                                        self.ui.label(&b.time_label, 12., T::SecondaryText)
                                    ]
                                    .spacing(2)
                                    .width(Fill),
                                    self.ui.label(
                                        format!(
                                            "{} · {}",
                                            if b.latest {
                                                "保存前 · 最近"
                                            } else {
                                                "保存前"
                                            },
                                            size(b.bytes)
                                        ),
                                        12.,
                                        T::SecondaryText
                                    ),
                                    self.ui.badge(
                                        match self.center_state.integrity.get(&(b.id, b.digest)) {
                                            Some(true) => "校验完整",
                                            Some(false) => "校验失败",
                                            None => "待校验",
                                        },
                                        T::Sidebar,
                                        if self.center_state.integrity.get(&(b.id, b.digest))
                                            == Some(&true)
                                        {
                                            T::FileExcel
                                        } else {
                                            T::SecondaryText
                                        }
                                    ),
                                    self.chip(
                                        "只读预览",
                                        Msg::Center(crate::shell::center::Action::Preview(
                                            b.id,
                                            b.digest,
                                            b.path.clone()
                                        )),
                                        false
                                    ),
                                    self.chip(
                                        "导出",
                                        Msg::Act(Act::ExportBackup(b.id, b.digest)),
                                        false
                                    ),
                                    self.chip(
                                        "恢复此版本",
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
                    for f in &self.trash {
                        list = list
                            .push(
                                row![
                                    Icon::path(&f.original).view(26.),
                                    self.ui
                                        .label(display_path(&f.original, 64), 13., T::Text)
                                        .width(Fill),
                                    self.chip(
                                        "放回原处",
                                        Msg::Act(Act::Restore(f.key.clone())),
                                        false
                                    ),
                                    self.chip(
                                        "彻底删除",
                                        Msg::Center(crate::shell::center::Action::AskPurge(
                                            f.key.clone()
                                        )),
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
                content = content.push(self.preferences());
            }
        }
        let main = floating_scroll(content.padding(if self.width < 800. { 12 } else { 24 }))
            .width(Fill)
            .height(Fill);
        if matches!(
            self.nav,
            Nav::Recent | Nav::Folder | Nav::Tree | Nav::Favorites
        ) {
            row![self.files_sidebar(self.channel_navigation()), main].into()
        } else {
            main.into()
        }
    }
    pub(in crate::shell) fn file_cards(&self, in_folder: bool) -> [(&'static str, Icon, Act); 6] {
        [
            ("Word 文档", Icon::Word, "docx"),
            ("Excel 工作簿", Icon::Excel, "xlsx"),
            ("PPT 演示", Icon::Ppt, "pptx"),
            ("PDF 文档", Icon::Pdf, "pdf"),
            ("Markdown", Icon::Markdown, "md"),
            ("TXT 文本", Icon::Txt, "txt"),
        ]
        .map(|(title, icon, ext)| {
            let action = if in_folder {
                Act::Form(Form::NewInFolder(ext.into()))
            } else {
                Act::NewFile(ext.into())
            };
            (title, icon, action)
        })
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
        floating_scroll(row)
            .direction(widget::scrollable::Direction::Horizontal(Default::default()))
            .into()
    }
    pub(super) fn empty<'a>(&self, label: &str) -> E<'a> {
        container(self.ui.label(label, 13., T::SecondaryText))
            .padding(18)
            .width(Fill)
            .into()
    }
    pub(super) fn cards<'a>(&self, cards: &[(&str, Icon, Act)], available: f32) -> E<'a> {
        const CARD_WIDTH: f32 = 164.;
        const GAP: f32 = 8.;
        let cols = (((available + GAP) / (CARD_WIDTH + GAP)).floor() as usize).max(1);
        let mut out = Column::new().spacing(7);
        for (r, group) in cards.chunks(cols).enumerate() {
            let mut group_row = Row::new().spacing(GAP);
            for (c, (label, icon, act)) in group.iter().enumerate() {
                let focused = self.menu && self.interactions.modal_index == Some(r * cols + c);
                let card = row![icon.view(38.), self.ui.heading(*label, 13.)]
                    .spacing(8)
                    .align_y(Alignment::Center);
                let ui = self.ui.clone();
                group_row = group_row.push(
                    button(card)
                        .on_press(Msg::Act(act.clone()))
                        .width(CARD_WIDTH.min(available.max(1.)))
                        .height(66)
                        .padding([12, 14])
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
                                Some(if focused { T::Focus } else { T::Border }),
                                8.,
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
            out = out.push(group_row);
        }
        out.into()
    }
    pub(super) fn breadcrumbs(&self) -> E<'_> {
        let mut crumbs =
            row![self.ui.label("此电脑", 13., T::SecondaryText)].align_y(Alignment::Center);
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
        }
        floating_scroll(crumbs)
            .direction(widget::scrollable::Direction::Horizontal(Default::default()))
            .into()
    }
    fn folder_branch<'a>(&self, relative: &Path, depth: usize, active: bool) -> E<'a> {
        let name = relative.file_name().unwrap_or_default().to_string_lossy();
        let indent = depth.min(5) * 7;
        self.nav_row(
            format!("› {}", shorten(&name, 15 - depth.min(5))),
            Msg::Act(Act::Folder(relative.to_string_lossy().replace('\\', "/"))),
            active,
        )
        .padding(iced::Padding {
            left: 9. + indent as f32,
            ..iced::Padding::from([5, 9])
        })
        .into()
    }
    pub(super) fn nav_row<'a>(
        &self,
        title: impl Into<String>,
        msg: Msg,
        active: bool,
    ) -> iced::widget::Button<'a, Msg> {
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
            .width(Fill)
    }
    fn channel_navigation(&self) -> E<'_> {
        use crate::shell::center::{Action, FolderPlace};
        let mut list = Column::new().spacing(4);
        if matches!(self.nav, Nav::Tree | Nav::Favorites) {
            list = list.push(self.ui.heading("本地文稿", 14.));
            for (label, nav) in [("知识目录", Nav::Tree), ("常用置顶", Nav::Favorites)] {
                list = list.push(self.nav_row(label, Msg::Act(Act::Nav(nav)), self.nav == nav));
            }
        } else {
            list = list
                .push(self.ui.heading("快速访问", 14.))
                .push(self.nav_row(
                    "最近使用",
                    Msg::Act(Act::Nav(Nav::Recent)),
                    self.nav == Nav::Recent,
                ));
            for (name, folder) in [
                ("桌面", "Desktop"),
                ("我的文档", "Documents"),
                ("下载", "Downloads"),
            ] {
                let active = self.nav == Nav::Folder
                    && self.center_state.place == Some(FolderPlace::Quick(folder));
                list = list.push(self.nav_row(name, Msg::Act(Act::KnownFolder(folder)), active));
                if active {
                    list = self.folder_children(list);
                }
            }
            list = list
                .push(self.ui.rule())
                .push(self.ui.heading("此电脑", 14.));
            for drive in platform::computer_drives() {
                let name = drive.display().to_string();
                let active = self.nav == Nav::Folder
                    && matches!(&self.center_state.place, Some(FolderPlace::Drive(p)) if *p == drive);
                list =
                    list.push(self.nav_row(name, Msg::Center(Action::BrowseDrive(drive)), active));
                if active {
                    list = self.folder_children(list);
                }
            }
            list = list.push(self.ui.heading("常用文件夹", 14.));
            for root in &self.roots {
                let name = root
                    .file_name()
                    .unwrap_or(root.as_os_str())
                    .to_string_lossy();
                let selected_root = self.nav == Nav::Folder
                    && self.root.as_ref() == Some(root)
                    && matches!(self.center_state.place, None | Some(FolderPlace::Favorite));
                list = list.push(self.nav_row(
                    shorten(&name, 16),
                    Msg::Act(Act::SelectRoot(root.clone())),
                    selected_root && self.relative.is_empty(),
                ));
                if selected_root {
                    list = self.folder_children(list);
                }
            }
            list = list.push(self.nav_row(
                "打开文件夹…",
                Msg::Center(Action::BrowseFolder),
                self.nav == Nav::Folder && self.center_state.place == Some(FolderPlace::Picked),
            ));
            if self.nav == Nav::Folder && self.center_state.place == Some(FolderPlace::Picked) {
                list = self.folder_children(list);
            }
        }
        self.panel(
            floating_scroll(list.width(Fill).padding(12))
                .width(Fill)
                .height(Fill),
            T::Sidebar,
            None,
            0.,
            false,
        )
        .width(Fill)
        .height(Fill)
        .into()
    }
    fn folder_children<'a>(&self, mut list: Column<'a, Msg>) -> Column<'a, Msg> {
        let Some(root) = &self.root else { return list };
        let mut branch = PathBuf::new();
        let mut depth = 0;
        for component in Path::new(&self.relative).components() {
            branch.push(component);
            depth += 1;
            list =
                list.push(self.folder_branch(&branch, depth, branch == Path::new(&self.relative)));
        }
        for folder in self.entries.iter().filter(|f| f.directory) {
            if let Ok(relative) = folder.path.strip_prefix(root) {
                list = list.push(self.folder_branch(relative, depth + 1, false));
            }
        }
        list
    }
}
pub(super) fn display_path(path: &Path, budget: usize) -> String {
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
