use super::center::{display_path, modified, size};
use super::*;
use crate::shell::center::{Action, FILTERS, SETTINGS};
use crate::shell::context::{Event as ContextEvent, Target};
use crate::shell::desktop::{Interaction, Pane, Preference};
use iced::widget::column;

impl Shell {
    pub(super) fn file_listing(&self, home: bool, folder: bool) -> E<'_> {
        let fire = |a| Msg::Center(a);
        let mut content = Column::new().spacing(10);
        if folder {
            content = content.push(self.breadcrumbs());
            let mut tools = Row::new()
                .spacing(4)
                .align_y(Alignment::Center)
                .push(self.chip(
                    if self.desktop.files_visible {
                        "收起侧栏"
                    } else {
                        "展开侧栏"
                    },
                    Msg::Desktop(Interaction::ToggleFiles),
                    false,
                ))
                .push(self.chip("上一级", Msg::Act(Act::Up), false))
                .push(self.chip("打开文件夹…", fire(Action::BrowseFolder), false));
            if self.root.is_some() {
                tools = tools
                    .push(self.chip("新建文件夹", Msg::Act(Act::Form(Form::NewFolder)), false))
                    .push(self.chip("+ 新建文件", Msg::NewInFolderMenu, false));
            }
            tools = tools
                .push(Space::new().width(Fill))
                .push(self.chip(
                    "列表",
                    fire(Action::Layout(false)),
                    !self.center_state.tiles,
                ))
                .push(self.chip(
                    "大图标",
                    fire(Action::Layout(true)),
                    self.center_state.tiles,
                ));
            content = content.push(if self.width < 900. {
                tools.wrap().into()
            } else {
                iced::Element::from(tools.width(Fill))
            });
            content = content.push(
                text_input("筛选当前文件夹中的名称", &self.center_state.folder_query)
                    .id("folder-name-filter")
                    .on_input(|s| Msg::Center(Action::FolderQuery(s)))
                    .width(240)
                    .size(13)
                    .padding([5, 9]),
            );
        } else {
            content = content.push(
                self.ui
                    .heading(if home { "最近打开" } else { "最近使用" }, 16.),
            );
            let mut filters = Row::new().spacing(4).align_y(Alignment::Center);
            for (i, category) in FILTERS.iter().enumerate() {
                filters = filters.push(self.chip(
                    *category,
                    fire(Action::Filter(i)),
                    self.center_state.filter == i,
                ));
            }
            content = content.push(filters.wrap()).push(
                text_input("筛选文件名或路径", &self.center_state.query)
                    .id("recent-file-filter")
                    .on_input(|s| Msg::Center(Action::Query(s)))
                    .width(240)
                    .size(13)
                    .padding([5, 9]),
            );
        }
        let rows = self
            .center_state
            .visible(if folder { &self.entries } else { &self.recent }, folder);
        if rows.is_empty() {
            return content
                .push(self.empty(
                    if folder && !self.center_state.folder_query.trim().is_empty() {
                        "没有匹配的名称"
                    } else if folder {
                        "此文件夹为空"
                    } else if !self.center_state.query.is_empty() || self.center_state.filter != 0 {
                        "没有匹配的文件"
                    } else {
                        "打开电脑文件后，可在这里继续编辑。"
                    },
                ))
                .into();
        }
        let compact = self.width < 850.;
        let mut list = Column::new();
        if folder && self.center_state.tiles {
            let cols = (((self.width - 320.) / 160.).floor() as usize).clamp(2, 7);
            for group in rows.chunks(cols) {
                let mut line = Row::new().spacing(8);
                for file in group {
                    let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                    let icon: E<'_> = if file.directory {
                        self.glyph('\u{E8B7}', 32., T::Primary).into()
                    } else {
                        Icon::path(&file.path).view(40.)
                    };
                    let body = column![icon, self.ui.label(shorten(&name, 18), 13., T::Text)]
                        .spacing(6)
                        .align_x(Alignment::Center);
                    line = line.push(
                        self.file_interaction(
                            file,
                            self.panel(body.padding(10), T::Card, Some(T::Border), 8., false)
                                .width(Fill)
                                .center_x(Fill)
                                .into(),
                        ),
                    )
                }
                for _ in group.len()..cols {
                    line = line.push(Space::new().width(Fill))
                }
                list = list.push(line);
            }
        } else {
            let mut header = row![
                self.ui
                    .label("名称", 12., T::SecondaryText)
                    .width(Length::FillPortion(4))
            ]
            .align_y(Alignment::Center)
            .spacing(8);
            if !compact {
                header = header
                    .push(
                        self.ui
                            .label(
                                if folder { "大小" } else { "完整路径" },
                                12.,
                                T::SecondaryText,
                            )
                            .width(Length::FillPortion(5)),
                    )
                    .push(self.ui.label("修改日期", 12., T::SecondaryText).width(87));
            }
            header = header.push(Space::new().width(33));
            list = list.push(self.panel(header.padding([8, 10]), T::Sidebar, None, 0., false));
            for file in rows {
                let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                let icon: E<'_> = if file.directory {
                    self.glyph('\u{E8B7}', 22., T::Primary).into()
                } else {
                    Icon::path(&file.path).view(22.)
                };
                let leading = row![icon, self.ui.label(shorten(&name, 42), 13., T::Text)]
                    .spacing(7)
                    .padding([4, 5])
                    .align_y(Alignment::Center);
                let mut row = row![container(leading).width(Length::FillPortion(4))]
                    .align_y(Alignment::Center)
                    .spacing(8);
                if !compact {
                    let info = if folder {
                        if file.directory {
                            "—".into()
                        } else {
                            size(file.bytes)
                        }
                    } else {
                        display_path(&file.path, usize::MAX)
                    };
                    row = row
                        .push(
                            self.ui
                                .label(info, 12., T::SecondaryText)
                                .width(Length::FillPortion(5)),
                        )
                        .push(
                            self.ui
                                .label(modified(file.modified), 12., T::SecondaryText)
                                .width(87),
                        );
                }
                let pin = self.center_state.pins.contains(&file.path);
                if file.directory {
                    row = row.push(Space::new().width(33));
                } else {
                    row = row.push(
                        button(self.glyph(
                            if pin { '\u{E735}' } else { '\u{E734}' },
                            14.,
                            if pin { T::Warning } else { T::SecondaryText },
                        ))
                        .style(button::text)
                        .on_press(fire(Action::Pin(file.path.clone())))
                        .width(33),
                    );
                }
                list = list
                    .push(self.file_interaction(file, row.padding([2, 10]).into()))
                    .push(self.ui.rule());
            }
        }
        content
            .push(
                self.panel(list, T::Paper, Some(T::Border), 8., false)
                    .width(Fill),
            )
            .into()
    }
    fn row_open(&self, file: &DirectoryRow) -> Msg {
        if file.directory {
            let relative = self
                .root
                .as_deref()
                .and_then(|r| file.path.strip_prefix(r).ok())
                .unwrap_or(file.path.as_path());
            Msg::Act(Act::Folder(relative.to_string_lossy().replace('\\', "/")))
        } else {
            Msg::Act(Act::Open(file.path.clone()))
        }
    }
    fn file_interaction<'a>(&self, file: &DirectoryRow, body: E<'a>) -> E<'a> {
        let selected = self
            .interactions
            .selected
            .as_ref()
            .is_some_and(|(p, _)| *p == file.path);
        let body = if selected {
            self.panel(body, T::Selected, Some(T::Focus), 6., false)
                .width(Fill)
                .into()
        } else {
            body
        };
        let row = widget::mouse_area(body)
            .on_press(Msg::Context(ContextEvent::FilePress(
                file.path.clone(),
                file.directory,
            )))
            .on_right_press(Msg::Context(ContextEvent::Open(Target::File(
                file.path.clone(),
                file.directory,
            ))));
        if self.nav == Nav::Folder {
            row.on_double_click(self.row_open(file)).into()
        } else {
            row.into()
        }
    }
    pub(super) fn preferences(&self) -> E<'_> {
        let mut sections = Column::new().spacing(5);
        for (i, title) in SETTINGS.iter().enumerate() {
            sections = sections.push(self.nav_row(
                *title,
                Msg::Center(Action::Settings(i)),
                self.center_state.settings == i,
            ))
        }
        let p = &self.desktop.prefs;
        let toggle = |label: &str, enabled: bool, msg: Msg| {
            row![
                self.ui.label(label.to_owned(), 14., T::Text).width(Fill),
                self.chip(if enabled { "开启" } else { "关闭" }, msg, enabled)
            ]
            .align_y(Alignment::Center)
        };
        let mut body = Column::new()
            .spacing(16)
            .push(self.ui.heading(SETTINGS[self.center_state.settings], 17.));
        match self.center_state.settings {
            0 => {
                body = body
                    .push(toggle(
                        "流畅动效",
                        p.smooth_motion,
                        Msg::Preference(Preference::SmoothMotion(!p.smooth_motion)),
                    ))
                    .push(toggle(
                        "下次启动时恢复窗口和标签",
                        p.remember_session,
                        Msg::Preference(Preference::RememberSession(!p.remember_session)),
                    ))
                    .push(self.ui.heading("常用文件夹", 14.));
                for root in &self.roots {
                    body = body.push(
                        row![
                            self.ui
                                .label(display_path(root, 70), 13., T::Text)
                                .width(Fill),
                            self.chip("移除", Msg::Act(Act::RemoveRoot(root.clone())), false)
                        ]
                        .align_y(Alignment::Center),
                    );
                }
                body = body.push(self.chip("添加文件夹…", Msg::Act(Act::AddRoot), false));
            }
            1 => {
                let mut choices = Row::new().spacing(5);
                for theme in desktop::AppTheme::ALL {
                    choices = choices.push(self.chip(
                        &theme.to_string(),
                        Msg::Preference(Preference::Theme(theme)),
                        p.app_theme == theme,
                    ));
                }
                body = body
                    .push(self.ui.heading("应用主题", 14.))
                    .push(choices.wrap())
                    .push(self.ui.label("Markdown 默认主题", 14., T::Text));
                let mut themes = Row::new().spacing(5);
                for (key, title) in [
                    ("clear", "清朗白"),
                    ("paper", "宣纸墨韵"),
                    ("academic", "学术稿纸"),
                    ("night", "静夜墨蓝"),
                ] {
                    themes = themes.push(self.chip(
                        title,
                        Msg::Preference(Preference::MarkdownTheme(key.into())),
                        p.markdown_theme == key,
                    ))
                }
                body = body.push(themes.wrap());
            }
            2 => {
                body = body
                    .push(toggle(
                        "保存前自动保留历史版本",
                        p.backup_before_save,
                        Msg::Preference(Preference::BackupBeforeSave(!p.backup_before_save)),
                    ))
                    .push(
                        self.ui
                            .label("最近一次保存的恢复副本始终保留。", 13., T::SecondaryText),
                    )
                    .push(self.chip("查看原件历史快照", Msg::Act(Act::Nav(Nav::Backups)), false));
            }
            _ => {
                body = body
                    .push(self.chip("打开快捷键总表", Msg::Command(Command::Shortcuts), false))
                    .push(self.ui.label("文澜 WenLan Office", 14., T::Text));
            }
        }
        let body = self
            .panel(body.padding(16), T::Paper, Some(T::Border), 8., false)
            .width(Fill);
        if self.width < 700. {
            column![sections, body].spacing(8).into()
        } else {
            row![container(sections).width(170), body]
                .spacing(16)
                .into()
        }
    }
    pub(super) fn files_sidebar<'a>(&'a self, body: E<'a>) -> E<'a> {
        self.side_panel(Pane::Files, body)
    }
}
