use super::*;
use iced::widget::column;
use wenlan_app::ui::floating_scroll;
mod ribbon;
use wenlan_app::{pdf_view::PdfTab, ui::Icon};
use wenlan_doc::{
    markdown::{Alignment as TableAlignment, InsertBlock},
    text::{LineCommand, LineEnding},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EditorMenu {
    File,
    StatusEncoding,
    Endings,
    Statistics,
}

impl Shell {
    pub(in crate::shell) fn editor_menu_items(&self, menu: EditorMenu) -> Vec<(String, Msg)> {
        use EditorMenu::*;
        let id = self.active;
        let tab = self.tab();
        let write = |m| Msg::Writing(id, m);
        let cmd = Msg::Command;
        let mut items: Vec<(String, Msg)> = Vec::new();
        let mut add = |s: &str, m: Msg| items.push((s.into(), m));
        match menu {
            File => {
                add("新建 Markdown", Msg::Act(Act::NewFile("md".into())));
                add("新建纯文本", Msg::Act(Act::NewFile("txt".into())));
                add("打开…    Ctrl+O", cmd(Command::Open));
                add(
                    if matches!(&tab.body, Body::Office(p) if !p.editable() || p.import_notice.is_some())
                    {
                        "保存副本…    Ctrl+S"
                    } else if matches!(tab.body, Body::Pdf(_)) {
                        "保存副本…    Ctrl+S"
                    } else {
                        "保存    Ctrl+S"
                    },
                    cmd(Command::Save),
                );
                add("另存为…    Ctrl+Shift+S", cmd(Command::SaveAs));
                if matches!(&tab.body,Body::Writing(w) if w.is_markdown()) {
                    add("导出 PDF…", write(WritingMsg::Export));
                }
                if let Body::Pdf(p) = &tab.body
                    && !p.copy_only()
                {
                    add("保存到原文件…", Msg::Pdf(id, PdfMessage::RequestOriginal));
                }
                if let Body::Office(preview) = &tab.body
                    && preview.can_export()
                {
                    add(
                        "导出 PDF…",
                        Msg::Office(id, wenlan_app::office::Message::ExportPdf),
                    );
                }
                if matches!(&tab.body, Body::Office(p) if p.editable() && matches!(p.format(), FileFormat::Xlsx|FileFormat::Xlsm))
                {
                    use wenlan_app::office::Message as O;
                    add("导入 CSV 为新工作表…", Msg::Office(id, O::ImportCsv));
                    add("导出 CSV · UTF-8…", Msg::Office(id, O::ExportCsv(false)));
                    add("导出 CSV · UTF-8 BOM…", Msg::Office(id, O::ExportCsv(true)));
                }
                add("打印…    Ctrl+P", cmd(Command::Print));
                add("原件备份", Msg::Act(Act::Nav(Nav::Backups)));

                add("关闭文稿    Ctrl+W", cmd(Command::Close));
            }
            StatusEncoding => {
                for (label, enc, bom) in [
                    ("UTF-8", TextEncoding::Utf8, false),
                    ("UTF-8 BOM", TextEncoding::Utf8, true),
                    ("UTF-16LE BOM", TextEncoding::Utf16Le, true),
                    ("UTF-16BE BOM", TextEncoding::Utf16Be, true),
                    ("UTF-16LE", TextEncoding::Utf16Le, false),
                    ("UTF-16BE", TextEncoding::Utf16Be, false),
                    ("GBK", TextEncoding::Gbk, false),
                    ("GB18030", TextEncoding::Gb18030, false),
                ] {
                    add(label, write(WritingMsg::FormatEncoding(enc, bom)));
                }
            }
            Endings => {
                for (label, e) in [
                    ("Windows · CRLF", LineEnding::CrLf),
                    ("Unix · LF", LineEnding::Lf),
                    ("经典 Mac · CR", LineEnding::Cr),
                ] {
                    add(label, write(WritingMsg::Ending(e)));
                }
            }
            Statistics => add("关闭", Msg::EditorMenu(None)),
        }
        items
    }
    fn editor_dropdown(&self, menu: EditorMenu) -> E<'_> {
        let mut c = Column::new().spacing(1);
        if menu == EditorMenu::Statistics
            && let Body::Writing(w) = &self.tab().body
        {
            let stats = w.stats();
            c = c.push(self.ui.heading("文稿统计", 14.));
            for (label, n) in [
                ("中文字", stats.chinese),
                ("英文词", stats.words),
                ("代码行", stats.code_lines),
                ("已完成待办", stats.done),
                ("全部待办", stats.tasks),
                ("预计阅读分钟", stats.minutes),
            ] {
                c = c.push(
                    row![
                        self.ui.label(label, 13., T::SecondaryText),
                        Space::new().width(Fill),
                        self.ui.label(n.to_string(), 13., T::Text)
                    ]
                    .padding([3, 4]),
                );
            }
        }
        for (i, (label, message)) in self.editor_menu_items(menu).into_iter().enumerate() {
            let active = self.ribbon_active(&message);
            c = c.push(
                self.ui
                    .action(
                        label,
                        message,
                        if self.interactions.modal_index == Some(i) || active {
                            Button::Active
                        } else {
                            Button::Plain
                        },
                    )
                    .width(Fill)
                    .padding([4, 10]),
            );
        }
        let popup = self
            .panel(
                floating_scroll(c).height(Length::Shrink),
                T::Popover,
                Some(T::Border),
                8.,
                true,
            )
            .width(218)
            .max_height((self.height - 108.).max(160.))
            .padding(5);
        widget::opaque(self.popover(popup.into())).into()
    }
}

