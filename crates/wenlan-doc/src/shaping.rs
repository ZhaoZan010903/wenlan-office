//! All layout coordinates returned here are device-independent pixels at 96 DPI.
//! Display-list adapters convert geometry to points exactly once.
mod tabs;
use fontique::{Collection, CollectionOptions, SourceCache};
use parley::{
    Affinity, Cursor, FontContext, FontStack, FontStyle, FontWeight, Layout, LayoutContext,
    PositionedLayoutItem, StyleProperty,
};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, io, ops::Range, sync::Arc};
use wenlan_model::{
    drawing::{ColorToken, GlyphRun, Paint, Point, PositionedGlyph, Rect},
    id::AssetId,
};

#[derive(Clone, Debug)]
pub struct TextStyle {
    pub size_pt: f64,
    pub family: String,
    pub paint: Paint,
    pub bold: bool,
    pub italic: bool,
}
impl Default for TextStyle {
    fn default() -> Self {
        Self {
            size_pt: 11.,
            family: "'Microsoft YaHei', 'Noto Sans CJK SC', 'DejaVu Sans', sans-serif".into(),
            paint: Paint::Theme(ColorToken::Text),
            bold: false,
            italic: false,
        }
    }
}
#[derive(Clone)]
pub struct FontFace {
    pub data: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub face_index: u32,
}
impl FontFace {
    pub fn bytes(&self) -> &[u8] {
        self.data.as_ref().as_ref()
    }
}

