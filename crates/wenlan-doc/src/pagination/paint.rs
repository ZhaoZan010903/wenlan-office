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
pub(super) struct LineDecoration {
    pub x_start_pt: f64,
    pub width_pt: f64,
    pub highlight: Option<Paint>,
    pub underline: bool,
    pub strike: bool,
    pub color: Paint,
    pub size_pt: f64,
}
#[derive(Clone, Debug)]
pub(super) struct Line {
    pub range: Range<usize>,
    pub height: i64,
    pub width: i64,
    pub runs: Vec<GlyphRun>,
    pub decorations: Vec<LineDecoration>,
}
#[derive(Hash, PartialEq, Eq)]
struct FontKey {
    family: String,
    size: u16,
    width: i64,
    tab_stops: Vec<i64>,
    tab_alignment: Vec<(i64, TabAlignment)>,
    default_tab: i64,
}
/// Reuse shaped paragraphs at a given width; cursor offsets refer to the original UTF-8 string.
pub(super) struct Typesetter<'a> {
    pub shaper: &'a mut Shaper,
    cache: HashMap<FontKey, HashMap<String, Arc<Vec<Line>>>>,
    row_offsets: HashMap<BlockId, Vec<usize>>,
    rich_cache: HashMap<(FontKey, String, Vec<(Range<usize>, RunStyle)>), Arc<Vec<Line>>>,
}
impl<'a> Typesetter<'a> {
    pub fn new(shaper: &'a mut Shaper) -> Self {
        Self {
            shaper,
            cache: Default::default(),
            row_offsets: Default::default(),
            rich_cache: Default::default(),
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
    pub fn styled_lines(
        &mut self,
        text: &str,
        family: &str,
        size: u16,
        width: i64,
        bold: bool,
    ) -> io::Result<Arc<Vec<Line>>> {
        if !bold {
            return self.lines(text, family, size, width);
        }
        if width <= 0 {
            return Err(bad("nonpositive shaping width"));
        }
        let style = TextStyle {
            size_pt: f64::from(size) / 2.0,
            family: family.into(),
            bold: true,
            ..Default::default()
        };
        let para = self
            .shaper
            .shape(text, &style, Some(points(width) / PT_PER_DIP))?;
        let mut lines = Vec::with_capacity(para.lines.len());
        for l in para.lines {
            lines.push(Line {
                range: l.range,
                width: emu(l.width),
                height: emu(l.height).max(1),
                runs: l.runs,
                decorations: vec![],
            });
        }
        if lines.is_empty() {
            lines.push(Line {
                range: 0..0,
                width: 0,
                height: pt(i64::from(size)) / 2,
                runs: vec![],
                decorations: vec![],
            });
        }
        Ok(Arc::new(lines))
    }
    pub fn rich_paragraph_lines(
        &mut self,
        text: &str,
        p: &Paragraph,
        width: i64,
        styled: &[(Range<usize>, RunStyle)],
    ) -> io::Result<Arc<Vec<Line>>> {
        if width <= 0 {
            return Err(bad("nonpositive shaping width"));
        }
        if text.is_empty()
            || styled.is_empty()
                && p.tab_alignment.is_empty()
                && !text
                    .chars()
                    .any(|c| "，。！？；：、）》」】〕〉』”’％…（《「【〔〈『“‘".contains(c))
        {
            return self.paragraph_lines(text, p, width);
        }
        let key = (
            FontKey {
                family: p.family.clone(),
                size: p.size_half_points,
                width,
                tab_stops: p.tab_stops.clone(),
                tab_alignment: p.tab_alignment.iter().map(|(k, v)| (*k, *v)).collect(),
                default_tab: p.default_tab,
            },
            text.to_owned(),
            styled.to_vec(),
        );
        if let Some(lines) = self.rich_cache.get(&key) {
            return Ok(lines.clone());
        }

        let base = TextStyle {
            family: p.family.clone(),
            size_pt: f64::from(p.size_half_points) / 2.,
            ..Default::default()
        };
        let ranges: Vec<_> = styled
            .iter()
            .map(|(range, style)| {
                (
                    range.clone(),
                    TextStyle {
                        family: style.family.clone().unwrap_or_else(|| base.family.clone()),
                        size_pt: style
                            .size_half_points
                            .map_or(base.size_pt, |v| f64::from(v) / 2.),
                        bold: style.bold,
                        italic: style.italic,
                        paint: style.color.map_or(base.paint, Paint::Authored),
                    },
                )
            })
            .collect();
        let width_dip = points(width) / PT_PER_DIP;
        let stops = p
            .tab_stops
            .iter()
            .map(|v| points(*v) / PT_PER_DIP)
            .collect::<Vec<_>>();
        let default = (points(p.default_tab) / PT_PER_DIP).max(1.);
        let shaped = if text.contains('\t') {
            self.shaper
                .shape_with_tabs(text, &base, Some(width_dip), &stops, default)?
        } else {
            self.shaper
                .shape_rich(text, &base, &ranges, Some(width_dip))?
        };
        let mut starts = vec![0];
        for l in shaped.lines.iter().skip(1) {
            let mut at = l.range.start;
            if at >= text.len() {
                continue;
            }
            let previous = *starts.last().unwrap_or(&0);
            // Move the break before its punctuation group. Retain a single
            // over-wide glyph on an otherwise empty line to guarantee progress.
            while at > previous && !text[..at].ends_with(['\n', '\r']) {
                let left = text[..at].char_indices().next_back().unwrap();
                let right = text[at..].chars().next().unwrap();
                if !("，。！？；：、）》」】〕〉』”’％…".contains(right)
                    || "（《「【〔〈『“‘".contains(left.1))
                {
                    break;
                }
                if left.0 == previous {
                    break;
                }
                at = left.0;
            }
            if at > previous {
                starts.push(at);
            }
        }
        starts.push(text.len());
        let mut lines = Vec::new();
        for pair in starts.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let line_text = text[a..b].trim_end_matches(['\n', '\r']);
            let mut at = a;
            let mut x = 0.;
            let mut runs = Vec::new();
            let mut decorations = Vec::new();
            let mut height = pt(i64::from(p.size_half_points)) / 2;
            for (i, field) in line_text.split('\t').enumerate() {
                let previous = x;
                if i > 0 {
                    x = stops
                        .iter()
                        .copied()
                        .find(|v| *v > x + 0.01)
                        .unwrap_or_else(|| ((x / default).floor() + 1.) * default);
                    at += 1;
                }
                let end = at + field.len();
                let relative = ranges
                    .iter()
                    .filter_map(|(r, style)| {
                        let start = r.start.max(at);
                        let finish = r.end.min(end);
                        (start < finish).then(|| ((start - at)..(finish - at), style.clone()))
                    })
                    .collect::<Vec<_>>();
                if !field.is_empty() {
                    let shaped = self.shaper.shape_rich(field, &base, &relative, None)?;
                    if i > 0
                        && let Some(align) = p.tab_alignment.get(&emu(x))
                    {
                        let advance = shaped.lines.first().map_or(0., |l| l.width);
                        let shift = match align {
                            TabAlignment::Center => advance / 2.,
                            TabAlignment::Right => advance,
                            TabAlignment::Decimal => field
                                .find(['.', '．'])
                                .map_or(advance, |byte| shaped.caret(byte, false).x),
                        };
                        x = (x - shift).max(previous);
                    }
                    for (r, st) in styled {
                        let from = r.start.max(at);
                        let to = r.end.min(end);
                        if from >= to || !(st.underline || st.strike || st.highlight.is_some()) {
                            continue;
                        }
                        let x1 = shaped.caret(from - at, false).x;
                        let x2 = shaped.caret(to - at, true).x;
                        decorations.push(LineDecoration {
                            x_start_pt: (x + x1.min(x2)) * PT_PER_DIP,
                            width_pt: (x2 - x1).abs() * PT_PER_DIP,
                            highlight: st.highlight.map(Paint::Authored),
                            underline: st.underline,
                            strike: st.strike,
                            color: st.color.map_or(base.paint, Paint::Authored),
                            size_pt: st
                                .size_half_points
                                .map_or(base.size_pt, |v| f64::from(v) / 2.),
                        });
                    }
                    for line in shaped.lines {
                        height = height.max(emu(line.height));
                        for mut run in line.runs {
                            for g in &mut run.glyphs {
                                g.position.x += x;
                            }
                            runs.push(run);
                        }
                        x += line.width;
                    }
                }
                at = end;
            }
            lines.push(Line {
                range: a..b,
                width: emu(x),
                height,
                runs,
                decorations,
            });
        }
        let lines = Arc::new(lines);
        self.rich_cache.insert(key, lines.clone());
        Ok(lines)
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
            tab_alignment: vec![],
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
                decorations: vec![],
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
                decorations: vec![],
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
    // Draw inline run highlight backgrounds before glyphs.
    for dec in &l.decorations {
        if let Some(bg) = dec.highlight {
            let x = points(at.x) + dec.x_start_pt;
            let y = points(at.y);
            let w = dec.width_pt;
            let h = points(at.height);
            let p = |x, y| Point { x, y };
            page.display.items.push(DrawItem {
                anchor: anchor.clone(),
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
                    fill: Some(bg),
                    stroke: None,
                }),
            });
        }
    }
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
    // Draw per-run underlines and strikethrough lines after glyphs.
    for dec in &l.decorations {
        let x0 = points(at.x) + dec.x_start_pt;
        let x1 = x0 + dec.width_pt;
        if dec.underline {
            let y = points(at.y) + dec.size_pt * 1.08;
            page.display.items.push(DrawItem {
                anchor: anchor.clone(),
                command: DrawCommand::Path(PaintedPath {
                    path: Path {
                        rule: FillRule::NonZero,
                        elements: vec![
                            PathElement::Move(Point { x: x0, y }),
                            PathElement::Line(Point { x: x1, y }),
                        ],
                    },
                    fill: None,
                    stroke: Some(Stroke {
                        paint: dec.color,
                        width: (dec.size_pt * 0.06).max(0.6),
                    }),
                }),
            });
        }
        if dec.strike {
            let y = points(at.y) + dec.size_pt * 0.56;
            page.display.items.push(DrawItem {
                anchor: anchor.clone(),
                command: DrawCommand::Path(PaintedPath {
                    path: Path {
                        rule: FillRule::NonZero,
                        elements: vec![
                            PathElement::Move(Point { x: x0, y }),
                            PathElement::Line(Point { x: x1, y }),
                        ],
                    },
                    fill: None,
                    stroke: Some(Stroke {
                        paint: dec.color,
                        width: (dec.size_pt * 0.06).max(0.6),
                    }),
                }),
            });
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
