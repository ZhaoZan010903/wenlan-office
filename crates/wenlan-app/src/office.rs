//! Editable Office documents and compatibility previews share the native print display lists.
mod entry;
mod find;
pub use find::FindEvent;
pub mod legacy;
pub mod workbook;
pub use workbook::{SheetCmd, SheetEvent};
mod sheets;
pub mod slide_edit;
mod slide_tables;
mod slides;
pub use slide_edit::{Animation, ShowEvent, SlideAlign, SlideCmd, SlideEvent};
#[cfg(test)]
mod tests;
mod word;
pub mod word_edit;
pub use word_edit::{WordCmd, WordEvent};

use crate::{
    render::{Assets, Frame},
    ui::UiTheme,
};
use iced::{
    Element, Fill,
    widget::{container, image, pick_list, scrollable},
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfficeColor {
    Automatic,
    Red,
    Blue,
    Green,
    Yellow,
    Purple,
}
impl OfficeColor {
    pub const ALL: [Self; 6] = [
        Self::Automatic,
        Self::Red,
        Self::Blue,
        Self::Green,
        Self::Yellow,
        Self::Purple,
    ];
    fn rgb(self) -> Option<[u8; 3]> {
        Some(match self {
            Self::Automatic => return None,
            Self::Red => [158, 42, 43],
            Self::Blue => [35, 75, 122],
            Self::Green => [30, 97, 70],
            Self::Yellow => [250, 232, 151],
            Self::Purple => [89, 62, 138],
        })
    }
    fn word_ink(self) -> String {
        self.rgb().map_or_else(
            || "auto".into(),
            |[r, g, b]| format!("{r:02X}{g:02X}{b:02X}"),
        )
    }
    fn word_highlight(self) -> &'static str {
        match self {
            Self::Automatic => "none",
            Self::Red => "red",
            Self::Blue => "cyan",
            Self::Green => "green",
            Self::Yellow => "yellow",
            Self::Purple => "magenta",
        }
    }
}
impl std::fmt::Display for OfficeColor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Automatic => "默认",
            Self::Red => "红色",
            Self::Blue => "蓝色",
            Self::Green => "绿色",
            Self::Yellow => "黄色",
            Self::Purple => "紫色",
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub enum ContextTarget {
    Word(word_edit::Target),
    Grid(workbook::Pos),
    SheetTab(usize),
    Shape(Option<wenlan_ooxml::pptx::ObjectId>),
    SlideThumb(usize),
}

pub use crate::ui::color_picker::{SwatchColor, ThemeColorPalette};
use wenlan_calc::style::StyleColor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RibbonMenu {
    Font,
    Fill,
    Borders,
    ReviewMore,
    Styles,
    Cells,
    Sheets,
    ExtraHome,
    Category(usize),
    ThemeScheme,
    Margins,
    Paper,
    Freeze,
    AlignObjects,
    Spacing,
    Columns,
    SlideShapes,
    SlideBackground,
}

#[derive(Debug, Clone)]
pub enum RibbonEvent {
    Open(RibbonMenu),
    Close,
    Move(i32, i32),
    Hex(String),
    ApplyHex,
    ApplyFocused,
    Pick(RibbonMenu, SwatchColor),
    Repeat(RibbonMenu),
}

#[derive(Clone)]
pub struct RibbonState {
    pub menu: Option<RibbonMenu>,
    pub focus: Option<usize>,
    pub hex: String,
    pub palette: ThemeColorPalette,
    last_font: SwatchColor,
    last_fill: SwatchColor,
}
impl Default for RibbonState {
    fn default() -> Self {
        Self {
            menu: None,
            focus: None,
            hex: String::new(),
            palette: ThemeColorPalette::default(),
            last_font: SwatchColor::Auto,
            last_fill: SwatchColor::None,
        }
    }
}
fn slide_paint(c: SwatchColor) -> wenlan_ooxml::pptx::SlidePaint {
    match c {
        SwatchColor::Auto | SwatchColor::None => wenlan_ooxml::pptx::SlidePaint::None,
        SwatchColor::Rgb(rgb) => wenlan_ooxml::pptx::SlidePaint::Rgb(rgb),
        SwatchColor::Theme {
            slot, tint_milli, ..
        } => wenlan_ooxml::pptx::SlidePaint::from_theme_slot(slot, tint_milli),
    }
}
fn document_color(c: SwatchColor) -> StyleColor {
    match c {
        SwatchColor::Auto => StyleColor::Auto,
        SwatchColor::None => StyleColor::None,
        SwatchColor::Rgb(v) => StyleColor::Rgb(v),
        SwatchColor::Theme {
            slot,
            tint_milli,
            rgb,
        } => StyleColor::Theme {
            slot,
            tint_milli,
            rgb,
        },
    }
}
#[derive(Debug, Clone)]
pub enum Message {
    Ribbon(RibbonEvent),
    Context(ContextTarget),
    Find(FindEvent),
    Sheet(SheetEvent),
    Word(WordEvent),
    Slide(SlideEvent),
    Layout(Arc<AtomicBool>, Result<LayoutReply, String>),
    EntryBounds(iced::Rectangle),
    EntryPoint(iced::Point, bool),
    EntryReleased,
    Key(iced::keyboard::Event),
    Clipboard(String),
    Cut,
    Undo(bool),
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
    PasteValues,
    ClipboardValues(String),
    ImportCsv,
    ExportCsv(bool),
}

