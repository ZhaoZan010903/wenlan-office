//! Native PDF annotations in unrotated default user space. The normal appearance
//! has its own local bounding box; the viewer maps it into the annotation Rect.
use crate::{PdfDocument, Point, Quad, Rect, invalid};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat, dictionary};
use std::fmt::Write as _;
use std::io;
use wenlan_model::drawing::Rgba;

#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    Highlight {
        quads: Vec<Quad>,
        color: Rgba,
    },
    TextLine {
        quads: Vec<Quad>,
        color: Rgba,
        strike: bool,
    },
    Note {
        rect: Rect,
        contents: String,
    },
}

fn charge(left: &mut usize, bytes: usize) -> io::Result<()> {
    *left = left
        .checked_sub(bytes)
        .ok_or_else(|| invalid("decoded annotations exceed PDF budget"))?;
    Ok(())
}
fn array(d: &Document, o: &Object, max: usize, budget: &mut usize) -> io::Result<Vec<f64>> {
    let values = d
        .dereference(o)
        .and_then(|(_, a)| a.as_array())
        .map_err(invalid)?;
    if values.len() > max {
        return Err(invalid("annotation coordinate count exceeds budget"));
    }
    // Coordinate buffer and owned quads can be live at the same time.
    charge(budget, values.len().saturating_mul(2 * size_of::<f64>()))?;
    values
        .iter()
        .map(|v| match d.dereference(v).map_err(invalid)?.1 {
            Object::Integer(n) => Ok(*n as f64),
            Object::Real(n) if n.is_finite() => Ok(f64::from(*n)),
            _ => Err(invalid("non-numeric annotation coordinate")),
        })
        .collect()
}
fn pdf_text(s: &str) -> Object {
    let mut bytes = vec![0xfe, 0xff];
    bytes.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
    Object::String(bytes, StringFormat::Hexadecimal)
}