impl Shell {
    pub(in crate::shell) fn load_markdown_siblings(&mut self) -> Result<()> {
        self.siblings.clear();
        if !self.markdown_files {
            return Ok(());
        }
        if let (Origin::Disk(disk), Body::Writing(w)) = (&self.tab().origin, &self.tab().body)
            && w.is_markdown()
        {
            let path = disk.file.path.clone();
            if let Some(parent) = path.parent()
                && (self.roots.iter().any(|root| parent.starts_with(root))
                    || self
                        .markdown_directory
                        .as_deref()
                        .is_some_and(|dir| parent.starts_with(dir)))
            {
                match self.db()?.markdown_files(parent) {
                    Ok(siblings) => self.siblings = siblings,
                    Err(error) => {
                        self.report_error(format!("无法打开文件夹 · {error:#}"));
                        self.siblings.push(path);
                    }
                }
            } else {
                self.siblings.push(path);
            }
        }
        Ok(())
    }

    fn small_button<'a>(
        &self,
        title: impl Into<String>,
        msg: Msg,
        active: bool,
    ) -> widget::Button<'a, Msg> {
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
            .padding([1, 7])
    }

    fn writing_side<'a>(&'a self, w: &'a Writing) -> E<'a> {
        let id = self.active;
        let switch = row![
            self.small_button(
                "文件",
                Msg::Act(Act::MarkdownFiles(true)),
                self.markdown_files
            ),
            self.small_button(
                "大纲",
                Msg::Act(Act::MarkdownFiles(false)),
                !self.markdown_files
            ),
            Space::new().width(Fill),
            self.small_button("×", Msg::Act(Act::Outline), false)
        ]
        .align_y(Alignment::Center);
        let content = if self.markdown_files {
            let mut files = Column::new().spacing(2);
            if matches!(self.tab().origin, Origin::Disk(_)) {
                files = files.push(self.small_button(
                    "打开文件夹…",
                    Msg::Act(Act::MarkdownDirectory),
                    false,
                ));
            }
            for path in &self.siblings {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                files = files.push(
                    button(
                        row![
                            Icon::Markdown.view::<Msg>(20.),
                            self.ui.label(name, 13., T::Text)
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .on_press(Msg::Act(Act::Open(path.clone())))
                    .style(button::text)
                    .width(Fill)
                    .padding([4, 5]),
                );
            }
            if self.siblings.is_empty() && matches!(self.tab().origin, Origin::Note { .. }) {
                files = files.push(
                    row![
                        Icon::Document.view::<Msg>(20.),
                        self.ui.label(&self.tab().title, 13., T::Text)
                    ]
                    .spacing(6),
                );
            }
            floating_scroll(files).height(Fill).into()
        } else {
            w.outline(&self.ui).map(move |m| Msg::Writing(id, m))
        };
        self.panel(
            column![switch, self.ui.rule(), content]
                .padding(8)
                .spacing(8),
            T::Sidebar,
            None,
            0.,
            false,
        )
        .width(Fill)
        .height(Fill)
        .into()
    }

    fn writing_canvas<'a>(&'a self, w: &'a Writing) -> E<'a> {
        let scene: E<'_> = if self.cpu
            && let Some(bitmap) = &self.bitmap
        {
            image(bitmap.clone())
                .content_fit(ContentFit::Fill)
                .width(Fill)
                .height(Fill)
                .into()
        } else if let Some(frame) = &self.frame {
            widget::Shader::new(frame.primitive(1.))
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
        let id = self.active;
        let paper: E<'_> = self
            .panel(view, T::Paper, None, 0., false)
            .width(Fill)
            .height(Fill)
            .into();
        let paper = if let Some(caret) = w.caret_overlay(&self.ui) {
            widget::stack![paper, caret.map(move |m| Msg::Writing(id, m))].into()
        } else {
            paper
        };
        let paper = if let Some((bounds, picker)) = w.language_picker(&self.ui, self.region.size())
        {
            let x = bounds.x as f32;
            let y = bounds.y as f32;
            let overlay = column![
                Space::new().height(y),
                row![
                    Space::new().width(x),
                    widget::opaque(self.popover(picker.map(move |m| Msg::Writing(id, m))))
                ]
            ];
            widget::stack![paper, overlay].into()
        } else {
            paper
        };
        let mut r = Row::new().height(Fill);
        if w.is_markdown() {
            r = r.push(self.side_panel(desktop::Pane::Markdown, self.writing_side(w)));
        }
        let paper = if let Some(tools) = w.panel_tools(&self.ui) {
            widget::stack![
                paper,
                container(widget::opaque(
                    self.popover(tools.map(move |m| Msg::Writing(id, m)))
                ))
                .align_right(Fill)
                .padding(8)
            ]
            .into()
        } else {
            paper
        };
        r.push(paper).width(Fill).height(Fill).into()
    }

    pub(super) fn editor(&self) -> E<'_> {
        let t = self.tab();
        let id = self.active;
        let body: E<'_> = match &t.body {
            Body::Home => return self.center(),
            Body::Writing(w) => self.writing_canvas(w),
            Body::Pdf(p) => {
                let width = self
                    .desktop
                    .side_width(desktop::Pane::Pdf)
                    .min(self.width * 0.56);
                let base = p
                    .view_with_panels(&self.ui, width, self.desktop.drawer_width())
                    .map(move |m| Msg::Pdf(id, m));
                if width > 6. {
                    widget::stack![
                        base,
                        row![
                            Space::new().width(width - 6.),
                            self.divider(desktop::Pane::Pdf)
                        ]
                    ]
                    .into()
                } else {
                    base
                }
            }
            Body::Office(preview) => {
                self.with_gate_probe(preview.view(&self.ui).map(move |m| Msg::Office(id, m)))
            }
        };
        let Some(menu) = self.editor_menu else {
            return body;
        };
        let dismiss = button(Space::new().width(Fill).height(Fill))
            .padding(0)
            .style(button::text)
            .on_press(Msg::EditorMenu(None));
        let popover = self.editor_dropdown(menu);
        let anchored: E<'_> = match menu {
            EditorMenu::Statistics | EditorMenu::StatusEncoding | EditorMenu::Endings => {
                container(popover)
                    .align_bottom(Fill)
                    .align_right(Fill)
                    .padding([2, 8])
                    .into()
            }
            _ => row![Space::new().width(5.), popover].into(),
        };
        widget::stack![context::inert(body), dismiss, anchored].into()
    }

    pub(super) fn statusbar(&self) -> E<'_> {
        let t = self.tab();
        let id = t.id;
        let mut r = Row::new().align_y(Alignment::Center).spacing(5);
        let saved = t.state();
        let state = self.ui.label(
            format!("● {saved}"),
            11.,
            if t.disk_dirty() {
                T::ImportantText
            } else {
                T::SecondaryText
            },
        );
        match &t.body {
            Body::Writing(w) => {
                let markdown = w.is_markdown();
                if markdown {
                    let (src, focus, typewriter) = w.view_modes();
                    for (label, msg, on) in [
                        (
                            "侧栏",
                            Msg::Act(Act::Outline),
                            if self.width < 760. {
                                self.narrow_outline
                            } else {
                                self.outline
                            },
                        ),
                        ("</> 源码", Msg::Writing(id, WritingMsg::ToggleMode), src),
                        ("专注", Msg::Writing(id, WritingMsg::Focus), focus),
                        (
                            "打字机",
                            Msg::Writing(id, WritingMsg::Typewriter),
                            typewriter,
                        ),
                    ] {
                        r = r.push(self.small_button(label, msg, on).padding([0, 4]));
                    }
                    r = r.push(self.small_button(
                        format!("主题 · {}", w.theme.label()),
                        Msg::Act(Act::EditorTab(2)),
                        !self.collapsed && w.ribbon_tab == 2,
                    ));
                } else {
                    r = r.push(self.ui.label(
                        format!("第 {} 行", w.current_line()),
                        12.,
                        T::ImportantText,
                    ));
                }
                r = r.push(Space::new().width(Fill));
                let feedback = if !self.notice.is_empty() {
                    self.notice.as_str()
                } else {
                    w.feedback()
                };
                if !feedback.is_empty() && self.width >= 760. {
                    r = r.push(self.ui.label(
                        feedback.chars().take(45).collect::<String>(),
                        11.,
                        T::SecondaryText,
                    ));
                }
                if let Some(progress) = w.job_progress() {
                    r = r
                        .push(
                            widget::progress_bar(0.0..=100., progress)
                                .length(78)
                                .girth(4),
                        )
                        .push(self.small_button(
                            "取消",
                            Msg::Writing(id, WritingMsg::CancelJob),
                            false,
                        ));
                }
                r = r.push(state);
                if markdown {
                    let stats = w.stats();
                    r = r
                        .push(self.ui.label(
                            format!("{} · {}", w.encoding_label(), w.ending_label()),
                            11.,
                            T::SecondaryText,
                        ))
                        .push(self.small_button(
                            format!("{} 字 ▾", stats.chinese + stats.words),
                            Msg::EditorMenu(Some(EditorMenu::Statistics)),
                            self.editor_menu == Some(EditorMenu::Statistics),
                        ));
                } else {
                    r = r
                        .push(self.small_button(
                            format!("{} ▾", w.encoding_label()),
                            Msg::EditorMenu(Some(EditorMenu::StatusEncoding)),
                            self.editor_menu == Some(EditorMenu::StatusEncoding),
                        ))
                        .push(self.small_button(
                            format!("{} ▾", w.ending_label()),
                            Msg::EditorMenu(Some(EditorMenu::Endings)),
                            self.editor_menu == Some(EditorMenu::Endings),
                        ));
                }
            }
            Body::Pdf(p) => {
                r = r
                    .push(p.status_controls(&self.ui).map(move |m| Msg::Pdf(id, m)))
                    .push(state);
                if let Some(job) = self.pdf_exports.get(&id) {
                    let percent = job
                        .percent
                        .load(std::sync::atomic::Ordering::Relaxed)
                        .min(100);
                    let cancelling = job.cancel.load(std::sync::atomic::Ordering::Acquire);
                    r = r
                        .push(self.ui.label(
                            if cancelling {
                                "正在取消".into()
                            } else {
                                format!("{} {percent}%", job.label)
                            },
                            11.,
                            T::ImportantText,
                        ))
                        .push(
                            widget::progress_bar(0.0..=100., percent as f32)
                                .length(78)
                                .girth(4),
                        );
                    if !cancelling {
                        r = r.push(self.small_button("取消", Msg::CancelPdfCopy(id), false));
                    }
                } else if !self.notice.is_empty() {
                    r = r.push(self.ui.label(
                        self.notice.chars().take(30).collect::<String>(),
                        11.,
                        T::ImportantText,
                    ));
                } else if p.status != "本地 PDF" && !p.status.is_empty() {
                    r = r.push(self.ui.label(
                        p.status.chars().take(30).collect::<String>(),
                        11.,
                        T::ImportantText,
                    ));
                }
            }
            Body::Office(p) => {
                if let Some(pages) = p.word_page_controls(&self.ui) {
                    r = r.push(pages.map(move |m| Msg::Office(id, m)));
                }
                r = r
                    .push(self.ui.label(p.status(), 12., T::ImportantText))
                    .push(Space::new().width(Fill));
                if !self.notice.is_empty() {
                    r = r.push(self.ui.label(&self.notice, 12., T::ImportantText));
                }
                if let Some(percent) = p.sheet_zoom() {
                    use wenlan_app::office::{Message as O, SheetEvent as S};
                    let id = self.active;
                    let zoom = move |value| Msg::Office(id, O::Sheet(S::Zoom(value)));
                    r = r
                        .push(self.small_button("−", zoom(percent.saturating_sub(10)), false))
                        .push(
                            iced::widget::slider(50..=200, percent, zoom)
                                .step(5u16)
                                .width(80),
                        )
                        .push(self.small_button("＋", zoom(percent + 10), false))
                        .push(self.ui.label(format!("{percent}%"), 12., T::SecondaryText));
                }
                r = r.push(self.ui.label(
                    if p.editable() {
                        "可编辑"
                    } else {
                        "兼容预览"
                    },
                    12.,
                    T::SecondaryText,
                ));
            }
            _ => {
                r = r.push(self.ui.label(&self.notice, 12., T::ImportantText));
            }
        }
        self.panel(r.padding([0, 8]), T::Toolbar, None, 0., false)
            .height(26)
            .align_y(Alignment::Center)
            .width(Fill)
            .into()
    }
}
