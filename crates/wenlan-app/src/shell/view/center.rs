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
            Nav::Home => "文澜本地文件中心",
            Nav::Recent => "最近打开",
            Nav::Tree => "工作区项目树",
            Nav::Favorites => "收藏文稿",
            Nav::Backups => "原件备份与恢复",
            Nav::Trash => "回收站",
            Nav::Folder => "授权目录",
        };
        let mut c = Column::new().spacing(if self.width < 840. { 12. } else { 18. });
        let headline = column![
            self.ui.heading(title, 24.),
            self.ui.label(
                match self.nav {
                    Nav::Home => "统一管理磁盘文件与工作区文稿，分别查看草稿与写回状态。",
                    Nav::Backups => "查看每次写回前保留的原件，恢复或导出选中的版本。",
                    Nav::Tree => "管理本地页面、子页与收藏。工作区修订保存在 SQLite WAL 中。",
                    Nav::Folder => "浏览授权范围内的文件与子目录。",
                    Nav::Trash => "恢复移入回收站的磁盘文件或工作区文稿。",
                    _ => "打开本地文件或继续编辑工作区文稿。",
                },
                13.,
                T::SecondaryText
            )
        ]
        .spacing(5)
        .width(Fill);
        let controls = row![
            self.ui.action(
                if self.width > 1040. {
                    "⌕  Ctrl+K 全文检索"
                } else {
                    "检索"
                },
                Msg::Command(Command::Search),
                Button::Outline
            ),
            self.ui
                .action("打开磁盘文件", Msg::Act(Act::PickFile), Button::Outline),
            self.ui.action("+ 新建文稿", Msg::NewMenu, Button::Primary)
        ]
        .spacing(6);
        if self.width > 890. {
            c = c.push(row![headline, controls].align_y(Alignment::Center))
        } else {
            c = c.push(headline).push(controls)
        }
        if self.nav == Nav::Home {
            c = c.push(
                row![
                    self.ui.heading("快速新建", 14.),
                    Space::new().width(Fill),
                    self.chip("+ TXT 文本", Msg::Act(Act::NewFile("txt".into())), false),
                    self.chip("+ 工作区笔记", Msg::Act(Act::NewNote(None)), false)
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            );
            let specs = [
                (
                    "W",
                    "Word 文档",
                    "DOCX · 分页与 OMath",
                    T::FileWord,
                    Act::Plan("Word 文档".into()),
                ),
                (
                    "X",
                    "Excel 表格",
                    "XLSX · 稀疏网格",
                    T::FileExcel,
                    Act::Plan("Excel 表格".into()),
                ),
                (
                    "P",
                    "PPT 演示",
                    "PPTX · 母版与动画",
                    T::FilePpt,
                    Act::Plan("PPT 演示".into()),
                ),
                (
                    "M",
                    "Markdown",
                    "即时预览与代码块",
                    T::FileMarkdown,
                    Act::NewFile("md".into()),
                ),
                (
                    "◇",
                    "流程图白板",
                    "流程图与泳道",
                    T::Whiteboard,
                    Act::Plan("流程图白板".into()),
                ),
                (
                    "▦",
                    "多维表格",
                    "表格、看板与日历",
                    T::WorkspaceBase,
                    Act::Plan("多维表格".into()),
                ),
            ];
            let count = if self.width >= 1150. {
                6
            } else if self.width > 640. {
                3
            } else {
                2
            };
            for chunk in specs.chunks(count) {
                let mut r = Row::new().spacing(8);
                for (letter, title, sub, token, action) in chunk {
                    let mark = self
                        .panel(
                            self.ui
                                .heading(*letter, 17.)
                                .color(self.ui.color(T::OnPrimary)),
                            *token,
                            None,
                            6.,
                            false,
                        )
                        .center_x(30)
                        .center_y(33);
                    let info = column![
                        self.ui.heading(*title, 13.),
                        self.ui.label(*sub, 10., T::SecondaryText)
                    ]
                    .spacing(3);
                    let contents = row![mark, info].spacing(8).align_y(Alignment::Center);
                    r = r.push(
                        button(
                            self.panel(contents, T::Card, Some(T::Border), 7., true)
                                .padding([10, 9])
                                .width(Fill),
                        )
                        .padding(0)
                        .on_press(Msg::Act(action.clone()))
                        .style(button::text)
                        .width(Fill),
                    );
                }
                c = c.push(r)
            }
        }
        let mut table = Column::new().spacing(0);
        let mut head = Row::new().align_y(Alignment::Center).spacing(4);
        head = head
            .push(self.ui.heading(
                match self.nav {
                    Nav::Home => "最近文稿与本地磁盘文件",
                    Nav::Folder => "文件列表",
                    _ => title,
                },
                15.,
            ))
            .push(Space::new().width(Fill));
        if self.nav == Nav::Home && self.width >= 860. {
            for (f, n) in [
                (Filter::All, "全部"),
                (Filter::Disk, "磁盘文件"),
                (Filter::Workspace, "工作区文稿"),
                (Filter::Protected, "原包保护"),
            ] {
                head = head.push(self.chip(n, Msg::Act(Act::Filter(f)), self.filter == f));
            }
        }
        if self.nav == Nav::Folder {
            head = head
                .push(self.chip("上一级", Msg::Act(Act::Up), false))
                .push(self.chip("新建文件夹", Msg::Act(Act::Form(Form::NewFolder)), false))
        }
        if self.nav == Nav::Tree {
            head = head.push(self.ui.action(
                "+ 新建笔记",
                Msg::Act(Act::NewNote(None)),
                Button::Primary,
            ))
        }
        table = table.push(head.padding([12, 14])).push(self.ui.rule());
        let mut rows = 0;
        match self.nav {
            Nav::Home | Nav::Recent | Nav::Folder => {
                if self.nav == Nav::Folder {
                    if let Some(root) = &self.root {
                        let curr = root.join(&self.relative);
                        table = table.push(
                            row![
                                self.ui
                                    .label(curr.display().to_string(), 12., T::ImportantText)
                                    .width(Fill),
                                self.chip(
                                    "+ Markdown",
                                    Msg::Act(Act::Form(Form::NewInFolder("md".into()))),
                                    false
                                ),
                                self.chip(
                                    "+ TXT",
                                    Msg::Act(Act::Form(Form::NewInFolder("txt".into()))),
                                    false
                                ),
                                self.chip(
                                    "移除授权",
                                    Msg::Act(Act::RemoveRoot(root.clone())),
                                    false
                                )
                            ]
                            .padding(6),
                        );
                    } else {
                        table = table.push(self.ui.action(
                            "添加授权目录",
                            Msg::Act(Act::AddRoot),
                            Button::Outline,
                        ))
                    }
                }
                let hdr = self.data_row(
                    "名称与格式",
                    "来源位置",
                    "保存与保护",
                    "体积",
                    "最近修改",
                    None,
                );
                table = table
                    .push(self.panel(hdr, T::AppShell, None, 0., false).width(Fill))
                    .push(self.ui.rule());
                if self.nav != Nav::Home || self.filter != Filter::Workspace {
                    for f in if self.nav == Nav::Folder {
                        &self.entries
                    } else {
                        &self.recent
                    } {
                        let name = f.path.file_name().unwrap_or_default().to_string_lossy();
                        let ext = f
                            .path
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or_default();
                        let fmt = FileFormat::from_extension(ext);
                        if self.nav == Nav::Home
                            && self.filter == Filter::Protected
                            && !matches!(fmt, Some(FileFormat::Xlsm | FileFormat::Pdf))
                        {
                            continue;
                        }
                        let rel = self
                            .root
                            .as_ref()
                            .and_then(|p| f.path.strip_prefix(p).ok())
                            .map(|p| p.to_string_lossy().replace('\\', "/"));
                        let action = if f.directory {
                            Act::Folder(rel.clone().unwrap_or_default())
                        } else {
                            Act::Open(f.path.clone())
                        };
                        let state = self
                            .tabs
                            .iter()
                            .find(|t| matches!(&t.origin,Origin::Disk(b) if b.file.path==f.path))
                            .map(|t| t.state())
                            .or_else(|| f.save_label())
                            .unwrap_or(if f.directory {
                                "目录"
                            } else {
                                "磁盘原件"
                            });
                        let status = match fmt {
                            Some(FileFormat::Xlsm) => format!("{state} · 宏只读"),
                            Some(FileFormat::Pdf) => format!("{state} · 副本输出"),
                            _ => state.to_owned(),
                        };
                        let line = self.data_row(
                            &name,
                            &f.path
                                .parent()
                                .unwrap_or(Path::new(""))
                                .display()
                                .to_string(),
                            &status,
                            &size(f.bytes),
                            &modified(f.modified),
                            Some((
                                action,
                                if f.directory {
                                    "DIR".into()
                                } else {
                                    ext.to_uppercase()
                                },
                                fmt.map(format_token).unwrap_or(T::SecondaryText),
                            )),
                        );
                        table = table.push(line);
                        if self.nav == Nav::Folder
                            && let Some(v) = rel
                        {
                            table = table.push(
                                row![
                                    Space::new().width(Fill),
                                    self.chip(
                                        "重命名",
                                        Msg::Act(Act::Form(Form::RenameFile(v.clone()))),
                                        false
                                    ),
                                    self.chip(
                                        "移动",
                                        Msg::Act(Act::Form(Form::MoveFile(v.clone()))),
                                        false
                                    ),
                                    self.chip("回收", Msg::Act(Act::Recycle(v)), false)
                                ]
                                .padding([0, 10]),
                            );
                        }
                        table = table.push(self.ui.rule());
                        rows += 1;
                    }
                }
                if self.nav == Nav::Home && matches!(self.filter, Filter::All | Filter::Workspace) {
                    for p in self.pages.iter().filter(|p| !p.trashed).take(12) {
                        table = table
                            .push(self.data_row(
                                &p.title,
                                "本地工作区",
                                &format!("WAL 修订 {}", p.revision),
                                "—",
                                "—",
                                Some((Act::Note(p.id), "文稿".into(), T::WorkspaceDocument)),
                            ))
                            .push(self.ui.rule());
                        rows += 1;
                    }
                }
            }
            Nav::Tree | Nav::Trash | Nav::Favorites => {
                for (depth, p) in self.page_tree(self.nav == Nav::Trash) {
                    if self.nav == Nav::Favorites && !p.favorite
                        || self.nav == Nav::Trash && depth != 0
                    {
                        continue;
                    }
                    let mut r = Row::new().spacing(5).align_y(Alignment::Center).push(
                        self.ui
                            .action(
                                format!(
                                    "{}{} {}",
                                    "  ".repeat(depth.min(10)),
                                    if p.favorite { "★" } else { "·" },
                                    p.title
                                ),
                                Msg::Act(Act::Note(p.id)),
                                Button::Plain,
                            )
                            .width(Fill),
                    );
                    if p.trashed {
                        r = r.push(self.chip("恢复", Msg::Act(Act::TrashNote(p.id, false)), false))
                    } else {
                        for (label, act) in [
                            ("+ 子页", Act::NewNote(Some(p.id))),
                            ("改名", Act::Form(Form::RenameNote(p.id))),
                            ("移动", Act::Form(Form::MoveNote(p.id))),
                            (
                                if p.favorite { "取消收藏" } else { "收藏" },
                                Act::Favorite(p.id, !p.favorite),
                            ),
                            ("导出", Act::ExportNote(p.id)),
                            ("回收", Act::TrashNote(p.id, true)),
                        ] {
                            r = r.push(self.chip(label, Msg::Act(act), false))
                        }
                    }
                    table = table
                        .push(scrollable(r.padding([5, 10])).direction(
                            widget::scrollable::Direction::Horizontal(Default::default()),
                        ))
                        .push(self.ui.rule());
                    rows += 1;
                }
                if self.nav == Nav::Trash {
                    for t in &self.trash {
                        table = table.push(
                            row![
                                self.ui
                                    .label(t.original.display().to_string(), 13., T::Text)
                                    .width(Fill),
                                self.chip("恢复文件", Msg::Act(Act::Restore(t.key.clone())), false)
                            ]
                            .padding(8),
                        );
                        rows += 1;
                    }
                }
            }
            Nav::Backups => {
                for b in &self.backups {
                    let hash = b.digest[..5]
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>();
                    let label = format!(
                        "{}  ·  {}  ·  {}  ·  {}",
                        b.path.file_name().unwrap_or_default().to_string_lossy(),
                        if b.latest {
                            "最近原件"
                        } else {
                            "历史原件"
                        },
                        size(b.bytes),
                        hash
                    );
                    table = table
                        .push(
                            row![
                                self.ui.label(label, 13., T::Text).width(Fill),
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
                            .align_y(Alignment::Center)
                            .padding(8),
                        )
                        .push(self.ui.rule());
                    rows += 1;
                }
            }
        }
        if rows == 0 {
            table = table.push(
                column![
                    self.ui.heading(
                        match self.nav {
                            Nav::Backups => "暂无原件备份",
                            Nav::Trash => "回收站为空",
                            Nav::Favorites => "还没有收藏文稿",
                            Nav::Folder => "目录中没有可显示的文件",
                            _ => "这里还没有文稿",
                        },
                        16.
                    ),
                    self.ui.label(
                        if self.nav == Nav::Backups {
                            "在磁盘标签中保存后，可在此恢复写回前的原件。"
                        } else {
                            "可以打开已有磁盘文件，或从工作区创建第一篇笔记。"
                        },
                        13.,
                        T::SecondaryText
                    )
                ]
                .spacing(6)
                .padding(24),
            );
        }
        c = c.push(
            self.panel(table, T::Card, Some(T::Border), 8., true)
                .width(Fill),
        );
        if home_nav(self.nav) {
            let mut r = Row::new().spacing(8);
            for (title, body, act) in [
                ("授权目录", "浏览目录与管理本地文件", Act::AddRoot),
                ("工作区", "页面树与全文检索", Act::Nav(Nav::Tree)),
                ("原件备份", "查看写回前的历史副本", Act::Nav(Nav::Backups)),
            ] {
                r = r.push(
                    button(
                        self.panel(
                            column![
                                self.ui.heading(title, 13.),
                                self.ui.label(body, 11., T::SecondaryText)
                            ]
                            .spacing(4),
                            T::Card,
                            Some(T::Border),
                            6.,
                            false,
                        )
                        .padding(10)
                        .width(Fill),
                    )
                    .padding(0)
                    .width(Fill)
                    .style(button::text)
                    .on_press(Msg::Act(act)),
                )
            }
            c = c.push(r);
        }
        if Local::legacy_path().is_some() {
            c = c.push(
                self.ui
                    .action("迁入砚页旧工作区…", Msg::Act(Act::Migrate), Button::Outline),
            )
        }
        scrollable(c.padding(if self.width < 820. { 12 } else { 24 }))
            .width(Fill)
            .height(Fill)
            .into()
    }
    fn data_row(
        &self,
        title: &str,
        path: &str,
        state: &str,
        size: &str,
        time: &str,
        item: Option<(Act, String, T)>,
    ) -> E<'_> {
        let mut line = Row::new().align_y(Alignment::Center).spacing(8);
        let mut lead = Row::new().align_y(Alignment::Center).spacing(8);
        if let Some((_, format, color)) = &item {
            lead = lead.push(self.ui.badge(format, color.to_owned(), T::OnPrimary))
        }
        let wrap = |s: &str, n: usize| {
            let mut chars = s.chars();
            let mut val = chars.by_ref().take(n).collect::<String>();
            if chars.next().is_some() {
                val.push('…')
            }
            val
        };
        lead = lead.push(self.ui.label(
            wrap(title, if self.width >= 1100. { 37 } else { 24 }),
            13.,
            T::Text,
        ));
        line = line.push(lead.width(Length::FillPortion(4)));
        if self.width >= 1000. {
            line = line.push(
                self.ui
                    .label(wrap(path, 42), 12., T::SecondaryText)
                    .width(Length::FillPortion(4)),
            )
        }
        line = line.push(
            container(if item.is_some() {
                self.ui.badge(state, T::Hover, T::ImportantText)
            } else {
                self.ui.label(state, 12., T::ImportantText).into()
            })
            .width(Length::FillPortion(3)),
        );
        if self.width > 750. {
            line = line.push(self.ui.label(size, 12., T::SecondaryText).width(65));
        }
        if self.width > 1150. {
            line = line.push(self.ui.label(time, 12., T::SecondaryText).width(90));
        }
        let line = line.padding([10, 12]);
        if let Some((a, _, _)) = item {
            let t = self.ui.clone();
            button(line)
                .width(Fill)
                .on_press(Msg::Act(a))
                .padding(0)
                .style(move |_, s| button::Style {
                    background: Some(
                        t.color(
                            if matches!(s, button::Status::Hovered | button::Status::Pressed) {
                                T::Hover
                            } else {
                                T::Card
                            },
                        )
                        .into(),
                    ),
                    text_color: t.color(T::Text),
                    ..Default::default()
                })
                .into()
        } else {
            line.into()
        }
    }
}
fn home_nav(n: Nav) -> bool {
    n == Nav::Home
}