#[derive(Default)]
struct Document {
    pages: Vec<Page>,
    word_hits: Vec<Vec<word_edit::Hit>>,
    thumbs: Vec<image::Handle>,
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
    source: Arc<[u8]>,
    book: Option<workbook::Book>,
    word: Option<word_edit::Word>,
    slides: Option<slide_edit::Slides>,
    layout_request: Option<(usize, Arc<AtomicBool>)>,
    word_reflow: Option<std::time::Instant>,
    entry: Option<entry::Entry>,
    revision: u64,
    find: find::Find,
    pub ribbon_tab: usize,
    pub ribbon: RibbonState,
    pub import_notice: Option<String>,
    doc: Arc<Document>,
    current: usize,
    pending: Option<(usize, Arc<AtomicBool>)>,
    wheel_pixels: f32,
    zoomed: bool,
    handle: image::Handle,
}
impl Preview {
    pub fn open(format: FileFormat, mut reader: impl Read + Seek) -> io::Result<Self> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        let source: Arc<[u8]> = bytes.into();
        let reader = Cursor::new(&*source);
        let mut doc = match format {
            FileFormat::Docx => word::read(reader)?,
            FileFormat::Xlsx | FileFormat::Xlsm => sheets::read(reader)?,
            FileFormat::Pptx => slides::read(&source)?,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("{} 格式需要本地转换后预览", format.extension()),
                ));
            }
        };
        doc.bind_fonts()?;
        if format == FileFormat::Pptx {
            doc.thumbs = (0..doc.pages.len())
                .map(|i| Self::render_limit(&doc, i, 160.))
                .collect::<io::Result<_>>()?;
        }
        if doc.pages.is_empty() {
            return Err(invalid("文稿中没有可显示的页面或工作表"));
        }
        let handle = Self::render_page(&doc, doc.initial_page)?;
        Ok(Self {
            format,
            source,
            book: None,
            word: None,
            slides: None,
            layout_request: None,
            word_reflow: None,
            entry: None,
            revision: 0,
            find: Default::default(),
            ribbon_tab: 0,
            ribbon: RibbonState::default(),
            import_notice: None,
            current: doc.initial_page,
            pending: None,
            wheel_pixels: 0.,
            doc: Arc::new(doc),
            zoomed: false,
            handle,
        })
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn format(&self) -> FileFormat {
        self.format
    }
    pub fn desktop(format: FileFormat, mut reader: impl Read + Seek) -> io::Result<Self> {
        if format == FileFormat::Pptx {
            let mut p = Self::open(format, reader)?;
            let slides = slide_edit::Slides::read(p.source.clone())?;
            p.ribbon.palette = slides.theme_palette();
            p.slides = Some(slides);
            return Ok(p);
        }
        if format == FileFormat::Docx {
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes)?;
            let source: Arc<[u8]> = bytes.into();
            let mut package =
                wenlan_ooxml::opc::Package::open(Cursor::new(source.as_ref()), Default::default())?;
            let palette = ThemeColorPalette::from_slots(
                wenlan_ooxml::xlsx::Spreadsheet::theme_slots(&mut package)?,
            );
            let word = match word_edit::Word::read(&source) {
                Ok(w) => w,
                Err(e) => {
                    let mut p = Self::open(format, Cursor::new(source))?;
                    p.import_notice = Some(format!("文稿受保护，已打开只读预览。{e}"));
                    return Ok(p);
                }
            };
            let mut doc = word.layout(source.clone())?;
            doc.bind_fonts()?;
            let handle = Self::render_page(&doc, 0)?;
            return Ok(Self {
                format,
                source,
                word: Some(word),
                book: None,
                slides: None,
                layout_request: None,
                word_reflow: None,
                entry: None,
                revision: 0,
                find: Default::default(),
                ribbon_tab: 0,
                ribbon: RibbonState {
                    palette,
                    ..Default::default()
                },
                import_notice: None,
                doc: Arc::new(doc),
                current: 0,
                pending: None,
                wheel_pixels: 0.,
                zoomed: false,
                handle,
            });
        }
        if !matches!(format, FileFormat::Xlsx | FileFormat::Xlsm) {
            return Self::open(format, reader);
        }
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        let book = workbook::Book::read(&bytes, format == FileFormat::Xlsm)?;
        let palette = ThemeColorPalette::from_slots(book.theme_slots());
        Ok(Self {
            format,
            source: bytes.into(),
            book: Some(book),
            word: None,
            slides: None,
            layout_request: None,
            word_reflow: None,
            entry: None,
            revision: 0,
            find: Default::default(),
            ribbon_tab: 0,
            ribbon: RibbonState {
                palette,
                ..Default::default()
            },
            import_notice: None,
            doc: Arc::new(Document::default()),
            current: 0,
            pending: None,
            wheel_pixels: 0.,
            zoomed: false,
            handle: image::Handle::from_rgba(1, 1, vec![0; 4]),
        })
    }
    /// A compatibility import becomes bound to its modern package on first save.
    pub fn finish_import(&mut self) -> io::Result<()> {
        if self.import_notice.is_some() && !self.editable() {
            match self.format {
                FileFormat::Docx => self.word = Some(word_edit::Word::read(&self.source)?),
                FileFormat::Xlsx | FileFormat::Xlsm => {
                    self.book = Some(workbook::Book::read(
                        &self.source,
                        self.format == FileFormat::Xlsm,
                    )?)
                }
                FileFormat::Pptx => {
                    let slides = slide_edit::Slides::read(self.source.clone())?;
                    self.ribbon.palette = slides.theme_palette();
                    self.slides = Some(slides);
                }
                _ => return Err(invalid("文稿没有对应的编辑器")),
            }
        }
        self.import_notice = None;
        Ok(())
    }
    pub(super) fn tool<'a>(
        ui: &'a UiTheme,
        icon: crate::ui::UiIcon,
        label: &'static str,
        event: Option<Message>,
    ) -> Element<'a, Message> {
        use iced::widget::{button, tooltip};
        let token = if event.is_some() {
            T::ImportantText
        } else {
            T::SecondaryText
        };
        tooltip(
            button(icon.view(14., ui.color(token)))
                .style(button::text)
                .padding(5)
                .on_press_maybe(event),
            ui.label(label, 12., T::ImportantText),
            tooltip::Position::Top,
        )
        .style(move |_| ui.panel(T::Paper, Some(T::Border), 6., false))
        .into()
    }
    pub fn import_csv(&mut self, input: impl Read) -> io::Result<()> {
        self.commit_entry()?;
        self.book
            .as_mut()
            .ok_or_else(|| invalid("请打开工作表"))?
            .import_csv(input)?;
        self.find.open = false;
        self.revision += 1;
        Ok(())
    }
    pub fn export_csv(&mut self, bom: bool, out: impl io::Write) -> io::Result<()> {
        self.commit_entry()?;
        self.book
            .as_ref()
            .ok_or_else(|| invalid("请打开工作表"))?
            .export_csv(bom, out)
    }
    pub fn editable(&self) -> bool {
        self.book.is_some() || self.word.is_some() || self.slides.is_some()
    }
    pub fn presenting(&self) -> bool {
        self.slides.as_ref().is_some_and(|s| s.show)
    }
    pub fn word_bands(&self) -> Option<(String, String)> {
        self.word.as_ref().map(word_edit::Word::bands)
    }
    pub fn word_comment(&self, id: i64) -> Option<String> {
        self.word.as_ref()?.comment_text(id)
    }
    pub fn has_entry(&self) -> bool {
        self.entry.is_some()
    }
    pub fn snapshot(&self, dpi: f32) -> Option<crate::platform::Snapshot> {
        self.entry.as_ref().map(|e| e.snapshot(dpi))
    }
    pub fn ime(&mut self, e: crate::platform::ImeEvent) {
        if let Some(entry) = &mut self.entry {
            if let crate::platform::ImeEvent::Commit { text, selection } = &e
                && let Some(w) = &mut self.word
                && w.flow.is_some()
            {
                let mut trial = entry.editor.clone();
                if trial.native_commit(text, selection.clone()) {
                    let bounds = entry.bounds;
                    match w
                        .replace_flow(text)
                        .and_then(|pos| w.entry_at(pos.unwrap_or(0)))
                    {
                        Ok(mut updated) => {
                            updated.bounds = bounds;
                            *entry = updated;
                            self.revision += 1;
                            self.schedule_word_reflow();
                        }
                        Err(e) => {
                            entry.editor.native_cancel();
                            self.import_notice = Some(e.to_string());
                        }
                    }
                }
                return;
            }
            let before = entry.editor.committed().to_owned();
            entry.ime(e);
            if before != entry.editor.committed() {
                self.revision += 1;
                self.schedule_word_reflow();
            }
        }
    }
    pub fn bytes(&self) -> io::Result<Arc<[u8]>> {
        if self.revision == 0 && self.entry.is_none() {
            return Ok(self.source.clone());
        }
        if let Some(s) = &self.slides {
            let mut slide = s.clone();
            if let Some(e) = &self.entry {
                slide.write(e.editor.committed())?;
            }
            return Ok(slide.bytes());
        }
        if let Some(w) = &self.word {
            let mut s = w.clone();
            if let Some(e) = &self.entry {
                s.write(e.editor.committed())?;
            }
            return s.bytes(&self.source);
        }
        if let Some(book) = &self.book {
            let mut snapshot = book.clone();
            if let Some(entry) = &self.entry {
                snapshot.write(entry.editor.committed())?;
            }
            return snapshot.bytes(&self.source);
        }
        Ok(self.source.clone())
    }
    pub fn has_word_selection(&self) -> bool {
        if self.word.as_ref().is_some_and(|w| w.flow.is_some()) {
            return true;
        }
        self.word.is_some()
            && !self.find.open
            && self
                .entry
                .as_ref()
                .is_some_and(|e| !e.editor.selection().is_empty())
    }
    pub fn workbook_theme(&self) -> [[u8; 3]; 10] {
        self.book
            .as_ref()
            .map(|b| b.theme_slots())
            .unwrap_or_default()
    }
    pub fn word_font(&self) -> Option<(String, u16)> {
        self.word.as_ref()?.font_at(
            self.entry
                .as_ref()
                .map_or(0, |e| e.editor.selection().start),
        )
    }
    pub fn word_style_id(&self) -> Option<&str> {
        self.word.as_ref().and_then(|w| w.style_id())
    }
    pub fn sheet_style(&self) -> Option<&wenlan_ooxml::xlsx::Xf> {
        self.book.as_ref().map(|b| b.focus_style())
    }
    pub fn current_swatch(&self, menu: RibbonMenu) -> SwatchColor {
        let fill = matches!(menu, RibbonMenu::Fill | RibbonMenu::SlideBackground);
        if let Some(x) = self.sheet_style() {
            return match x.swatch(fill) {
                StyleColor::Auto => SwatchColor::Auto,
                StyleColor::None => SwatchColor::None,
                StyleColor::Rgb(v) => SwatchColor::Rgb(v),
                StyleColor::Theme {
                    slot,
                    tint_milli,
                    rgb,
                } => SwatchColor::Theme {
                    slot,
                    tint_milli,
                    rgb,
                },
            };
        }
        if let Some(w) = &self.word {
            let pos = self
                .entry
                .as_ref()
                .map_or(0, |e| e.editor.selection().start);
            return w.selection_swatch(fill, pos);
        }
        if fill {
            SwatchColor::None
        } else {
            SwatchColor::Auto
        }
    }
    pub fn repeat_color(&self, menu: RibbonMenu) -> SwatchColor {
        if matches!(menu, RibbonMenu::Fill | RibbonMenu::SlideBackground) {
            self.ribbon.last_fill
        } else {
            self.ribbon.last_font
        }
    }
    fn ribbon_event(&mut self, event: RibbonEvent) -> io::Result<Option<PageRender>> {
        use crate::ui::color_picker::{TOTAL_SWATCHES, move_grid_focus, parse_hex_rgb};
        use RibbonEvent::*;
        let (menu, color) = match event {
            Open(m) => {
                if self.ribbon.menu == Some(m) {
                    self.ribbon.menu = None;
                    return Ok(None);
                }
                let color = self.current_swatch(m);
                self.ribbon.menu = Some(m);
                self.ribbon.focus = (0..TOTAL_SWATCHES)
                    .find(|&i| self.ribbon.palette.swatch_at_index(i) == Some(color));
                self.ribbon.hex.clear();
                return Ok(None);
            }
            Close => {
                self.ribbon.menu = None;
                return Ok(None);
            }
            Hex(s) => {
                self.ribbon.hex = s;
                return Ok(None);
            }
            Move(dx, dy) => {
                if self.ribbon.menu.is_some() {
                    self.ribbon.focus = Some(move_grid_focus(self.ribbon.focus, dx, dy));
                }
                return Ok(None);
            }
            ApplyFocused => {
                let Some(m) = self.ribbon.menu else {
                    return Ok(None);
                };
                let Some(c) = self
                    .ribbon
                    .palette
                    .swatch_at_index(self.ribbon.focus.unwrap_or(0))
                else {
                    return Ok(None);
                };
                (m, c)
            }
            ApplyHex => {
                let Some(m) = self.ribbon.menu else {
                    return Ok(None);
                };
                let hex = self.ribbon.hex.trim();
                let plain = hex.strip_prefix('#').unwrap_or(hex);
                let Some(rgb) = parse_hex_rgb(hex)
                    .filter(|_| plain.len() == 6 && plain.bytes().all(|b| b.is_ascii_hexdigit()))
                else {
                    return Err(invalid("请输入六位十六进制颜色，如 #1E40AF"));
                };
                (m, SwatchColor::Rgb(rgb))
            }
            Repeat(m) => (
                m,
                if matches!(m, RibbonMenu::Fill | RibbonMenu::SlideBackground) {
                    self.ribbon.last_fill
                } else {
                    self.ribbon.last_font
                },
            ),
            Pick(m, c) => (m, c),
        };
        let fill = matches!(menu, RibbonMenu::Fill | RibbonMenu::SlideBackground);
        if !fill && menu != RibbonMenu::Font {
            return Ok(None);
        }
        let action = if self.slides.is_some() {
            let paint = slide_paint(color);
            let cmd = match menu {
                RibbonMenu::SlideBackground => SlideCmd::SlideBackground(paint),
                RibbonMenu::Fill => SlideCmd::ShapeFill(paint),
                _ => SlideCmd::ShapeStroke(paint),
            };
            Message::Slide(SlideEvent::Cmd(cmd))
        } else if self.book.is_some() {
            Message::Sheet(SheetEvent::Cmd(SheetCmd::Swatch {
                fill,
                color: document_color(color),
            }))
        } else {
            Message::Word(WordEvent::Cmd(WordCmd::Swatch {
                highlight: fill,
                color,
            }))
        };
        let job = self.update(action)?;
        if fill {
            self.ribbon.last_fill = color;
        } else {
            self.ribbon.last_font = color;
        }
        self.ribbon.menu = None;
        Ok(job)
    }
    pub fn select_ribbon(&mut self, index: usize) {
        self.ribbon.menu = None;
        self.ribbon_tab = index;
        if index == 4
            && let Some(word) = &mut self.word
        {
            word.review = true;
        }
    }
    pub fn in_table(&self) -> bool {
        self.word.as_ref().is_some_and(|w| w.target.cell.is_some())
    }
    pub fn copy_text(&self) -> io::Result<String> {
        if let Some(value) = self.word.as_ref().and_then(|w| w.flow_text()) {
            return Ok(value);
        }
        if let Some(e) = &self.entry {
            return Ok(e.editor.selected_text().to_owned());
        }
        self.book.as_ref().map_or(Ok(String::new()), |b| b.tsv())
    }
    pub fn sheet_clipboard_values(&self) -> io::Result<Option<String>> {
        self.book
            .as_ref()
            .filter(|_| self.entry.is_none())
            .map(|book| book.selection_tsv(true))
            .transpose()
    }
    fn commit_entry(&mut self) -> io::Result<()> {
        if let (Some(b), Some(e)) = (&mut self.book, &self.entry) {
            if b.write(e.editor.committed())? {
                self.revision += 1;
            }
        }
        if let (Some(w), Some(e)) = (&mut self.word, &self.entry)
            && w.write(e.editor.committed())?
        {
            self.revision += 1;
        }
        if let (Some(s), Some(e)) = (&mut self.slides, &self.entry)
            && s.write(e.editor.committed())?
        {
            self.revision += 1;
        }
        self.entry = None;
        Ok(())
    }
    pub fn key_message(&self, k: &iced::keyboard::Event) -> Option<Message> {
        use iced::keyboard::{Event, Key, key::Named};
        let Event::KeyPressed {
            key,
            modifiers,
            text,
            ..
        } = k
        else {
            return None;
        };
        if self.book.as_ref().is_some_and(|b| b.tool_open()) {
            return (key == &Key::Named(Named::Escape))
                .then_some(Message::Sheet(SheetEvent::CloseTool));
        }
        if self.word.is_some() || self.book.is_some() {
            if modifiers.command() && !modifiers.shift() && !modifiers.alt() {
                match key.as_ref() {
                    Key::Character("f") => return Some(Message::Find(FindEvent::Open(false))),
                    Key::Character("h") => return Some(Message::Find(FindEvent::Open(true))),
                    _ => {}
                }
            }
            if self.find.open {
                return match key {
                    Key::Named(Named::Escape) => Some(Message::Find(FindEvent::Close)),
                    Key::Named(Named::F3) => {
                        Some(Message::Find(FindEvent::Step(!modifiers.shift())))
                    }
                    _ => None,
                };
            }
        }
        if let Some(slide) = &self.slides {
            let action = match key {
                Key::Named(Named::Home) if slide.show => SlideEvent::Page(0),
                Key::Named(Named::End) if slide.show => SlideEvent::Page(usize::MAX),
                Key::Character(s)
                    if slide.show && modifiers.is_empty() && s.eq_ignore_ascii_case("l") =>
                {
                    SlideEvent::Playback(ShowEvent::Laser)
                }
                Key::Character(s)
                    if slide.show && modifiers.is_empty() && s.eq_ignore_ascii_case("b") =>
                {
                    SlideEvent::Playback(ShowEvent::Blank(false))
                }
                Key::Character(s)
                    if slide.show && modifiers.is_empty() && s.eq_ignore_ascii_case("w") =>
                {
                    SlideEvent::Playback(ShowEvent::Blank(true))
                }
                Key::Named(Named::F5) => SlideEvent::Cmd(SlideCmd::Show(!modifiers.shift())),
                Key::Named(Named::Escape) if slide.show => SlideEvent::Cmd(SlideCmd::Stop),
                Key::Named(Named::ArrowRight | Named::Space | Named::PageDown) if slide.show => {
                    SlideEvent::Cmd(SlideCmd::Step(1))
                }
                Key::Named(Named::ArrowLeft | Named::PageUp) if slide.show => {
                    SlideEvent::Cmd(SlideCmd::Step(-1))
                }
                Key::Named(Named::F2) if !slide.show => SlideEvent::Edit(slide.edit_object()?),
                Key::Named(Named::Enter) if self.has_entry() => {
                    return Some(Message::Clipboard("\n".into()));
                }
                Key::Character(s) if s == "a" && modifiers.command() && self.has_entry() => {
                    return Some(Message::Key(k.clone()));
                }
                Key::Named(Named::Escape) if self.has_entry() => SlideEvent::Select(slide.selected),
                _ if self.has_entry() && !modifiers.command() => {
                    return Some(Message::Key(k.clone()));
                }
                _ => return None,
            };
            return Some(Message::Slide(action));
        }
        if let Some(w) = &self.word {
            if key == &Key::Named(Named::F2) {
                return Some(Message::Word(WordEvent::Choose(w.target)));
            }
            if !modifiers.command() {
                let page = match key {
                    Key::Named(Named::PageUp) => Some(self.requested().saturating_sub(1)),
                    Key::Named(Named::PageDown) => {
                        Some((self.requested() + 1).min(self.page_count().saturating_sub(1)))
                    }
                    _ => None,
                };
                if let Some(page) = page {
                    return Some(Message::Word(WordEvent::Page(page)));
                }
            }
            if modifiers.command() {
                if modifiers.shift() || modifiers.alt() {
                    return None;
                }
                match key.as_ref() {
                    Key::Character("b") => {
                        return Some(Message::Word(WordEvent::Cmd(WordCmd::Bold)));
                    }
                    Key::Character("i") => {
                        return Some(Message::Word(WordEvent::Cmd(WordCmd::Italic)));
                    }
                    Key::Character("u") => {
                        return Some(Message::Word(WordEvent::Cmd(WordCmd::Underline)));
                    }
                    Key::Character("a") if self.has_entry() => {
                        return Some(Message::Key(k.clone()));
                    }
                    _ => return None,
                }
            }
            if let Some(e) = &self.entry
                && w.target.cell.is_none()
                && !modifiers.command()
            {
                let r = e.editor.selection();
                let has_flow = w.flow.is_some();
                if matches!(key, Key::Named(Named::Backspace | Named::Delete)) && has_flow {
                    return Some(Message::Cut);
                }
                if r.is_empty() && r.start == 0 && key == &Key::Named(Named::Backspace) {
                    return Some(Message::Word(WordEvent::JoinPrevious));
                }
                if let Key::Named(Named::ArrowUp | Named::ArrowDown) = key {
                    let scene = e.scene();
                    let down = key == &Key::Named(Named::ArrowDown);
                    let next_y = scene.caret.y + scene.caret.height * if down { 1.5 } else { -0.5 };
                    let within = (next_y >= 0. && next_y < scene.height)
                        .then(|| scene.hit(scene.caret.x, next_y));
                    if within.is_none() || has_flow {
                        return Some(Message::Word(WordEvent::TravelLine {
                            down,
                            extend: modifiers.shift(),
                            x: scene.caret.x,
                            within,
                            bounds: e.bounds,
                        }));
                    }
                }
                if let Key::Named(Named::ArrowLeft | Named::ArrowRight) = key {
                    let right = key == &Key::Named(Named::ArrowRight);
                    if has_flow
                        || (if right {
                            r.end == e.editor.committed().len()
                        } else {
                            r.start == 0
                        })
                    {
                        return Some(Message::Word(WordEvent::Travel {
                            right,
                            extend: modifiers.shift(),
                        }));
                    }
                }
            }
            if key == &Key::Named(Named::Enter) {
                return Some(Message::Word(WordEvent::Cmd(WordCmd::Paragraph)));
            }
            if self.has_entry()
                || text
                    .as_ref()
                    .is_some_and(|s| !s.is_empty() && !s.chars().any(char::is_control))
            {
                return Some(Message::Key(k.clone()));
            }
        }
        if self.book.is_some() {
            if modifiers.command() && matches!(key.as_ref(), Key::Character("`")) {
                return Some(Message::Sheet(SheetEvent::Cmd(SheetCmd::Work(
                    workbook::WorkAction::View(workbook::ViewFlag::Formulas),
                ))));
            }
            if key == &Key::Named(Named::F9) {
                return Some(Message::Sheet(SheetEvent::Cmd(SheetCmd::Recalculate)));
            }
            let extend = modifiers.shift();
            if modifiers.command() {
                if modifiers.shift() || modifiers.alt() {
                    return None;
                }
                return match key.as_ref() {
                    Key::Character("b") => Some(Message::Sheet(SheetEvent::Cmd(SheetCmd::Bold))),
                    Key::Character("z") => Some(Message::Undo(false)),
                    Key::Character("y") => Some(Message::Undo(true)),
                    Key::Character("a") if self.has_entry() => Some(Message::Key(k.clone())),
                    _ => None,
                };
            }
            let action = match key {
                Key::Named(Named::Escape)
                    if self.has_entry()
                        || self
                            .book
                            .as_ref()
                            .is_some_and(|b| b.active_command(SheetCmd::Painter)) =>
                {
                    SheetEvent::Cancel
                }
                Key::Named(Named::F2) => SheetEvent::Edit(true),
                Key::Named(Named::Delete) if !self.has_entry() => return Some(Message::Cut),
                Key::Named(Named::Enter) => {
                    SheetEvent::Navigate(if extend { -1 } else { 1 }, 0, false)
                }
                Key::Named(Named::Tab) => {
                    SheetEvent::Navigate(0, if extend { -1 } else { 1 }, false)
                }
                _ if self.has_entry() => return Some(Message::Key(k.clone())),
                Key::Named(Named::ArrowDown) => SheetEvent::Navigate(1, 0, extend),
                Key::Named(Named::ArrowUp) => SheetEvent::Navigate(-1, 0, extend),
                Key::Named(Named::ArrowRight) => SheetEvent::Navigate(0, 1, extend),
                Key::Named(Named::ArrowLeft) => SheetEvent::Navigate(0, -1, extend),
                _ if text
                    .as_ref()
                    .is_some_and(|t| !t.is_empty() && !t.chars().any(char::is_control)) =>
                {
                    return Some(Message::Key(k.clone()));
                }
                _ => return None,
            };
            return Some(Message::Sheet(action));
        }
        None
    }
    pub fn can_export(&self) -> bool {
        self.editable() || !self.doc.pages.is_empty()
    }
    pub fn page_count(&self) -> usize {
        self.book
            .as_ref()
            .map_or(self.doc.pages.len(), |b| b.sheet_count())
    }
    pub fn current_page(&self) -> usize {
        self.current
    }
    fn render_page(doc: &Document, i: usize) -> io::Result<image::Handle> {
        Self::render_limit(doc, i, 1650.)
    }
    fn render_limit(doc: &Document, i: usize, max_side: f64) -> io::Result<image::Handle> {
        let page = &doc
            .pages
            .get(i)
            .ok_or_else(|| invalid("页码超出范围"))?
            .display;
        let rect = page.page;
        let scale = (max_side / rect.height.max(rect.width))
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
    pub fn requested(&self) -> usize {
        self.layout_request
            .as_ref()
            .or(self.pending.as_ref())
            .map_or(self.current, |p| p.0)
    }
    pub fn active_sheet(&self) -> Option<usize> {
        self.book.as_ref().map(|b| b.active)
    }
    pub fn sheet_zoom(&self) -> Option<u16> {
        self.book.as_ref().map(|b| b.zoom)
    }
    pub fn word_page_controls<'a>(&self, ui: &'a UiTheme) -> Option<Element<'a, Message>> {
        use crate::ui::UiIcon;
        if self.word.is_none() || self.page_count() < 2 {
            return None;
        }
        let page = self.requested();
        let go = |i| Message::Word(WordEvent::Page(i));
        Some(
            iced::widget::row![
                Self::tool(
                    ui,
                    UiIcon::Previous,
                    "上一页  Page Up",
                    page.checked_sub(1).map(go)
                ),
                Self::tool(
                    ui,
                    UiIcon::Next,
                    "下一页  Page Down",
                    (page + 1 < self.page_count()).then(|| go(page + 1))
                )
            ]
            .into(),
        )
    }
    pub fn status(&self) -> String {
        if let Some(b) = &self.book {
            return b.status();
        }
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
            rebuild: None,
        }))
    }
    pub fn update(&mut self, message: Message) -> io::Result<Option<PageRender>> {
        let before = self.revision;
        if let Message::Ribbon(event) = message {
            return self.ribbon_event(event);
        }
        if matches!(
            message,
            Message::Sheet(SheetEvent::Cmd(_) | SheetEvent::Template(_))
                | Message::Word(WordEvent::Cmd(_))
                | Message::Slide(SlideEvent::Cmd(_))
                | Message::Find(_)
        ) {
            self.ribbon.menu = None;
        }
        if let Message::Find(event) = message {
            return self.find_event(event);
        }
        if self.find.open
            && let Message::Sheet(SheetEvent::Tab(index)) = message
        {
            self.commit_entry()?;
            if let Some(book) = &mut self.book {
                book.event(SheetEvent::Tab(index))?;
            }
            self.current = self.active_sheet().unwrap_or(0);
            return self.find_event(FindEvent::Open(self.find.replacing()));
        }
        if !matches!(
            message,
            Message::EntryBounds(_) | Message::Layout(..) | Message::Rendered { .. }
        ) {
            self.find.open = false;
        }
        match message {
            Message::Context(target) => {
                let action = match target {
                    ContextTarget::Word(t)
                        if self
                            .word
                            .as_ref()
                            .is_some_and(|w| w.target != t || self.entry.is_none()) =>
                    {
                        Message::Word(WordEvent::Choose(t))
                    }
                    ContextTarget::Grid(pos)
                        if self
                            .book
                            .as_ref()
                            .is_some_and(|b| !b.contains_selection(pos)) =>
                    {
                        Message::Sheet(SheetEvent::Select(pos, false))
                    }
                    ContextTarget::SheetTab(i)
                        if self.book.as_ref().is_some_and(|b| b.active != i) =>
                    {
                        Message::Sheet(SheetEvent::Tab(i))
                    }
                    ContextTarget::Shape(id)
                        if self.slides.as_ref().is_some_and(|d| d.selected != id) =>
                    {
                        Message::Slide(SlideEvent::Select(id))
                    }
                    ContextTarget::SlideThumb(i)
                        if self.slides.as_ref().is_some_and(|d| d.page != i) =>
                    {
                        Message::Slide(SlideEvent::Page(i))
                    }
                    _ => return Ok(None),
                };
                return self.update(action);
            }
            Message::Layout(token, result) => {
                if self
                    .layout_request
                    .as_ref()
                    .is_some_and(|(_, v)| Arc::ptr_eq(v, &token))
                {
                    self.layout_request = None;
                    let next = result.map_err(invalid)?;
                    self.doc = next.doc;
                    self.handle = next.handle;
                    self.current = next.page;
                    self.pending = None;
                }
            }
            Message::Slide(event) if self.slides.is_some() => {
                self.commit_entry()?;
                let deck = self
                    .slides
                    .as_mut()
                    .ok_or_else(|| invalid("请打开演示文稿"))?;
                let edit = matches!(
                    event,
                    SlideEvent::Edit(_) | SlideEvent::EditCell(..) | SlideEvent::EditNotes
                );
                if deck.event(event)? {
                    self.revision += 1;
                }
                self.ribbon.palette = deck.theme_palette();
                if edit {
                    self.entry = Some(entry::Entry::new(deck.value(), 16.));
                }
                let page = deck.page;
                if self.revision != before {
                    return Ok(Some(self.rebuild()));
                }
                if page != self.requested() && self.layout_request.is_some() {
                    return Ok(Some(self.rebuild_at(page)));
                }
                if page != self.requested() && page < self.doc.pages.len() {
                    return self.request(page);
                }
            }
            Message::Word(WordEvent::Cmd(WordCmd::Picture)) => {}
            Message::Word(event) if self.word.is_some() => {
                let selection = self
                    .entry
                    .as_ref()
                    .map(|e| e.editor.selection())
                    .unwrap_or_else(|| {
                        let end = self
                            .word
                            .as_ref()
                            .and_then(|w| w.value().ok())
                            .map_or(0, |s| s.len());
                        end..end
                    });
                let backward = self.entry.as_ref().is_some_and(|e| {
                    !e.editor.selection().is_empty() && e.scene().active_at_start()
                });
                let old_bounds = self.entry.as_ref().map(|e| e.bounds);
                self.commit_entry()?;
                let w = self
                    .word
                    .as_mut()
                    .ok_or_else(|| invalid("请打开 Word 文档"))?;
                match event {
                    WordEvent::Page(i) => {
                        let hits = self
                            .doc
                            .word_hits
                            .get(i)
                            .ok_or_else(|| invalid("页码超出范围"))?;
                        if let Some(hit) = hits.first() {
                            w.target = hit.target;
                        }
                        if before == self.revision && self.layout_request.is_none() {
                            return self.request(i);
                        }
                        return Ok(Some(self.rebuild_at(i)));
                    }
                    WordEvent::Travel { right, extend } => {
                        let byte = w.flow.map_or(
                            if right {
                                selection.end
                            } else {
                                selection.start
                            },
                            |f| f.1.1,
                        );
                        let start = w.flow.map_or(
                            (
                                w.target.block,
                                if right {
                                    selection.start
                                } else {
                                    selection.end
                                },
                            ),
                            |f| f.0,
                        );
                        let dest = w.travel(byte, right, extend)?;
                        if extend && let Some(f) = &mut w.flow {
                            f.0 = start;
                        }
                        let mut e = w.entry()?;
                        let u = e.editor.committed()[..dest].encode_utf16().count();
                        e.editor.select_acp(u..u);
                        self.entry = Some(e);
                        if let Some(i) = self
                            .doc
                            .word_hits
                            .iter()
                            .position(|h| h.iter().any(|h| h.target == w.target))
                            && i != self.current
                        {
                            return self.request(i);
                        }
                    }
                    WordEvent::TravelLine {
                        down,
                        extend,
                        x,
                        within,
                        bounds,
                    } => {
                        let current = (
                            w.target.block,
                            if down { selection.end } else { selection.start },
                        );
                        let anchor = w.flow.map_or(
                            (
                                current.0,
                                if down { selection.start } else { selection.end },
                            ),
                            |f| f.0,
                        );
                        let next = if down {
                            current.0.checked_add(1)
                        } else {
                            current.0.checked_sub(1)
                        };
                        let mut dest = current;
                        if let Some(byte) = within {
                            dest.1 = byte;
                        } else if let Some(block) = next {
                            let target = word_edit::Target { block, cell: None };
                            if let Ok(mut e) = w.entry_for(target) {
                                e.bounds = bounds;
                                let scene = e.scene();
                                dest = (block, scene.hit(x, if down { 0. } else { scene.height }));
                                w.target = target;
                            }
                        }
                        w.flow = (extend && anchor != dest).then_some((anchor, dest));
                        let mut e = w.entry_at(dest.1)?;
                        e.bounds = bounds;
                        self.entry = Some(e);
                        if let Some(i) = self
                            .doc
                            .word_hits
                            .iter()
                            .position(|hits| hits.iter().any(|h| h.target == w.target))
                            && i != self.current
                        {
                            return self.request(i);
                        }
                    }
                    WordEvent::JoinPrevious => {
                        if let Some(byte) = w.join_previous()? {
                            let mut e = w.entry()?;
                            let u = e.editor.committed()[..byte].encode_utf16().count();
                            e.editor.select_acp(u..u);
                            self.entry = Some(e);
                            self.revision += 1;
                        }
                    }
                    WordEvent::CommentAnchor(id) => {
                        self.entry = Some(w.select_comment(id)?);
                        if let Some(i) = self
                            .doc
                            .word_hits
                            .iter()
                            .position(|hits| hits.iter().any(|h| h.target == w.target))
                            && i != self.current
                        {
                            return self.request(i);
                        }
                    }
                    WordEvent::Choose(t) => {
                        w.flow = None;
                        w.target = t;
                        self.entry = Some(w.entry()?);
                        if !self
                            .doc
                            .word_hits
                            .get(self.current)
                            .is_some_and(|hits| hits.iter().any(|h| h.target == t))
                            && let Some(i) = self
                                .doc
                                .word_hits
                                .iter()
                                .position(|hits| hits.iter().any(|h| h.target == t))
                            && i != self.requested()
                        {
                            return if before == self.revision && self.layout_request.is_none() {
                                self.request(i)
                            } else {
                                Ok(Some(self.rebuild_at(i)))
                            };
                        }
                    }
                    WordEvent::Place(t, point, bounds) => {
                        w.flow = None;
                        w.target = t;
                        let mut entry = w.entry()?;
                        entry.bounds = bounds;
                        entry.selecting = true;
                        entry.point(point, false);
                        w.drag_anchor = Some((t.block, entry.editor.selection().start));
                        self.entry = Some(entry);
                    }
                    WordEvent::Point(_) => {
                        if let Some(t) = self
                            .doc
                            .word_hits
                            .get(self.current)
                            .and_then(|v| v.first())
                            .map(|h| h.target)
                        {
                            w.target = t;
                        }
                        self.entry = Some(w.entry()?);
                    }
                    WordEvent::Cmd(c) => {
                        let toggle_markup = matches!(c, WordCmd::Markup);
                        let enter = matches!(c, WordCmd::Paragraph);
                        let keep_selection = c.character_property().is_some()
                            || matches!(
                                c,
                                WordCmd::Review
                                    | WordCmd::Track
                                    | WordCmd::Markup
                                    | WordCmd::Resolve(_)
                                    | WordCmd::ResolveOne(..)
                                    | WordCmd::AcceptNext
                                    | WordCmd::SaveComment(..)
                                    | WordCmd::DeleteComment(_)
                            );
                        let bookmark = keep_selection.then(|| w.review_anchor(selection.clone()));
                        let caret = if w.target.cell.is_some() {
                            selection.start + 1
                        } else {
                            0
                        };
                        if w.cmd(c, selection)? {
                            self.revision += 1;
                        }
                        if let Some(bookmark) = bookmark {
                            let original = bookmark.restore(w)?;
                            let value = w.value()?;
                            let to_acp =
                                |byte| value.get(..byte).map_or(0, |s| s.encode_utf16().count());
                            let range = to_acp(original.start)..to_acp(original.end);
                            let mut entry = w.entry()?;
                            entry.editor.select_acp_directed(range, backward);
                            if let Some(bounds) = old_bounds {
                                entry.bounds = bounds;
                            }
                            self.entry = Some(entry);
                        }
                        if toggle_markup {
                            return Ok(Some(self.rebuild()));
                        }
                        if enter {
                            let value = w.value()?;
                            let acp = value.get(..caret).map_or(0, |s| s.encode_utf16().count());
                            let mut entry = w.entry()?;
                            entry.editor.select_acp(acp..acp);
                            self.entry = Some(entry);
                        }
                    }
                }
                if before != self.revision {
                    return Ok(Some(self.rebuild()));
                }
            }
            Message::Sheet(e) if self.book.is_some() => match e {
                SheetEvent::Edit(inline) => {
                    let b = self
                        .book
                        .as_mut()
                        .ok_or_else(|| invalid("请先选择工作表"))?;
                    b.check_unlocked()?;
                    b.inline = inline;
                    if self.entry.is_none() {
                        self.entry = Some(entry::Entry::new(b.value(), 14.));
                    }
                }
                SheetEvent::Template(template) => {
                    self.commit_entry()?;
                    let b = self.book.as_mut().ok_or_else(|| invalid("请选择工作表"))?;
                    b.check_unlocked()?;
                    if b.restricted() {
                        return Err(invalid("宏工作簿仅支持常量编辑"));
                    }
                    let (prefix, args) = template
                        .split_once('(')
                        .ok_or_else(|| invalid("函数模板缺少参数区"))?;
                    let start = prefix.encode_utf16().count() + 1;
                    let end = start + args.trim_end_matches(')').encode_utf16().count();
                    b.inline = false;
                    let mut entry = entry::Entry::new(template.to_owned(), 14.);
                    entry.editor.select_acp(start..end);
                    self.entry = Some(entry);
                }
                SheetEvent::Function(name) => {
                    if !wenlan_calc::formula::SUPPORTED_FUNCTIONS.contains(&name) {
                        return Err(invalid("未知函数"));
                    }
                    self.commit_entry()?;
                    let book = self.book.as_mut().ok_or_else(|| invalid("请选择工作表"))?;
                    if book.restricted() {
                        return Err(invalid("此工作簿仅支持常量编辑"));
                    }
                    book.close_function_library();
                    book.inline = false;
                    let mut entry = entry::Entry::new(format!("={name}()"), 14.);
                    let caret = name.len() + 2;
                    entry.editor.select_acp(caret..caret);
                    self.entry = Some(entry);
                }
                SheetEvent::Cancel => {
                    self.entry = None;
                    if let Some(b) = &mut self.book {
                        b.cancel_painter();
                    }
                }
                SheetEvent::HoverNote(_)
                | SheetEvent::Address(_)
                | SheetEvent::Name(_)
                | SheetEvent::Scroll(..) => {
                    if let Some(b) = &mut self.book {
                        b.event(e)?;
                    }
                }
                other => {
                    self.commit_entry()?;
                    if let Some(b) = &mut self.book
                        && b.event(other)?
                    {
                        self.ribbon.palette = ThemeColorPalette::from_slots(b.theme_slots());
                        self.revision += 1;
                    }
                }
            },
            Message::EntryBounds(bounds) => {
                if let Some(e) = &mut self.entry {
                    e.bounds = bounds;
                    if let Some(w) = &mut self.word
                        && let Some(hit) = self
                            .doc
                            .word_hits
                            .get(self.current)
                            .and_then(|hits| hits.iter().find(|h| h.target == w.target))
                        && hit.rect.width > 0.
                        && bounds.width > 8.
                    {
                        // Page geometry is in points, Entry and its TSF snapshot use logical pixels.
                        let scale = bounds.width / hit.rect.width;
                        w.fit_scale = (scale / w.zoom).clamp(0.1, 96. / 72.);
                        e.font = 11. * w.fit_scale * w.zoom;
                    }
                }
            }
            Message::EntryReleased => {
                let paint = self.word.as_ref().is_some_and(|w| w.painter_ready())
                    && self
                        .entry
                        .as_ref()
                        .is_some_and(|e| !e.editor.selection().is_empty());
                if let Some(w) = &mut self.word {
                    w.drag_anchor = None;
                }
                if let Some(e) = &mut self.entry {
                    e.selecting = false;
                }
                if paint {
                    return self.update(Message::Word(WordEvent::Cmd(WordCmd::Painter)));
                }
            }
            Message::EntryPoint(p, extend) => {
                if let (Some(w), Some(e)) = (&mut self.word, &mut self.entry)
                    && w.target.cell.is_none()
                {
                    if !extend {
                        e.point(p, false);
                        w.flow = None;
                        w.drag_anchor = Some((w.target.block, e.editor.selection().start));
                    } else if let Some(anchor) = w.drag_anchor {
                        let hits = self
                            .doc
                            .word_hits
                            .get(self.current)
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        let hit = hits.iter().find(|h| h.target == w.target);
                        if let Some(h) = hit
                            && e.bounds.width > 0.
                            && h.rect.width > 0.
                        {
                            let scale = e.bounds.width / h.rect.width;
                            let target_point =
                                iced::Point::new(h.rect.x + p.x / scale, h.rect.y + p.y / scale);
                            if let Some(to) = hits
                                .iter()
                                .filter(|v| v.target.cell.is_none())
                                .min_by(|a, b| {
                                    let distance = |v: &word_edit::Hit| {
                                        (v.rect.y - target_point.y)
                                            .max(0.)
                                            .max(target_point.y - v.rect.y - v.rect.height)
                                    };
                                    distance(a).total_cmp(&distance(b))
                                })
                            {
                                if to.target != w.target {
                                    w.write(e.editor.committed())?;
                                    w.target = to.target;
                                    let mut next = w.entry()?;
                                    next.bounds = iced::Rectangle {
                                        x: e.bounds.x + (to.rect.x - h.rect.x) * scale,
                                        y: e.bounds.y + (to.rect.y - h.rect.y) * scale,
                                        width: to.rect.width * scale,
                                        height: to.rect.height * scale,
                                    };
                                    next.selecting = true;
                                    *e = next;
                                }
                                e.point(
                                    iced::Point::new(
                                        (target_point.x - to.rect.x) * scale,
                                        (target_point.y - to.rect.y) * scale,
                                    ),
                                    false,
                                );
                                let dest = (to.target.block, e.editor.selection().start);
                                w.flow = (anchor != dest).then_some((anchor, dest));
                            }
                        }
                    } else {
                        e.point(p, true);
                    }
                } else if let Some(e) = &mut self.entry {
                    e.point(p, extend);
                }
            }
            Message::Key(k) => {
                if let Some(w) = &mut self.word
                    && w.flow.is_some()
                    && let iced::keyboard::Event::KeyPressed {
                        text: Some(text),
                        modifiers,
                        ..
                    } = &k
                    && !modifiers.command()
                    && !text.is_empty()
                    && !text.chars().any(char::is_control)
                {
                    let at = w.replace_flow(text)?.unwrap_or(0);
                    self.entry = Some(w.entry_at(at)?);
                    self.revision += 1;
                    return Ok(Some(self.rebuild()));
                }

                if self.entry.is_none()
                    && let Some(w) = &self.word
                {
                    self.entry = Some(w.entry()?);
                }
                if self.entry.is_none()
                    && let Some(b) = &mut self.book
                {
                    b.inline = true;
                    self.entry = Some(entry::Entry::new(String::new(), 14.));
                }
                if let Some(e) = &mut self.entry {
                    let old = e.editor.committed().to_owned();
                    e.key(&k);
                    if old != e.editor.committed() {
                        self.revision += 1;
                    }
                }
            }
            Message::Undo(redo) => {
                let entry_changed = self.entry.as_mut().is_some_and(|e| {
                    if redo {
                        e.editor.redo()
                    } else {
                        e.editor.undo()
                    }
                });
                if entry_changed {
                    self.revision += 1;
                } else if redo
                    && self
                        .entry
                        .as_ref()
                        .is_some_and(|e| e.editor.undo_depth() != 0)
                {
                    return Ok(None);
                } else if let Some(b) = &mut self.book
                    && b.undo(redo)
                {
                    self.ribbon.palette = ThemeColorPalette::from_slots(b.theme_slots());
                    self.entry = None;
                    self.revision += 1;
                } else if let Some(s) = &mut self.slides
                    && s.undo(redo)
                {
                    self.ribbon.palette = s.theme_palette();
                    self.entry = None;
                    self.revision += 1;
                    return Ok(Some(self.rebuild()));
                } else if let Some(w) = &mut self.word
                    && w.undo(redo)
                {
                    self.entry = None;
                    self.revision += 1;
                    return Ok(Some(self.rebuild()));
                }
            }
            Message::Cut if self.word.as_ref().is_some_and(|w| w.flow.is_some()) => {
                if let Some(w) = &mut self.word {
                    let at = w.replace_flow("")?.unwrap_or(0);
                    let mut e = w.entry()?;
                    let u = e.editor.committed()[..at].encode_utf16().count();
                    e.editor.select_acp(u..u);
                    self.entry = Some(e);
                }
                self.revision += 1;
                return Ok(Some(self.rebuild()));
            }
            Message::Cut => {
                let changed = if let Some(e) = &mut self.entry {
                    !e.editor.selection().is_empty() && e.editor.delete()
                } else if let Some(b) = &mut self.book {
                    b.clear_selection()?
                } else {
                    false
                };
                if changed {
                    self.revision += 1;
                }
            }
            Message::ClipboardValues(text) => {
                self.commit_entry()?;
                if let Some(b) = &mut self.book
                    && b.paste_values(&text)?
                {
                    self.revision += 1;
                }
            }
            Message::Clipboard(t)
                if self.word.as_ref().is_some_and(|w| {
                    w.flow.is_some() || w.target.cell.is_none() && t.contains(['\r', '\n'])
                }) =>
            {
                let w = self.word.as_mut().ok_or_else(|| invalid("文稿已关闭"))?;
                if w.flow.is_none() {
                    let range = if let Some(entry) = &self.entry {
                        w.write(entry.editor.committed())?;
                        entry.editor.selection()
                    } else {
                        let n = w.value()?.len();
                        n..n
                    };
                    w.flow = Some(((w.target.block, range.start), (w.target.block, range.end)));
                }
                let at = w.replace_flow(&t)?.unwrap_or(0);
                self.entry = Some(w.entry_at(at)?);
                self.revision += 1;
                return Ok(Some(self.rebuild()));
            }
            Message::Clipboard(t) => {
                if t.is_empty() {
                    return Ok(None);
                }
                if self.entry.is_none()
                    && let Some(w) = &self.word
                {
                    self.entry = Some(w.entry()?);
                }
                if let Some(e) = &mut self.entry {
                    if e.editor.insert(&t) {
                        self.revision += 1;
                    }
                } else if let Some(b) = &mut self.book
                    && b.paste(&t)?
                {
                    self.revision += 1;
                }
            }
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
        if self.revision != before {
            self.schedule_word_reflow();
        }
        Ok(None)
    }
    fn schedule_word_reflow(&mut self) {
        if self.word.is_some() && self.entry.is_some() {
            if let Some((_, request)) = self.layout_request.take() {
                request.store(true, std::sync::atomic::Ordering::Release);
            }
            self.word_reflow =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(120));
        }
    }
    pub fn waiting_for_word_layout(&self) -> bool {
        self.word_reflow.is_some()
    }
    pub fn take_word_layout(&mut self, now: std::time::Instant) -> Option<PageRender> {
        self.word_reflow
            .is_some_and(|due| now >= due)
            .then(|| self.rebuild())
    }
    fn rebuild(&mut self) -> PageRender {
        self.rebuild_at(self.slides.as_ref().map_or(self.current, |s| s.page))
    }
    fn rebuild_at(&mut self, page: usize) -> PageRender {
        self.word_reflow = None;
        if let Some((_, r)) = self.layout_request.take() {
            r.store(true, std::sync::atomic::Ordering::Release);
        }
        if let Some((_, r)) = self.pending.take() {
            r.store(true, std::sync::atomic::Ordering::Release);
        }
        let request = Arc::new(AtomicBool::new(false));
        self.layout_request = Some((page, request.clone()));
        PageRender {
            doc: self.doc.clone(),
            page,
            request,
            rebuild: Some(Box::new(self.clone())),
        }
    }
    /// Render to a caller-owned staging path. The shell publishes the confirmed destination.
    pub fn export_pdf(&self, path: &Path, cancel: &AtomicBool) -> io::Result<()> {
        let projected;
        let doc = if let Some(mut word) = self.word.clone() {
            if let Some(entry) = &self.entry {
                word.write(entry.editor.committed())?;
            }
            projected = word.layout(self.source.clone())?;
            &projected
        } else if let Some(mut book) = self.book.clone() {
            if let Some(entry) = &self.entry {
                book.write(entry.editor.committed())?;
            }
            projected = book.print_document()?;
            &projected
        } else if self.editable() {
            return Self::open(self.format, Cursor::new(self.bytes()?))?.export_pdf(path, cancel);
        } else {
            self.doc.as_ref()
        };
        let mut options = ExportOptions::new(0);
        options.images = doc.images.clone();
        let marks = doc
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
            &doc.pages,
            &doc.fonts,
            &marks,
            &options,
            &AtomicU64::new(0),
            cancel,
            path,
        )
        .map(|_| ())
    }
    pub fn ribbon_active(&self, message: &Message) -> bool {
        match message {
            Message::Zoom(v) => self.zoomed == *v,
            Message::Sheet(SheetEvent::Cmd(c)) => {
                self.book.as_ref().is_some_and(|b| b.active_command(*c))
            }
            Message::Word(WordEvent::Cmd(c)) => self.word.as_ref().is_some_and(|w| {
                w.active(
                    c,
                    self.entry
                        .as_ref()
                        .map_or(0, |e| e.editor.selection().start),
                )
            }),
            Message::Slide(SlideEvent::Cmd(SlideCmd::Notes)) => {
                self.slides.as_ref().is_some_and(|s| s.notes)
            }
            Message::Slide(SlideEvent::Cmd(SlideCmd::ToggleGuides)) => {
                self.slides.as_ref().is_some_and(|s| s.show_guides)
            }
            _ => false,
        }
    }

    pub fn page_selector(&self) -> Element<'_, Message> {
        pick_list(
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
        .text_size(13)
        .style(|theme, status| {
            let mut style = iced::widget::pick_list::default(theme, status);
            style.border.radius = 6.into();
            style
        })
        .into()
    }

    pub fn view<'a>(&'a self, ui: &'a UiTheme) -> Element<'a, Message> {
        let mut content = self.body_view(ui);
        if self.find.open {
            content =
                iced::widget::column![self.find.view(ui, self.book.is_some()), content].into();
        }
        if let Some(notice) = &self.import_notice {
            return iced::widget::column![
                iced::widget::row![
                    ui.label(notice, 13., T::ImportantText),
                    ui.action(
                        format!("另存为 .{}…", self.format.extension()),
                        Message::SaveAs,
                        crate::ui::Button::Outline
                    )
                ]
                .spacing(14)
                .padding([4, 10])
                .align_y(iced::Alignment::Center),
                content
            ]
            .into();
        }
        content
    }
    fn body_view<'a>(&'a self, ui: &'a UiTheme) -> Element<'a, Message> {
        if let Some(s) = &self.slides {
            return s.view(self, ui);
        }
        if let Some(w) = &self.word {
            return w.view(self, ui);
        }
        if let Some(book) = &self.book {
            return book.view(ui, self.entry.as_ref());
        }
        let handle = &self.handle;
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
        let mut body = iced::widget::Column::new();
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
                    .style(move |_| ui.panel(T::Canvas, None, 0., false)),
            )
            .on_scroll(Message::Wheel),
        )
        .into()
    }
}

