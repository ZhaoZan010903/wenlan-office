use super::*;
use crate::shaping::{Shaper, TextStyle};
use std::{collections::HashMap, ops::Range, sync::Arc};
use wenlan_model::drawing::*;

const PT_PER_DIP: f64 = 0.75;
pub(super) fn points(v: i64) -> f64 {
    v as f64 / EMU_PER_PT as f64
}
pub(super) fn emu(dip: f64) -> i64 {
    (dip * PT_PER_DIP * EMU_PER_PT as f64).round() as i64
}
pub(super) fn point_rect(r: BoxEmu) -> Rect {
    Rect {
        x: points(r.x),
        y: points(r.y),
        width: points(r.width),
        height: points(r.height),
    }
}
pub(super) fn rect(
    page: &mut LaidPage,
    r: BoxEmu,
    fill: Option<Paint>,
    stroke: Option<(Paint, i64)>,
) {
    let rect = point_rect(r);
    let p = |x, y| Point { x, y };
    let x = rect.x;
    let y = rect.y;
    let w = rect.width;
    let h = rect.height;
    page.display.items.push(DrawItem {
        anchor: None,
        command: DrawCommand::Path(PaintedPath {
            path: Path {
                rule: FillRule::NonZero,
                elements: vec![
                    PathElement::Move(p(x, y)),
                    PathElement::Line(p(x + w, y)),
                    PathElement::Line(p(x + w, y + h)),
                    PathElement::Line(p(x, y + h)),
                    PathElement::Close,
                ],
            },
            fill,
            stroke: stroke.map(|(paint, width)| Stroke {
                paint,
                width: points(width),
            }),
        }),
    });
}
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub range: Range<usize>,
    pub height: i64,
    pub width: i64,
    pub runs: Vec<GlyphRun>,
}
#[derive(Hash, PartialEq, Eq)]
struct FontKey {
    family: String,
    size: u16,
    width: i64,
    tab_stops: Vec<i64>,
    default_tab: i64,
}
/// Reuse shaped paragraphs at a given width; cursor offsets refer to the original UTF-8 string.
pub(super) struct Typesetter<'a> {
    pub shaper: &'a mut Shaper,
    cache: HashMap<FontKey, HashMap<String, Arc<Vec<Line>>>>,
    row_offsets: HashMap<BlockId, Vec<usize>>,
}
impl<'a> Typesetter<'a> {
    pub fn new(shaper: &'a mut Shaper) -> Self {
        Self {
            shaper,
            cache: Default::default(),
            row_offsets: Default::default(),
        }
    }
    /// The editable table story uses TAB between cells and LF between rows.
    pub fn row_offset(&mut self, t: &Table, index: usize) -> usize {
        self.row_offsets.entry(t.id).or_insert_with(|| {
            let mut start = 0;
            t.rows
                .iter()
                .map(|row| {
                    let offset = start;
                    start += row.iter().map(|cell| cell.len() + 1).sum::<usize>();
                    offset
                })
                .collect()
        })[index]
    }
    pub fn lines(
        &mut self,
        text: &str,
        family: &str,
        size: u16,
        width: i64,
    ) -> io::Result<Arc<Vec<Line>>> {
        self.stopped_lines(text, family, size, width, &[], pt(36))
    }
    pub fn paragraph_lines(
        &mut self,
        text: &str,
        p: &Paragraph,
        width: i64,
    ) -> io::Result<Arc<Vec<Line>>> {
        self.stopped_lines(
            text,
            &p.family,
            p.size_half_points,
            width,
            &p.tab_stops,
            p.default_tab,
        )
    }
    fn stopped_lines(
        &mut self,
        text: &str,
        family: &str,
        size: u16,
        width: i64,
        stops: &[i64],
        default: i64,
    ) -> io::Result<Arc<Vec<Line>>> {
        if width <= 0 {
            return Err(bad("nonpositive shaping width"));
        }
        let key = FontKey {
            family: family.into(),
            size,
            width,
            tab_stops: stops.to_vec(),
            default_tab: default,
        };
        if let Some(lines) = self.cache.get(&key).and_then(|m| m.get(text)) {
            return Ok(lines.clone());
        }
        let style = TextStyle {
            size_pt: f64::from(size) / 2.0,
            family: family.into(),
            ..Default::default()
        };
        let width_dip = Some(points(width) / PT_PER_DIP);
        let para = if text.contains('\t') {
            let stops = stops
                .iter()
                .map(|&v| points(v) / PT_PER_DIP)
                .collect::<Vec<_>>();
            self.shaper.shape_with_tabs(
                text,
                &style,
                width_dip,
                &stops,
                points(default) / PT_PER_DIP,
            )?
        } else {
            self.shaper.shape(text, &style, width_dip)?
        };
        let mut lines = Vec::with_capacity(para.lines.len());
        for l in para.lines {
            if !(l.height.is_finite() && l.height >= 0.0 && l.width.is_finite() && l.width >= 0.0)
                || !text.is_char_boundary(l.range.start)
                || !text.is_char_boundary(l.range.end)
            {
                return Err(bad("invalid shaped line"));
            }
            lines.push(Line {
                range: l.range,
                width: emu(l.width),
                height: emu(l.height).max(1),
                runs: l.runs,
            });
        }
        if lines.is_empty() {
            if !text.is_empty() {
                return Err(bad("shaper omitted text"));
            }
            lines.push(Line {
                range: 0..0,
                width: 0,
                height: pt(i64::from(size)) / 2,
                runs: vec![],
            })
        }
        let lines = Arc::new(lines);
        self.cache
            .entry(key)
            .or_default()
            .insert(text.into(), lines.clone());
        Ok(lines)
    }
}
pub(super) struct LineAt<'a> {
    pub doc: DocumentId,
    pub block: Option<BlockId>,
    pub role: Role,
    pub x: i64,
    pub y: i64,
    pub height: i64,
    pub text: &'a str,
    pub source: Range<usize>,
    pub marks: &'a [(Range<usize>, bool)],
}
pub(super) fn place(page: &mut LaidPage, l: &Line, at: LineAt<'_>) {
    let anchor = at.block.map(|block| {
        SourceAnchor::Text(TextAnchor {
            document: at.doc,
            block,
            start: at.source.start as u64,
            end: at.source.end as u64,
        })
    });
    let mut search = 0;
    for original in &l.runs {
        let mut run = original.clone();
        let run_start = at.text[search..]
            .find(&run.text)
            .map(|x| x + search)
            .unwrap_or(0);
        search = (run_start + run.text.len()).min(at.text.len());
        if !at.text.is_char_boundary(search) {
            search = 0
        }
        for glyph in &mut run.glyphs {
            glyph.position.x = points(at.x) + glyph.position.x * PT_PER_DIP;
            glyph.position.y = points(at.y) + glyph.position.y * PT_PER_DIP;
            glyph.advance.x *= PT_PER_DIP;
            glyph.advance.y *= PT_PER_DIP;
        }
        page.display.items.push(DrawItem {
            command: DrawCommand::Glyphs(run.clone()),
            anchor: anchor.clone(),
        });
        for (mark, deleted) in at.marks {
            for g in &run.glyphs {
                let pos = run_start + g.cluster_start as usize;
                if mark.contains(&pos) {
                    let y = g.position.y + if *deleted { -run.size_pt * 0.30 } else { 1.0 };
                    page.display.items.push(DrawItem {
                        anchor: anchor.clone(),
                        command: DrawCommand::Path(PaintedPath {
                            path: Path {
                                rule: FillRule::NonZero,
                                elements: vec![
                                    PathElement::Move(Point { x: g.position.x, y }),
                                    PathElement::Line(Point {
                                        x: g.position.x + g.advance.x,
                                        y,
                                    }),
                                ],
                            },
                            fill: None,
                            stroke: Some(Stroke {
                                paint: Paint::Theme(if *deleted {
                                    ColorToken::Danger
                                } else {
                                    ColorToken::Primary
                                }),
                                width: 0.6,
                            }),
                        }),
                    });
                }
            }
        }
    }
    page.placements.push(Placement {
        role: at.role,
        block: at.block,
        bounds: BoxEmu {
            x: at.x,
            y: at.y,
            width: l.width,
            height: at.height,
        },
        text: at.text.into(),
        source: at.source,
    });
}
pub(super) fn plain(
    page: &mut LaidPage,
    types: &mut Typesetter<'_>,
    doc: DocumentId,
    id: Option<BlockId>,
    text: &str,
    b: BoxEmu,
    role: Role,
    size: u16,
) -> io::Result<()> {
    let mut y = b.y;
    let lines = types.lines(text, "SimSun, serif", size, b.width)?;
    for l in lines.iter() {
        if y + l.height > b.bottom() {
            break;
        }
        place(
            page,
            l,
            LineAt {
                doc,
                block: id,
                role,
                x: b.x,
                y,
                height: l.height,
                text: &text[l.range.clone()],
                source: l.range.clone(),
                marks: &[],
            },
        );
        y += l.height;
    }
    Ok(())
}
