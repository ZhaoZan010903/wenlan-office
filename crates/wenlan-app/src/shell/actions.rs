use super::*;
use wenlan_app::local::{DialogKind, ExportDestination, SaveTarget};
impl Shell {
    pub(super) fn action(&mut self, a: Act) -> Result<Task<Msg>> {
        self.menu = false;
        if matches!(self.modal, Some(Modal::PageMenu(_))) {
            self.modal = None;
        }
        match a {
            Act::Nav(n) => {
                if n == Nav::Backups {
                    self.center_state.history = None;
                }
                self.nav = n;
                self.refresh()?;
                let t = self.select(0)?;
                return Ok(Task::batch([t, self.verify_history()]));
            }
            Act::MarkdownDirectory => {
                return self.pick_path(DialogKind::Directory, |shell, path| {
                    shell.siblings = shell.db()?.markdown_files(&path)?;
                    shell.markdown_directory = Some(path);
                    Ok(Task::none())
                });
            }
            Act::MarkdownFiles(files) => {
                self.markdown_files = files;
                if files {
                    self.load_markdown_siblings()?;
                }
            }
            Act::EditorTab(index) => {
                let i = self.index(self.active).context("未找到当前文稿")?;
                if let Body::Writing(w) = &mut self.tabs[i].body {
                    w.ribbon_tab = index;
                } else if let Body::Office(p) = &mut self.tabs[i].body {
                    p.select_ribbon(index);
                }
                self.collapsed = false;
            }
            Act::InsertPicture => {
                let id = self.active;
                return self.pick_path(DialogKind::Open, move |shell, path| {
                    if let Some(i) = shell.index(id)
                        && let Body::Writing(w) = &mut shell.tabs[i].body
                    {
                        w.insert_picture(&path)?;
                        shell.reframe()?;
                    }
                    Ok(shell.debounce())
                });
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
                self.center_state.folder_query.clear();
                self.interactions.selected = None;
                self.entries = entries;
                self.nav = Nav::Folder;
                return self.select(0);
            }
            Act::Up => {
                self.center_state.folder_query.clear();
                self.interactions.selected = None;
                self.relative = Path::new(&self.relative)
                    .parent()
                    .map_or(String::new(), |p| p.to_string_lossy().replace('\\', "/"));
                self.refresh()?
            }
            Act::SelectRoot(p) => {
                return self.browse_place(&p, center::FolderPlace::Favorite);
            }
            Act::RemoveRoot(p) => {
                self.db()?.remove_root(&p)?;
                if self.root.as_ref() == Some(&p) && self.db()?.root()?.is_none() {
                    self.relative.clear();
                    self.center_state.place = None;
                }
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
                return self.browse_place(&path, center::FolderPlace::Quick(name));
            }
            Act::PageMenu(id) => return self.show_modal(Modal::PageMenu(id)),
            Act::Space(space) => {
                if self.db()?.workspace_id() != space {
                    self.db_mut()?.switch_space(space)?;
                }
                return self.action(Act::Nav(Nav::Tree));
            }
            Act::AddRoot => {
                if self.nav == Nav::Settings {
                    return self.pick_path(DialogKind::Directory, |s, p| {
                        s.db()?.favorite_root(&p)?;
                        s.refresh()?;
                        Ok(Task::none())
                    });
                }
                return self.pick_path(DialogKind::Directory, |s, p| s.action(Act::SelectRoot(p)));
            }
            Act::PickFile => return self.pick_path(DialogKind::Open, |s, p| s.open_file(p, None)),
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
                    Form::NewInFolder(_) => "未命名".to_owned(),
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
                let original = self.root.as_ref().context("请选择文件夹")?.join(&r);
                let before = self
                    .db()?
                    .trash_entries()?
                    .into_iter()
                    .map(|item| item.key)
                    .collect::<std::collections::HashSet<_>>();
                self.db()?.recycle_file(&r)?;
                self.refresh()?;
                if let Some(item) = self
                    .trash
                    .iter()
                    .find(|t| t.original == original && !before.contains(&t.key))
                {
                    return Ok(self.show_toast(context::Toast::Recycle(item.key.clone())));
                }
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
                return self.pick_save(suggested, move |s, target| {
                    let source_profile = s.profile.clone();
                    s.export_selected(target, move |path| {
                        Local::worker(&source_profile)?.export_backup_version(id, digest, path)
                    })
                });
            }
            Act::RestoreBackup(id, digest) => {
                return self.show_modal(Modal::Confirm {
                    title: "恢复原件备份".into(),
                    detail: "恢复后，原文件将回到所选版本。请先关闭这份文档。".into(),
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

            Act::ExportNote(id) => {
                let p = self
                    .pages
                    .iter()
                    .find(|p| p.id == id)
                    .context("找不到文稿")?;
                return self.pick_save(format!("{}.md", p.title), move |s, target| {
                    let text = s.db()?.note(id)?;
                    s.export_selected(target, move |path| {
                        let mut file = std::fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(path)?;
                        std::io::Write::write_all(&mut file, text.as_bytes())?;
                        Ok(())
                    })
                });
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
    pub(super) fn guard_closed_path(&self, rel: &str) -> Result<()> {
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
        self.interactions.menu = None;
        self.interactions.modal_index = None;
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
            Modal::Editor(form) => self.submit_editor_form(form),
            Modal::PageMenu(_) => Ok(Task::none()),
            Modal::PdfPassword { path, value, .. } => {
                let restoring = self.desktop.restore_waiting
                    && self.desktop.restore_current.as_ref() == Some(&path);
                let profile = self.profile.clone();
                Ok(Task::perform(
                    async move {
                        Delivery::new(
                            files::load_with_password(&profile, &path, None, Some(&value))
                                .map_err(|e| format!("无法解锁「{}」\\n{e:#}", path.display())),
                        )
                    },
                    move |r| {
                        if restoring {
                            Msg::RestoreLoaded(r)
                        } else {
                            Msg::Loaded(r)
                        }
                    },
                ))
            }
            Modal::Encoding { path, chosen, .. } => {
                match self.interactions.reload_encoding.take() {
                    Some(id) => self.reload_disk(id, Some(chosen)),
                    None if self.desktop.restore_waiting
                        && self.desktop.restore_current.as_ref() == Some(&path) =>
                    {
                        self.desktop.restore_waiting = false;
                        Ok(self.load_queued(path, Some(chosen)))
                    }
                    None => self.open_file(path, Some(chosen)),
                }
            }
            Modal::Shortcuts(_) | Modal::Info { .. } => {
                self.focus(self.writer_present())?;
                Ok(Task::none())
            }
            Modal::Search { rows, query } => {
                if let Some(r) = rows.first() {
                    self.hit_search(r.doc, r.start_byte as usize)
                } else if let Some(hit) = self.center_state.hits.first().cloned() {
                    self.center_action(crate::shell::center::Action::Go(hit))
                } else if let Some(file) = self.matching_files(&query).first() {
                    self.open_file(file.path.clone(), None)
                } else {
                    Ok(Task::none())
                }
            }
            Modal::Confirm { action, .. } => match action {
                Confirm::DeleteSheet(id, sheet) => {
                    let Some(i) = self.index(id) else {
                        return Ok(Task::none());
                    };
                    if let Body::Office(p) = &mut self.tabs[i].body
                        && p.active_sheet() == Some(sheet)
                    {
                        p.update(wenlan_app::office::Message::Sheet(
                            wenlan_app::office::SheetEvent::Cmd(
                                wenlan_app::office::SheetCmd::Delete,
                            ),
                        ))?;
                    }
                    Ok(Task::none())
                }
                Confirm::SaveCopy(id) => {
                    self.focus(self.writer_present())?;
                    self.save_as(id)
                }
                Confirm::Print(id) => self.print_document(id),
                Confirm::ReplaceNew(ext, target) => self.create_at_target(ext, target),
                Confirm::Purge(key) => {
                    self.db()?.purge_recycled(&key)?;
                    self.refresh()?;
                    Ok(Task::none())
                }
                Confirm::Close(id) => {
                    if let Some(i) = self.index(id)
                        && matches!(self.tabs[i].body, Body::Pdf(_))
                    {
                        return self.pdf_copy(id, None, true);
                    }
                    if let Some(i) = self.index(id) {
                        if matches!(self.tabs[i].origin, Origin::Untitled { .. })
                            && !self.tabs[i].working
                        {
                            return self.pick_first_save(id, true);
                        }
                        self.tabs[i].close_after = true;
                        return self.persist(id, true);
                    }
                    self.next_close()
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
                    Ok(self.verify_history())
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
                    Form::NewInFolder(ext) => {
                        let folder = self
                            .root
                            .as_ref()
                            .context("请先打开目标文件夹")?
                            .join(&self.relative);
                        if val.is_empty() || val == "未命名" {
                            return self.create_untitled_in(folder, &ext);
                        }
                        let name = wenlan_app::local::file_name_with_extension(val, &ext)?;
                        let path = folder.join(name);
                        if path.try_exists()? {
                            return Ok(Task::perform(
                                async move {
                                    SaveTarget::existing(&path).map_err(|e| {
                                        format!("无法替换「{}」：{e:#}", path.display())
                                    })
                                },
                                move |result| Msg::ConfirmNew(ext.clone(), result),
                            ));
                        }
                        return self.create_at_target(ext, SaveTarget::new_file(path));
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
        self.center_state.reset_search();
        self.modal = Some(Modal::Search {
            query: q.clone(),
            rows: vec![],
        });
        if q.trim().is_empty() {
            return Ok(Task::none());
        }
        if !matches!(self.tab().origin, Origin::Note { .. }) {
            return Ok(self.begin_source_search(q));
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
        let active = self.active;
        if let Body::Office(p) = &self.tab().body
            && p.editable()
        {
            use wenlan_app::office::Message as O;
            match c {
                Command::Copy | Command::Cut => {
                    let raw = p.copy_text()?;
                    self.interactions.sheet_clipboard =
                        p.sheet_clipboard_values()?.map(|v| (raw.clone(), v));
                    let copy = clipboard::write(raw);
                    return if c == Command::Cut {
                        Ok(Task::batch([copy, self.office_action(active, O::Cut)?]))
                    } else {
                        Ok(copy)
                    };
                }
                Command::Paste => {
                    return Ok(clipboard::read().map(move |v: Option<String>| {
                        Msg::Office(active, O::Clipboard(v.unwrap_or_default()))
                    }));
                }
                Command::Undo | Command::Redo => {
                    return self.office_action(active, O::Undo(c == Command::Redo));
                }
                _ => {}
            }
        }
        if let Some(task) = self.extra_command(c)? {
            return Ok(task);
        }
        let id = self.active;
        match c {
            Command::New => self.handle(Msg::NewMenu),
            Command::Open => self.action(Act::PickFile),
            Command::Search => {
                self.center_state.reset_search();
                self.show_modal(Modal::Search {
                    query: String::new(),
                    rows: vec![],
                })
            }
            Command::Save => {
                if matches!(self.tab().body, Body::Pdf(_)) {
                    self.pdf_msg(id, PdfMessage::SaveCopy)
                } else if matches!(&self.tab().body, Body::Office(p) if !p.editable() || p.import_notice.is_some())
                {
                    self.save_as(id)
                } else {
                    self.persist(id, true)
                }
            }
            Command::SaveAs => self.save_as(id),
            Command::Print if !matches!(self.tab().body, Body::Home) => {
                self.show_modal(Modal::Confirm {
                    title: "打印文稿".into(),
                    detail: format!(
                        "把《{}》的当前内容交给 Windows 打印程序？系统可能直接使用默认打印机。",
                        self.tab().title
                    ),
                    action: Confirm::Print(id),
                })
            }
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
            Command::Paste => {
                #[cfg(windows)]
                if matches!(&self.tab().body,Body::Writing(w) if w.is_markdown())
                    && let Some(hwnd) = self.desktop.hwnd
                    && let Some(source) = platform::clipboard_markdown(hwnd)?
                {
                    return self.write_msg(id, WritingMsg::Paste(source));
                }
                Ok(clipboard::read().map(move |s| Msg::CopyFromSystem(id, s)))
            }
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
            Body::Office(p) => {
                let p = p.clone();
                let path = dir.join(name).with_extension("pdf");
                Box::new(move || {
                    p.export_pdf(&path, &AtomicBool::new(false))?;
                    platform::print_file(&path)?;
                    Ok(())
                })
            }
            Body::Home => return Ok(Task::none()),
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
        let line = matches!(msg, WritingMsg::Line(_));
        let before = w.revision();
        let effect = w.update(msg)?;
        let after = w.revision();
        let opened = w.panel_open();
        let mut task = self.writing_effect(id, effect)?;
        if line && after != before {
            task = Task::batch([task, self.show_toast(context::Toast::Lines(id, after))]);
        } else if after != before
            && matches!(self.interactions.toast,Some(context::Toast::Lines(tab,_)) if tab==id)
        {
            self.interactions.toast = None;
        }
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
            writing::Effect::CopyRich {
                source,
                plain,
                html,
            } => {
                #[cfg(windows)]
                {
                    let hwnd = self.desktop.hwnd.context("窗口尚未就绪，请再试一次")?;
                    platform::copy_markdown_html(hwnd, &source, &plain, &html)?;
                    Task::none()
                }
                #[cfg(not(windows))]
                {
                    let _ = (source, plain);
                    clipboard::write(html)
                }
            }
            writing::Effect::FocusLanguage => {
                self.focus(false)?;
                iced::widget::operation::focus("writing-language")
            }
            writing::Effect::None => Task::none(),
            writing::Effect::Copy(s) => {
                let copy = clipboard::write(s);
                if let Some(at) = self.index(id).and_then(|i| {
                    if let Body::Writing(w) = &self.tabs[i].body {
                        w.copy_feedback()
                    } else {
                        None
                    }
                }) {
                    Task::batch([
                        copy,
                        Task::perform(
                            async move {
                                std::thread::sleep(
                                    std::time::Duration::from_millis(1350)
                                        .saturating_sub(at.elapsed()),
                                );
                            },
                            move |_| Msg::Writing(id, WritingMsg::CopyExpired(at)),
                        ),
                    ])
                } else {
                    copy
                }
            }
            writing::Effect::Task(t) => t.map(move |m| Msg::Writing(id, m)),
            writing::Effect::ExportPdf | writing::Effect::ExportWord => {
                let word = matches!(e, writing::Effect::ExportWord);
                let Some(i) = self.index(id) else {
                    return Ok(Task::none());
                };
                let suggest = Path::new(&self.tabs[i].title).with_extension(if word {
                    "docx"
                } else {
                    "pdf"
                });
                return self.pick_save(suggest.to_string_lossy().into_owned(), move |s, target| {
                    let Some(i) = s.index(id) else {
                        return Ok(Task::none());
                    };
                    let Body::Writing(w) = &mut s.tabs[i].body else {
                        return Ok(Task::none());
                    };
                    let destination = ExportDestination::selected(s.profile.clone(), target);
                    let e = if word {
                        w.start_word_export(destination)?
                    } else {
                        w.start_export(destination, s.ui.model.clone())?
                    };
                    s.writing_effect(id, e)
                });
            }
        };
        if id == self.active {
            self.reframe()?;
        }
        Ok(Task::batch([task, self.debounce()]))
    }
    fn export_selected(
        &mut self,
        target: SaveTarget,
        render: impl FnOnce(&Path) -> Result<()> + Send + 'static,
    ) -> Result<Task<Msg>> {
        anyhow::ensure!(
            self.open_copy_target(target.path()).is_none(),
            "目标文件正在其他标签中使用，请关闭后再替换"
        );
        let dest = ExportDestination::selected(self.profile.clone(), target);
        self.external_busy += 1;
        Ok(Task::perform(
            async move {
                dest.write(|p| render(p).map_err(|e| std::io::Error::other(format!("{e:#}"))))
                    .map(|()| format!("已导出 {}", dest.path().display()))
                    .map_err(|e| e.to_string())
            },
            Msg::ExportDone,
        ))
    }
    pub(super) fn office_action(
        &mut self,
        id: TabId,
        msg: wenlan_app::office::Message,
    ) -> Result<Task<Msg>> {
        use wenlan_app::office::Message;
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        if matches!(
            msg,
            Message::Slide(wenlan_app::office::SlideEvent::Cmd(
                wenlan_app::office::SlideCmd::Show(_) | wenlan_app::office::SlideCmd::Stop
            ))
        ) {
            let Body::Office(p) = &mut self.tabs[i].body else {
                return Ok(Task::none());
            };
            let job = p.update(msg)?;
            let on = p.presenting();
            #[cfg(windows)]
            if self.desktop.hwnd.is_some() {
                platform::set_caption_fullscreen(on);
            }
            self.focus(false)?;
            let mode = self
                .window
                .map(|win| {
                    window::set_mode(
                        win,
                        if on {
                            window::Mode::Fullscreen
                        } else {
                            window::Mode::Windowed
                        },
                    )
                })
                .unwrap_or_else(Task::none);
            let render = job
                .map(|job| Task::perform(async move { job.run() }, move |m| Msg::Office(id, m)))
                .unwrap_or_else(Task::none);
            return Ok(Task::batch([mode, render]));
        }
        match msg {
            Message::Word(wenlan_app::office::WordEvent::Cmd(
                wenlan_app::office::WordCmd::Comment(cid),
            )) => self.show_editor_form(id, editor_dialog::Kind::Comment(cid)),
            Message::Word(wenlan_app::office::WordEvent::Cmd(
                wenlan_app::office::WordCmd::HeaderFooter,
            )) => self.show_editor_form(id, editor_dialog::Kind::Bands),
            Message::Word(wenlan_app::office::WordEvent::Cmd(
                wenlan_app::office::WordCmd::Picture,
            )) => self.pick_path(DialogKind::Open, move |s, path| {
                let file = s.db()?.import_source(&path)?;
                let mut bytes = Vec::new();
                file.take((32 << 20) + 1).read_to_end(&mut bytes)?;
                anyhow::ensure!(bytes.len() <= 32 << 20, "图片超过 32 MiB");
                s.office_action(
                    id,
                    Message::Word(wenlan_app::office::WordEvent::Cmd(
                        wenlan_app::office::WordCmd::PictureData(Arc::new(bytes)),
                    )),
                )
            }),
            Message::Sheet(wenlan_app::office::SheetEvent::Cmd(
                wenlan_app::office::SheetCmd::Delete,
            )) => {
                let Body::Office(p) = &self.tabs[i].body else {
                    return Ok(Task::none());
                };
                let sheet = p.active_sheet().context("请选择工作表")?;
                anyhow::ensure!(p.page_count() > 1, "至少保留一个工作表");
                self.show_modal(Modal::Confirm {
                    title: "删除当前工作表？".into(),
                    detail: "可以通过撤销恢复工作表。".into(),
                    action: Confirm::DeleteSheet(id, sheet),
                })
            }
            Message::Context(target) => {
                let Body::Office(p) = &mut self.tabs[i].body else {
                    return Ok(Task::none());
                };
                let job = p.update(Message::Context(target))?;
                let menu =
                    self.context_event(context::Event::Open(context::Target::Office(id, target)))?;
                let render = job
                    .map(|j| Task::perform(async move { j.run() }, move |m| Msg::Office(id, m)))
                    .unwrap_or_else(Task::none);
                Ok(Task::batch([menu, render]))
            }
            Message::EntryReleased => {
                if let Body::Office(p) = &mut self.tabs[i].body {
                    p.update(Message::EntryReleased)?;
                    if p.has_word_selection() && id == self.active {
                        self.interactions.selection_anchor = self.mouse.map(|point| (id, point));
                    }
                }
                Ok(Task::none())
            }
            Message::Find(event) => {
                let opening = matches!(event, wenlan_app::office::FindEvent::Open(_));
                let Body::Office(p) = &mut self.tabs[i].body else {
                    return Ok(Task::none());
                };
                let job = p.update(Message::Find(event))?;
                let scroll = p.find_scroll().map(move |m| Msg::Office(id, m));
                let editing = p.has_entry() && !p.finding() && p.ribbon.menu.is_none();
                self.focus(editing)?;
                let render = job
                    .map(|j| Task::perform(async move { j.run() }, move |m| Msg::Office(id, m)))
                    .unwrap_or_else(Task::none);
                let focus = if opening {
                    iced::widget::operation::focus("office-find")
                } else {
                    Task::none()
                };
                Ok(Task::batch([render, focus, scroll]))
            }
            Message::PasteValues => {
                let last = self.interactions.sheet_clipboard.clone();
                Ok(clipboard::read().map(move |v: Option<String>| {
                    let raw = v.unwrap_or_default();
                    let value = last
                        .as_ref()
                        .filter(|(source, _)| source == &raw)
                        .map_or(raw, |(_, values)| values.clone());
                    Msg::Office(id, Message::ClipboardValues(value))
                }))
            }
            Message::ImportCsv => self.pick_path(DialogKind::Open, move |s, path| {
                let file = s.db()?.import_source(&path)?;
                if let Some(i) = s.index(id)
                    && let Body::Office(p) = &mut s.tabs[i].body
                {
                    p.import_csv(file)?;
                }
                Ok(Task::none())
            }),
            Message::ExportCsv(bom) => {
                let name = Path::new(&self.tabs[i].title)
                    .with_extension("csv")
                    .to_string_lossy()
                    .into_owned();
                self.pick_save(name, move |s, target| {
                    let i = s.index(id).context("工作簿已关闭")?;
                    let Body::Office(preview) = &s.tabs[i].body else {
                        return Ok(Task::none());
                    };
                    let mut preview = preview.clone();
                    s.export_selected(target, move |path| {
                        let parent = path.parent().context("缺少导出目录")?;
                        let mut stage = tempfile::NamedTempFile::new_in(parent)?;
                        preview.export_csv(bom, stage.as_file_mut())?;
                        stage.as_file().sync_all()?;
                        stage.persist_noclobber(path)?;
                        Ok(())
                    })
                })
            }
            Message::Ribbon(_) => {
                let Body::Office(p) = &mut self.tabs[i].body else {
                    return Ok(Task::none());
                };
                let job = p.update(msg)?;
                let focus = p.has_entry() && !p.finding() && p.ribbon.menu.is_none();
                if id == self.active && !self.composing {
                    self.focus(focus)?;
                }
                Ok(job
                    .map(|j| Task::perform(async move { j.run() }, move |m| Msg::Office(id, m)))
                    .unwrap_or_else(Task::none))
            }
            Message::SaveAs => self.save_as(id),
            Message::ExportPdf => {
                let name = Path::new(&self.tabs[i].title).with_extension("pdf");
                self.pick_save(name.to_string_lossy().into_owned(), move |s, target| {
                    let Some(i) = s.index(id) else {
                        return Ok(Task::none());
                    };
                    let Body::Office(preview) = &s.tabs[i].body else {
                        return Ok(Task::none());
                    };
                    let preview = preview.clone();
                    s.notice = "正在后台生成 PDF…".into();
                    s.export_selected(target, move |stage| {
                        Ok(preview.export_pdf(stage, &AtomicBool::new(false))?)
                    })
                })
            }
            other => {
                let relocate = matches!(
                    other,
                    Message::Rendered { .. }
                        | Message::Layout(..)
                        | Message::Sheet(wenlan_app::office::SheetEvent::Tab(_))
                );
                if let Body::Office(p) = &mut self.tabs[i].body
                    && let Some(job) = p.update(other)?
                {
                    let editing = p.has_entry() && !p.finding() && p.ribbon.menu.is_none();
                    if id == self.active {
                        self.focus(editing)?;
                    }
                    return Ok(Task::perform(async move { job.run() }, move |m| {
                        Msg::Office(id, m)
                    }));
                }
                if id == self.active {
                    let editing = matches!(&self.tab().body,Body::Office(p) if p.has_entry() && !p.finding() && p.ribbon.menu.is_none());
                    self.focus(editing)?;
                    if relocate && let Body::Office(p) = &self.tab().body {
                        return Ok(p.find_scroll().map(move |m| Msg::Office(id, m)));
                    }
                }
                Ok(Task::none())
            }
        }
    }
    pub(super) fn pdf_msg(&mut self, id: TabId, m: PdfMessage) -> Result<Task<Msg>> {
        let motion = self.motion_enabled();
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        let Body::Pdf(p) = &mut self.tabs[i].body else {
            return Ok(Task::none());
        };
        if id == self.active && matches!(m, PdfMessage::Tab(_)) {
            self.collapsed = false;
        }
        p.motion_enabled = motion;
        let selection_finished = matches!(m, PdfMessage::Up(..));
        let (t, e) = p.update(m);
        if selection_finished && p.has_selection() && id == self.active {
            self.interactions.selection_anchor = self.mouse.map(|point| (id, point));
        }
        let task = t.map(move |m| Msg::Pdf(id, m));
        let effect = match e {
            None => Task::none(),
            Some(PdfEffect::ThumbnailMenu) => {
                self.context_event(context::Event::Open(context::Target::PdfThumb(id)))?
            }
            Some(PdfEffect::ContextMenu) => {
                self.context_event(context::Event::Open(context::Target::Editor(id)))?
            }
            Some(PdfEffect::CopyText(s)) => clipboard::write(s),
            Some(PdfEffect::EditTool(encrypt)) => self.show_editor_form(
                id,
                if encrypt {
                    editor_dialog::Kind::Encrypt
                } else {
                    editor_dialog::Kind::Watermark
                },
            )?,
            Some(PdfEffect::ToolCopy(tool)) => {
                let stem = Path::new(&self.tabs[i].title)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy();
                let suffix = match tool {
                    wenlan_app::pdf_view::CopyTool::Watermark(_) => "水印",
                    _ => "加密",
                };
                self.pick_save(format!("{stem}-{suffix}.pdf"), move |shell, path| {
                    shell.pdf_export_to(id, None, false, path, Some(tool))
                })?
            }
            Some(PdfEffect::WriteOriginal) => self.persist(id, true)?,
            Some(PdfEffect::SaveCopy) => self.pdf_copy(id, None, false)?,
            Some(PdfEffect::Extract(pages)) => self.pdf_copy(id, Some(pages), false)?,
            Some(PdfEffect::PickMerge) => self.pick_path(DialogKind::Open, move |s, path| {
                let Some(i) = s.index(id) else {
                    return Ok(Task::none());
                };
                let f = s.db()?.inspect(&path)?;
                let Body::Pdf(p) = &mut s.tabs[i].body else {
                    return Ok(Task::none());
                };
                Ok(p.append(f.reader)?.map(move |m| Msg::Pdf(id, m)))
            })?,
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
        if !matches!(&self.tabs[i].body, Body::Pdf(_)) {
            bail!("当前不是 PDF");
        }
        if self.pdf_exports.contains_key(&id) {
            self.notice = "此文档正在导出，可在状态栏取消".into();
            self.closing = false;
            return Ok(Task::none());
        }
        let suffix = if pages.is_some() { "提取" } else { "副本" };
        let stem = Path::new(&self.tabs[i].title)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        self.pick_save(format!("{stem}-{suffix}.pdf"), move |s, target| {
            s.pdf_copy_to(id, pages, close, target)
        })
    }
    fn pdf_copy_to(
        &mut self,
        id: TabId,
        pages: Option<Vec<usize>>,
        close: bool,
        target: SaveTarget,
    ) -> Result<Task<Msg>> {
        self.pdf_export_to(id, pages, close, target, None)
    }
    fn pdf_export_to(
        &mut self,
        id: TabId,
        pages: Option<Vec<usize>>,
        close: bool,
        target: SaveTarget,
        tool: Option<wenlan_app::pdf_view::CopyTool>,
    ) -> Result<Task<Msg>> {
        anyhow::ensure!(!self.pdf_exports.contains_key(&id), "此文件正在导出");
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        let Body::Pdf(p) = &self.tabs[i].body else {
            return Ok(Task::none());
        };
        if let Some(open) = self.open_copy_target(target.path()) {
            anyhow::ensure!(
                open == id && pages.is_none() && tool.is_none() && !p.copy_only(),
                "请选择其他文件名，或先关闭正在使用目标文件的标签"
            );
            self.tabs[i].close_after = close;
            return self.persist_to(id, true, Some(target));
        }
        let destination = ExportDestination::selected(self.profile.clone(), target);
        let snap = p.snapshot();
        let revision = p.revision();
        let ack = snap.signed();
        let cancel = Arc::new(AtomicBool::new(false));
        let percent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        self.pdf_exports.insert(
            id,
            PdfExport {
                label: if pages.is_some() {
                    "正在提取页面"
                } else {
                    "正在保存副本"
                },
                cancel: cancel.clone(),
                percent: percent.clone(),
            },
        );
        self.external_busy += 1;
        Ok(Task::perform(
            async move {
                let result = destination.write(|path| {
                    if let Some(tool) = &tool {
                        return snap.export_tool(tool, path, ack, &cancel);
                    }
                    snap.export_copy(pages.as_deref(), path, ack, &cancel, &mut |done, total| {
                        percent.store(
                            done.saturating_mul(100) / total.max(1),
                            std::sync::atomic::Ordering::Relaxed,
                        );
                    })
                });
                let outcome = match result {
                    Ok(()) => Ok(Some(format!(
                        "已导出独立副本 · {}",
                        destination.path().display()
                    ))),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::Interrupted
                            && cancel.load(std::sync::atomic::Ordering::Acquire) =>
                    {
                        Ok(None)
                    }
                    Err(e) => Err(e.to_string()),
                };
                Delivery::new((id, revision, close, outcome))
            },
            Msg::PdfCopied,
        ))
    }
}
