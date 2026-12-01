//! Projection boundary. Geometry in a DisplayList is in typographic points.
pub mod ppt;
pub mod sources;
use crate::{
    math::MathBox,
    shaping::{ShapedLine, Shaper, TextStyle},
};
pub use sources::txt_viewport;
use std::io;
use wenlan_model::{
    deck::{AutoShape, Deck, ObjectKind},
    document::{BlockContent, Document, TextRun},
    drawing::*,
    id::DocumentId,
};
pub fn line_items(
    line: &ShapedLine,
    x_pt: f64,
    y_pt: f64,
    anchor: Option<SourceAnchor>,
) -> Vec<DrawItem> {
    line.runs
        .iter()
        .cloned()
        .map(|mut r| {
            for g in &mut r.glyphs {
                g.position.x = g.position.x * 0.75 + x_pt;
                g.position.y = g.position.y * 0.75 + y_pt;
                g.advance.x *= 0.75;
                g.advance.y *= 0.75;
            }
            DrawItem {
                command: DrawCommand::Glyphs(r),
                anchor: anchor.clone(),
            }
        })
        .collect()
}
pub fn place_items(out: &mut Vec<DrawItem>, items: &[DrawItem], x: f64, y: f64, scale: f64) {
    out.push(item(DrawCommand::Save));
    out.push(item(DrawCommand::Transform(Transform {
        a: scale,
        b: 0.,
        c: 0.,
        d: scale,
        e: x,
        f: y,
    })));
    out.extend_from_slice(items);
    out.push(item(DrawCommand::Restore));
}
pub fn math_items(b: &MathBox, x: f64, y: f64) -> Vec<DrawItem> {
    // Glyph sizes are already points. Convert them to the coordinates of the inner transform.
    let mut local = b.items.clone();
    for i in &mut local {
        if let DrawCommand::Glyphs(r) = &mut i.command {
            r.size_pt /= 0.75;
        }
    }
    let mut out = vec![];
    place_items(&mut out, &local, x, y, 0.75);
    out
}
fn item(command: DrawCommand) -> DrawItem {
    DrawItem {
        command,
        anchor: None,
    }
}
fn poly(vertices: &[(f64, f64)]) -> Path {
    let mut elements: Vec<_> = vertices
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            if i == 0 {
                PathElement::Move(Point { x, y })
            } else {
                PathElement::Line(Point { x, y })
            }
        })
        .collect();
    elements.push(PathElement::Close);
    Path {
        elements,
        rule: FillRule::NonZero,
    }
}
pub fn rect_path(r: Rect) -> Path {
    poly(&[
        (r.x, r.y),
        (r.x + r.width, r.y),
        (r.x + r.width, r.y + r.height),
        (r.x, r.y + r.height),
    ])
}
fn shape_path(shape: AutoShape, r: Rect) -> Path {
    let (x, y, w, h) = (r.x, r.y, r.width, r.height);
    let at = |u: f64, v: f64| Point {
        x: x + u * w,
        y: y + v * h,
    };
    match shape {
        AutoShape::Ellipse | AutoShape::RoundRectangle => {
            let (rx, ry) = if shape == AutoShape::Ellipse {
                (0.5, 0.5)
            } else {
                (0.15, 0.15)
            };
            let k = 0.5522847498307936;
            let mut e = vec![
                PathElement::Move(at(rx, 0.)),
                PathElement::Line(at(1. - rx, 0.)),
            ];
            for (a, b, c, end) in [
                (
                    (1. - rx + k * rx, 0.),
                    (1., ry - k * ry),
                    (1., ry),
                    (1., 1. - ry),
                ),
                (
                    (1., 1. - ry + k * ry),
                    (1. - rx + k * rx, 1.),
                    (1. - rx, 1.),
                    (rx, 1.),
                ),
                (
                    (rx - k * rx, 1.),
                    (0., 1. - ry + k * ry),
                    (0., 1. - ry),
                    (0., ry),
                ),
                ((0., ry - k * ry), (rx - k * rx, 0.), (rx, 0.), (rx, 0.)),
            ] {
                e.push(PathElement::Cubic {
                    control1: at(a.0, a.1),
                    control2: at(b.0, b.1),
                    to: at(c.0, c.1),
                });
                e.push(PathElement::Line(at(end.0, end.1)));
            }
            e.push(PathElement::Close);
            Path {
                elements: e,
                rule: FillRule::NonZero,
            }
        }
        AutoShape::Diamond => poly(&[
            (x + w / 2., y),
            (x + w, y + h / 2.),
            (x + w / 2., y + h),
            (x, y + h / 2.),
        ]),
        AutoShape::Triangle => poly(&[(x + w / 2., y), (x + w, y + h), (x, y + h)]),
        AutoShape::Arrow => poly(&[
            (x, y + h / 3.),
            (x + w * 0.65, y + h / 3.),
            (x + w * 0.65, y),
            (x + w, y + h / 2.),
            (x + w * 0.65, y + h),
            (x + w * 0.65, y + h * 2. / 3.),
            (x, y + h * 2. / 3.),
        ]),
        AutoShape::Rectangle => rect_path(r),
    }
}
fn path_item(
    p: Path,
    fill: Option<Paint>,
    stroke: Option<Stroke>,
    anchor: Option<SourceAnchor>,
) -> DrawItem {
    DrawItem {
        anchor,
        command: DrawCommand::Path(PaintedPath {
            path: p,
            fill,
            stroke,
        }),
    }
}
pub fn shaped_text(
    list: &mut DisplayList,
    sh: &mut Shaper,
    text: &str,
    style: &TextStyle,
    rect: Rect,
    anchor: Option<SourceAnchor>,
) -> io::Result<f64> {
    let para = sh.shape(text, style, Some(rect.width / 0.75))?;
    let mut y = rect.y;
    for line in &para.lines {
        list.items
            .extend(line_items(line, rect.x, y, anchor.clone()));
        y += line.height * 0.75;
    }
    Ok(y - rect.y)
}
fn run_style(r: &TextRun, size: f64) -> TextStyle {
    let mut s = TextStyle {
        bold: r.bold,
        italic: r.italic,
        size_pt: r
            .size_millipoints
            .map(|v| f64::from(v) / 1000.)
            .unwrap_or(size),
        ..Default::default()
    };
    if let Some(f) = &r.font {
        s.family = f.clone();
    }
    if let Some(p) = r.foreground {
        s.paint = p;
    }
    s
}
/// Shape author-styled runs together so kerning and line breaks span run boundaries.
pub fn rich_text(
    list: &mut DisplayList,
    sh: &mut Shaper,
    runs: &[TextRun],
    r: Rect,
    size: f64,
    anchor: Option<SourceAnchor>,
) -> io::Result<f64> {
    let mut source = String::new();
    let mut spans = Vec::new();
    for run in runs {
        let start = source.len();
        source.push_str(&run.text);
        if !run.text.is_empty() {
            spans.push((start..source.len(), run_style(run, size)));
        }
    }
    let para = sh.shape_rich(
        &source,
        &TextStyle {
            size_pt: size,
            ..Default::default()
        },
        &spans,
        Some(r.width / 0.75),
    )?;
    let mut y = r.y;
    for line in para.lines {
        list.items.extend(line_items(&line, r.x, y, anchor.clone()));
        y += line.height * 0.75;
    }
    Ok(y - r.y)
}
pub fn slide(
    sh: &mut Shaper,
    document: DocumentId,
    deck: &Deck,
    index: usize,
) -> io::Result<DisplayList> {
    let slide = deck
        .slides
        .get(index)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "slide index"))?;
    let master = slide
        .master
        .and_then(|id| deck.masters.iter().find(|m| m.id == id));
    let page = Rect {
        x: 0.,
        y: 0.,
        width: deck.width_pt,
        height: deck.height_pt,
    };
    let mut list = DisplayList {
        page,
        items: vec![],
    };
    if let Some(p) = slide
        .background
        .or_else(|| master.and_then(|m| m.background))
    {
        list.items
            .push(path_item(rect_path(page), Some(p), None, None));
    }
    let placeholder = |kind: &ObjectKind| match kind {
        ObjectKind::Text(
            role @ (wenlan_model::deck::TextRole::Title | wenlan_model::deck::TextRole::Body),
        ) => Some(*role),
        _ => None,
    };
    let inherited = master.into_iter().flat_map(|m| &m.objects).filter(|m| {
        placeholder(&m.kind).is_none_or(|role| {
            !slide
                .objects
                .iter()
                .any(|s| placeholder(&s.kind) == Some(role))
        })
    });
    for ob in inherited.chain(&slide.objects) {
        let parent = placeholder(&ob.kind).and_then(|role| {
            master?
                .objects
                .iter()
                .find(|m| m.id != ob.id && placeholder(&m.kind) == Some(role))
        });
        let fill = ob.fill.or_else(|| parent.and_then(|m| m.fill));
        let a = Some(SourceAnchor::Slide(SlideAnchor {
            document,
            slide: slide.id,
            object: ob.id,
        }));
        let r = ob.bounds;
        list.items.push(item(DrawCommand::Save));
        if ob.rotation_degrees != 0. {
            let (s, c) = ob.rotation_degrees.to_radians().sin_cos();
            let (cx, cy) = (r.x + r.width / 2., r.y + r.height / 2.);
            list.items.push(item(DrawCommand::Transform(Transform {
                a: c,
                b: s,
                c: -s,
                d: c,
                e: cx - c * cx + s * cy,
                f: cy - s * cx - c * cy,
            })));
        }
        match ob.kind {
            ObjectKind::Picture(asset) => list.items.push(DrawItem {
                anchor: a.clone(),
                command: DrawCommand::Image(PlacedImage {
                    asset,
                    destination: r,
                }),
            }),
            ObjectKind::Shape(shape) => list.items.push(path_item(
                shape_path(shape, r),
                ob.fill,
                Some(Stroke {
                    width: 1.,
                    paint: Paint::Theme(ColorToken::Text),
                }),
                a.clone(),
            )),
            ObjectKind::Text(_) => {
                if fill.is_some() {
                    list.items
                        .push(path_item(rect_path(r), fill, None, a.clone()))
                }
            }
        }
        let mut y = r.y;
        for (index, para) in ob.paragraphs.iter().enumerate() {
            let default_run = parent
                .and_then(|m| m.paragraphs.get(index).or_else(|| m.paragraphs.last()))
                .and_then(|p| p.first());
            if let Some(default) = default_run {
                let runs = para
                    .iter()
                    .cloned()
                    .map(|mut r| {
                        r.font = r.font.or_else(|| default.font.clone());
                        r.size_millipoints = r.size_millipoints.or(default.size_millipoints);
                        r.foreground = r.foreground.or(default.foreground);
                        r
                    })
                    .collect::<Vec<_>>();
                y += rich_text(&mut list, sh, &runs, Rect { y, ..r }, 18., a.clone())?;
            } else {
                y += rich_text(&mut list, sh, para, Rect { y, ..r }, 18., a.clone())?;
            }
        }
        list.items.push(item(DrawCommand::Restore));
    }
    Ok(list)
}
pub fn blocks(
    sh: &mut Shaper,
    id: DocumentId,
    doc: &Document,
    visible: std::ops::Range<usize>,
    page: Rect,
) -> io::Result<DisplayList> {
    let mut list = DisplayList {
        page,
        items: vec![],
    };
    let mut y = page.y;
    let start = visible.start;
    let blocks = doc
        .blocks
        .get(visible)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "block window"))?;
    let mut number = 0;
    if let Some(first) = blocks.first()
        && matches!(first.content, BlockContent::Numbered(_))
    {
        number = doc.blocks[..start]
            .iter()
            .rev()
            .take_while(|b| {
                b.parent == first.parent && matches!(b.content, BlockContent::Numbered(_))
            })
            .count();
    }
    let mut last_parent = blocks.first().and_then(|b| b.parent);
    for b in blocks {
        let mut r = Rect { y, ..page };
        let (runs, size) = match &b.content {
            BlockContent::Paragraph(t)
            | BlockContent::Bullet(t)
            | BlockContent::Numbered(t)
            | BlockContent::Quote(t) => (Some(t.as_slice()), 11.),
            BlockContent::Heading(h) => {
                (Some(h.runs.as_slice()), (23. - f64::from(h.level)).max(12.))
            }
            BlockContent::Task(t) => (Some(t.runs.as_slice()), 11.),
            _ => (None, 11.),
        };
        let len = runs.map_or_else(
            || match &b.content {
                BlockContent::Code(c) => c.source.len(),
                BlockContent::Source(s) => s.len(),
                _ => 0,
            },
            |v| v.iter().map(|r| r.text.len()).sum(),
        );
        let anchor = Some(SourceAnchor::Text(TextAnchor {
            document: id,
            block: b.id,
            start: 0,
            end: len as u64,
        }));
        if last_parent != b.parent || !matches!(b.content, BlockContent::Numbered(_)) {
            number = 0;
        }
        last_parent = b.parent;
        let marker = match &b.content {
            BlockContent::Bullet(_) => Some("•".into()),
            BlockContent::Numbered(_) => {
                number += 1;
                Some(format!("{number}."))
            }
            BlockContent::Task(t) => Some(if t.checked { "☑" } else { "☐" }.into()),
            _ => None,
        };
        if let Some(marker) = marker {
            let s = TextStyle {
                size_pt: size,
                ..Default::default()
            };
            let para = sh.shape(&marker, &s, None)?;
            let mut indent = 0.;
            for line in &para.lines {
                list.items.extend(line_items(line, r.x, y, anchor.clone()));
                indent = line.width * 0.75 + 6.;
            }
            if indent < r.width {
                r.x += indent;
                r.width -= indent;
            }
        } else if matches!(b.content, BlockContent::Quote(_)) && r.width > 8. {
            list.items.push(path_item(
                rect_path(Rect {
                    x: r.x,
                    y,
                    width: 2.,
                    height: size * 1.35,
                }),
                Some(Paint::Theme(ColorToken::StrongBorder)),
                None,
                anchor.clone(),
            ));
            r.x += 8.;
            r.width -= 8.;
        }
        y += if let Some(runs) = runs {
            rich_text(&mut list, sh, runs, r, size, anchor)?
        } else {
            match &b.content {
                BlockContent::Code(c) => shaped_text(
                    &mut list,
                    sh,
                    &c.source,
                    &TextStyle {
                        family: "monospace".into(),
                        ..Default::default()
                    },
                    r,
                    anchor,
                )?,
                BlockContent::Source(s) => {
                    shaped_text(&mut list, sh, s, &TextStyle::default(), r, anchor)?
                }
                BlockContent::Image(i) => {
                    let h = page.width.min(144.);
                    list.items.push(DrawItem {
                        command: DrawCommand::Image(PlacedImage {
                            asset: i.asset,
                            destination: Rect { height: h, ..r },
                        }),
                        anchor,
                    });
                    h
                }
                BlockContent::ChildPage(id) => shaped_text(
                    &mut list,
                    sh,
                    &id.to_string(),
                    &TextStyle::default(),
                    r,
                    anchor,
                )?,
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "missing text runs for document block",
                    ));
                }
            }
        };
        if y >= page.y + page.height {
            break;
        }
    }
    Ok(list)
}
/// Cells from the print planner arrive in page order, already including repeated header bands.
pub struct PrintCell {
    pub bounds: Rect,
    pub anchor: CellAnchor,
    pub value: String,
    pub style: TextStyle,
    pub fill: Option<Paint>,
}
pub fn print_page(
    sh: &mut Shaper,
    page: Rect,
    cells: impl IntoIterator<Item = PrintCell>,
) -> io::Result<DisplayList> {
    let mut list = DisplayList {
        page,
        items: vec![],
    };
    for c in cells {
        let anchor = Some(SourceAnchor::Cell(c.anchor));
        list.items.push(path_item(
            rect_path(c.bounds),
            c.fill,
            Some(Stroke {
                width: 0.5,
                paint: Paint::Theme(ColorToken::Border),
            }),
            anchor.clone(),
        ));
        list.items.push(item(DrawCommand::Save));
        list.items
            .push(item(DrawCommand::Clip(rect_path(c.bounds))));
        shaped_text(&mut list, sh, &c.value, &c.style, c.bounds, anchor)?;
        list.items.push(item(DrawCommand::Restore));
    }
    Ok(list)
}
