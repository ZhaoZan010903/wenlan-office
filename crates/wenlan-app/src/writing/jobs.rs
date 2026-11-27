use super::*;
use sha2::{Digest, Sha256};
use std::io::Cursor;
use wenlan_doc::{
    display::{place_items, rect_path},
    output::{self, Bookmark, ExportOptions, Link, Page},
};
use wenlan_model::{
    drawing::{DisplayList, DrawCommand, DrawItem},
    id::{BlockId, DocumentId},
};

impl Writing {
    /// Both display and PDF paths receive the same verified local resource. The file's
    /// signature and pixel dimensions are checked before allocating raster memory.
    pub fn bind_resources(&mut self, path: &Path, roots: &[PathBuf]) -> io::Result<()> {
        self.resource_location = Some((path.to_path_buf(), roots.to_vec()));
        self.last_images = None;
        self.images_dirty = true;
        self.sync_images()
    }
    pub(super) fn sync_images(&mut self) -> io::Result<()> {
        if !self.images_dirty {
            return Ok(());
        }
        self.images_dirty = false;
        let Some((path, roots)) = &self.resource_location else {
            return Ok(());
        };
        let Body::Markdown { doc, .. } = &mut self.body else {
            return Ok(());
        };
        let requested = doc.image_references();
        if self.last_images.as_ref() == Some(&requested) {
            return Ok(());
        }
        doc.clear_image_bindings();
        self.last_images = Some(requested.clone());
        let mut total = 0u64;
        let mut skipped = 0;
        let mut assets = Assets::default();
        let mut bytes_out = BTreeMap::new();
        let mut refs = BTreeMap::new();
        for reference in requested {
            let result = (|| -> io::Result<()> {
                let file = markdown::resolve_resource(path, Path::new(&reference), roots)?;
                let source = std::fs::File::open(file)?;
                let mut bytes = Vec::new();
                source.take((16 << 20) + 1).read_to_end(&mut bytes)?;
                if bytes.len() > 16 << 20 {
                    return Err(invalid("图片压缩数据超过 16 MiB"));
                }
                let reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
                if !matches!(
                    reader.format(),
                    Some(
                        image::ImageFormat::Png
                            | image::ImageFormat::Jpeg
                            | image::ImageFormat::Gif
                            | image::ImageFormat::WebP
                    )
                ) {
                    return Err(invalid("不支持的图片类型"));
                }
                let (w, h) = reader.into_dimensions().map_err(invalid)?;
                let allocation = u64::from(w) * u64::from(h) * 4;
                if w == 0
                    || h == 0
                    || w > 8192
                    || h > 8192
                    || allocation > 32 << 20
                    || total + allocation > 64 << 20
                {
                    return Err(invalid("图片解码超出预算"));
                }
                let mut digest = [0; 16];
                digest.copy_from_slice(&Sha256::digest(&bytes)[..16]);
                let asset =
                    AssetId::from_u128(u128::from_be_bytes(digest).max(1)).map_err(invalid)?;
                if let std::collections::btree_map::Entry::Vacant(entry) = bytes_out.entry(asset) {
                    let rgba = image::load_from_memory(&bytes).map_err(invalid)?.to_rgba8();
                    assets
                        .insert_image(asset, w as u16, h as u16, &rgba)
                        .map_err(invalid)?;
                    // Krilla accepts PNG or JPEG. Other decoded formats use a bounded PNG copy.
                    let pdf = if bytes.starts_with(b"\x89PNG") || bytes.starts_with(&[0xff, 0xd8]) {
                        bytes
                    } else {
                        let mut png = Cursor::new(vec![]);
                        image::DynamicImage::ImageRgba8(rgba)
                            .write_to(&mut png, image::ImageFormat::Png)
                            .map_err(invalid)?;
                        png.into_inner()
                    };
                    entry.insert(Arc::new(pdf));
                    total += allocation;
                }
                let size = (asset, f64::from(w) * 0.75, f64::from(h) * 0.75);
                doc.bind_image(&reference, size.0, size.1, size.2)?;
                refs.insert(reference.clone(), size);
                Ok(())
            })();
            if result.is_err() {
                skipped += 1;
            }
        }
        self.assets = assets;
        self.image_bytes = bytes_out;
        self.image_refs = refs;
        if skipped > 0 {
            self.message = format!("{skipped} 项图片未授权、缺失或超出尺寸预算")
        }
        Ok(())
    }
    pub(super) fn cancel_job(&mut self) {
        if let Some(c) = self.job.take() {
            c.store(true, Ordering::Release);
        }
        self.generation = self.generation.wrapping_add(1);
    }
    fn worker(
        &mut self,
        label: &str,
        run: impl FnOnce(&AtomicBool) -> io::Result<Outcome> + Send + 'static,
    ) -> Effect {
        self.cancel_job();
        let c = Arc::new(AtomicBool::new(false));
        self.job = Some(c.clone());
        let generation = self.generation;
        let rev = self.version.clone();
        let pinned = self.revision();
        self.message = label.into();
        let (tx, rx) = iced::futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let mut value = run(&c).unwrap_or_else(|e| Outcome::Failed(e.to_string()));
            if c.load(Ordering::Acquire) || rev.load(Ordering::Acquire) != pinned {
                value = Outcome::Failed("任务已取消或文稿已修改".into());
            }
            let _ = tx.send(value);
        });
        Effect::Task(Task::perform(
            async move {
                rx.await
                    .unwrap_or_else(|_| Outcome::Failed("后台任务已结束".into()))
            },
            move |value| {
                WritingMsg::Job(JobResult {
                    generation,
                    value: Arc::new(Mutex::new(Some(value))),
                })
            },
        ))
    }
    fn find(&mut self, replace: bool) -> io::Result<Effect> {
        let q = self.panel.query.clone();
        if q.is_empty() {
            return Err(invalid("请输入查找文本"));
        }
        let value = self.panel.replacement.clone();
        match &mut self.body {
            Body::Text { doc, .. } => {
                let mut copy = doc.snapshot();
                Ok(self.worker(
                    if replace {
                        "正在替换…"
                    } else {
                        "正在查找…"
                    },
                    move |cancel| {
                        if replace {
                            let n = copy.replace_all(&q, &value, cancel).map_err(invalid)?;
                            Ok(Outcome::Replaced(copy, n))
                        } else {
                            let mut hits = vec![];
                            let mut limited = false;
                            copy.search(&q, cancel, |r| {
                                if hits.len() == 1000 {
                                    limited = true;
                                    return Ok(false);
                                }
                                hits.push(r);
                                Ok(true)
                            })
                            .map_err(invalid)?;
                            Ok(Outcome::Found(hits, limited))
                        }
                    },
                ))
            }
            Body::Markdown { doc, .. } => {
                let hits = doc.search(&q, true);
                if replace {
                    let count = hits.len();
                    let first = hits.first().map(|r| r.start).unwrap_or(doc.view.head);
                    let patches = hits
                        .into_iter()
                        .map(|range| markdown::Patch {
                            range,
                            text: value.clone(),
                        })
                        .collect::<Vec<_>>();
                    if !patches.is_empty() {
                        doc.transaction(patches, first, first)?;
                        self.changed();
                    }
                    self.message = format!("已替换 {count} 处");
                } else {
                    self.apply_hits(hits, false)?;
                }
                Ok(Effect::None)
            }
        }
    }
    fn apply_hits(&mut self, hits: Vec<Range<usize>>, limit: bool) -> io::Result<()> {
        self.panel.hits = hits;
        self.panel.limit = limit;
        self.message = format!(
            "找到 {}{} 处",
            self.panel.hits.len(),
            if limit { "+" } else { "" }
        );
        if let Some(r) = self.panel.hits.first().cloned() {
            self.select(r.start, r.end)?;
            self.reveal();
        }
        Ok(())
    }
    fn history(&mut self, redo: bool) -> io::Result<()> {
        let selection = self.selection();
        let ok = match &mut self.body {
            Body::Markdown { doc, .. } => {
                if redo {
                    doc.redo()?
                } else {
                    doc.undo()?
                }
            }
            Body::Text { doc, anchor, head } => {
                let (ok, h, f) = if redo {
                    (doc.redo(), &mut self.txt_redo, &mut self.txt_undo)
                } else {
                    (doc.undo(), &mut self.txt_undo, &mut self.txt_redo)
                };
                if ok {
                    let (a, b) = h.pop().unwrap_or((0, 0));
                    f.push(selection);
                    *anchor = a.min(doc.len_utf16());
                    *head = b.min(doc.len_utf16());
                }
                ok
            }
        };
        if ok {
            self.changed()
        }
        Ok(())
    }
    pub(super) fn fence(&self) -> Option<usize> {
        let Body::Markdown { doc, .. } = &self.body else {
            return None;
        };
        [Some(doc.block_at(doc.view.head)), self.active_fence]
            .into_iter()
            .flatten()
            .find(|&i| {
                matches!(
                    doc.blocks().get(i).map(|b| &b.kind),
                    Some(BlockKind::Fence { .. })
                )
            })
            .or_else(|| {
                doc.blocks()
                    .iter()
                    .position(|b| matches!(b.kind, BlockKind::Fence { .. }))
            })
    }
    pub fn update(&mut self, msg: WritingMsg) -> io::Result<Effect> {
        let oldsel = self.selection();
        let fence = self.fence();
        match msg {
            WritingMsg::Undo | WritingMsg::Redo => self.history(matches!(msg, WritingMsg::Redo))?,
            WritingMsg::ToggleMode => self.toggle_mode(),
            WritingMsg::JumpHeading(i) => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.jump_heading(i)?;
                    self.top = doc.line_at(doc.view.head);
                }
            }
            WritingMsg::JumpRef(l, r) => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.jump_reference(&l, r)?;
                    self.top = doc.line_at(doc.view.head);
                }
            }
            WritingMsg::Copy => return Ok(Effect::Copy(self.slice(self.selected())?)),
            WritingMsg::Paste(t) => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.paste(&t)?;
                    self.changed()
                } else {
                    self.insert(&t)?
                }
            }
            WritingMsg::CopyCode => {
                if let (Body::Markdown { doc, .. }, Some(i)) = (&self.body, fence) {
                    return Ok(Effect::Copy(doc.extract_code(i)?.into()));
                }
            }
            WritingMsg::ToggleFold => {
                if let (Body::Markdown { doc, .. }, Some(i)) = (&mut self.body, fence) {
                    doc.toggle_fold(i)?
                }
            }
            WritingMsg::ToggleWrap => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.view.soft_wrap = !doc.view.soft_wrap;
                    self.left = 0
                }
            }
            WritingMsg::Focus => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.view.focus = !doc.view.focus
                }
            }
            WritingMsg::Typewriter => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.view.typewriter = !doc.view.typewriter;
                    self.reveal();
                }
            }
            WritingMsg::LanguagePicker => {
                self.panel.languages = !self.panel.languages;
                self.panel.language.clear();
            }
            WritingMsg::LanguageQuery(t) => self.panel.language = t,
            WritingMsg::Language(t) => {
                if let (Body::Markdown { doc, .. }, Some(i)) = (&mut self.body, fence) {
                    doc.set_language(i, &t)?;
                    self.panel.languages = false;
                    self.changed()
                }
            }
            WritingMsg::Align(a) => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    let row = doc
                        .line_range(doc.line_at(doc.view.head))
                        .ok_or_else(|| invalid("未找到表格行"))?;
                    let col = doc.source()[row.start..doc.view.head.min(row.end)]
                        .chars()
                        .filter(|c| *c == '|')
                        .count()
                        .saturating_sub(1);
                    doc.set_alignment(col, a)?;
                    self.changed();
                }
            }
            WritingMsg::InsertRow => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.table_insert_below()?;
                    self.changed()
                }
            }
            WritingMsg::InsertBlock(kind) => {
                let r = self.selected();
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.insert_block(r, kind)?;
                    self.changed();
                }
            }
            WritingMsg::Mark(mark) => {
                let r = self.selected();
                let chosen = self.slice(r.clone())?;
                if let Body::Markdown { doc, .. } = &mut self.body {
                    let a = r.start + mark.len();
                    let b = a + chosen.len();
                    doc.transaction(
                        vec![markdown::Patch {
                            range: r,
                            text: format!("{mark}{chosen}{mark}"),
                        }],
                        a,
                        b,
                    )?;
                    self.changed();
                }
            }
            WritingMsg::ToggleTask(l) => {
                if let Body::Markdown { doc, .. } = &mut self.body {
                    doc.toggle_task(l)?;
                    self.changed()
                }
            }
            WritingMsg::Encoding(_)
            | WritingMsg::FormatEncoding(..)
            | WritingMsg::Ending(_)
            | WritingMsg::Bom => {
                if let Body::Text { doc, .. } = &mut self.body {
                    let f = doc.format();
                    let enc =
                        if let WritingMsg::Encoding(e) | WritingMsg::FormatEncoding(e, _) = msg {
                            e
                        } else {
                            f.encoding
                        };
                    let bom = if let WritingMsg::FormatEncoding(_, bom) = msg {
                        bom
                    } else if matches!(msg, WritingMsg::Bom) {
                        !f.bom
                    } else {
                        f.bom && !matches!(enc, TextEncoding::Gbk | TextEncoding::Gb18030)
                    };
                    let end = if let WritingMsg::Ending(e) = msg {
                        Some(e)
                    } else {
                        None
                    };
                    doc.convert(enc, bom, end).map_err(invalid)?;
                    self.edited(oldsel);
                }
            }
            WritingMsg::Line(c) => {
                if let Body::Text { doc, anchor, head } = &mut self.body {
                    let selected = (*anchor).min(*head)..(*anchor).max(*head);
                    doc.edit_lines(Some(selected), c).map_err(invalid)?;
                    *anchor = (*anchor).min(doc.len_utf16());
                    *head = (*head).min(doc.len_utf16());
                    self.edited(oldsel);
                }
            }
            WritingMsg::Bookmark => {
                if let Body::Text { doc, head, .. } = &mut self.body {
                    doc.toggle_bookmark(*head).map_err(invalid)?
                }
            }
            WritingMsg::NextBookmark(next) => {
                if let Body::Text { doc, head, .. } = &self.body
                    && let Some(at) = doc.jump_bookmark(*head, next)
                {
                    self.select(at, at)?;
                    self.reveal();
                }
            }
            WritingMsg::BookmarkLine(one) => {
                let at = self.line(one.saturating_sub(1))?.start;
                self.select(at, at)?;
                self.reveal();
            }
            WritingMsg::OpenFind => {
                self.panel.find = !self.panel.find;
                self.panel.goto = false;
            }
            WritingMsg::OpenGoto => {
                self.panel.goto = !self.panel.goto;
                self.panel.find = false;
            }
            WritingMsg::ClosePanel => {
                self.panel.find = false;
                self.panel.goto = false;
                self.panel.languages = false;
            }
            WritingMsg::Query(q) => {
                self.panel.query = q;
                self.panel.hits.clear();
                self.cancel_job();
            }
            WritingMsg::Replacement(t) => self.panel.replacement = t,
            WritingMsg::Goto(t) => self.panel.number = t,
            WritingMsg::Go => {
                let line = self
                    .panel
                    .number
                    .trim()
                    .parse::<usize>()
                    .map_err(invalid)?
                    .checked_sub(1)
                    .ok_or_else(|| invalid("行号从 1 开始"))?;
                let at = self.line(line)?.start;
                self.select(at, at)?;
                self.top = line;
                self.sync_scroll();
                self.panel.goto = false;
            }
            WritingMsg::HitResult(i) => {
                if let Some(r) = self.panel.hits.get(i).cloned() {
                    self.select(r.start, r.end)?;
                    self.reveal();
                }
            }
            WritingMsg::Search => return self.find(false),
            WritingMsg::ReplaceAll => return self.find(true),
            WritingMsg::ReplaceOne => {
                let r = self.selected();
                if !self.panel.hits.contains(&r) {
                    return self.find(false);
                }
                let t = self.panel.replacement.clone();
                self.replace(r, &t)?;
            }
            WritingMsg::Export => return Ok(Effect::ExportPdf),
            WritingMsg::CancelJob => {
                self.cancel_job();
                self.message = "已取消".into();
            }
            WritingMsg::Job(result) => {
                if self.generation == result.generation {
                    self.job = None;
                    let d = result
                        .value
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .take();
                    match d {
                        Some(Outcome::Found(hits, limit)) => self.apply_hits(hits, limit)?,
                        Some(Outcome::Replaced(doc, n)) => {
                            if n != 0
                                && let Body::Text {
                                    doc: live,
                                    anchor,
                                    head,
                                } = &mut self.body
                            {
                                live.adopt_snapshot(doc);
                                *anchor = (*anchor).min(live.len_utf16());
                                *head = (*head).min(live.len_utf16());
                                self.edited(oldsel);
                            }
                            self.message = format!("已替换 {n} 处");
                        }
                        Some(Outcome::Printed) => self.message = "已交给系统打印程序".into(),
                        Some(Outcome::Exported(path)) => {
                            self.message = format!("PDF 已导出 · {}", path.display())
                        }
                        Some(Outcome::Failed(e)) => self.message = e,
                        None => {}
                    }
                }
            }
        }
        Ok(Effect::None)
    }
    pub fn start_export(&mut self, destination: PathBuf, theme: Theme) -> io::Result<Effect> {
        self.output_pdf(destination, theme, false)
    }
    pub fn start_print(&mut self, destination: PathBuf, theme: Theme) -> io::Result<Effect> {
        self.output_pdf(destination, theme, true)
    }
    fn output_pdf(
        &mut self,
        destination: PathBuf,
        theme: Theme,
        print: bool,
    ) -> io::Result<Effect> {
        self.sync_images()?;
        let Body::Markdown { doc, .. } = &self.body else {
            return Err(invalid("此处导出 Markdown 文稿"));
        };
        let source = doc.source().to_owned();
        let revision = self.version.clone();
        let pinned = self.revision();
        let images = self.image_bytes.clone();
        let refs = self.image_refs.clone();
        Ok(self.worker("正在排版并导出 PDF…", move |cancel| {
            let alive = || {
                if cancel.load(Ordering::Acquire) || revision.load(Ordering::Acquire) != pinned {
                    Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "导出已取消或源稿已改变",
                    ))
                } else {
                    Ok(())
                }
            };
            let mut doc = markdown::Document::open_with_disk(source, false)?;
            for (name, (id, w, h)) in refs {
                doc.bind_image(&name, id, w, h)?;
            }
            let paper = Rect {
                x: 0.,
                y: 0.,
                width: 595.28,
                height: 841.89,
            };
            let margin = 48.;
            let width = paper.width - 2. * margin;
            let bottom = paper.height - margin;
            let new_page = || Page {
                display: DisplayList {
                    page: paper,
                    items: vec![],
                },
                links: vec![],
            };
            let mut pages = vec![new_page()];
            let mut bookmarks = vec![];
            let mut sh = Shaper::new();
            let mut y = margin;
            let id = DocumentId::from_u128(1).map_err(invalid)?;
            let headings = doc
                .outline()
                .into_iter()
                .map(|h| (h.block, h.title))
                .collect::<BTreeMap<_, _>>();
            for i in 0..doc.blocks().len() {
                alive()?;
                let b = doc.layout_block(
                    i,
                    id,
                    BlockId::from_u128(i as u128 + 1).map_err(invalid)?,
                    &mut sh,
                    width,
                    true,
                )?;
                let height = b.list.page.height;
                if y > margin && (y + height > bottom || y >= bottom - 1.) {
                    pages.push(new_page());
                    y = margin;
                }
                if let Some(title) = headings.get(&i) {
                    bookmarks.push(Bookmark {
                        title: title.clone(),
                        page: pages.len() - 1,
                        x: margin,
                        y,
                    });
                }
                // Long prose and code fences emit monotonic runs. Partition their
                // glyphs as well as their paint, preserving a searchable text layer
                // without repeating an entire fence on every printed page.
                let glyph_tops: Option<Vec<f64>> = b
                    .list
                    .items
                    .iter()
                    .map(|item| {
                        let DrawCommand::Glyphs(run) = &item.command else {
                            return None;
                        };
                        run.glyphs
                            .first()
                            .map(|g| (g.position.y - run.size_pt * 0.85).max(0.))
                    })
                    .collect();
                let glyph_tops = glyph_tops.filter(|v| v.windows(2).all(|p| p[0] <= p[1]));
                let mut first_item = 0;
                let mut offset = 0.;
                while offset < height {
                    alive()?;
                    let remaining = (bottom - y).max(0.);
                    if remaining < 0.01 {
                        pages.push(new_page());
                        y = margin;
                        continue;
                    }
                    let mut span = (height - offset).min(remaining);
                    let mut end_item = b.list.items.len();
                    if let Some(tops) = &glyph_tops
                        && offset + span < height
                    {
                        // Leave the last row on the next page if its descent would be clipped.
                        end_item = tops.partition_point(|top| *top + 18. <= offset + span);
                        if end_item > first_item && end_item < tops.len() && tops[end_item] > offset
                        {
                            span = span.min(tops[end_item] - offset);
                        } else {
                            end_item = tops.partition_point(|top| *top < offset + span);
                        }
                    }
                    let page = pages.last_mut().expect("initial page");
                    let bounds = Rect {
                        x: margin,
                        y,
                        width,
                        height: span,
                    };
                    page.display.items.push(DrawItem {
                        anchor: None,
                        command: DrawCommand::Save,
                    });
                    page.display.items.push(DrawItem {
                        anchor: None,
                        command: DrawCommand::Clip(rect_path(bounds)),
                    });
                    place_items(
                        &mut page.display.items,
                        &b.list.items[first_item..end_item],
                        margin,
                        y - offset,
                        1.,
                    );
                    page.display.items.push(DrawItem {
                        anchor: None,
                        command: DrawCommand::Restore,
                    });
                    for link in &b.links {
                        let top = link.bounds.y.max(offset);
                        let end = (link.bounds.y + link.bounds.height).min(offset + span);
                        if top < end {
                            page.links.push(Link {
                                uri: link.uri.clone(),
                                bounds: Rect {
                                    x: margin + link.bounds.x,
                                    y: y + top - offset,
                                    width: link.bounds.width,
                                    height: end - top,
                                },
                            });
                        }
                    }
                    offset += span;
                    y += span;
                    if glyph_tops.is_some() {
                        first_item = end_item;
                    }
                    if offset < height {
                        pages.push(new_page());
                        y = margin;
                    }
                }
                y += 4.;
            }
            let mut options = ExportOptions::new(pinned);
            options.images = images;
            options.theme = theme;
            output::export(
                &pages,
                sh.fonts(),
                &bookmarks,
                &options,
                &revision,
                cancel,
                &destination,
            )?;
            if print {
                alive()?;
                crate::platform::print_file(&destination)?;
                Ok(Outcome::Printed)
            } else {
                Ok(Outcome::Exported(destination))
            }
        }))
    }
}
