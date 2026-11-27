//! Editable presentation math shared by Markdown and Word. All boxes use DIPs.
mod latex;
mod omath;
mod variants;
use crate::shaping::{Shaper, TextStyle};
use skrifa::raw::{FontRef, TableProvider};
use std::io;
use wenlan_model::drawing::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    Text(String),
    Row(Vec<Expr>),
    Fraction(Box<Expr>, Box<Expr>),
    Root(Box<Expr>, Option<Box<Expr>>),
    Scripts {
        base: Box<Expr>,
        lower: Option<Box<Expr>>,
        upper: Option<Box<Expr>>,
        limits: bool,
    },
    Delimited(String, Box<Expr>, String),
    Matrix(Vec<Vec<Expr>>),
}
#[derive(Clone, Debug)]
pub struct Formula {
    pub source: String,
    pub expression: Expr,
}
fn error(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
impl Formula {
    pub fn latex(s: &str) -> io::Result<Self> {
        Ok(Self {
            source: s.into(),
            expression: latex::parse(s)?,
        })
    }
    pub fn omath(s: &str) -> io::Result<Self> {
        Ok(Self {
            source: s.into(),
            expression: omath::parse(s)?,
        })
    }
    pub fn layout(&self, shaper: &mut Shaper, size_pt: f64, paint: Paint) -> io::Result<MathBox> {
        let style = TextStyle {
            family: "'Cambria Math', 'STIX Two Math', 'DejaVu Math TeX Gyre', serif".into(),
            size_pt,
            paint,
            ..Default::default()
        };
        let probe = shaper.shape("∫", &style, None)?;
        let font = probe
            .lines
            .iter()
            .flat_map(|l| &l.runs)
            .find_map(|r| shaper.fonts().get(r.font, r.face_index));
        let metrics = font
            .and_then(|f| {
                let font = FontRef::from_index(f.bytes(), f.face_index).ok()?;
                let scale = 1. / f64::from(font.head().ok()?.units_per_em());
                // MATH 1.0 MathConstants starts with four 16-bit integers, followed
                // by four-byte MathValueRecords. The second word is a device offset.
                let data = font.table_data(skrifa::Tag::new(b"MATH"))?.as_bytes();
                let word = |i: usize| -> Option<[u8; 2]> { data.get(i..i + 2)?.try_into().ok() };
                let base = usize::from(u16::from_be_bytes(word(4)?));
                let val =
                    |i: usize| Some(f64::from(i16::from_be_bytes(word(base + 8 + 4 * i)?)) * scale);
                Some(Metrics {
                    axis: val(1)?,
                    rule: val(34)?,
                    gap: val(32)?,
                    script: f64::from(i16::from_be_bytes(word(base)?)) / 100.,
                    sup: val(7)?,
                    sub: val(4)?,
                    from_font: true,
                })
            })
            .unwrap_or(Metrics {
                axis: 0.25,
                rule: 0.055,
                gap: 0.15,
                script: 0.72,
                sup: 0.38,
                sub: 0.23,
                from_font: false,
            });
        layout(&self.expression, shaper, &style, metrics, 0)
    }
}
#[derive(Clone, Copy)]
struct Metrics {
    axis: f64,
    rule: f64,
    gap: f64,
    script: f64,
    sup: f64,
    sub: f64,
    from_font: bool,
}
#[derive(Debug, Clone, Default)]
pub struct MathBox {
    pub width: f64,
    pub height: f64,
    pub baseline: f64,
    pub items: Vec<DrawItem>,
    pub opentype_metrics: bool,
}
impl MathBox {
    fn add(&mut self, b: MathBox, x: f64, y: f64) {
        self.width = self.width.max(x + b.width);
        self.height = self.height.max(y + b.height);
        for mut it in b.items {
            match &mut it.command {
                DrawCommand::Glyphs(run) => {
                    for g in &mut run.glyphs {
                        g.position.x += x;
                        g.position.y += y;
                    }
                }
                DrawCommand::Path(p) => {
                    for e in &mut p.path.elements {
                        match e {
                            PathElement::Move(v) | PathElement::Line(v) => {
                                v.x += x;
                                v.y += y;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            self.items.push(it);
        }
    }
    fn rule(&mut self, from: Point, to: Point, width: f64, paint: Paint) {
        self.items.push(DrawItem {
            anchor: None,
            command: DrawCommand::Path(PaintedPath {
                path: Path {
                    rule: FillRule::NonZero,
                    elements: vec![PathElement::Move(from), PathElement::Line(to)],
                },
                fill: None,
                stroke: Some(Stroke { width, paint }),
            }),
        });
    }
}
fn atom(sh: &mut Shaper, style: &TextStyle, text: &str) -> io::Result<MathBox> {
    let paragraph = sh.shape(text, style, None)?;
    let line = paragraph
        .lines
        .into_iter()
        .next()
        .ok_or_else(|| error("math atom has no line metrics"))?;
    Ok(MathBox {
        width: line.width,
        height: line.height,
        baseline: line.baseline,
        items: line
            .runs
            .into_iter()
            .map(|r| DrawItem {
                command: DrawCommand::Glyphs(r),
                anchor: None,
            })
            .collect(),
        opentype_metrics: false,
    })
}
fn row(boxes: Vec<MathBox>) -> MathBox {
    let mut out = MathBox {
        baseline: boxes.iter().map(|b| b.baseline).fold(0., f64::max),
        ..Default::default()
    };
    for b in boxes {
        let dy = out.baseline - b.baseline;
        out.add(b, out.width, dy);
    }
    out
}
fn layout(
    e: &Expr,
    sh: &mut Shaper,
    style: &TextStyle,
    m: Metrics,
    depth: u32,
) -> io::Result<MathBox> {
    if depth > 64 {
        return Err(error("formula nesting exceeds 64"));
    }
    let em = style.size_pt * 4. / 3.;
    let gap = (em * m.gap).max(em * 0.04);
    let rule = (em * m.rule).max(0.25);
    let small = TextStyle {
        size_pt: (style.size_pt * m.script.clamp(0.4, 1.)).max(2.),
        ..style.clone()
    };
    let mut out = match e {
        Expr::Text(t) => atom(sh, style, t)?,
        Expr::Row(es) => row(es
            .iter()
            .map(|e| layout(e, sh, style, m, depth + 1))
            .collect::<io::Result<_>>()?),
        Expr::Fraction(n, d) => {
            let n = layout(n, sh, &small, m, depth + 1)?;
            let d = layout(d, sh, &small, m, depth + 1)?;
            let w = n.width.max(d.width) + 2. * gap;
            let axis = n.height + gap + rule / 2.;
            let mut b = MathBox {
                baseline: axis + em * m.axis,
                width: w,
                ..Default::default()
            };
            let dx = (w - n.width) / 2.;
            b.add(n, dx, 0.);
            b.rule(
                Point { x: 0., y: axis },
                Point { x: w, y: axis },
                rule,
                style.paint,
            );
            let dx = (w - d.width) / 2.;
            b.add(d, dx, axis + rule / 2. + gap);
            b
        }
        Expr::Root(rad, index) => {
            let body = layout(rad, sh, style, m, depth + 1)?;
            let top = gap + rule;
            let radical = variants::stretch(sh, style, "√", body.height + top)?;
            let mut b = MathBox {
                baseline: body.baseline + top,
                ..Default::default()
            };
            if let Some(i) = index {
                let index = layout(i, sh, &small, m, depth + 1)?;
                b.add(index, 0., 0.);
            }
            let x = b.width + radical.width;
            b.add(radical, b.width, 0.);
            let end = x + body.width;
            b.rule(
                Point { x, y: rule / 2. },
                Point {
                    x: end,
                    y: rule / 2.,
                },
                rule,
                style.paint,
            );
            b.add(body, x, top);
            b
        }
        Expr::Scripts {
            base,
            lower,
            upper,
            limits,
        } => {
            let main = layout(base, sh, style, m, depth + 1)?;
            let lo = lower
                .as_deref()
                .map(|e| layout(e, sh, &small, m, depth + 1))
                .transpose()?;
            let hi = upper
                .as_deref()
                .map(|e| layout(e, sh, &small, m, depth + 1))
                .transpose()?;
            let mut b = MathBox::default();
            if *limits {
                let w = main
                    .width
                    .max(lo.as_ref().map_or(0., |v| v.width))
                    .max(hi.as_ref().map_or(0., |v| v.width));
                if let Some(h) = hi {
                    let dx = (w - h.width) / 2.;
                    b.add(h, dx, 0.);
                }
                let y = if b.height > 0. { b.height + gap } else { 0. };
                b.baseline = y + main.baseline;
                let dx = (w - main.width) / 2.;
                b.add(main, dx, y);
                if let Some(l) = lo {
                    let dx = (w - l.width) / 2.;
                    b.add(l, dx, b.height + gap);
                }
            } else {
                let x = main.width;
                let shift = hi
                    .as_ref()
                    .map_or(0., |h| (h.baseline + em * m.sup - main.baseline).max(0.));
                b.baseline = main.baseline + shift;
                b.add(main, 0., shift);
                let mut low = b.baseline + em * m.sub;
                if let Some(h) = hi {
                    let y = (b.baseline - em * m.sup - h.baseline).max(0.);
                    low = low.max(y + h.height + gap + lo.as_ref().map_or(0., |l| l.baseline));
                    b.add(h, x, y);
                }
                if let Some(l) = lo {
                    let y = (low - l.baseline).max(0.);
                    b.add(l, x, y);
                }
            }
            b
        }
        Expr::Delimited(l, inner, r) => {
            let inner = layout(inner, sh, style, m, depth + 1)?;
            let left = variants::stretch(sh, style, l, inner.height)?;
            let right = variants::stretch(sh, style, r, inner.height)?;
            let h = left.height.max(inner.height).max(right.height);
            let mut b = MathBox {
                baseline: (h - inner.height) / 2. + inner.baseline,
                ..Default::default()
            };
            let dy = (h - left.height) / 2.;
            b.add(left, 0., dy);
            let dy = (h - inner.height) / 2.;
            b.add(inner, b.width, dy);
            let dy = (h - right.height) / 2.;
            b.add(right, b.width, dy);
            b
        }
        Expr::Matrix(rows) => {
            let mut boxes = vec![];
            let mut widths = vec![0_f64; rows.iter().map(Vec::len).max().unwrap_or(0)];
            for r in rows {
                let mut cells = vec![];
                for (c, e) in r.iter().enumerate() {
                    let b = layout(e, sh, style, m, depth + 1)?;
                    widths[c] = widths[c].max(b.width);
                    cells.push(b);
                }
                boxes.push(cells);
            }
            let mut b = MathBox::default();
            let mut y = 0.;
            for cells in boxes {
                let baseline = cells.iter().map(|b| b.baseline).fold(0., f64::max);
                let mut x = 0.;
                for (c, cell) in cells.into_iter().enumerate() {
                    let dx = (widths[c] - cell.width) / 2.;
                    let dy = baseline - cell.baseline;
                    b.add(cell, x + dx, y + dy);
                    x += widths[c] + em * 0.5;
                }
                y = b.height + gap;
            }
            b.baseline = b.height / 2. + em * m.axis;
            b
        }
    };
    out.opentype_metrics = m.from_font;
    Ok(out)
}
