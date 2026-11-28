//! Glyph-based page text. All geometry stays in original PDF user coordinates.
use crate::{PageId, PdfDocument, cancelled, geometry::Quad, invalid};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, InterpreterWarning, RenderContent, SoftMask,
    font::{Glyph, GlyphRun},
    hayro_cmap::{BfString, WritingMode},
    kurbo::{Affine, BezPath, Point as KPoint, Rect as KRect, Shape},
};
use hayro_syntax::object::{Dict, String as PdfString};
use std::{
    collections::BTreeMap,
    io,
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wenlan_model::drawing::Point;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTextKind {
    Text,
    MissingUnicodeMapping,
    ScannedImage,
    GraphicsOnly,
    Blank,
}

#[derive(Clone, Debug)]
pub struct TextGlyph {
    /// UTF-8 range in TextLayer::text. One glyph may represent several characters.
    pub bytes: Range<usize>,
    pub quad: Quad,
    pub char_code: u32,
    pub mapped: bool,
}
#[derive(Clone, Debug)]
pub struct TextHit {
    pub revision: [u8; 32],
    pub page: PageId,
    pub bytes: Range<usize>,
    pub quads: Vec<Quad>,
}
impl TextHit {
    fn charge(&self, remaining: &mut usize) -> io::Result<()> {
        let bytes = size_of::<Self>()
            .saturating_add(self.quads.capacity().saturating_mul(size_of::<Quad>()));
        *remaining = remaining.checked_sub(bytes).ok_or_else(|| {
            invalid("PDF search results exceed memory budget; use streaming search")
        })?;
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct TextLayer {
    pub revision: [u8; 32],
    pub page: PageId,
    pub kind: PageTextKind,
    pub text: String,
    pub glyphs: Vec<TextGlyph>,
    result_budget: usize,
}

impl TextLayer {
    /// Rectangles are deliberately per glyph. A match crossing two baselines must not
    /// produce a single bounding rectangle over the intervening page content.
    pub fn select_bytes(&self, bytes: Range<usize>) -> io::Result<TextHit> {
        if bytes.start > bytes.end
            || bytes.end > self.text.len()
            || !self.text.is_char_boundary(bytes.start)
            || !self.text.is_char_boundary(bytes.end)
        {
            return Err(invalid("invalid UTF-8 page selection"));
        }
        let start = self.glyphs.partition_point(|g| g.bytes.end <= bytes.start);
        let mut quads = Vec::new();
        if !bytes.is_empty() {
            for g in &self.glyphs[start..] {
                if g.bytes.start >= bytes.end {
                    break;
                }
                quads.push(g.quad);
            }
        }
        Ok(TextHit {
            revision: self.revision,
            page: self.page,
            bytes,
            quads,
        })
    }
    /// Byte offset of the first character of the drawn glyph under the PDF point.
    pub fn hit_test(&self, point: Point) -> Option<usize> {
        self.glyphs
            .iter()
            .find(|g| g.quad.contains(point))
            .map(|g| g.bytes.start)
    }
    pub fn select_between(&self, a: Point, b: Point) -> io::Result<Option<TextHit>> {
        let a = self.glyphs.iter().find(|g| g.quad.contains(a));
        let b = self.glyphs.iter().find(|g| g.quad.contains(b));
        match (a, b) {
            (Some(a), Some(b)) => self
                .select_bytes(a.bytes.start.min(b.bytes.start)..a.bytes.end.max(b.bytes.end))
                .map(Some),
            _ => Ok(None),
        }
    }
    /// Literal case-sensitive search. Returning through a callback permits partial
    /// consumption without retaining all hits in a large document.
    pub fn visit_hits(
        &self,
        needle: &str,
        cancel: &AtomicBool,
        mut sink: impl FnMut(TextHit) -> io::Result<()>,
    ) -> io::Result<()> {
        cancelled(cancel)?;
        if needle.is_empty() {
            return Err(invalid("empty PDF text search"));
        }
        for (at, s) in self.text.match_indices(needle) {
            cancelled(cancel)?;
            sink(self.select_bytes(at..at + s.len())?)?;
        }
        Ok(())
    }
    pub fn find(&self, needle: &str, cancel: &AtomicBool) -> io::Result<Vec<TextHit>> {
        let mut hits = Vec::new();
        let mut remaining = self.result_budget;
        self.visit_hits(needle, cancel, |hit| {
            hit.charge(&mut remaining)?;
            hits.push(hit);
            Ok(())
        })?;
        Ok(hits)
    }
}
struct Positioned {
    value: String,
    mapped: bool,
    code: u32,
    quad: Quad,
    origin: KPoint,
    end: KPoint,
    unit: (f64, f64),
    em: f64,
    // Identifies ActualText sequences so that all component quads map to the span.
    replacement: Option<usize>,
}
struct Collector<'a> {
    input: Vec<Positioned>,
    budget: usize,
    chars_left: usize,
    cancel: &'a AtomicBool,
    error: Option<&'static str>,
    images: bool,
    paths: bool,
    missing: bool,
    // Hayro paints fill + stroke in separate callbacks for the identical run.
    last_fill: Option<(usize, usize, Affine)>,
    marked: Vec<Option<usize>>,
    replacements: Vec<String>,
}
fn point(p: KPoint) -> Point {
    Point { x: p.x, y: p.y }
}
fn transformed(m: Affine, x: f64, y: f64) -> KPoint {
    m * KPoint::new(x, y)
}
impl<'p> Device<'p> for Collector<'_> {
    fn draw_path(&mut self, path: &BezPath, _: DrawProps<'p>, _: &DrawMode) {
        self.paths |= !path.elements().is_empty();
        self.last_fill = None
    }
    fn draw_image(&mut self, _: Image<'p, '_>, _: ImageDrawProps<'p>) {
        self.images = true;
        self.last_fill = None
    }
    // Clipping and compositing do not alter the glyph's PDF-space matrix.
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn pop_clip(&mut self) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'p>>, _: BlendMode) {}
    fn pop_transparency_group(&mut self) {}
    fn begin_marked_content(&mut self, _: &[u8], properties: Option<&Dict<'_>>) {
        if self.error.is_some() {
            return;
        }
        if self.marked.len() >= 128 {
            self.error = Some("PDF marked-content depth exceeded");
            return;
        }
        let parent = self.marked.last().copied().flatten();
        let mut id = parent;
        if parent.is_none() {
            if let Some(actual) = properties.and_then(|p| p.get::<PdfString<'_>>(b"ActualText")) {
                let bytes = actual.as_bytes();
                if bytes.len() > self.chars_left || self.replacements.len() >= self.budget {
                    self.error = Some("PDF ActualText budget exceeded");
                    return;
                }
                let raw = lopdf::Object::String(bytes.to_vec(), lopdf::StringFormat::Literal);
                match lopdf::decode_text_string(&raw) {
                    Ok(text) if text.len() <= self.chars_left => {
                        self.chars_left -= text.len();
                        id = Some(self.replacements.len());
                        self.replacements.push(text);
                    }
                    _ => {
                        self.error = Some("invalid or oversized PDF ActualText");
                        return;
                    }
                }
            }
        }
        self.marked.push(id);
    }
    fn end_marked_content(&mut self) {
        self.marked.pop();
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'p>, props: DrawProps<'p>, mode: &DrawMode) {
        if self.error.is_some() || self.cancel.load(Ordering::Relaxed) {
            return;
        }
        let gs = run.glyphs();
        let signature = (gs.as_ptr() as usize, gs.len(), props.transform);
        if matches!(mode, DrawMode::Stroke(_)) && self.last_fill.take() == Some(signature) {
            // The scratch allocation can be reused by the next string. Only
            // discard a repaint if its first/last glyph positions also match.
            if let (Some(g), Some(prev)) = (gs.last(), self.input.last()) {
                let now = transformed(props.transform * g.transform(), 0., 0.);
                if now == prev.origin && g.char_code() == prev.code {
                    return;
                }
            }
        }
        self.last_fill = matches!(mode, DrawMode::Fill(_)).then_some(signature);
        if gs.len() > self.budget.saturating_sub(self.input.len()) {
            self.error = Some("PDF glyph count exceeds budget");
            return;
        }
        let replacement = self.marked.last().copied().flatten();
        for g in gs {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let m = props.transform * g.transform();
            let (advance, ink) = match &**g {
                Glyph::Outline(o) => {
                    let outline = o.outline();
                    let bbox = if outline.elements().is_empty() {
                        None
                    } else {
                        Some(outline.bounding_box())
                    };
                    (o.advance_width(), bbox)
                }
                Glyph::Type3(t) => (t.advance_width(), None),
            };
            let advance = f64::from(advance.unwrap_or(500.));
            // Outlines and advance are expressed by the interpreter in 1000 units/em.
            // Spaces and Type3 glyph programs without an exposed outline use their advance box.
            let bounds = ink
                .filter(|r| r.width() > 0. && r.height() > 0.)
                .unwrap_or_else(|| KRect::new(0., -200., advance.abs().max(1.), 800.));
            let quad = Quad {
                points: [
                    point(transformed(m, bounds.x0, bounds.y1)),
                    point(transformed(m, bounds.x1, bounds.y1)),
                    point(transformed(m, bounds.x0, bounds.y0)),
                    point(transformed(m, bounds.x1, bounds.y0)),
                ],
            };
            let (dx, dy) = match run.writing_mode() {
                WritingMode::Horizontal => (1., 0.),
                WritingMode::Vertical => (0., -1.),
            };
            let origin = transformed(m, 0., 0.);
            let axis = transformed(m, dx * 1000., dy * 1000.) - origin;
            let unit = axis.hypot();
            if unit <= 1e-10 {
                continue;
            }
            let em = (transformed(m, -dy * 1000., dx * 1000.) - origin).hypot();
            if !em.is_finite()
                || !unit.is_finite()
                || quad
                    .points
                    .iter()
                    .any(|p| !p.x.is_finite() || !p.y.is_finite())
            {
                self.error = Some("nonfinite PDF glyph geometry");
                return;
            }
            let value = match g.as_unicode() {
                Some(BfString::Char(c)) => Some(c.to_string()),
                Some(BfString::String(s)) => Some(s),
                None => None,
            }
            .filter(|s| !s.is_empty() && !s.contains(['\0', '\u{fffd}']));
            let mapped = value.is_some() || replacement.is_some();
            self.missing |= !mapped;
            let value = value.unwrap_or_else(|| "\u{fffd}".into());
            let Some(remaining) = self.chars_left.checked_sub(value.len()) else {
                self.error = Some("PDF page text exceeds budget");
                return;
            };
            self.chars_left = remaining;
            self.input.push(Positioned {
                value,
                mapped,
                code: g.char_code(),
                quad,
                origin,
                end: transformed(m, dx * advance.abs(), dy * advance.abs()),
                unit: (axis.x / unit, axis.y / unit),
                em,
                replacement,
            });
        }
    }
}
impl Collector<'_> {
    fn finish(
        self,
        revision: [u8; 32],
        page: PageId,
        warning: bool,
        result_budget: usize,
    ) -> io::Result<TextLayer> {
        cancelled(self.cancel)?;
        if let Some(e) = self.error {
            return Err(invalid(e));
        }
        let kind = if self.missing || warning {
            PageTextKind::MissingUnicodeMapping
        } else if !self.input.is_empty() {
            PageTextKind::Text
        } else if self.images && !self.paths {
            PageTextKind::ScannedImage
        } else if self.paths || self.images {
            PageTextKind::GraphicsOnly
        } else {
            PageTextKind::Blank
        };
        let mut text = String::new();
        let mut glyphs = Vec::new();
        // Keep independent writing directions in the order first seen. In a direction
        // group, sort baselines along their perpendicular, then glyphs along each line.
        let mut by_direction = BTreeMap::new();
        let mut groups: Vec<Vec<Positioned>> = Vec::new();
        for p in self.input {
            let bin = (p.unit.1.atan2(p.unit.0).to_degrees().round() as i32).rem_euclid(360);
            let idx = *by_direction.entry(bin).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[idx].push(p);
        }
        let mut replacement_ranges = BTreeMap::<usize, Range<usize>>::new();
        for mut group in groups {
            let (u, v) = group[0].unit;
            let along = |p: KPoint| p.x * u + p.y * v;
            let normal = |p: KPoint| p.y * u - p.x * v;
            group.sort_by(|a, b| normal(b.origin).total_cmp(&normal(a.origin)));
            let mut start = 0;
            while start < group.len() {
                cancelled(self.cancel)?;
                let first = normal(group[start].origin);
                let em = group[start].em;
                let end = start
                    + 1
                    + group[start + 1..]
                        .iter()
                        .take_while(|p| (normal(p.origin) - first).abs() <= 0.35 * em.min(p.em))
                        .count();
                let line = &mut group[start..end];
                line.sort_by(|a, b| along(a.origin).total_cmp(&along(b.origin)));
                if !text.is_empty() {
                    text.push('\n');
                }
                let mut previous = None;
                for g in line {
                    let span = if let Some(range) =
                        g.replacement.and_then(|id| replacement_ranges.get(&id))
                    {
                        range.clone()
                    } else {
                        let value = g
                            .replacement
                            .map_or(g.value.as_str(), |id| self.replacements[id].as_str());
                        if let Some(x) = previous {
                            if along(g.origin) - x > 0.2 * g.em
                                && !text.ends_with(char::is_whitespace)
                                && !value.starts_with(char::is_whitespace)
                            {
                                text.push(' ');
                            }
                        }
                        let at = text.len();
                        text.push_str(value);
                        let range = at..text.len();
                        if let Some(i) = g.replacement {
                            replacement_ranges.insert(i, range.clone());
                        }
                        range
                    };
                    previous = Some(along(g.end));
                    glyphs.push(TextGlyph {
                        bytes: span,
                        quad: g.quad,
                        char_code: g.code,
                        mapped: g.mapped,
                    });
                }
                start = end;
            }
        }
        glyphs.sort_by_key(|g| g.bytes.start);
        Ok(TextLayer {
            revision,
            page,
            kind,
            text,
            glyphs,
            result_budget,
        })
    }
}
impl PdfDocument {
    pub fn text_layer(&self, index: usize, cancel: &AtomicBool) -> io::Result<TextLayer> {
        let _slot = self.acquire_decode(cancel)?;
        let info = self.page(index)?;
        crate::tiles::guard_content(self, index, 1.0, 0, cancel)?;
        let page = self
            .syntax
            .pages()
            .get(index)
            .ok_or_else(|| invalid("missing PDF interpreter page"))?;
        let crop = info.geometry.effective_crop()?;
        let bbox = KRect::new(crop.x, crop.y, crop.x + crop.width, crop.y + crop.height);
        let font_warning = Arc::new(AtomicBool::new(false));
        let warnings = font_warning.clone();
        let mut settings = InterpreterSettings {
            render_content: RenderContent::PAGE,
            warning_sink: Arc::new(move |w| {
                if matches!(w, InterpreterWarning::UnsupportedFont) {
                    warnings.store(true, Ordering::Relaxed);
                }
            }),
            ..Default::default()
        };
        crate::fonts::install_fallback(&mut settings);
        let cache = InterpreterCache::new();
        let mut context = Context::new(Affine::IDENTITY, bbox, &cache, page.xref(), settings);
        let mut device = Collector {
            input: vec![],
            budget: self.limits.max_glyphs,
            chars_left: self.limits.max_decoded_bytes,
            cancel,
            error: None,
            images: false,
            paths: false,
            missing: false,
            last_fill: None,
            marked: vec![],
            replacements: vec![],
        };
        // A malformed font or page may fail inside a third-party decoder. Discard
        // this page's private cache and collector together on failure.
        catch_unwind(AssertUnwindSafe(|| {
            hayro_interpret::interpret_page(page, &mut context, &mut device);
        }))
        .map_err(|_| invalid("PDF text interpreter failed on page content or font data"))?;
        device.finish(
            self.revision(),
            info.id,
            font_warning.load(Ordering::Relaxed),
            self.limits.max_decoded_bytes,
        )
    }
    pub fn visit_text_hits(
        &self,
        needle: &str,
        cancel: &AtomicBool,
        mut sink: impl FnMut(TextHit) -> io::Result<()>,
    ) -> io::Result<()> {
        if needle.is_empty() {
            return Err(invalid("empty PDF text search"));
        }
        for index in 0..self.pages.len() {
            self.text_layer(index, cancel)?
                .visit_hits(needle, cancel, &mut sink)?;
        }
        Ok(())
    }
    pub fn search_text(&self, needle: &str, cancel: &AtomicBool) -> io::Result<Vec<TextHit>> {
        let mut hits = vec![];
        let mut remaining = self.limits.max_decoded_bytes;
        self.visit_text_hits(needle, cancel, |hit| {
            hit.charge(&mut remaining)?;
            hits.push(hit);
            Ok(())
        })?;
        Ok(hits)
    }
}