#[derive(Clone)]
pub struct LayoutReply {
    doc: Arc<Document>,
    page: usize,
    handle: image::Handle,
}
impl std::fmt::Debug for LayoutReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("page layout")
    }
}
pub struct PageRender {
    rebuild: Option<Box<Preview>>,
    doc: Arc<Document>,
    page: usize,
    request: Arc<AtomicBool>,
}
impl PageRender {
    pub fn run(self) -> Message {
        if let Some(p) = self.rebuild {
            let result = (|| -> io::Result<_> {
                if self.request.load(std::sync::atomic::Ordering::Acquire) {
                    return Err(invalid("排版已更新"));
                }
                if let Some(mut word) = p.word {
                    if let Some(e) = &p.entry {
                        word.write(e.editor.committed())?;
                    }
                    let mut doc = word.layout(p.source.clone())?;
                    doc.bind_fonts()?;
                    let mut page = self.page.min(doc.pages.len().saturating_sub(1));
                    if p.entry.is_some()
                        && !doc
                            .word_hits
                            .get(page)
                            .is_some_and(|hits| hits.iter().any(|h| h.target == word.target))
                        && let Some(i) = doc
                            .word_hits
                            .iter()
                            .position(|hits| hits.iter().any(|h| h.target == word.target))
                    {
                        page = i;
                    }
                    let handle = Preview::render_page(&doc, page)?;
                    return Ok(LayoutReply {
                        doc: Arc::new(doc),
                        page,
                        handle,
                    });
                }
                let fresh = Preview::open(p.format, Cursor::new(p.bytes()?))?;
                let mut page = self.page.min(fresh.page_count().saturating_sub(1));
                if p.entry.is_some()
                    && let Some(word) = &p.word
                    && !fresh
                        .doc
                        .word_hits
                        .get(page)
                        .is_some_and(|hits| hits.iter().any(|h| h.target == word.target))
                    && let Some(i) = fresh
                        .doc
                        .word_hits
                        .iter()
                        .position(|hits| hits.iter().any(|h| h.target == word.target))
                {
                    page = i;
                }
                let handle = if page == fresh.current {
                    fresh.handle
                } else {
                    Preview::render_page(&fresh.doc, page)?
                };
                Ok(LayoutReply {
                    doc: fresh.doc,
                    page,
                    handle,
                })
            })();
            return Message::Layout(self.request, result.map_err(|e| e.to_string()));
        }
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