impl PdfDocument {
    /// Unknown annotation subtypes are retained in the PDF, and omitted from this
    /// list of editable highlights and sticky notes.
    pub fn annotations(&self, index: usize) -> io::Result<Vec<Annotation>> {
        let page = self.page(index)?;
        let d = &self.parsed;
        let page = d.get_dictionary(page.object).map_err(invalid)?;
        let Ok(value) = page.get(b"Annots") else {
            return Ok(vec![]);
        };
        let entries = d
            .dereference(value)
            .and_then(|(_, o)| o.as_array())
            .map_err(invalid)?;
        let mut out = Vec::new();
        let mut budget = self.limits.max_decoded_bytes;
        if entries.len() > self.limits.max_objects {
            return Err(invalid("too many page annotations"));
        }
        for entry in entries {
            let a = d
                .dereference(entry)
                .and_then(|(_, o)| o.as_dict())
                .map_err(invalid)?;
            match a.get(b"Subtype").and_then(Object::as_name) {
                Ok(subtype @ (b"Highlight" | b"Underline" | b"StrikeOut")) => {
                    charge(&mut budget, size_of::<Annotation>())?;
                    let values = array(
                        d,
                        a.get(b"QuadPoints").map_err(invalid)?,
                        8 * 65536,
                        &mut budget,
                    )?;
                    if values.len() % 8 != 0 || values.is_empty() {
                        return Err(invalid("invalid highlight QuadPoints"));
                    }
                    let quads = values
                        .chunks_exact(8)
                        .map(|v| Quad {
                            points: std::array::from_fn(|i| Point {
                                x: v[2 * i],
                                y: v[2 * i + 1],
                            }),
                        })
                        .collect();
                    let rgb = a
                        .get(b"C")
                        .ok()
                        .map(|o| array(d, o, 4, &mut budget))
                        .transpose()?
                        .unwrap_or_default();
                    let alpha = a.get(b"CA").and_then(Object::as_float).unwrap_or(1.);
                    let channel = |c: f64| (255. * c.clamp(0., 1.)).round() as u8;
                    let (r, g, b) = match rgb.as_slice() {
                        [r, g, b] => (*r, *g, *b),
                        [k] => (*k, *k, *k),
                        [c, m, y, k] => (
                            1. - (c + k).min(1.),
                            1. - (m + k).min(1.),
                            1. - (y + k).min(1.),
                        ),
                        _ => (1., 1., 0.),
                    };
                    let color = Rgba {
                        r: channel(r),
                        g: channel(g),
                        b: channel(b),
                        a: channel(alpha.into()),
                    };
                    out.push(if subtype == b"Highlight" {
                        Annotation::Highlight { quads, color }
                    } else {
                        Annotation::TextLine {
                            quads,
                            color,
                            strike: subtype == b"StrikeOut",
                        }
                    });
                }
                Ok(b"Text") => {
                    charge(&mut budget, size_of::<Annotation>())?;
                    let r = array(d, a.get(b"Rect").map_err(invalid)?, 4, &mut budget)?;
                    let [x0, y0, x1, y1] = r[..] else {
                        return Err(invalid("invalid note rectangle"));
                    };
                    let contents = a
                        .get(b"Contents")
                        .ok()
                        .map(|v| {
                            let (_, o) = d.dereference(v).map_err(invalid)?;
                            let source = o.as_str().map_err(invalid)?;
                            charge(&mut budget, source.len().saturating_mul(3))?;
                            lopdf::decode_text_string(o).map_err(invalid)
                        })
                        .transpose()?
                        .unwrap_or_default();
                    out.push(Annotation::Note {
                        rect: Rect {
                            x: x0.min(x1),
                            y: y0.min(y1),
                            width: (x1 - x0).abs(),
                            height: (y1 - y0).abs(),
                        },
                        contents,
                    });
                }
                _ => {}
            }
        }
        Ok(out)
    }
}
fn numbers(values: impl IntoIterator<Item = f64>) -> Object {
    Object::Array(values.into_iter().map(Object::from).collect())
}
fn area(a: Point, b: Point, c: Point) -> f64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}
pub(crate) fn validate(a: &Annotation) -> io::Result<()> {
    let finite = |v: f64| v.is_finite() && v.abs() <= 1.0e10;
    match a {
        Annotation::Note { rect: r, contents } => {
            if contents.len() > 1024 * 1024
                || r.width <= 0.
                || r.height <= 0.
                || ![r.x, r.y, r.x + r.width, r.y + r.height, r.width, r.height]
                    .into_iter()
                    .all(finite)
            {
                return Err(invalid("note size or position exceeds budget"));
            }
        }
        Annotation::Highlight { quads, .. } | Annotation::TextLine { quads, .. } => {
            if quads.is_empty() || quads.len() > 65536 {
                return Err(invalid("invalid highlight quad count"));
            }
            for q in quads {
                let [a, b, c, d] = q.points;
                let turns = [area(a, b, d), area(b, d, c), area(d, c, a), area(c, a, b)];
                if q.points.iter().any(|p| !finite(p.x) || !finite(p.y))
                    || !(turns.iter().all(|v| *v > 0.) || turns.iter().all(|v| *v < 0.))
                {
                    return Err(invalid(
                        "degenerate or self-intersecting highlight quadrilateral",
                    ));
                }
            }
        }
    }
    Ok(())
}
pub(crate) fn write(
    doc: &mut Document,
    page: ObjectId,
    annotation: &Annotation,
) -> io::Result<ObjectId> {
    validate(annotation)?;
    let mut d = dictionary! {"Type"=>"Annot","P"=>page,"F"=>4};
    let (x, y, w, h, resources, content) = match annotation {
        Annotation::Highlight { quads, color } | Annotation::TextLine { quads, color, .. } => {
            let mut x = f64::INFINITY;
            let mut y = f64::INFINITY;
            let mut right = f64::NEG_INFINITY;
            let mut top = f64::NEG_INFINITY;
            for p in quads.iter().flat_map(|q| &q.points) {
                x = x.min(p.x);
                y = y.min(p.y);
                right = right.max(p.x);
                top = top.max(p.y);
            }
            let rgb = [color.r, color.g, color.b].map(|n| f64::from(n) / 255.);
            let alpha = f64::from(color.a) / 255.;
            let mut content = format!("q /GS gs {:.6} {:.6} {:.6} rg\n", rgb[0], rgb[1], rgb[2]);
            for q in quads {
                if let Annotation::TextLine { strike, .. } = annotation {
                    let t = if *strike { 0.50 } else { 0.08 };
                    let [a, b, c, d] = q.points;
                    let point =
                        |a: Point, b: Point| (a.x + (b.x - a.x) * t - x, a.y + (b.y - a.y) * t - y);
                    let (x0, y0) = point(c, a);
                    let (x1, y1) = point(d, b);
                    writeln!(
                        &mut content,
                        "{:.6} {:.6} {:.6} RG 1 w {x0:.6} {y0:.6} m {x1:.6} {y1:.6} l S",
                        rgb[0], rgb[1], rgb[2]
                    )
                    .expect("String writer");
                    continue;
                }
                for (i, id) in [0, 1, 3, 2].iter().enumerate() {
                    let p = q.points[*id];
                    writeln!(
                        &mut content,
                        "{:.6} {:.6} {}",
                        p.x - x,
                        p.y - y,
                        if i == 0 { "m" } else { "l" }
                    )
                    .expect("String writer");
                }
                content.push_str("h f\n");
            }
            content.push_str("Q\n");
            d.set(
                "Subtype",
                match annotation {
                    Annotation::TextLine { strike: true, .. } => "StrikeOut",
                    Annotation::TextLine { strike: false, .. } => "Underline",
                    _ => "Highlight",
                },
            );
            d.set("C", numbers(rgb));
            d.set("CA", alpha);
            d.set(
                "QuadPoints",
                numbers(
                    quads
                        .iter()
                        .flat_map(|q| q.points.iter().flat_map(|p| [p.x, p.y])),
                ),
            );
            let gs = dictionary! {"Type"=>"ExtGState","ca"=>alpha,"CA"=>alpha,"BM"=>"Multiply"};
            (
                x,
                y,
                right - x,
                top - y,
                dictionary! {"ExtGState"=>dictionary!{"GS"=>gs}},
                content,
            )
        }
        Annotation::Note { rect: r, contents } => {
            d.set("Subtype", "Text");
            d.set("Name", "Comment");
            d.set("Open", false);
            d.set("Contents", pdf_text(contents));
            d.set("C", numbers([1., 0.83, 0.18]));
            // An icon with a folded corner, expressed in a local unit square.
            let content = format!(
                "q {:.6} 0 0 {:.6} 0 0 cm 1 .83 .18 rg .25 .2 .05 RG .05 w .04 .04 m .96 .04 l .96 .68 l .68 .96 l .04 .96 l h B .68 .96 m .68 .68 l .96 .68 l S Q",
                r.width, r.height
            );
            (r.x, r.y, r.width, r.height, Dictionary::new(), content)
        }
    };
    d.set("Rect", numbers([x, y, x + w, y + h]));
    let appearance=doc.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Form","FormType"=>1,"BBox"=>numbers([0.,0.,w,h]),"Resources"=>resources},content.into_bytes()));
    d.set("AP", dictionary! {"N"=>appearance});
    Ok(doc.add_object(d))
}
