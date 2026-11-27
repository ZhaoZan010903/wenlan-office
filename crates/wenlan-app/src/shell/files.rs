use super::*;
use std::io::Cursor;
pub(super) enum Loaded {
    Disk { binding: DiskBinding, body: Body },
    Encoding(PathBuf, EncodingPreview, Vec<TextEncoding>),
}
enum Payload {
    Text(writing::WritingSnapshot),
    Pdf(wenlan_app::pdf_view::PdfSnapshot),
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
        if let Some(tab) = self
            .tabs
            .iter()
            .find(|t| matches!(&t.origin,Origin::Disk(b) if b.file.path==path))
        {
            return self.select(tab.id);
        }
        let profile = self.profile.clone();
        self.notice = format!(
            "正在打开 {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        Ok(Task::perform(
            async move { Delivery::new(load(&profile, &path, encoding).map_err(|e| format!("{e:#}"))) },
            Msg::Loaded,
        ))
    }
    pub(super) fn loaded(&mut self, loaded: Loaded) -> Result<Task<Msg>> {
        match loaded {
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
                let title = binding
                    .file
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                self.new_tab(title, Origin::Disk(binding), body)
            }
        }
    }
    pub(super) fn new_tab(
        &mut self,
        title: String,
        origin: Origin,
        body: Body,
    ) -> Result<Task<Msg>> {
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
        self.tabs.push(t);
        self.notice.clear();
        self.refresh()?;
        self.select(id)
    }
    pub(super) fn select(&mut self, id: TabId) -> Result<Task<Msg>> {
        let Some(next) = self.index(id) else {
            return Ok(Task::none());
        };
        self.menu = false;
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
        Ok(Task::batch([pdf, pending]))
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
                detail: format!("{} · 已保存在澜阁", manuscript_label(&p.kind)),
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
        if !self.tabs[i].pending() || self.tabs[i].working {
            return Ok(Task::none());
        }
        if matches!(self.tabs[i].body, Body::Pdf(_)) {
            return Ok(Task::none());
        }
        self.persist(id, false)
    }
    pub(super) fn persist(&mut self, id: TabId, publish: bool) -> Result<Task<Msg>> {
        let i = self.index(id).context("标签已关闭")?;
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
                let source = w.source().context("工作区文稿缺少源码")?.to_owned();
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
            _ => bail!("此格式提供元数据预览，可另存原件副本"),
        };
        self.tabs[i].working = true;
        let profile = self.profile.clone();
        Ok(Task::perform(
            async move {
                let mut b = b;
                let result = (|| -> Result<_> {
                    let mut local = Local::worker(&profile)?;
                    let mut stage = tempfile::tempfile()?;
                    match payload {
                        Payload::Text(w) => w.write_to(&mut stage)?,
                        Payload::Pdf(p) => {
                            p.stage_writeback(b.file.sha256, &mut stage, &AtomicBool::new(false))?
                        }
                    }
                    stage.rewind()?;
                    if publish {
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
        if let Err(e) = c.result {
            self.tabs[i].close_after = false;
            self.tabs[i].publish_after = false;
            self.closing = false;
            let detail = if e.is::<wenlan_storage::files::OriginalChanged>() {
                self.tabs[i].checkpoint = c.revision;
                "磁盘原件已更改。已保留本次保存的草稿，可以另存为新文件。".to_owned()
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
        if let Body::Pdf(_) = &self.tabs[i].body {
            return self.pdf_msg(id, PdfMessage::SaveCopy);
        }
        let tab = &self.tabs[i];
        if matches!(tab.body, Body::Home) {
            return Ok(Task::none());
        }
        let name = if matches!(tab.origin, Origin::Note { .. }) {
            format!("{}.md", tab.title)
        } else {
            tab.title.clone()
        };
        let Some(target) = self.dialogs.save_file(&name)? else {
            return Ok(Task::none());
        };
        let expected = match &tab.origin {
            Origin::Disk(b) => b.file.format,
            Origin::Note { .. } => FileFormat::Md,
            Origin::Home => return Ok(Task::none()),
        };
        anyhow::ensure!(
            target
                .extension()
                .and_then(|s| s.to_str())
                .and_then(FileFormat::from_extension)
                == Some(expected),
            "另存副本须保留源文件格式"
        );
        let profile = self.profile.clone();
        let source = match &tab.body {
            Body::Writing(w) => Some(w.file_snapshot()),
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
                        s.write_to(&mut stage)?;
                        stage.rewind()?;
                        db.save_as(&target, stage)?;
                    } else {
                        let f = original.context("原件不可用")?;
                        let current = db.inspect(&f.path)?;
                        anyhow::ensure!(current.metadata.sha256 == f.sha256, "原件已在外部改变");
                        db.save_as(&target, current.reader)?;
                    }
                    load(&profile, &target, None)
                })();
                Delivery::new(r.map_err(|e| format!("{e:#}")))
            },
            Msg::Loaded,
        ))
    }
    pub(super) fn new_file(&mut self, ext: &str) -> Result<Task<Msg>> {
        let Some(path) = self.dialogs.save_file(&format!("未命名.{ext}"))? else {
            return Ok(Task::none());
        };
        anyhow::ensure!(
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext)),
            "文件扩展名须为 .{ext}"
        );
        let file = self.db()?.save_as(&path, Cursor::new(blank_file(ext)?))?;
        self.open_file(file.metadata.path, Some(TextEncoding::Utf8))
    }
    pub(super) fn debounce(&mut self) -> Task<Msg> {
        if self.debouncing
            || !self
                .tabs
                .iter()
                .any(|t| t.pending() && !t.working && matches!(t.body, Body::Writing(_)))
        {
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
            .filter(|t| t.pending() && !t.working && matches!(t.body, Body::Writing(_)))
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
        if self.tabs[i].disk_dirty() && matches!(self.tabs[i].origin, Origin::Disk(_)) {
            return self.show_modal(Modal::Confirm{title:"关闭文稿".into(),detail:if matches!(&self.tabs[i].body,Body::Pdf(p) if p.signed()) {"原件含数字签名。输出的编辑副本将无法保留原签名效力，原件仍有效。继续另存并关闭？"}else if matches!(self.tabs[i].body,Body::Pdf(_)){"将编辑后的 PDF 另存为独立副本，再关闭标签。"}else{"将当前版本保留为本地草稿。下次打开时可继续编辑，磁盘原件保留当前版本。"}.into(),action:Confirm::Close(id)});
        }
        self.close_now(id)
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
        if self.tabs[i].pending() && matches!(self.tabs[i].body, Body::Writing(_)) {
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
        self.tabs.remove(i);
        if self.closing {
            return self.exit_request();
        }
        Ok(t)
    }
    pub(super) fn exit_request(&mut self) -> Result<Task<Msg>> {
        if self.external_busy > 0 {
            self.notice = "后台副本操作正在进行，请稍候".into();
            return Ok(Task::none());
        }
        self.closing = true;
        if let Some(id) = self
            .tabs
            .iter()
            .find(|t| t.id != 0 && (t.working || t.pending()))
            .map(|t| t.id)
        {
            return self.request_close(id);
        }
        Ok(iced::exit())
    }
}
fn load(profile: &Path, path: &Path, encoding: Option<TextEncoding>) -> Result<Loaded> {
    let mut local = Local::worker(profile)?;
    let file = local.inspect(path)?;
    let metadata = file.metadata;
    let old = local.existing_binding(&metadata)?;
    let input = if let Some(b) = &old {
        local.load_draft(b)?.unwrap_or(file.reader)
    } else {
        file.reader
    };
    finish_open(&mut local, metadata, input, old, encoding)
}
fn finish_open(
    local: &mut Local,
    metadata: wenlan_storage::files::DiskFile,
    mut input: std::fs::File,
    mut previous: Option<DiskBinding>,
    encoding: Option<TextEncoding>,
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
            FileFormat::Txt => match Writing::txt(&mut input, encoding) {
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
            FileFormat::Pdf => Body::Pdf(Box::new(PdfView::open(input)?)),
            _ => Body::Office,
        };
        let binding = match previous {
            Some(b) => b,
            None => {
                let binding = local.bind(&metadata)?;
                if binding.dirty {
                    // Another editor created a draft while we were decoding the
                    // original. Open the exact bytes associated with its revision.
                    input = local.load_draft(&binding)?.context("找不到已保存的草稿")?;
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
        "pdf" => {
            use wenlan_doc::output::{self, ExportOptions, Page};
            use wenlan_model::drawing::{DisplayList, Rect};
            let temp = tempfile::tempdir()?;
            let target = temp.path().join("blank.pdf");
            let page = Page {
                display: DisplayList {
                    page: Rect {
                        x: 0.,
                        y: 0.,
                        width: 595.28,
                        height: 841.89,
                    },
                    items: vec![],
                },
                links: vec![],
            };
            output::export(
                &[page],
                &Default::default(),
                &[],
                &ExportOptions::new(0),
                &std::sync::atomic::AtomicU64::new(0),
                &AtomicBool::new(false),
                &target,
            )?;
            bytes = std::fs::read(target)?;
        }
        _ => bail!("无法新建这种文件"),
    }
    Ok(bytes)
}
