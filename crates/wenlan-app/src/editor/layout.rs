mod acp;
use super::{Box2, Direction, Mark, Span, ceil, floor, units};
use acp::AcpTable;
use parley::{
    Affinity, BoundingBox, Cursor, FontContext, FontStack, FontStyle, FontWeight, Layout,
    LayoutContext, LineHeight, PositionedLayoutItem, Selection, StyleProperty,
};
use std::{ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
use wenlan_model::id::AssetId;
pub(crate) type StyledRange = (Range<usize>, wenlan_doc::pagination::RunStyle);

#[derive(Clone, Debug)]
pub struct Glyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub cluster: Range<usize>,
}
#[derive(Clone)]
pub struct TextRun {
    pub font_id: AssetId,
    pub font: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub face_index: u32,
    pub font_size: f32,
    pub glyphs: Vec<Glyph>,
}
#[derive(Clone)]
pub struct TextScene {
    pub text: String,
    pub runs: Vec<TextRun>,
    pub caret: Box2,
    pub selection: Vec<Box2>,
    pub preedit: Vec<Box2>,
    pub width: f32,
    pub height: f32,
    pub lines: usize,
    pub preedit_bytes: Option<Range<usize>>,
    pub(crate) styles: Vec<StyledRange>,
    layout: Arc<Layout<()>>,
    acp: Arc<AcpTable>,
    span: Span,
}
fn geometry(b: BoundingBox) -> Box2 {
    Box2 {
        x: b.x0 as f32,
        y: b.y0 as f32,
        width: b.width() as f32,
        height: b.height() as f32,
    }
}
fn cursor(layout: &Layout<()>, mark: Mark) -> Cursor {
    Cursor::from_byte_index(
        layout,
        mark.byte,
        if mark.upstream {
            Affinity::Upstream
        } else {
            Affinity::Downstream
        },
    )
}
fn mark(text: &str, cursor: Cursor) -> Mark {
    let upstream = cursor.affinity() == Affinity::Upstream;
    let i = cursor.index().min(text.len());
    Mark {
        byte: if upstream {
            ceil(text, i)
        } else {
            floor(text, i)
        },
        upstream,
    }
}
fn boxes(layout: &Layout<()>, s: Span) -> Vec<Box2> {
    Selection::new(cursor(layout, s.anchor), cursor(layout, s.focus))
        .geometry(layout)
        .into_iter()
        .map(|(rect, _)| geometry(rect))
        .collect()
}
struct CachedLayout {
    text: String,
    width: f32,
    size: f32,
    styles: Vec<StyledRange>,
    layout: Arc<Layout<()>>,
    acp: Arc<AcpTable>,
}
pub struct TextEngine {
    fonts: FontContext,
    context: LayoutContext<()>,
    // A document editor and a formula editor can retain their layouts at the same time.
    cache: Vec<CachedLayout>,
}
impl TextEngine {
    pub fn new() -> Self {
        Self {
            fonts: FontContext {
                collection: fontique::Collection::new(fontique::CollectionOptions {
                    system_fonts: true,
                    shared: false,
                }),
                source_cache: fontique::SourceCache::default(),
            },
            context: LayoutContext::new(),
            cache: Vec::new(),
        }
    }
    fn layout(
        &mut self,
        text: &str,
        width: f32,
        size: f32,
        styles: &[StyledRange],
    ) -> (Arc<Layout<()>>, Arc<AcpTable>) {
        if let Some(i) = self.cache.iter().position(|c| {
            c.text == text && c.width == width && c.size == size && c.styles == styles
        }) {
            let item = self.cache.remove(i);
            let found = (item.layout.clone(), item.acp.clone());
            self.cache.push(item);
            return found;
        }
        let mut builder = self
            .context
            .ranged_builder(&mut self.fonts, text, 1., false);
        builder.push_default(StyleProperty::FontStack(FontStack::Source("'Segoe UI', 'Microsoft YaHei UI', 'Microsoft YaHei', 'Noto Sans CJK SC', 'Segoe UI Emoji', sans-serif".into())));
        builder.push_default(StyleProperty::FontSize(size));
        builder.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
            if styles.is_empty() { 1.45 } else { 1.15 },
        )));
        for (range, style) in styles {
            if let Some(family) = &style.family {
                builder.push(
                    StyleProperty::FontStack(FontStack::Source(family.as_str().into())),
                    range.clone(),
                );
            }
            if let Some(points) = style.size_half_points {
                builder.push(
                    StyleProperty::FontSize(f32::from(points) * size / 22.),
                    range.clone(),
                );
            }
            if style.bold {
                builder.push(StyleProperty::FontWeight(FontWeight::BOLD), range.clone());
            }
            if style.italic {
                builder.push(StyleProperty::FontStyle(FontStyle::Italic), range.clone());
            }
        }
        for (start, g) in text.grapheme_indices(true) {
            if g.chars()
                .any(|c| matches!(c, '\u{1F000}'..='\u{1FAFF}' | '\u{FE0F}'))
            {
                builder.push(
                    StyleProperty::FontStack(FontStack::Source(
                        "'Segoe UI Emoji','Apple Color Emoji','Noto Color Emoji',sans-serif".into(),
                    )),
                    start..start + g.len(),
                );
            }
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(Some(width));
        let layout = Arc::new(layout);
        if self.cache.len() == 2 {
            self.cache.remove(0);
        }
        let acp = Arc::new(AcpTable::build(text, &layout));
        self.cache.push(CachedLayout {
            text: text.into(),
            width,
            size,
            styles: styles.to_vec(),
            layout: layout.clone(),
            acp: acp.clone(),
        });
        (layout, acp)
    }
    pub(super) fn scene(
        &mut self,
        text: String,
        span: Span,
        composition: Option<Range<usize>>,
        width: f32,
        size: f32,
        styles: Vec<StyledRange>,
    ) -> TextScene {
        let width = if width.is_finite() { width.max(1.) } else { 1. };
        let size = if size.is_finite() { size.max(1.) } else { 16. };
        let (layout, acp) = self.layout(&text, width, size, &styles);
        let mut runs = vec![];
        for line in layout.lines() {
            let mut previous = None;
            let mut consumed = 0usize;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(g) = item else {
                    continue;
                };
                let run = g.run();
                if previous != Some(run.index()) {
                    consumed = 0;
                    previous = Some(run.index());
                }
                let clusters = run
                    .visual_clusters()
                    .flat_map(|c| {
                        let range = c.text_range();
                        std::iter::repeat_n(range, c.glyphs().count())
                    })
                    .skip(consumed);
                let mut glyphs = vec![];
                for (glyph, cluster) in g.positioned_glyphs().zip(clusters) {
                    consumed += 1;
                    // Parley shapes a sentinel for the empty line. Its caret metrics
                    // are useful, but it has no corresponding source or visible ink.
                    if cluster.is_empty() || text.get(cluster.clone()).is_none() {
                        continue;
                    }
                    glyphs.push(Glyph {
                        id: glyph.id,
                        x: glyph.x,
                        y: glyph.y,
                        advance: glyph.advance,
                        cluster,
                    });
                }
                if glyphs.is_empty() {
                    continue;
                }
                let (bytes, id) = run.font().data.clone().into_raw_parts();
                let font_id = AssetId::from_u128((0x574C464F4E54_u128 << 64) | u128::from(id))
                    .expect("font resource namespace");
                runs.push(TextRun {
                    font_id,
                    font: bytes,
                    face_index: run.font().index,
                    font_size: run.font_size(),
                    glyphs,
                });
            }
        }
        let caret = geometry(cursor(&layout, span.focus).geometry(&layout, 1.));
        let selection = if span.range().is_empty() {
            vec![]
        } else {
            boxes(&layout, span)
        };
        let preedit = composition
            .as_ref()
            .map(|r| {
                boxes(
                    &layout,
                    Span {
                        anchor: Mark {
                            byte: r.start,
                            upstream: false,
                        },
                        focus: Mark {
                            byte: r.end,
                            upstream: true,
                        },
                    },
                )
            })
            .unwrap_or_default();
        let lines = layout.lines().count();
        let height = layout.height();
        TextScene {
            text,
            styles,
            runs,
            caret,
            selection,
            preedit,
            width,
            height,
            lines,
            preedit_bytes: composition,
            layout,
            acp,
            span,
        }
    }
}
impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}
impl TextScene {
    pub(crate) fn boxes_for_bytes(&self, range: &Range<usize>) -> Vec<Box2> {
        if range.is_empty() || self.text.get(range.clone()).is_none() {
            return vec![];
        }
        boxes(
            &self.layout,
            Span {
                anchor: Mark {
                    byte: range.start,
                    upstream: false,
                },
                focus: Mark {
                    byte: range.end,
                    upstream: true,
                },
            },
        )
    }
    pub fn active_at_start(&self) -> bool {
        self.span.focus.byte < self.span.anchor.byte
    }
    pub fn display_text(&self) -> &str {
        &self.text
    }
    pub fn hit(&self, x: f32, y: f32) -> usize {
        self.hit_mark(x, y).byte
    }
    pub(super) fn hit_mark(&self, x: f32, y: f32) -> Mark {
        mark(&self.text, Cursor::from_point(&self.layout, x, y))
    }
    pub fn acp_at(&self, x: f32, y: f32) -> usize {
        units(&self.text, self.hit(x, y))
    }
    pub fn utf16_selection(&self) -> Range<usize> {
        let r = self.span.range();
        units(&self.text, r.start)..units(&self.text, r.end)
    }
    pub fn rect_for_acp(&self, range: Range<usize>) -> Option<Box2> {
        self.acp.rect(range, self.span.focus, self.caret)
    }
    /// One record per extended grapheme in logical order plus a final empty
    /// range for the end insertion point. Shared by accessibility and TSF.
    pub fn acp_geometry(&self) -> impl ExactSizeIterator<Item = (Range<usize>, Box2, Box2)> + '_ {
        self.acp.iter(self.span.focus, self.caret)
    }
    pub(super) fn move_selection(
        &self,
        s: Span,
        d: Direction,
        extend: bool,
        preferred: Option<f32>,
    ) -> (Span, Option<f32>) {
        let layout = &*self.layout;
        let cur = cursor(layout, s.focus);
        let selection = Selection::new(cursor(layout, s.anchor), cur);
        let (target, x) = match d {
            Direction::Left => (selection.previous_visual(layout, extend).focus(), None),
            Direction::Right => (selection.next_visual(layout, extend).focus(), None),
            Direction::Home => (selection.line_start(layout, extend).focus(), None),
            Direction::End => (selection.line_end(layout, extend).focus(), None),
            Direction::Up | Direction::Down => {
                let x = preferred.unwrap_or(cur.geometry(layout, 1.).x0 as f32);
                let step = if matches!(d, Direction::Up) {
                    selection.previous_line(layout, true)
                } else {
                    selection.next_line(layout, true)
                };
                let target = step.focus();
                let b = target.geometry(layout, 1.);
                let hit = if (b.y0 - cur.geometry(layout, 1.).y0).abs() < 0.01 {
                    target
                } else {
                    Cursor::from_point(layout, x, ((b.y0 + b.y1) / 2.) as f32)
                };
                (hit, Some(x))
            }
        };
        let mut m = mark(&self.text, target);
        // A font may shape an emoji into multiple clusters. Skip internal cursor
        // candidates until the movement reaches an extended grapheme boundary.
        if m.byte == s.focus.byte
            && m.upstream == s.focus.upstream
            && matches!(d, Direction::Left | Direction::Right)
            && target.index() != s.focus.byte
        {
            m.byte = if target.index() < s.focus.byte {
                floor(&self.text, target.index())
            } else {
                ceil(&self.text, target.index())
            };
        }
        (
            Span {
                anchor: if extend { s.anchor } else { m },
                focus: m,
            },
            x,
        )
    }
}