#[derive(Default, Clone)]
pub struct FontBook {
    faces: HashMap<(AssetId, u32), FontFace>,
}
impl FontBook {
    pub fn get(&self, font: AssetId, face: u32) -> Option<&FontFace> {
        self.faces.get(&(font, face))
    }
    pub fn len(&self) -> usize {
        self.faces.len()
    }
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }
}
#[derive(Clone, Debug)]
pub struct ShapedLine {
    pub range: Range<usize>,
    pub width: f64,
    pub height: f64,
    pub baseline: f64,
    pub runs: Vec<GlyphRun>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingGlyph {
    pub range: Range<usize>,
    pub font: AssetId,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub utf8: usize,
    pub utf16: usize,
    pub upstream: bool,
}
pub struct ShapedParagraph {
    pub lines: Vec<ShapedLine>,
    pub missing: Vec<MissingGlyph>,
    fragments: Vec<Fragment>,
    offsets: Vec<(usize, usize)>,
}
struct Fragment {
    bytes: Range<usize>,
    rect: Rect,
    layout: Layout<usize>,
}
impl ShapedParagraph {
    fn offset(&self, byte: usize) -> (usize, usize) {
        self.offsets[self
            .offsets
            .partition_point(|&(b, _)| b <= byte)
            .saturating_sub(1)]
    }
    pub fn hit(&self, x: f64, y: f64) -> Hit {
        let f = self
            .fragments
            .iter()
            .min_by(|a, b| {
                let dist = |r: Rect| {
                    (x.clamp(r.x, r.x + r.width) - x).hypot(y.clamp(r.y, r.y + r.height) - y)
                };
                dist(a.rect).total_cmp(&dist(b.rect))
            })
            .expect("at least one text layout");
        let c = Cursor::from_point(&f.layout, (x - f.rect.x) as f32, (y - f.rect.y) as f32);
        let (utf8, utf16) = self.offset(f.bytes.start + c.index());
        Hit {
            utf8,
            utf16,
            upstream: c.affinity() == Affinity::Upstream,
        }
    }
    pub fn caret(&self, byte: usize, upstream: bool) -> Rect {
        let byte = self.offset(byte).0;
        let idx = self.fragments.partition_point(|f| {
            if upstream {
                f.bytes.end < byte
            } else {
                f.bytes.end <= byte
            }
        });
        let f = &self.fragments[idx.min(self.fragments.len() - 1)];
        let c = Cursor::from_byte_index(
            &f.layout,
            byte.saturating_sub(f.bytes.start).min(f.bytes.len()),
            if upstream {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            },
        );
        let r = c.geometry(&f.layout, 1.);
        Rect {
            x: r.x0 + f.rect.x,
            y: r.y0 + f.rect.y,
            width: r.width(),
            height: r.height(),
        }
    }
    pub fn utf16_to_utf8(&self, units: usize, trailing: bool) -> usize {
        let idx = self.offsets.partition_point(|&(_, u)| u < units);
        let pair = self.offsets[idx.min(self.offsets.len() - 1)];
        if pair.1 == units || trailing || idx == 0 || idx == self.offsets.len() {
            pair.0
        } else {
            self.offsets[idx - 1].0
        }
    }
}

pub struct Shaper {
    fonts: FontContext,
    context: LayoutContext<usize>,
    book: FontBook,
    ids: HashMap<u64, AssetId>,
}
impl Default for Shaper {
    fn default() -> Self {
        Self::new()
    }
}
impl Shaper {
    pub fn new() -> Self {
        Self::with_system_fonts(true)
    }
    pub fn with_system_fonts(system_fonts: bool) -> Self {
        Self {
            fonts: FontContext {
                collection: Collection::new(CollectionOptions {
                    system_fonts,
                    shared: false,
                }),
                source_cache: SourceCache::default(),
            },
            context: LayoutContext::new(),
            book: FontBook::default(),
            ids: HashMap::new(),
        }
    }
    pub fn register_font(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        let families = self.fonts.collection.register_fonts(bytes.into(), None);
        if families.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "no valid font faces",
            ));
        }
        Ok(())
    }
    pub fn fonts(&self) -> &FontBook {
        &self.book
    }
    pub fn shape(
        &mut self,
        text: &str,
        style: &TextStyle,
        width_dip: Option<f64>,
    ) -> io::Result<ShapedParagraph> {
        self.shape_rich(text, style, &[], width_dip)
    }
    /// All ranges are UTF-8 byte offsets in one paragraph. A single line breaker handles
    /// inline style transitions, punctuation, ligatures and bidirectional run ordering.
    pub fn shape_rich(
        &mut self,
        text: &str,
        style: &TextStyle,
        spans: &[(Range<usize>, TextStyle)],
        width_dip: Option<f64>,
    ) -> io::Result<ShapedParagraph> {
        if text.len() > u32::MAX as usize
            || !(0.01..=65536.).contains(&style.size_pt)
            || width_dip.is_some_and(|v| !v.is_finite() || v <= 0. || v > f64::from(f32::MAX))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid shaping extent",
            ));
        }
        let mut b = self
            .context
            .ranged_builder(&mut self.fonts, text, 1., false);
        b.push_default(StyleProperty::FontStack(FontStack::Source(
            style.family.as_str().into(),
        )));
        b.push_default(StyleProperty::FontSize((style.size_pt * 4. / 3.) as f32));
        if style.bold {
            b.push_default(StyleProperty::FontWeight(FontWeight::BOLD));
        }
        if style.italic {
            b.push_default(StyleProperty::FontStyle(FontStyle::Italic));
        }
        for (i, (range, span)) in spans.iter().enumerate() {
            if text.get(range.clone()).is_none() || !(0.01..=65536.).contains(&span.size_pt) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid attributed text range or size",
                ));
            }
            b.push(
                StyleProperty::FontStack(FontStack::Source(span.family.as_str().into())),
                range.clone(),
            );
            b.push(
                StyleProperty::FontSize((span.size_pt * 4. / 3.) as f32),
                range.clone(),
            );
            b.push(
                StyleProperty::FontWeight(if span.bold {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                }),
                range.clone(),
            );
            b.push(
                StyleProperty::FontStyle(if span.italic {
                    FontStyle::Italic
                } else {
                    FontStyle::Normal
                }),
                range.clone(),
            );
            b.push(StyleProperty::Brush(i + 1), range.clone());
        }
        let mut layout = b.build(text);
        layout.break_all_lines(width_dip.map(|x| x as f32));
        let mut lines = Vec::new();
        let mut missing = Vec::new();
        for line in layout.lines() {
            let m = line.metrics();
            let mut runs = Vec::new();
            let mut previous = None;
            let mut consumed = 0;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(gr) = item else {
                    continue;
                };
                let run = gr.run();
                if previous != Some(run.index()) {
                    previous = Some(run.index());
                    consumed = 0;
                }
                let mut clusters: Vec<(Range<usize>, usize)> = Vec::new();
                for c in run.visual_clusters() {
                    let range = c.text_range();
                    if c.is_ligature_continuation()
                        && let Some((prev, _)) = clusters.last_mut()
                    {
                        prev.start = prev.start.min(range.start);
                        prev.end = prev.end.max(range.end);
                    } else {
                        clusters.push((range, c.glyphs().count()));
                    }
                }
                let ranges = clusters
                    .into_iter()
                    .flat_map(|(r, n)| std::iter::repeat_n(r, n))
                    .skip(consumed);
                let (data, blob) = run.font().data.clone().into_raw_parts();
                let font = *self.ids.entry(blob).or_insert_with(|| {
                    let hash = Sha256::digest(data.as_ref().as_ref());
                    let mut bytes = [0; 16];
                    bytes.copy_from_slice(&hash[..16]);
                    AssetId::from_u128(u128::from_be_bytes(bytes).max(1))
                        .expect("nonzero fingerprint")
                });
                let face_index = run.font().index;
                self.book
                    .faces
                    .entry((font, face_index))
                    .or_insert_with(|| FontFace { data, face_index });
                let mut glyphs = Vec::new();
                let mut start = text.len();
                let mut end = 0;
                for (g, r) in gr.positioned_glyphs().zip(ranges) {
                    consumed += 1;
                    if r.is_empty() || text.get(r.clone()).is_none() {
                        continue;
                    }
                    if g.id == 0 {
                        missing.push(MissingGlyph {
                            range: r.clone(),
                            font,
                        })
                    }
                    start = start.min(r.start);
                    end = end.max(r.end);
                    glyphs.push(PositionedGlyph {
                        glyph_id: g.id,
                        position: Point {
                            x: g.x.into(),
                            y: (g.y - m.min_coord).into(),
                        },
                        advance: Point {
                            x: g.advance.into(),
                            y: 0.,
                        },
                        cluster_start: r.start as u32,
                        cluster_end: r.end as u32,
                    });
                }
                if !glyphs.is_empty() {
                    for g in &mut glyphs {
                        g.cluster_start -= start as u32;
                        g.cluster_end -= start as u32;
                    }
                    let paint = gr
                        .style()
                        .brush
                        .checked_sub(1)
                        .map_or(style.paint, |i| spans[i].1.paint);
                    runs.push(GlyphRun {
                        font,
                        face_index,
                        size_pt: f64::from(run.font_size()) * 0.75,
                        text: text[start..end].into(),
                        glyphs,
                        paint,
                    });
                }
            }
            lines.push(ShapedLine {
                // Parley measures an empty paragraph with a synthetic space.
                // Source offsets still refer to the original zero-byte string.
                range: if text.is_empty() {
                    0..0
                } else {
                    line.text_range()
                },
                width: m.advance.into(),
                height: (m.max_coord - m.min_coord).into(),
                baseline: (m.baseline - m.min_coord).into(),
                runs,
            });
        }
        let mut utf16 = 0;
        let mut offsets = Vec::with_capacity(text.chars().count() + 1);
        for (b, c) in text.char_indices() {
            offsets.push((b, utf16));
            utf16 += c.len_utf16();
        }
        offsets.push((text.len(), utf16));
        let rect = Rect {
            x: 0.,
            y: 0.,
            width: layout.full_width().into(),
            height: layout.height().into(),
        };
        Ok(ShapedParagraph {
            lines,
            missing,
            fragments: vec![Fragment {
                bytes: 0..text.len(),
                rect,
                layout,
            }],
            offsets,
        })
    }
}
