use super::*;
use wenlan_app::local::SaveTarget;
pub(super) enum Loaded {
    Disk { binding: DiskBinding, body: Body },
    Encoding(PathBuf, EncodingPreview, Vec<TextEncoding>),
    Import(PathBuf, Box<wenlan_app::office::Preview>),
    Password(PathBuf, bool),
}
enum Payload {
    Text(writing::WritingSnapshot),
    Pdf(wenlan_app::pdf_view::PdfSnapshot),
    Office(Box<wenlan_app::office::Preview>),
}
impl Payload {
    fn write(self, out: &mut std::fs::File, digest: Option<[u8; 32]>) -> Result<()> {
        match self {
            Self::Text(w) => w.write_to(out)?,
            Self::Pdf(p) => p.stage_writeback(
                digest.context("未关联 PDF 原件")?,
                out,
                &AtomicBool::new(false),
            )?,
            Self::Office(p) => {
                std::io::Write::write_all(out, &p.bytes()?)?;
            }
        }
        Ok(())
    }
}
pub(super) struct Completion {
    tab: TabId,
    revision: u64,
    published: bool,
    binding: DiskBinding,
    result: Result<()>,
}
impl Shell {
    pub(super) fn open_file(
        &mut self,
        path: PathBuf,
        encoding: Option<TextEncoding>,
    ) -> Result<Task<Msg>> {
        if path
            .extension()
            .and_then(|e| e.to_str())
            .and_then(FileFormat::from_extension)
            .is_none()
            && !wenlan_app::office::legacy::import_extension(&path)
        {
            return self.show_modal(Modal::Info {
                title: "暂不支持打开此格式".into(),
                detail: format!(
                    "「{}」可以在资源管理器中使用相应的应用打开。",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
            });
        }
        if let Some(id) = self.open_copy_target(&path) {
            return self.select(id);
        }
        let profile = self.profile.clone();
        self.notice = format!(
            "正在打开 {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        Ok(Task::perform(
            async move {
                Delivery::new(
                    load(&profile, &path, encoding)
                        .map_err(|e| format!("无法打开「{}」\n{e:#}", path.display())),
                )
            },
            Msg::Loaded,
        ))
    }
    pub(super) fn loaded(&mut self, loaded: Loaded) -> Result<Task<Msg>> {
        match loaded {
            Loaded::Password(path, wrong) => self.show_modal(Modal::PdfPassword {
                path,
                value: String::new(),
                wrong,
            }),
            Loaded::Import(path, office) => {
                let format = office.format();
                let title = path
                    .with_extension(format.extension())
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.new_tab(
                    title,
                    Origin::Untitled {
                        format,
                        saving_to: None,
                    },
                    Body::Office(office),
                )
            }
            Loaded::Encoding(path, preview, choices) => {
                let chosen = *choices.first().context("编码候选为空")?;
                self.show_modal(Modal::Encoding {
                    path,
                    preview,
                    choices,
                    chosen,
                })
            }
            Loaded::Disk { binding, body } => {
                if let Some(tab) = self
                    .tabs
                    .iter()
                    .find(|t| matches!(&t.origin,Origin::Disk(b) if b.file.id==binding.file.id))
                {
                    return self.select(tab.id);
                }
                if let Some(id) = self.open_copy_target(&binding.file.path) {
                    return self.select(id);
                }
                let title = binding
                    .file
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let tab = self.new_tab(title, Origin::Disk(binding), body)?;
                Ok(Task::batch([tab, self.finish_source_jump()?]))
            }
        }
    }
    pub(super) fn new_tab(
        &mut self,
        title: String,
        origin: Origin,
        mut body: Body,
    ) -> Result<Task<Msg>> {
        if let Body::Writing(w) = &mut body
            && w.is_markdown()
        {
            w.theme = self.desktop.prefs.manuscript_theme();
        }
        let id = self.next;
        self.next += 1;
        let mut t = Tab {
            id,
            title,
            space: if matches!(origin, Origin::Note { .. }) {
                Some(self.db()?.workspace_id())
            } else {
                None
            },
            origin,
            body,
            working: false,
            publish_after: false,
            checkpoint: 0,
            close_after: false,
        };
        t.checkpoint = t.revision();
        let refresh = !matches!(t.origin, Origin::Untitled { .. });
        self.tabs.push(t);
        self.notice.clear();
        if refresh {
            self.refresh()?;
        }
        self.select(id)
    }
    pub(super) fn select(&mut self, id: TabId) -> Result<Task<Msg>> {
        let Some(next) = self.index(id) else {
            return Ok(Task::none());
        };
        self.menu = false;
        self.interactions.menu = None;
        self.modal = None;
        self.editor_menu = None;
        self.narrow_outline = false;
        if self.active == id {
            return Ok(Task::none());
        }
        let old = self.active;
        self.focus(false)?;
        self.ime = None;
        let oldi = self.index(old).context("关闭的标签")?;
        match &mut self.tabs[oldi].body {
            Body::Writing(w) => w.deactivate(),
            Body::Pdf(p) => p.suspend(),
            _ => {}
        }
        self.frame = None;
        self.bitmap = None;
        if let Some(space) = self.tabs[next].space
            && self.db()?.workspace_id() != space
        {
            self.db_mut()?.switch_space(space)?;
            self.refresh()?;
        }
        self.active = id;
        self.load_markdown_siblings()?;
        let pdf = if let Body::Pdf(p) = &mut self.tabs[next].body {
            let _ = p.update(PdfMessage::ScaleFactor(f64::from(self.dpi)));
            p.activate().map(move |m| Msg::Pdf(id, m))
        } else {
            Task::none()
        };
        self.focus(self.writer_present())?;
        self.reframe()?;
        let pending = self.autosave(old)?;
        Ok(Task::batch([pdf, pending, self.reveal_tab(next)]))
    }
    pub(super) fn open_note(&mut self, id: DocumentId) -> Result<Task<Msg>> {
        self.db()?.record_page_open(id)?;
        self.recent_pages = self.db()?.recent_pages()?;
        if let Some(t) = self
            .tabs
            .iter()
            .find(|t| matches!(&t.origin,Origin::Note{id:n,..} if *n==id))
        {
            return self.select(t.id);
        }
        let p = self
            .pages
            .iter()
            .find(|p| p.id == id)
            .context("找不到页面")?;
        anyhow::ensure!(!p.trashed, "请先从回收站恢复页面");
        if p.kind != "document" || !self.db()?.editable_note(id)? {
            return self.show_modal(Modal::Info {
                title: p.title.clone(),
                detail: format!("{} · 已保存到本机", manuscript_label(&p.kind)),
            });
        }
        let source = self.db()?.note(id)?;
        let w = Writing::markdown(source)?;
        self.new_tab(
            p.title.clone(),
            Origin::Note {
                id,
                db_revision: p.revision,
            },
            Body::Writing(Box::new(w)),
        )
    }
    pub(super) fn autosave(&mut self, id: TabId) -> Result<Task<Msg>> {
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        if !self.tabs[i].needs_autosave() {
            return Ok(Task::none());
        }
        self.persist(id, false)
    }
    pub(super) fn persist(&mut self, id: TabId, publish: bool) -> Result<Task<Msg>> {
        self.persist_to(id, publish, None)
    }
    pub(super) fn persist_to(
        &mut self,
        id: TabId,
        publish: bool,
        target: Option<SaveTarget>,
    ) -> Result<Task<Msg>> {
        let i = self.index(id).context("标签已关闭")?;
        anyhow::ensure!(
            !(self.tabs[i].working && target.is_some()),
            "文稿正在保存，请稍后再试"
        );
        if self.tabs[i].working {
            self.tabs[i].publish_after |= publish;
            return Ok(Task::none());
        }
        let revision = self.tabs[i].revision();
        let b = match &self.tabs[i].origin {
            Origin::Note { id, db_revision } => {
                if !self.tabs[i].pending() {
                    return Ok(Task::none());
                }
                let did = *id;
                let expected = *db_revision;
                let Body::Writing(w) = &self.tabs[i].body else {
                    bail!("文稿类型不匹配")
                };
                let source = w.source().context("无法读取文稿内容")?.to_owned();
                let space = self.tabs[i].space.context("找不到文稿所属空间")?;
                let saved = if self.db()?.workspace_id() == space {
                    self.db_mut()?.commit_note_at(did, expected, &source)?
                } else {
                    Local::worker_in(&self.profile, space)?
                        .commit_note_at(did, expected, &source)?
                };
                self.tabs[i].origin = Origin::Note {
                    id: did,
                    db_revision: saved,
                };
                self.tabs[i].checkpoint = revision;
                self.refresh()?;
                return Ok(Task::none());
            }
            Origin::Untitled { .. } => {
                return if publish {
                    self.pick_first_save(id, false)
                } else {
                    Ok(Task::none())
                };
            }
            Origin::Disk(b) => b.clone(),
            Origin::Home => return Ok(Task::none()),
        };
        let payload = match &self.tabs[i].body {
            Body::Writing(w) => Payload::Text(w.file_snapshot()),
            Body::Pdf(p) => {
                if p.copy_only() {
                    bail!("签名或合并文档请另存副本")
                }
                Payload::Pdf(p.snapshot())
            }
            Body::Office(p) if p.import_notice.is_some() => return self.save_as(id),
            Body::Office(p) => Payload::Office(p.clone()),
            Body::Home => return Ok(Task::none()),
        };
        self.tabs[i].working = true;
        let profile = self.profile.clone();
        Ok(Task::perform(
            async move {
                let mut b = b;
                let result = (|| -> Result<_> {
                    let mut local = Local::worker(&profile)?;
                    let mut stage = tempfile::tempfile()?;
                    payload.write(&mut stage, Some(b.file.sha256))?;
                    stage.rewind()?;
                    if let Some(target) = target {
                        local.save_bound_to_target(&mut b, &target, stage)?;
                    } else if publish {
                        local.save(&mut b, stage)?;
                    } else {
                        local.store_draft(&mut b, stage)?;
                    }
                    Ok(())
                })();
                Delivery::new(Completion {
                    tab: id,
                    revision,
                    published: publish,
                    binding: b,
                    result,
                })
            },
            Msg::Saved,
        ))
    }
    pub(super) fn saved(&mut self, c: Completion) -> Result<Task<Msg>> {
        let Some(i) = self.index(c.tab) else {
            return Ok(Task::none());
        };
        self.tabs[i].working = false;
        let b = c.binding;
        if self.interactions.discard_after == Some(c.tab) {
            self.interactions.discard_after = None;
            self.tabs[i].origin = Origin::Disk(b);
            return self.discard_tab(c.tab);
        }
        if let Err(e) = c.result {
            self.interactions.close_queue.clear();
            self.tabs[i].close_after = false;
            self.tabs[i].publish_after = false;
            self.closing = false;
            let detail = if e.is::<wenlan_storage::files::OriginalChanged>() {
                self.tabs[i].checkpoint = c.revision;
                "文件已被其他程序修改。可以保存一份副本，重新打开原件，或继续编辑。".to_owned()
            } else {
                format!("可以将当前编辑另存为新文件。\n{e:#}")
            };
            // Only adopt revisions actually acknowledged to this writer. A
            // stale writer must not inherit another window's draft revision.
            self.tabs[i].origin = Origin::Disk(b);
            self.save_errors.push_back(Modal::Confirm {
                title: format!("未能保存「{}」", self.tabs[i].title),
                detail,
                action: Confirm::SaveCopy(c.tab),
            });
            return Ok(Task::none());
        }
        if c.published
            && let Body::Pdf(p) = &mut self.tabs[i].body
        {
            p.mark_saved(c.revision, b.file.sha256)
        }
        self.tabs[i].checkpoint = c.revision;
        self.tabs[i].origin = Origin::Disk(b);
        self.refresh()?;
        if std::mem::take(&mut self.tabs[i].publish_after)
            && (!c.published || self.tabs[i].pending())
        {
            return self.persist(c.tab, true);
        }
        if self.tabs[i].close_after && self.tabs[i].pending() {
            return self.persist(c.tab, true);
        }
        if self.tabs[i].pending() {
            return Ok(self.debounce());
        }
        if self.tabs[i].close_after {
            return self.close_now(c.tab);
        }
        Ok(Task::none())
    }
    pub(super) fn save_as(&mut self, id: TabId) -> Result<Task<Msg>> {
        let i = self.index(id).context("标签已关闭")?;
        if matches!(self.tabs[i].origin, Origin::Untitled { .. }) {
            return self.persist(id, true);
        }
        if let Body::Pdf(_) = &self.tabs[i].body {
            return self.pdf_msg(id, PdfMessage::SaveCopy);
        }
        let tab = &self.tabs[i];
        if matches!(tab.body, Body::Home) {
            return Ok(Task::none());
        }
        let name = if let Body::Office(p) = &tab.body {
            Path::new(&tab.title)
                .with_extension(p.format().extension())
                .to_string_lossy()
                .into_owned()
        } else if matches!(tab.origin, Origin::Note { .. }) {
            format!("{}.md", tab.title)
        } else {
            tab.title.clone()
        };
        self.pick_save(name, move |s, target| s.save_as_to(id, target))
    }
    fn save_as_to(&mut self, id: TabId, target: SaveTarget) -> Result<Task<Msg>> {
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        let tab = &self.tabs[i];
        if let Some(other) = self.open_copy_target(target.path()) {
            anyhow::ensure!(
                other == id,
                "目标文件已在另一个标签打开，请先关闭该标签再替换"
            );
            if matches!(&tab.body, Body::Writing(_))
                || matches!(&tab.body, Body::Office(p) if p.import_notice.is_none())
            {
                return self.persist_to(id, true, Some(target));
            }
        }
        let expected = match &tab.origin {
            Origin::Disk(_) if matches!(tab.body, Body::Office(_)) => match &tab.body {
                Body::Office(p) => p.format(),
                _ => return Ok(Task::none()),
            },
            Origin::Disk(b) => b.file.format,
            Origin::Note { .. } => FileFormat::Md,
            Origin::Untitled { .. } => return self.first_save_to(id, false, target),
            Origin::Home => return Ok(Task::none()),
        };
        anyhow::ensure!(
            target
                .path()
                .extension()
                .and_then(|s| s.to_str())
                .and_then(FileFormat::from_extension)
                == Some(expected),
            "另存副本须保留源文件格式"
        );
        let profile = self.profile.clone();
        let source = match &tab.body {
            Body::Writing(w) => Some(Payload::Text(w.file_snapshot())),
            Body::Office(p) => Some(Payload::Office(p.clone())),
            _ => None,
        };
        let original = match &tab.origin {
            Origin::Disk(b) => Some(b.file.clone()),
            _ => None,
        };
        Ok(Task::perform(
            async move {
                let r = (|| -> Result<Loaded> {
                    let db = Local::worker(&profile)?;
                    if let Some(s) = source {
                        let mut stage = tempfile::tempfile()?;
                        s.write(&mut stage, None)?;
                        stage.rewind()?;
                        db.save_to_target(&target, stage)?;
                    } else {
                        let f = original.context("原件不可用")?;
                        let current = db.inspect(&f.path)?;
                        anyhow::ensure!(current.metadata.sha256 == f.sha256, "原件已在外部改变");
                        db.save_to_target(&target, current.reader)?;
                    }
                    load(&profile, target.path(), None)
                })();
                Delivery::new(r.map_err(|e| format!("{e:#}")))
            },
            Msg::Loaded,
        ))
    }
    pub(super) fn open_copy_target(&self, path: &Path) -> Option<TabId> {
        let canonical = std::fs::canonicalize(path).ok();
        self.tabs.iter().find_map(|t| {
            let file = match &t.origin {
                Origin::Disk(b) => &b.file.path,
                Origin::Untitled {
                    saving_to: Some(path),
                    ..
                } => path,
                _ => return None,
            };
            let same = file == path
                || canonical
                    .as_ref()
                    .is_some_and(|dest| std::fs::canonicalize(file).ok().as_ref() == Some(dest));
            same.then_some(t.id)
        })
    }
    pub(super) fn new_file(&mut self, ext: &str) -> Result<Task<Msg>> {
        let format = FileFormat::from_extension(ext).context("未知文件类型")?;
        let body = match format {
            FileFormat::Md => Body::Writing(Box::new(Writing::markdown(String::new())?)),
            FileFormat::Txt => Body::Writing(Box::new(Writing::txt(
                &mut std::io::Cursor::new([]),
                Some(TextEncoding::Utf8),
            )?)),
            FileFormat::Docx | FileFormat::Xlsx | FileFormat::Pptx => {
                Body::Office(Box::new(wenlan_app::office::Preview::desktop(
                    format,
                    std::io::Cursor::new(blank_file(format.extension())?),
                )?))
            }
            FileFormat::Pdf => return self.create_untitled_in(self.dialogs.documents()?, ext),
            _ => bail!("此格式支持打开已有文件进行预览"),
        };
        let mut title = format!("未命名.{ext}");
        let mut number = 1;
        while self.tabs.iter().any(|tab| tab.title == title) {
            number += 1;
            title = format!("未命名 ({number}).{ext}");
        }
        self.new_tab(
            title,
            Origin::Untitled {
                format,
                saving_to: None,
            },
            body,
        )
    }
    pub(super) fn pick_first_save(&mut self, id: TabId, close: bool) -> Result<Task<Msg>> {
        let i = self.index(id).context("标签已关闭")?;
        self.pick_save(self.tabs[i].title.clone(), move |s, target| {
            s.first_save_to(id, close, target)
        })
    }
    pub(super) fn first_save_to(
        &mut self,
        id: TabId,
        close: bool,
        target: SaveTarget,
    ) -> Result<Task<Msg>> {
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        anyhow::ensure!(
            self.open_copy_target(target.path()).is_none(),
            "目标文件已在其他标签中打开或保存，请选择其他文件名"
        );
        let tab = &mut self.tabs[i];
        let Origin::Untitled { format, saving_to } = &mut tab.origin else {
            bail!("此标签已经保存，请重试");
        };
        anyhow::ensure!(
            target
                .path()
                .extension()
                .and_then(|e| e.to_str())
                .and_then(FileFormat::from_extension)
                == Some(*format),
            "所选文件格式与当前文稿不一致"
        );
        let (snapshot, revision) = match &tab.body {
            Body::Writing(w) => (Payload::Text(w.file_snapshot()), w.revision()),
            Body::Office(p) => (Payload::Office(p.clone()), p.revision()),
            _ => bail!("文稿类型不匹配"),
        };
        *saving_to = Some(target.path().to_owned());
        tab.working = true;
        tab.close_after = close;
        let profile = self.profile.clone();
        Ok(Task::perform(
            async move {
                let result = (|| -> Result<DiskBinding> {
                    let mut local = Local::worker(&profile)?;
                    let mut stage = tempfile::tempfile()?;
                    snapshot.write(&mut stage, None)?;
                    stage.rewind()?;
                    use sha2::{Digest, Sha256};
                    let mut hash = Sha256::new();
                    std::io::copy(&mut stage, &mut hash)?;
                    let expected: [u8; 32] = hash.finalize().into();
                    stage.rewind()?;
                    let file = local.save_to_target(&target, stage)?;
                    anyhow::ensure!(
                        file.metadata.sha256 == expected,
                        "保存后文件已在其他窗口改变，请选择其他文件名"
                    );
                    let binding = local
                        .bind(&file.metadata)
                        .context("文件已经写入，未能关联当前标签")?;
                    anyhow::ensure!(
                        !binding.dirty && binding.file.sha256 == file.metadata.sha256,
                        "文件已写入，但另一窗口有独立修改。请保存为其他文件名"
                    );
                    Ok(binding)
                })();
                Delivery::new(result.map_err(|e| format!("「{}」\n{e:#}", target.path().display())))
            },
            move |reply| Msg::FirstSaved(id, revision, reply),
        ))
    }
    pub(super) fn first_saved(
        &mut self,
        id: TabId,
        revision: u64,
        result: JobResult<DiskBinding>,
    ) -> Result<Task<Msg>> {
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        let images = if self
            .desktop
            .pending_images
            .as_ref()
            .is_some_and(|(tab, _)| *tab == id)
        {
            self.desktop
                .pending_images
                .take()
                .map(|(_, v)| v)
                .unwrap_or_default()
        } else {
            vec![]
        };
        let binding = match result {
            Ok(binding) => binding,
            Err(error) => {
                let tab = &mut self.tabs[i];
                tab.working = false;
                tab.close_after = false;
                tab.publish_after = false;
                if let Origin::Untitled { saving_to, .. } = &mut tab.origin {
                    *saving_to = None;
                }
                self.closing = false;
                self.interactions.close_queue.clear();
                self.interactions.discard_after = None;
                return self.show_modal(Modal::Info {
                    title: "未能完成保存".into(),
                    detail: error,
                });
            }
        };
        let path = binding.file.path.clone();
        if let Body::Office(p) = &mut self.tabs[i].body
            && let Err(e) = p.finish_import()
        {
            p.import_notice = Some(format!("副本已保存，当前文稿以只读方式打开。{e}"));
        }
        self.tabs[i].title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if self.closing
            && let Some(session) = &mut self.desktop.exit_session
        {
            if !session.tabs.contains(&path) {
                session.tabs.push(path.clone());
            }
            if self.active == id {
                session.active = Some(path.clone());
            }
        }
        // Finish the save before reloading resources: a missing linked image
        // must never leave a published file marked as an in-flight first save.
        let task = self.saved(Completion {
            tab: id,
            revision,
            published: true,
            binding,
            result: Ok(()),
        })?;
        if let Some(i) = self.index(id)
            && let Body::Writing(w) = &mut self.tabs[i].body
            && w.is_markdown()
        {
            let resources = w
                .bind_resources(&path, &self.roots)
                .and_then(|()| images.iter().try_for_each(|image| w.insert_picture(image)))
                .map_err(anyhow::Error::from)
                .and_then(|()| {
                    if id == self.active {
                        self.load_markdown_siblings()?;
                        self.reframe()?;
                    }
                    Ok(())
                });
            if let Err(e) = resources {
                self.report_error(format!("文稿已保存，关联内容未能刷新。\n{e:#}"));
            }
        }
        Ok(if images.is_empty() {
            task
        } else {
            Task::batch([task, self.debounce()])
        })
    }
    pub(super) fn create_at_target(
        &mut self,
        ext: String,
        target: SaveTarget,
    ) -> Result<Task<Msg>> {
        anyhow::ensure!(
            self.open_copy_target(target.path()).is_none(),
            "请先关闭同名文件的标签，再替换它"
        );
        let profile = self.profile.clone();
        Ok(Task::perform(
            async move {
                let result = (|| -> Result<Loaded> {
                    let db = Local::worker(&profile)?;
                    let data = blank_file(&ext)?;
                    let file = db.save_to_target(&target, data.as_slice())?;
                    load(&profile, &file.metadata.path, Some(TextEncoding::Utf8))
                })();
                Delivery::new(
                    result.map_err(|e| format!("无法新建「{}」\n{e:#}", target.path().display())),
                )
            },
            Msg::Loaded,
        ))
    }
    pub(super) fn create_untitled_in(
        &mut self,
        directory: PathBuf,
        ext: &str,
    ) -> Result<Task<Msg>> {
        let profile = self.profile.clone();
        let ext = ext.to_owned();
        Ok(Task::perform(
            async move {
                let result = (|| -> Result<Loaded> {
                    let local = Local::worker(&profile)?;
                    let data = blank_file(&ext)?;
                    let f = local.create_untitled(&directory, &ext, &data)?;
                    load(&profile, &f.metadata.path, Some(TextEncoding::Utf8))
                })();
                Delivery::new(
                    result.map_err(|e| format!("无法在「{}」新建文件\n{e:#}", directory.display())),
                )
            },
            Msg::Loaded,
        ))
    }
    pub(super) fn debounce(&mut self) -> Task<Msg> {
        if self.debouncing || !self.tabs.iter().any(Tab::needs_autosave) {
            return Task::none();
        }
        self.debouncing = true;
        Task::perform(
            async { std::thread::sleep(std::time::Duration::from_millis(1250)) },
            |_| Msg::Tick,
        )
    }
    pub(super) fn tick(&mut self) -> Result<Task<Msg>> {
        self.debouncing = false;
        let mut tasks = vec![];
        for id in self
            .tabs
            .iter()
            .filter(|t| t.needs_autosave())
            .map(|t| t.id)
            .collect::<Vec<_>>()
        {
            tasks.push(self.autosave(id)?)
        }
        Ok(Task::batch(tasks))
    }
    pub(super) fn request_close(&mut self, id: TabId) -> Result<Task<Msg>> {
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        if id == 0 {
            return self.select(0);
        }
        if self.tabs[i].disk_dirty()
            && matches!(
                self.tabs[i].origin,
                Origin::Disk(_) | Origin::Untitled { .. }
            )
        {
            return self.show_modal(Modal::Confirm {
                title: format!("保存对「{}」的更改？", self.tabs[i].title),
                detail: if matches!(&self.tabs[i].body, Body::Pdf(p) if p.signed()) {
                    "保存时将创建新副本，原件上的数字签名会保留。"
                } else if matches!(self.tabs[i].body, Body::Pdf(_)) {
                    "保存时将创建 PDF 副本。"
                } else {
                    "关闭前可将本次修改保存到文件。"
                }
                .into(),
                action: Confirm::Close(id),
            });
        }
        self.close_now(id)
    }
    pub(super) fn discard_tab(&mut self, id: TabId) -> Result<Task<Msg>> {
        self.modal = None;
        let Some(i) = self.index(id) else {
            return self.next_close();
        };
        if self.tabs[i].working {
            self.interactions.discard_after = Some(id);
            return Ok(Task::none());
        }
        if let Origin::Disk(binding) = &self.tabs[i].origin {
            self.db()?.discard_draft(binding)?;
        }
        self.tabs[i].checkpoint = self.tabs[i].revision();
        self.close_now(id)
    }
    pub(super) fn reload_disk(
        &mut self,
        id: TabId,
        encoding: Option<TextEncoding>,
    ) -> Result<Task<Msg>> {
        let i = self.index(id).context("标签已关闭")?;
        let Origin::Disk(old) = self.tabs[i].origin.clone() else {
            return Ok(Task::none());
        };
        anyhow::ensure!(!self.tabs[i].working, "文件正在保存，请稍候");
        let mut local = Local::worker(&self.profile)?;
        let file = local.inspect(&old.file.path)?;
        // Decode before discarding anything. An unsupported or damaged disk
        // version must leave both the live document and its recovery draft available.
        let decoded = finish_open(
            &mut local,
            file.metadata.clone(),
            file.reader,
            Some(old.clone()),
            encoding,
        )?;
        match decoded {
            Loaded::Password(path, wrong) => self.loaded(Loaded::Password(path, wrong)),
            Loaded::Import(path, body) => self.loaded(Loaded::Import(path, body)),
            Loaded::Encoding(path, preview, choices) => {
                self.interactions.reload_encoding = Some(id);
                let chosen = *choices.first().context("未能识别编码")?;
                self.show_modal(Modal::Encoding {
                    path,
                    preview,
                    choices,
                    chosen,
                })
            }
            Loaded::Disk { body, .. } => {
                local.discard_draft(&old)?;
                let binding = local.bind(&file.metadata)?;
                anyhow::ensure!(!binding.dirty, "另一窗口有更新的修改，请先另存当前文稿");
                self.modal = None;
                let selection = self.select(id)?;
                self.focus(false)?;
                self.tabs[i].origin = Origin::Disk(binding);
                self.tabs[i].body = body;
                self.tabs[i].checkpoint = self.tabs[i].revision();
                let task = if let Body::Pdf(p) = &mut self.tabs[i].body {
                    p.activate().map(move |m| Msg::Pdf(id, m))
                } else {
                    Task::none()
                };
                self.focus(self.writer_present())?;
                self.reframe()?;
                self.refresh()?;
                Ok(Task::batch([selection, task]))
            }
        }
    }
    pub(super) fn close_now(&mut self, id: TabId) -> Result<Task<Msg>> {
        if id == 0 {
            return Ok(Task::none());
        }
        let Some(i) = self.index(id) else {
            return Ok(Task::none());
        };
        if self.tabs[i].working {
            self.tabs[i].close_after = true;
            return Ok(Task::none());
        }
        if self.tabs[i].needs_autosave() {
            self.tabs[i].close_after = true;
            let t = self.autosave(id)?;
            if self.tabs[i].working {
                return Ok(t);
            }
        }
        let mut t = Task::none();
        if self.active == id {
            let next = self.tabs[i.saturating_sub(1)].id;
            t = self.select(next)?;
        }
        if self.motion_enabled() && !self.closing {
            let width = self
                .desktop
                .locked_width
                .unwrap_or_else(|| Self::normal_tab_width(self.width, self.tabs.len()));
            self.desktop.closed = Some((i, width, std::time::Instant::now()));
            self.desktop.animate_for(190);
        }
        if let Some(job) = self.pdf_exports.get(&id) {
            job.cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        self.tabs.remove(i);
        if !self.interactions.close_queue.is_empty() {
            return Ok(Task::batch([t, self.next_close()?]));
        }
        if self.closing {
            return self.exit_request();
        }
        Ok(t)
    }
    pub(super) fn exit_request(&mut self) -> Result<Task<Msg>> {
        if self.on_selection.is_some() {
            return Ok(Task::none());
        }
        if self.external_busy > 0 {
            self.notice = "后台副本操作正在进行，请稍候".into();
            return Ok(Task::none());
        }
        if !self.closing && self.capture.is_none() && self.desktop.prefs.remember_session {
            self.desktop.exit_session = Some(self.snapshot_session());
        }
        self.closing = true;
        if let Some(id) = self
            .tabs
            .iter()
            .find(|t| t.id != 0 && (t.working || t.disk_dirty()))
            .map(|t| t.id)
        {
            return self.request_close(id);
        }
        if self.capture.is_none() && self.desktop.prefs.remember_session {
            self.desktop
                .exit_session
                .take()
                .unwrap_or_else(|| self.snapshot_session())
                .save(&self.profile)?;
        }
        Ok(iced::exit())
    }
}
pub(super) fn load(profile: &Path, path: &Path, encoding: Option<TextEncoding>) -> Result<Loaded> {
    load_with_password(profile, path, encoding, None)
}
pub(super) fn load_with_password(
    profile: &Path,
    path: &Path,
    encoding: Option<TextEncoding>,
    password: Option<&str>,
) -> Result<Loaded> {
    let mut local = Local::worker(profile)?;
    if wenlan_app::office::legacy::import_extension(path) {
        let file = local.import_source(path)?;
        let office = wenlan_app::office::legacy::open(
            FileFormat::Doc,
            file,
            wenlan_storage::conversion::Converter::discover()
                .ok()
                .as_ref(),
        )?;
        return Ok(Loaded::Import(path.to_owned(), Box::new(office)));
    }
    let file = local.inspect(path)?;
    let metadata = file.metadata;
    let old = local.existing_binding(&metadata)?;
    let input = if let Some(b) = &old {
        local.load_draft(b)?.unwrap_or(file.reader)
    } else {
        file.reader
    };
    decode(&mut local, metadata, input, old, encoding, password)
}
fn finish_open(
    local: &mut Local,
    metadata: wenlan_storage::files::DiskFile,
    input: std::fs::File,
    previous: Option<DiskBinding>,
    encoding: Option<TextEncoding>,
) -> Result<Loaded> {
    decode(local, metadata, input, previous, encoding, None)
}
fn decode(
    local: &mut Local,
    metadata: wenlan_storage::files::DiskFile,
    mut input: std::fs::File,
    mut previous: Option<DiskBinding>,
    encoding: Option<TextEncoding>,
    password: Option<&str>,
) -> Result<Loaded> {
    loop {
        let body = match metadata.format {
            FileFormat::Md => {
                let mut data = vec![];
                input.read_to_end(&mut data)?;
                let mut w = Writing::markdown_bytes(data)?;
                w.bind_resources(&metadata.path, &local.roots()?)?;
                Body::Writing(Box::new(w))
            }
            FileFormat::Txt | FileFormat::Csv => match Writing::txt(&mut input, encoding) {
                Ok(w) => Body::Writing(Box::new(w)),
                Err(wenlan_doc::text::Error::EncodingChoice(d)) => {
                    input.rewind()?;
                    return Ok(Loaded::Encoding(
                        metadata.path,
                        EncodingPreview::read(&mut input)?,
                        d.candidates,
                    ));
                }
                Err(e) => return Err(e.into()),
            },
            FileFormat::Pdf => {
                let result = if let Some(password) = password {
                    PdfView::open_unlocked(&mut input, password)
                } else {
                    PdfView::open(&mut input)
                };
                match result {
                    Ok(pdf) => Body::Pdf(Box::new(pdf)),
                    Err(e)
                        if e.kind() == std::io::ErrorKind::PermissionDenied
                            || (e.kind() == std::io::ErrorKind::Unsupported
                                && e.to_string() == "encrypted PDF") =>
                    {
                        return Ok(Loaded::Password(metadata.path, password.is_some()));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            format => {
                let preview = if format.conversion_target().is_some() {
                    wenlan_app::office::legacy::open(
                        format,
                        &mut input,
                        wenlan_storage::conversion::Converter::discover()
                            .ok()
                            .as_ref(),
                    )?
                } else {
                    wenlan_app::office::Preview::desktop(format, &mut input)?
                };
                Body::Office(Box::new(preview))
            }
        };
        let binding = match previous {
            Some(b) => b,
            None => {
                let binding = local.bind(&metadata)?;
                if binding.dirty {
                    // Another editor created a draft while we were decoding the
                    // original. Open the exact bytes associated with its revision.
                    input = local.load_draft(&binding)?.context("无法找回上次的修改")?;
                    previous = Some(binding);
                    continue;
                }
                binding
            }
        };
        return Ok(Loaded::Disk { binding, body });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_open_reads_the_draft_created_during_decode() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let profile = temp.path().join("profile");
        let path = temp.path().join("会议.md");
        std::fs::write(&path, "磁盘原件")?;
        let mut opening = Local::open(&profile)?;
        let file = opening.inspect(&path)?;
        let prior = opening.existing_binding(&file.metadata)?;
        assert!(prior.is_none());

        let mut other = Local::worker(&profile)?;
        let mut new_binding = other.bind(&file.metadata)?;
        other.store_draft(&mut new_binding, "另一窗的草稿".as_bytes())?;
        let loaded = finish_open(&mut opening, file.metadata, file.reader, prior, None)?;
        let Loaded::Disk {
            binding,
            body: Body::Writing(editor),
        } = loaded
        else {
            bail!("expected a disk-backed Markdown editor")
        };
        assert_eq!(binding.revision, new_binding.revision);
        assert_eq!(editor.source(), Some("另一窗的草稿"));
        assert_eq!(std::fs::read_to_string(path)?, "磁盘原件");
        Ok(())
    }
}
pub(super) fn blank_file(ext: &str) -> Result<Vec<u8>> {
    use wenlan_ooxml::{
        docx::Document,
        pptx::DeckBuilder,
        xlsx::{Spreadsheet, Worksheet},
    };
    let mut bytes = Vec::new();
    match ext {
        "md" | "txt" => {}
        "docx" => Document::new().write_new(&mut bytes)?,
        "xlsx" => {
            let sheet = Worksheet::new(
                wenlan_model::id::SheetId::from_bytes(*uuid::Uuid::now_v7().as_bytes())?,
                "工作表1",
                "xl/worksheets/sheet1.xml",
            );
            Spreadsheet::new(sheet).write(&mut bytes)?;
        }
        "pptx" => DeckBuilder::default().write(&mut bytes)?,
        "pdf" => bytes = wenlan_pdf::pages::blank_page(595.28, 841.89)?,
        _ => bail!("无法新建这种文件"),
    }
    Ok(bytes)
}
