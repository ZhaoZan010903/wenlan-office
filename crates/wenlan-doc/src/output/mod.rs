//! Native searchable PDF. Font and PDF implementation types stay behind this boundary.
mod spool;
pub mod word;
use crate::shaping::FontBook;
use krilla::{
    Document,
    action::{Action, LinkAction},
    annotation::{Annotation, LinkAnnotation, Target},
    color::rgb,
    destination::XyzDestination,
    geom::{PathBuilder, Point as KPoint, Rect as KRect, Size, Transform as KTransform},
    image::Image,
    num::NormalizedF32,
    outline::{Outline, OutlineNode},
    page::PageSettings,
    paint::{Fill, FillRule, Stroke},
    text::{Font, GlyphId, KrillaGlyph},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{self, Write},
    ops::Range,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use wenlan_model::{
    Validate,
    drawing::{self, DisplayList, DrawCommand, PathElement, Rect, Theme},
    id::AssetId,
};
pub use word::{ExportBlock, ExportRun, parse_markdown_blocks};
#[derive(Clone, Debug)]
pub struct Link {
    pub bounds: Rect,
    pub uri: String,
}
#[derive(Clone, Debug)]
pub struct Bookmark {
    pub title: String,
    pub page: usize,
    pub x: f64,
    pub y: f64,
}
#[derive(Clone, Debug)]
pub struct Page {
    pub display: DisplayList,
    pub links: Vec<Link>,
}
pub struct ExportOptions {
    pub revision: u64,
    pub selection: Option<Range<usize>>,
    pub budget_bytes: usize,
    pub max_page_bytes: usize,
    pub theme: Theme,
    pub images: BTreeMap<AssetId, Arc<Vec<u8>>>,
}
impl ExportOptions {
    pub fn new(revision: u64) -> Self {
        Self {
            revision,
            selection: None,
            budget_bytes: 64 << 20,
            max_page_bytes: 128 << 20,
            theme: Theme::corporate_clean_light(),
            images: BTreeMap::new(),
        }
    }
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum ExportPath {
    Regular,
    Spool,
}
#[derive(Debug)]
pub struct ExportReport {
    pub path: ExportPath,
    pub pages: usize,
    pub bytes: u64,
}
fn invalid(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}
pub(super) fn guard(o: &ExportOptions, r: &AtomicU64, c: &AtomicBool) -> io::Result<()> {
    if c.load(Ordering::Acquire) || r.load(Ordering::Acquire) != o.revision {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "export cancelled or superseded by another revision",
        ))
    } else {
        Ok(())
    }
}
fn size_estimate(pages: &[Page], fonts: &FontBook, o: &ExportOptions) -> io::Result<usize> {
    let mut n = 8192usize;
    let mut faces = HashSet::new();
    let mut images = HashSet::new();
    for p in pages {
        n = n.saturating_add(16384);
        for link in &p.links {
            n = n
                .saturating_add(link.uri.len().saturating_mul(4))
                .saturating_add(512);
        }
        for item in &p.display.items {
            let bytes = match &item.command {
                DrawCommand::Path(p) => p.path.elements.len().saturating_mul(240),
                DrawCommand::Clip(p) => p.elements.len().saturating_mul(240),
                DrawCommand::Glyphs(r) => {
                    if faces.insert((r.font, r.face_index)) {
                        n = n.saturating_add(
                            fonts
                                .get(r.font, r.face_index)
                                .ok_or_else(|| invalid("unbound font face"))?
                                .bytes()
                                .len(),
                        );
                    }
                    r.glyphs
                        .len()
                        .saturating_mul(128)
                        .saturating_add(r.text.len().saturating_mul(2))
                }
                DrawCommand::Image(i) => {
                    if images.insert(i.asset) {
                        spool::image_work_bytes(
                            o.images
                                .get(&i.asset)
                                .ok_or_else(|| invalid("unbound image"))?,
                        )?
                    } else {
                        64
                    }
                }
                _ => 64,
            };
            n = n.saturating_add(bytes);
        }
    }
    Ok(n)
}
pub fn export(
    pages: &[Page],
    fonts: &FontBook,
    bookmarks: &[Bookmark],
    options: &ExportOptions,
    revision: &AtomicU64,
    cancel: &AtomicBool,
    destination: &Path,
) -> io::Result<ExportReport> {
    guard(options, revision, cancel)?;
    let range = options.selection.clone().unwrap_or(0..pages.len());
    let selected = pages
        .get(range.clone())
        .filter(|p| !p.is_empty())
        .ok_or_else(|| invalid("empty or invalid export page range"))?;
    for page in selected {
        guard(options, revision, cancel)?;
        if size_estimate(std::slice::from_ref(page), fonts, options)? > options.max_page_bytes {
            return Err(invalid("single page exceeds export working-set budget"));
        }
    }
    let marks = bookmarks
        .iter()
        .filter(|b| range.contains(&b.page))
        .map(|b| Bookmark {
            page: b.page - range.start,
            ..b.clone()
        })
        .collect::<Vec<_>>();
    let mark_bytes = marks.iter().fold(0usize, |n, b| {
        n.saturating_add(b.title.len().saturating_mul(6))
            .saturating_add(512)
    });
    let dir = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let mode = if size_estimate(selected, fonts, options)?.saturating_add(mark_bytes)
        > options.budget_bytes
    {
        spool::write(
            tmp.as_file_mut(),
            selected,
            fonts,
            &marks,
            options,
            revision,
            cancel,
        )?;
        ExportPath::Spool
    } else {
        let bytes = render(selected, fonts, &marks, options, revision, cancel)?;
        tmp.write_all(&bytes)?;
        ExportPath::Regular
    };
    tmp.as_file().sync_all()?;
    let bytes = tmp.as_file().metadata()?.len();
    guard(options, revision, cancel)?;
    tmp.persist(destination).map_err(|e| e.error)?;
    Ok(ExportReport {
        path: mode,
        pages: selected.len(),
        bytes,
    })
}
fn convert_path(p: &drawing::Path) -> io::Result<krilla::geom::Path> {
    let mut b = PathBuilder::new();
    for v in &p.elements {
        match v {
            PathElement::Move(p) => b.move_to(p.x as f32, p.y as f32),
            PathElement::Line(p) => b.line_to(p.x as f32, p.y as f32),
            PathElement::Quad { control, to } => {
                b.quad_to(control.x as f32, control.y as f32, to.x as f32, to.y as f32)
            }
            PathElement::Cubic {
                control1: a,
                control2: b2,
                to,
            } => b.cubic_to(
                a.x as f32,
                a.y as f32,
                b2.x as f32,
                b2.y as f32,
                to.x as f32,
                to.y as f32,
            ),
            PathElement::Close => b.close(),
        }
    }
    b.finish().ok_or_else(|| invalid("invalid vector path"))
}
fn fill(p: drawing::Paint, theme: &Theme, rule: FillRule) -> Fill {
    let c = p.resolve(theme);
    Fill {
        paint: rgb::Color::new(c.r, c.g, c.b).into(),
        opacity: NormalizedF32::new(f32::from(c.a) / 255.).unwrap_or(NormalizedF32::ONE),
        rule,
    }
}
fn rule(r: drawing::FillRule) -> FillRule {
    match r {
        drawing::FillRule::NonZero => FillRule::NonZero,
        drawing::FillRule::EvenOdd => FillRule::EvenOdd,
    }
}
pub(super) fn render(
    pages: &[Page],
    fonts: &FontBook,
    marks: &[Bookmark],
    o: &ExportOptions,
    revision: &AtomicU64,
    cancel: &AtomicBool,
) -> io::Result<Vec<u8>> {
    let mut doc = Document::new();
    let mut faces = HashMap::new();
    let mut images = HashMap::new();
    for p in pages {
        guard(o, revision, cancel)?;
        p.display.validate().map_err(invalid)?;
        let r = p.display.page;
        let settings = PageSettings::from_wh(r.width as f32, r.height as f32)
            .ok_or_else(|| invalid("invalid PDF page extent"))?;
        let mut page = doc.start_page_with(settings);
        for link in &p.links {
            let b = link.bounds;
            let rect = KRect::from_xywh(
                (b.x - r.x) as f32,
                (b.y - r.y) as f32,
                b.width as f32,
                b.height as f32,
            )
            .ok_or_else(|| invalid("invalid link rectangle"))?;
            page.add_annotation(Annotation::new_link(
                LinkAnnotation::new(
                    rect,
                    Target::Action(Action::Link(LinkAction::new(link.uri.clone()))),
                ),
                None,
            ));
        }
        let mut s = page.surface();
        let mut frames = Vec::new();
        let mut pushes = 0;
        s.push_transform(&KTransform::from_translate(-r.x as f32, -r.y as f32));
        // Balance graphics state even when a source resource is unavailable.
        let replay = (|| -> io::Result<()> {
            for it in &p.display.items {
                guard(o, revision, cancel)?;
                match &it.command {
                    DrawCommand::Save => frames.push(pushes),
                    DrawCommand::Restore => {
                        let target = frames.pop().ok_or_else(|| invalid("unbalanced restore"))?;
                        while pushes > target {
                            s.pop();
                            pushes -= 1;
                        }
                    }
                    DrawCommand::Transform(t) => {
                        s.push_transform(&KTransform::from_row(
                            t.a as f32, t.b as f32, t.c as f32, t.d as f32, t.e as f32, t.f as f32,
                        ));
                        pushes += 1;
                    }
                    DrawCommand::Clip(p) => {
                        s.push_clip_path(&convert_path(p)?, &rule(p.rule));
                        pushes += 1;
                    }
                    DrawCommand::Path(p) => {
                        s.set_fill(p.fill.map(|v| fill(v, &o.theme, rule(p.path.rule))));
                        s.set_stroke(p.stroke.as_ref().map(|v| {
                            let f = fill(v.paint, &o.theme, FillRule::NonZero);
                            Stroke {
                                paint: f.paint,
                                opacity: f.opacity,
                                width: v.width as f32,
                                ..Default::default()
                            }
                        }));
                        s.draw_path(&convert_path(&p.path)?);
                    }
                    DrawCommand::Glyphs(r) => {
                        let key = (r.font, r.face_index);
                        if let std::collections::hash_map::Entry::Vacant(e) = faces.entry(key) {
                            let data = fonts
                                .get(r.font, r.face_index)
                                .ok_or_else(|| invalid("missing layout font"))?;
                            e.insert(
                                Font::new(data.data.clone().into(), r.face_index)
                                    .ok_or_else(|| invalid("unsupported font face"))?,
                            );
                        }
                        let size = r.size_pt;
                        let origin = r.glyphs[0].position;
                        let mut cursor = origin.x;
                        let mut glyphs = Vec::with_capacity(r.glyphs.len());
                        for g in &r.glyphs {
                            glyphs.push(KrillaGlyph::new(
                                GlyphId::new(g.glyph_id),
                                (g.advance.x / size) as f32,
                                ((g.position.x - cursor) / size) as f32,
                                ((origin.y - g.position.y) / size) as f32,
                                0.,
                                g.cluster_start as usize..g.cluster_end as usize,
                                None,
                            ));
                            cursor += g.advance.x;
                        }
                        s.set_stroke(None);
                        s.set_fill(Some(fill(r.paint, &o.theme, FillRule::NonZero)));
                        s.draw_glyphs(
                            KPoint::from_xy(origin.x as f32, origin.y as f32),
                            &glyphs,
                            faces[&key].clone(),
                            &r.text,
                            size as f32,
                            false,
                        );
                    }
                    DrawCommand::Image(i) => {
                        let dest = i.destination;
                        if let std::collections::hash_map::Entry::Vacant(e) = images.entry(i.asset)
                        {
                            let bytes = o
                                .images
                                .get(&i.asset)
                                .ok_or_else(|| invalid("missing image resource"))?
                                .clone();
                            let img = if bytes.starts_with(b"\x89PNG") {
                                Image::from_png(bytes.into(), true)
                            } else {
                                Image::from_jpeg(bytes.into(), true)
                            }
                            .map_err(invalid)?;
                            e.insert(img);
                        }
                        let size = Size::from_wh(dest.width as f32, dest.height as f32)
                            .ok_or_else(|| invalid("invalid image extent"))?;
                        s.push_transform(&KTransform::from_translate(dest.x as f32, dest.y as f32));
                        s.draw_image(images[&i.asset].clone(), size);
                        s.pop();
                    }
                }
            }
            Ok(())
        })();
        for _ in 0..=pushes {
            s.pop();
        }
        s.finish();
        page.finish();
        replay?;
    }
    if !marks.is_empty() {
        let mut outline = Outline::new();
        for mark in marks {
            outline.push_child(OutlineNode::new(
                mark.title.clone(),
                XyzDestination::new(mark.page, KPoint::from_xy(mark.x as f32, mark.y as f32)),
            ));
        }
        doc.set_outline(outline);
    }
    guard(o, revision, cancel)?;
    doc.finish()
        .map_err(|e| invalid(format!("PDF serialization: {e:?}")))
}
