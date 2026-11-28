//! Read-only Office pages. The screen and searchable PDF share a native display list.
mod sheets;
mod slides;
#[cfg(test)]
mod tests;
mod word;

use crate::{
    render::{Assets, Frame},
    ui::{Button, UiTheme},
};
use iced::{
    Alignment, Element, Fill,
    widget::{column, container, image, pick_list, row, scrollable},
};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read, Seek},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64},
    },
};
use wenlan_doc::{
    output::{self, Bookmark, ExportOptions, Page},
    shaping::FontBook,
};
use wenlan_model::{
    drawing::{ColorToken as T, DisplayList, DrawCommand, Paint, Rgba},
    files::FileFormat,
    id::{AssetId, DocumentId},
};

#[derive(Debug, Clone)]
pub enum Message {
    Page(usize),
    Wheel(iced::mouse::ScrollDelta),
    Rendered {
        request: Arc<AtomicBool>,
        page: usize,
        result: Result<image::Handle, String>,
    },
    Zoom(bool),
    SaveAs,
    ExportPdf,
}

#[derive(Default)]
struct Document {
    pages: Vec<Page>,
    labels: Vec<String>,
    fonts: FontBook,
    assets: Assets,
    images: BTreeMap<AssetId, Arc<Vec<u8>>>,
    decoded_bytes: u64,
    warnings: Vec<&'static str>,
    initial_page: usize,
}
impl Document {
    fn push(&mut self, label: String, display: DisplayList) {
        self.labels.push(label);
        self.pages.push(Page {
            display,
            links: vec![],
        });
    }
    fn warn(&mut self, warning: &'static str) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }
    fn add_image(&mut self, bytes: Vec<u8>) -> io::Result<AssetId> {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(&bytes);
        let mut prefix = [0; 16];
        prefix.copy_from_slice(&hash[..16]);
        let id = AssetId::from_u128(u128::from_be_bytes(prefix).max(1)).map_err(invalid)?;
        if self.images.contains_key(&id) {
            return Ok(id);
        }
        let reader = image_reader(&bytes)?;
        let (w, h) = reader.into_dimensions().map_err(invalid)?;
        let budget = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
        if w == 0
            || h == 0
            || w > 8192
            || h > 8192
            || budget > 32 << 20
            || self.decoded_bytes + budget > 96 << 20
        {
            return Err(invalid("图片超过预览解码上限"));
        }
        let decoded = image_reader(&bytes)?.decode().map_err(invalid)?.to_rgba8();
        self.assets
            .insert_image(id, w as u16, h as u16, &decoded)
            .map_err(invalid)?;
        let encoded = if matches!(
            ::image::guess_format(&bytes),
            Ok(::image::ImageFormat::Png | ::image::ImageFormat::Jpeg)
        ) {
            bytes
        } else {
            let mut out = Cursor::new(Vec::new());
            decoded
                .write_to(&mut out, ::image::ImageFormat::Png)
                .map_err(invalid)?;
            out.into_inner()
        };
        self.decoded_bytes += budget;
        self.images.insert(id, Arc::new(encoded));
        Ok(id)
    }
    fn bind_fonts(&mut self) -> io::Result<()> {
        for item in self.pages.iter().flat_map(|p| &p.display.items) {
            if let DrawCommand::Glyphs(run) = &item.command {
                let face = self
                    .fonts
                    .get(run.font, run.face_index)
                    .ok_or_else(|| invalid("找不到页面字形"))?;
                self.assets.insert_font(run.font, face.data.clone());
            }
        }
        Ok(())
    }
}
fn image_reader(bytes: &[u8]) -> io::Result<::image::ImageReader<Cursor<&[u8]>>> {
    ::image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()
}
fn invalid(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}
fn document_id() -> DocumentId {
    DocumentId::from_u128(1).expect("nonzero document identity")
}
fn paint([r, g, b]: [u8; 3]) -> Paint {
    Paint::Authored(Rgba::rgb(r, g, b))
}
fn rgb(value: &str) -> Option<Paint> {
    let rgb = u32::from_str_radix(value.strip_prefix('#').unwrap_or(value), 16).ok()?;
    let [_, r, g, b] = rgb.to_be_bytes();
    Some(paint([r, g, b]))
}
#[derive(Clone)]
pub struct Preview {
    format: FileFormat,
    doc: Arc<Document>,
    current: usize,
    pending: Option<(usize, Arc<AtomicBool>)>,
    wheel_pixels: f32,
    zoomed: bool,
    handle: image::Handle,
}
impl Preview {
    pub fn open(format: FileFormat, reader: impl Read + Seek) -> io::Result<Self> {
        let mut doc = match format {
            FileFormat::Docx => word::read(reader)?,
            FileFormat::Xlsx | FileFormat::Xlsm => sheets::read(reader)?,
            FileFormat::Pptx => slides::read(reader)?,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("{} 格式需要本地转换后预览", format.extension()),
                ));
            }
        };
        doc.bind_fonts()?;
        if doc.pages.is_empty() {
            return Err(invalid("文稿中没有可显示的页面或工作表"));
        }
        let handle = Self::render_page(&doc, doc.initial_page)?;
        Ok(Self {
            format,
            current: doc.initial_page,
            pending: None,
            wheel_pixels: 0.,
            doc: Arc::new(doc),
            zoomed: false,
            handle,
        })
    }
    pub fn can_export(&self) -> bool {
        !self.doc.pages.is_empty()
    }
    pub fn page_count(&self) -> usize {
        self.doc.pages.len()
    }
    pub fn current_page(&self) -> usize {
        self.current
    }
    fn render_page(doc: &Document, i: usize) -> io::Result<image::Handle> {
        let page = &doc
            .pages
            .get(i)
            .ok_or_else(|| invalid("页码超出范围"))?
            .display;
        let rect = page.page;
        let scale = (1650. / rect.height.max(rect.width))
            .min(2.)
            .max(f64::MIN_POSITIVE);
        let w = (rect.width * scale).ceil().max(1.) as u16;
        let h = (rect.height * scale).ceil().max(1.) as u16;
        let frame = Frame::new(
            Arc::new(page.clone()),
            Arc::new(doc.assets.clone()),
            crate::theme(),
        )
        .map_err(invalid)?;
        let rgba = frame.cpu(w, h, scale).map_err(invalid)?;
        Ok(image::Handle::from_rgba(w.into(), h.into(), rgba))
    }
    fn requested(&self) -> usize {
        self.pending.as_ref().map_or(self.current, |p| p.0)
    }
    pub fn status(&self) -> String {
        let page = self.current + 1;
        let total = self.page_count();
        let label = match self.format {
            FileFormat::Xlsx | FileFormat::Xlsm => format!(
                "{}   ·   第 {page} / {total} 页",
                self.doc.labels[self.current]
            ),
            FileFormat::Pptx => format!("幻灯片 {page} / {total}"),
            _ => format!("第 {page} / {total} 页"),
        };
        if let Some((next, _)) = &self.pending {
            format!("{label}   ·   正在载入第 {} 页", next + 1)
        } else {
            label
        }
    }
    fn request(&mut self, i: usize) -> io::Result<Option<PageRender>> {
        if i >= self.page_count() {
            return Err(invalid("页码超出范围"));
        }
        if i == self.requested() {
            return Ok(None);
        }
        if let Some((_, old)) = self.pending.take() {
            old.store(true, std::sync::atomic::Ordering::Release);
        }
        if i == self.current {
            return Ok(None);
        }
        let request = Arc::new(AtomicBool::new(false));
        self.pending = Some((i, request.clone()));
        Ok(Some(PageRender {
            doc: self.doc.clone(),
            page: i,
            request,
        }))
    }
    pub fn update(&mut self, message: Message) -> io::Result<Option<PageRender>> {
        match message {
            Message::Page(i) => return self.request(i),
            Message::Wheel(delta) => {
                let delta = match delta {
                    iced::mouse::ScrollDelta::Lines { y, .. } => y,
                    iced::mouse::ScrollDelta::Pixels { y, .. } => {
                        if self.wheel_pixels.signum() != y.signum() {
                            self.wheel_pixels = 0.;
                        }
                        self.wheel_pixels += y;
                        if self.wheel_pixels.abs() < 64. {
                            return Ok(None);
                        }
                        let movement = self.wheel_pixels.signum();
                        self.wheel_pixels = 0.;
                        movement
                    }
                };
                let next = if delta < 0. {
                    self.requested()
                        .saturating_add(1)
                        .min(self.page_count() - 1)
                } else if delta > 0. {
                    self.requested().saturating_sub(1)
                } else {
                    return Ok(None);
                };
                return self.request(next);
            }
            Message::Rendered {
                request,
                page,
                result,
            } if self
                .pending
                .as_ref()
                .is_some_and(|(i, active)| *i == page && Arc::ptr_eq(active, &request)) =>
            {
                self.pending = None;
                self.handle = result.map_err(invalid)?;
                self.current = page;
            }
            Message::Zoom(v) => self.zoomed = v,
            _ => {}
        }
        Ok(None)
    }
    /// Render to a caller-owned staging path. The shell publishes the confirmed destination.
    pub fn export_pdf(&self, path: &Path, cancel: &AtomicBool) -> io::Result<()> {
        let mut options = ExportOptions::new(0);
        options.images = self.doc.images.clone();
        let marks = self
            .doc
            .labels
            .iter()
            .enumerate()
            .map(|(page, title)| Bookmark {
                title: title.clone(),
                page,
                x: 0.,
                y: 0.,
            })
            .collect::<Vec<_>>();
        output::export(
            &self.doc.pages,
            &self.doc.fonts,
            &marks,
            &options,
            &AtomicU64::new(0),
            cancel,
            path,
        )
        .map(|_| ())
    }
    pub fn view<'a>(&'a self, ui: &'a UiTheme) -> Element<'a, Message> {
        let handle = &self.handle;
        let selector = pick_list(
            self.doc.labels.as_slice(),
            self.doc.labels.get(self.requested()).cloned(),
            |label| {
                Message::Page(
                    self.doc
                        .labels
                        .iter()
                        .position(|s| *s == label)
                        .unwrap_or(self.current),
                )
            },
        )
        .text_size(13);
        let mut nav = row![ui.label("只读预览", 13., T::SecondaryText)]
            .align_y(Alignment::Center)
            .spacing(8);
        if self.requested() > 0 {
            nav = nav.push(ui.action("上一页", Message::Page(self.requested() - 1), Button::Plain));
        }
        nav = nav.push(selector);
        if self.requested() + 1 < self.page_count() {
            nav = nav.push(ui.action("下一页", Message::Page(self.requested() + 1), Button::Plain));
        }
        nav = nav.push(ui.action(
            if self.zoomed {
                "适合窗口"
            } else {
                "实际大小"
            },
            Message::Zoom(!self.zoomed),
            Button::Plain,
        ));
        let dims = self.doc.pages[self.current].display.page;
        let sheet: Element<_> = if self.zoomed {
            let page = image(handle.clone())
                .width((dims.width * 96. / 72.).min(10000.) as f32)
                .height((dims.height * 96. / 72.).min(10000.) as f32);
            scrollable(container(page).style(move |_| ui.panel(T::Paper, None, 0., false)))
                .direction(scrollable::Direction::Both {
                    vertical: Default::default(),
                    horizontal: Default::default(),
                })
                .into()
        } else {
            iced::widget::responsive(move |size| {
                let factor =
                    (f64::from(size.width) / dims.width).min(f64::from(size.height) / dims.height);
                let paper = container(
                    image(handle.clone())
                        .width((dims.width * factor) as f32)
                        .height((dims.height * factor) as f32),
                )
                .style(move |_| ui.panel(T::Paper, Some(T::Border), 0., false));
                container(paper).center(Fill).into()
            })
            .into()
        };
        let mut body = column![nav.padding([4, 10])];
        if !self.doc.warnings.is_empty() {
            body = body.push(
                container(ui.label(self.doc.warnings.join(" · "), 12., T::SecondaryText))
                    .padding([3, 10]),
            );
        }
        if self.format == FileFormat::Xlsm {
            body = body.push(
                container(ui.label("宏已禁用，另存原件保留宏。", 12., T::SecondaryText))
                    .padding([4, 10]),
            );
        }
        body.push(
            iced::widget::mouse_area(
                container(sheet)
                    .center(Fill)
                    .padding(10)
                    .style(move |_| ui.panel(T::AppShell, None, 0., false)),
            )
            .on_scroll(Message::Wheel),
        )
        .into()
    }
}

pub struct PageRender {
    doc: Arc<Document>,
    page: usize,
    request: Arc<AtomicBool>,
}
impl PageRender {
    pub fn run(self) -> Message {
        let result = if self.request.load(std::sync::atomic::Ordering::Acquire) {
            Err("翻页已取消".into())
        } else {
            Preview::render_page(&self.doc, self.page).map_err(|e| e.to_string())
        };
        Message::Rendered {
            request: self.request,
            page: self.page,
            result,
        }
    }
}
