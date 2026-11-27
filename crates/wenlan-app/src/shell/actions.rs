use super::*;
impl Shell {
    pub(super) fn action(&mut self, a: Act) -> Result<Task<Msg>> {
        self.menu = false;
        if matches!(self.modal, Some(Modal::PageMenu(_) | Modal::FileMenu(..))) {
            self.modal = None;
        }
        match a {
            Act::Nav(n) => {
                self.nav = n;
                self.refresh()?;
                let t = self.select(0)?;
                return Ok(t);
            }
            Act::MarkdownDirectory => {
                if let Some(path) = self.dialogs.directory()? {
                    self.siblings = self.db()?.markdown_files(&path)?;
                    self.markdown_directory = Some(path);
                }
            }
            Act::MarkdownFiles(files) => {
                self.markdown_files = files;
                if files {
                    self.load_markdown_siblings()?;
                }
            }
            Act::WritingTheme(soft) => {
                let base = wenlan_model::drawing::Theme::corporate_clean_light();
                let model = wenlan_model::drawing::Theme::try_from_fn(|role| {
                    base.color(if soft && role == T::Paper {
                        T::AppShell
                    } else {
                        role
                    })
                })?;
                let software = self.ui.software;
                self.ui = UiTheme::new(model);
                self.ui.software = software;
                self.reframe()?;
            }
            Act::Outline => {
                if self.width < 760. {
                    self.narrow_outline = !self.narrow_outline
                } else {
                    self.outline = !self.outline
                }
            }
            Act::Folder(rel) => {
                let entries = self.db()?.list(&rel)?;
                self.relative = rel;
                self.entries = entries;
                self.nav = Nav::Folder;
                return self.select(0);
            }
            Act::Up => {
                self.relative = Path::new(&self.relative)
                    .parent()
                    .map_or(String::new(), |p| p.to_string_lossy().replace('\\', "/"));
                self.refresh()?
            }
            Act::SelectRoot(p) => {
                self.db()?.select_root(&p)?;
                self.relative.clear();
                self.nav = Nav::Folder;
                self.refresh()?;
                return self.select(0);
            }
            Act::RemoveRoot(p) => {
                self.db()?.remove_root(&p)?;
                self.relative.clear();
                self.nav = Nav::Home;
                self.refresh()?;
                let roots = &self.roots;
                for t in &mut self.tabs {
                    if let (Origin::Disk(b), Body::Writing(w)) = (&t.origin, &mut t.body) {
                        w.bind_resources(&b.file.path, roots)?;
                    }
                }
                self.reframe()?
            }
            Act::KnownFolder(name) => {
                let path = wenlan_app::local::known_folder(name)?;
                return self.action(Act::SelectRoot(path));
            }
            Act::FileMenu(path, directory) => {
                return self.show_modal(Modal::FileMenu(path, directory));
            }
            Act::PageMenu(id) => return self.show_modal(Modal::PageMenu(id)),
            Act::Space(space) => {
                if self.db()?.workspace_id() != space {
                    self.db_mut()?.switch_space(space)?;
                }
                return self.action(Act::Nav(Nav::Tree));
            }
            Act::AddRoot => {
                if let Some(p) = self.dialogs.directory()? {
                    return self.action(Act::SelectRoot(p));
                }
            }
            Act::PickFile => {
                if let Some(path) = self.dialogs.open_file()? {
                    return self.open_file(path, None);
                }
            }
            Act::Open(path) => {
                self.modal = None;
                return self.open_file(path, None);
            }

            Act::NewFile(ext) => return self.new_file(&ext),
            Act::NewNote(p) => return self.form(Form::NewNote(p), String::new()),
            Act::Note(n) => return self.open_note(n),

            Act::Favorite(id, v) => {
                self.set_meta(id, wenlan_app::local::NoteMeta::Favorite(v))?;
                self.refresh()?
            }
            Act::TrashNote(id, v) => {
                if self.tabs.iter().any(|t| {
                    matches!(t.origin,
Origin::Note{
id:n,
..}
 if self.ancestor_or_self(n,
id))
                }) {
                    bail!("请先关闭此页面及子页的编辑标签，再更改回收状态")
                }
                self.db_mut()?.recycle_note(id, v)?;
                self.refresh()?
            }
            Act::Form(f) => {
                let value = match &f {
                    Form::RenameNote(id) => self
                        .pages
                        .iter()
                        .find(|p| p.id == *id)
                        .map(|p| p.title.clone())
                        .unwrap_or_default(),
                    Form::RenameFile(path) => Path::new(path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    _ => String::new(),
                };
                return self.form(f, value);
            }
            Act::Recycle(r) => {
                self.guard_closed_path(&r)?;
                self.db()?.recycle_file(&r)?;
                self.refresh()?
            }
            Act::Restore(key) => {
                self.db()?.restore_file(&key)?;
                self.refresh()?
            }
            Act::ExportBackup(id, digest) => {
                let name = self
                    .backups
                    .iter()
                    .find(|b| b.id == id && b.digest == digest)
                    .context("备份版本不存在")?
                    .path
                    .file_name()
                    .context("缺少文件名称")?
                    .to_string_lossy();
                let suggested = format!("备份-{name}");
                if let Some(path) = self.dialogs.save_file(&suggested)? {
                    self.db()?.export_backup_version(id, digest, &path)?;
                    self.notice = "已导出原件备份".into()
                }
            }
            Act::RestoreBackup(id, digest) => {
                return self.show_modal(Modal::Confirm {
                    title: "恢复原件备份".into(),
                    detail: "将备份内容写回绑定的磁盘文件。请确认已关闭对应编辑标签。".into(),
                    action: Confirm::RestoreBackup(id, digest),
                });
            }

            Act::Migrate => {
                return self.show_modal(Modal::Confirm {
                    title: "迁入砚页工作区".into(),
                    detail:
                        "将从旧工作区创建一致副本并核对内容，迁入后打开新工作区。请先关闭编辑标签。"
                            .into(),
                    action: Confirm::Migrate,
                });
            }

            Act::Import(id) => {
                let i = self.index(id).context("找不到文件")?;
                let Origin::Disk(b) = &self.tabs[i].origin else {
                    bail!("请选择磁盘文稿")
                };
                let file = b.file.clone();
                let Body::Writing(w) = &self.tabs[i].body else {
                    bail!("请选择 Markdown 或 TXT 文稿")
                };
                let source = if let Some(s) = w.source() {
                    s.to_owned()
                } else {
                    w.note_text()?
                };
                let id = self.db_mut()?.import_note(&file, &source)?;
                self.refresh()?;
                return self.open_note(id);
            }
            Act::ExportNote(id) => {
                let p = self
                    .pages
                    .iter()
                    .find(|p| p.id == id)
                    .context("找不到文稿")?;
                if let Some(target) = self.dialogs.save_file(&format!("{}.md", p.title))? {
                    self.db()?.export_note(id, &target)?;
                    self.notice = format!("已导出 {}", target.display())
                }
            }
        }

        Ok(Task::none())
    }
    fn set_meta(&mut self, id: DocumentId, edit: wenlan_app::local::NoteMeta) -> Result<()> {
        let tab = self
            .tabs
            .iter()
            .position(|t| matches!(t.origin,Origin::Note{id:n,..} if n==id));
        let expected = if let Some(i) = tab
            && let Origin::Note { db_revision, .. } = self.tabs[i].origin
        {
            db_revision
        } else {
            self.db()?.page_rev(id)?
        };
        let rev = self.db_mut()?.set_note_meta_at(id, expected, edit)?;
        if let Some(i) = tab {
            self.tabs[i].origin = Origin::Note {
                id,
                db_revision: rev,
            }
        }
        Ok(())
    }
    fn ancestor_or_self(&self, page: DocumentId, ancestor: DocumentId) -> bool {
        let mut cursor = Some(page);
        while let Some(node) = cursor {
            if node == ancestor {
                return true;
            }
            cursor = self
                .pages
                .iter()
                .find(|p| p.id == node)
                .and_then(|p| p.parent)
        }
        false
    }
    fn guard_closed_path(&self, rel: &str) -> Result<()> {
        if let Some(p) = self.root.as_ref().map(|r| r.join(rel)) {
            anyhow::ensure!(
                !self
                    .tabs
                    .iter()
                    .any(|t| matches!(&t.origin,Origin::Disk(b) if b.file.path.starts_with(&p))),
                "请先关闭该文件或文件夹中的打开标签"
            )
        }
        Ok(())
    }
    fn form(&mut self, form: Form, value: String) -> Result<Task<Msg>> {
        self.show_modal(Modal::Form { form, value })
    }
    pub(super) fn show_modal(&mut self, m: Modal) -> Result<Task<Msg>> {
        self.focus(false)?;
        self.menu = false;
        self.modal = Some(m);
        Ok(iced::widget::operation::focus("wenlan-modal-input"))
    }
    pub(super) fn accept_modal(&mut self) -> Result<Task<Msg>> {
        let Some(m) = self.modal.take() else {
            return Ok(Task::none());
        };
        match m {
            Modal::PageMenu(_) | Modal::FileMenu(..) => Ok(Task::none()),
            Modal::Encoding { path, chosen, .. } => self.open_file(path, Some(chosen)),
            Modal::Info { .. } => {
                self.focus(self.writer_present())?;
                Ok(Task::none())
            }
            Modal::Search { rows, query } => {
                if let Some(r) = rows.first() {
                    self.hit_search(r.doc, r.start_byte as usize)
                } else if let Some(file) = self.matching_files(&query).first() {
                    self.open_file(file.path.clone(), None)
                } else {
                    Ok(Task::none())
                }
            }
            Modal::Confirm { action, .. } => match action {
                Confirm::SaveCopy(id) => {
                    self.focus(self.writer_present())?;
                    self.save_as(id)
                }
                Confirm::Print(id) => self.print_document(id),
                Confirm::Close(id) => {
                    if let Some(i) = self.index(id)
                        && matches!(self.tabs[i].body, Body::Pdf(_))
                    {
                        return self.pdf_copy(id, None, true);
                    }
                    self.close_now(id)
                }
                Confirm::RestoreBackup(id, digest) => {
                    anyhow::ensure!(
                        !self
                            .tabs
                            .iter()
                            .any(|t| matches!(&t.origin,Origin::Disk(b) if b.file.id==id)),
                        "请先关闭原件标签"
                    );
                    self.db()?.restore_backup_version(id, digest)?;
                    self.refresh()?;
                    Ok(Task::none())
                }
                Confirm::Migrate => {
                    anyhow::ensure!(self.tabs.len() == 1, "请先关闭编辑标签");
                    let path = Local::legacy_path().context("没有检测到旧库")?;
                    let n = self.db_mut()?.migrate(&path)?;
                    self.notice = format!("迁入完成 · {n} 个页面");
                    self.refresh()?;
                    Ok(Task::none())
                }
            },
            Modal::Form { form, value } => {
                let val = value.trim();
                match form {
                    Form::NewSpace => {
                        anyhow::ensure!(!val.is_empty(), "请输入空间名称");
                        self.db_mut()?.create_space(val)?;
                        return self.action(Act::Nav(Nav::Tree));
                    }
                    Form::NewPage(kind) => {
                        let id = self.db_mut()?.create_page(kind, val, None)?;
                        self.nav = Nav::Tree;
                        self.refresh()?;
                        if kind == "document" {
                            return self.open_note(id);
                        }
                        return self.select(0);
                    }
                    Form::NewNote(parent) => {
                        let id = self.db_mut()?.create_note(val, parent, "")?;
                        self.refresh()?;
                        return self.open_note(id);
                    }
                    Form::RenameNote(id) => {
                        self.set_meta(id, wenlan_app::local::NoteMeta::Title(val.into()))?;
                        if let Some(t) = self
                            .tabs
                            .iter_mut()
                            .find(|t| matches!(t.origin,Origin::Note{id:n,..} if n==id))
                        {
                            t.title = val.into()
                        }
                    }
                    Form::MoveNote(id) => {
                        let parent = if val.is_empty() {
                            None
                        } else {
                            Some(
                                self.pages
                                    .iter()
                                    .find(|p| p.id.to_string() == val)
                                    .context("请选择目标父页面")?
                                    .id,
                            )
                        };
                        self.set_meta(id, wenlan_app::local::NoteMeta::Parent(parent))?
                    }
                    Form::NewFolder => {
                        self.db()?.create_dir(&self.relative, val)?;
                    }
                    Form::RenameFile(relative) => {
                        self.guard_closed_path(&relative)?;
                        self.db()?.rename(&relative, val)?
                    }
                    Form::MoveFile(relative) => {
                        self.guard_closed_path(&relative)?;
                        self.db()?.move_file(&relative, val)?
                    }
                    Form::NewInFolder(ext) => {
                        let name = if val.ends_with(&format!(".{ext}")) {
                            val.into()
                        } else {
                            format!("{val}.{ext}")
                        };
                        let path = self.db()?.create_file(&self.relative, &name)?.metadata.path;
                        return self.open_file(path, Some(TextEncoding::Utf8));
                    }
                }
                self.refresh()?;
                self.focus(self.writer_present())?;
                Ok(Task::none())
            }
        }
    }
    pub(super) fn matching_files(&self, query: &str) -> Vec<&DirectoryRow> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let mut seen = std::collections::BTreeSet::new();
        self.recent
            .iter()
            .chain(&self.entries)
            .filter(|f| {
                !f.directory
                    && f.path
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&query))
                    && seen.insert(&f.path)
            })
            .take(50)
            .collect()
    }
    pub(super) fn search(&mut self, q: String) -> Result<Task<Msg>> {
        self.modal = Some(Modal::Search {
            query: q.clone(),
            rows: vec![],
        });
        if q.trim().is_empty() {
            return Ok(Task::none());
        }
        let profile = self.profile.clone();
        let space = self.db()?.workspace_id();
        Ok(Task::perform(
            async move {
                let rows = Local::worker_in(&profile, space)
                    .and_then(|mut l| l.search(&q))
                    .map_err(|e| format!("{e:#}"));
                (space, q, Delivery::new(rows))
            },
            |(space, q, rows)| Msg::SearchRows(space, q, rows),
        ))
    }
    pub(super) fn hit_search(&mut self, id: DocumentId, offset: usize) -> Result<Task<Msg>> {
        self.modal = None;
        let t = self.open_note(id)?;
        if self.modal.is_none()
            && matches!(self.tab().origin,Origin::Note{id:active,..} if active==id)
            && let Some(w) = self.writer()
        {
            w.jump_source_byte(offset)?;
            self.reframe()?;
            self.focus(true)?
        }
        Ok(t)
    }
    pub(super) fn command(&mut self, c: Command) -> Result<Task<Msg>> {
        let id = self.active;
        match c {
            Command::New => self.action(Act::NewNote(None)),
            Command::Open => self.action(Act::PickFile),
            Command::Search => self.show_modal(Modal::Search {
                query: String::new(),
                rows: vec![],
            }),
            Command::Save => {
                if matches!(self.tab().body, Body::Pdf(_)) {
                    self.pdf_msg(id, PdfMessage::SaveCopy)
                } else {
                    self.persist(id, true)
                }
            }
            Command::SaveAs => self.save_as(id),
            Command::Print if matches!(self.tab().body, Body::Pdf(_) | Body::Writing(_)) => self
                .show_modal(Modal::Confirm {
                    title: "打印文稿".into(),
                    detail: format!(
                        "把《{}》的当前内容交给 Windows 打印程序？系统可能直接使用默认打印机。",
                        self.tab().title
                    ),
                    action: Confirm::Print(id),
                }),
            Command::Close => self.request_close(id),
            Command::Ribbon => {
                self.ribbon = Some(0);
                self.collapsed = false;
                self.focus(false)?;
                Ok(Task::none())
            }
            Command::Collapse => {
                self.collapsed = !self.collapsed;
                self.ribbon = None;
                Ok(Task::none())
            }
            Command::Paste => Ok(clipboard::read().map(move |s| Msg::CopyFromSystem(id, s))),
            Command::Cut => {
                if let Some(w) = self.writer() {
                    let s = w.cut_selection()?;
                    self.reframe()?;
                    return Ok(Task::batch([clipboard::write(s), self.debounce()]));
                }
                Ok(Task::none())
            }
            _ => {
                if matches!(self.tab().body, Body::Pdf(_)) {
                    match c {
                        Command::Find => self.pdf_msg(id, PdfMessage::Find),
                        Command::Copy => self.pdf_msg(id, PdfMessage::CopySelection),
                        Command::Undo => self.pdf_msg(id, PdfMessage::Undo),
                        Command::Redo => self.pdf_msg(id, PdfMessage::Redo),
                        _ => Ok(Task::none()),
                    }
                } else {
                    let m = match c {
                        Command::Find => WritingMsg::OpenFind,
                        Command::Goto => WritingMsg::OpenGoto,
                        Command::Undo => WritingMsg::Undo,
                        Command::Redo => WritingMsg::Redo,
                        Command::SwitchMode => WritingMsg::ToggleMode,
                        Command::Focus => WritingMsg::Focus,
                        Command::Typewriter => WritingMsg::Typewriter,
                        Command::Copy => WritingMsg::Copy,
                        _ => return Ok(Task::none()),
                    };
                    self.write_msg(id, m)
                }
            }
        }
    }
    fn print_document(&mut self, id: TabId) -> Result<Task<Msg>> {
        let idx = self.index(id).context("找不到待打印的文稿")?;
        if self.print_dir.is_none() {
            self.print_dir = Some(tempfile::Builder::new().prefix("wenlan-print-").tempdir()?);
        }
        let dir = self
            .print_dir
            .as_ref()
            .context("打开打印临时目录失败")?
            .path();
        let name = uuid::Uuid::now_v7().to_string();
        let theme = self.ui.model.clone();
        let job: Box<dyn FnOnce() -> Result<()> + Send> = match &mut self.tabs[idx].body {
            Body::Writing(writer) if writer.is_markdown() => {
                let effect = writer.start_print(dir.join(name).with_extension("pdf"), theme)?;
                return self.writing_effect(id, effect);
            }
            Body::Writing(writer) => {
                let source = writer.file_snapshot();
                let path = dir.join(name).with_extension("txt");
                Box::new(move || {
                    source.write_to(&mut std::fs::File::create_new(&path)?)?;
                    platform::print_file(&path)?;
                    Ok(())
                })
            }
            Body::Pdf(pdf) => {
                let source = pdf.snapshot();
                let path = dir.join(name).with_extension("pdf");
                Box::new(move || {
                    source.save_copy(&path, true, &AtomicBool::new(false))?;
                    platform::print_file(&path)?;
                    Ok(())
                })
            }
            _ => return Ok(Task::none()),
        };
        self.external_busy += 1;
        self.focus(self.writer_present())?;
        Ok(Task::perform(
            async move { job().map_err(|e| format!("{e:#}")) },
            Msg::PrintDone,
        ))
    }

    pub(super) fn write_msg(&mut self, id: TabId, msg: WritingMsg) -> Result<Task<Msg>> {
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        let focus = match msg {
            WritingMsg::OpenFind => Some("writing-find"),
            WritingMsg::OpenGoto => Some("writing-goto"),
            WritingMsg::LanguagePicker => Some("writing-language"),
            _ => None,
        };
        let resume = matches!(
            msg,
            WritingMsg::Go
                | WritingMsg::ClosePanel
                | WritingMsg::Language(_)
                | WritingMsg::JumpHeading(_)
                | WritingMsg::HitResult(_)
                | WritingMsg::InsertBlock(_)
                | WritingMsg::Mark(_)
                | WritingMsg::JumpRef(..)
                | WritingMsg::InsertRow
                | WritingMsg::ToggleMode
                | WritingMsg::Typewriter
                | WritingMsg::BookmarkLine(_)
        );
        let Body::Writing(w) = &mut self.tabs[i].body else {
            return Ok(Task::none());
        };
        let effect = w.update(msg)?;
        let opened = w.panel_open();
        let mut task = self.writing_effect(id, effect)?;
        if id == self.active {
            if let Some(target) = focus.filter(|_| opened) {
                self.focus(false)?;
                self.collapsed = false;
                task = Task::batch([task, iced::widget::operation::focus(target)]);
            } else if resume {
                self.narrow_outline = false;
                self.focus(true)?;
            }
        }
        Ok(task)
    }
    pub(super) fn writing_effect(&mut self, id: TabId, e: writing::Effect) -> Result<Task<Msg>> {
        let task = match e {
            writing::Effect::FocusLanguage => {
                self.focus(false)?;
                iced::widget::operation::focus("writing-language")
            }
            writing::Effect::None => Task::none(),
            writing::Effect::Copy(s) => clipboard::write(s),
            writing::Effect::Task(t) => t.map(move |m| Msg::Writing(id, m)),
            writing::Effect::ExportPdf => {
                let Some(i) = self.index(id) else {
                    return Ok(Task::none());
                };
                let suggest = Path::new(&self.tabs[i].title).with_extension("pdf");
                let Some(path) = self.dialogs.save_file(&suggest.to_string_lossy())? else {
                    return Ok(Task::none());
                };
                let Body::Writing(w) = &mut self.tabs[i].body else {
                    return Ok(Task::none());
                };
                let e = w.start_export(path, self.ui.model.clone())?;
                return self.writing_effect(id, e);
            }
        };
        if id == self.active {
            self.reframe()?;
        }
        Ok(Task::batch([task, self.debounce()]))
    }
    pub(super) fn pdf_msg(&mut self, id: TabId, m: PdfMessage) -> Result<Task<Msg>> {
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        let Body::Pdf(p) = &mut self.tabs[i].body else {
            return Ok(Task::none());
        };
        let (t, e) = p.update(m);
        let task = t.map(move |m| Msg::Pdf(id, m));
        let effect = match e {
            None => Task::none(),
            Some(PdfEffect::CopyText(s)) => clipboard::write(s),
            Some(PdfEffect::WriteOriginal) => self.persist(id, true)?,
            Some(PdfEffect::SaveCopy) => self.pdf_copy(id, None, false)?,
            Some(PdfEffect::Extract(pages)) => self.pdf_copy(id, Some(pages), false)?,
            Some(PdfEffect::PickMerge) => {
                if let Some(path) = self.dialogs.open_file()? {
                    let f = self.db()?.inspect(&path)?;
                    let Body::Pdf(p) = &mut self.tabs[i].body else {
                        unreachable!()
                    };
                    p.append(f.reader)?.map(move |m| Msg::Pdf(id, m))
                } else {
                    Task::none()
                }
            }
        };
        Ok(Task::batch([task, effect]))
    }
    pub(super) fn pdf_copy(
        &mut self,
        id: TabId,
        pages: Option<Vec<usize>>,
        close: bool,
    ) -> Result<Task<Msg>> {
        let i = self.index(id).context("找不到 PDF 标签")?;
        let Body::Pdf(p) = &self.tabs[i].body else {
            bail!("当前不是 PDF")
        };
        let suffix = if pages.is_some() { "提取" } else { "副本" };
        let stem = Path::new(&self.tabs[i].title)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let Some(path) = self.dialogs.save_file(&format!("{stem}-{suffix}.pdf"))? else {
            self.closing = false;
            return Ok(Task::none());
        };
        let snap = p.snapshot();
        let revision = p.revision();
        let ack = snap.signed();
        self.external_busy += 1;
        Ok(Task::perform(
            async move {
                let c = AtomicBool::new(false);
                let res = match pages {
                    Some(p) => snap.extract_copy(&p, &path, ack, &c),
                    None => snap.save_copy(&path, ack, &c),
                };
                Delivery::new((
                    id,
                    revision,
                    close,
                    res.map(|_| format!("已导出独立副本 · {}", path.display()))
                        .map_err(|e| e.to_string()),
                ))
            },
            Msg::PdfCopied,
        ))
    }
}
