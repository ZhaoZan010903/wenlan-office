use super::{BlockKind, Document, InlineKind, Projection, invalid};
use crate::{
    display::{line_items, math_items},
    math::Formula,
    shaping::{Shaper, TextStyle},
};
use std::{io, ops::Range};
use wenlan_canvas::render::DefaultText;
use wenlan_model::{
    drawing::{
        ColorToken, DisplayList, DrawCommand, DrawItem, Paint, Rect, SourceAnchor, TextAnchor,
        Transform,
    },
    id::{BlockId, DocumentId},
};

#[derive(Clone, Debug)]
pub struct LayoutLink {
    pub uri: String,
    pub bounds: Rect,
    pub source: Range<usize>,
}
#[derive(Clone, Debug)]
pub struct LayoutBlock {
    pub list: DisplayList,
    /// One entry per visual baseline, expressed as its original zero-based logical source line.
    pub logical_lines: Vec<usize>,
    pub diagnostics: Vec<(Range<usize>, String)>,
    pub links: Vec<LayoutLink>,
}
struct Flow<'a> {
    shaper: &'a mut Shaper,
    items: Vec<DrawItem>,
    width: f64,
    x: f64,
    y: f64,
    line_height: f64,
    lines: Vec<usize>,
    doc: DocumentId,
    block: BlockId,
}
impl Flow<'_> {
    fn newline(&mut self, logical: usize) {
        self.lines.push(logical);
        self.y += self.line_height.max(12.0);
        self.line_height = 0.0;
        self.x = 0.0;
    }
    fn anchor(&self, r: Range<usize>) -> SourceAnchor {
        SourceAnchor::Text(TextAnchor {
            document: self.doc,
            block: self.block,
            start: r.start as u64,
            end: r.end as u64,
        })
    }
    fn checkbox(&mut self, checked: bool, source: Range<usize>) {
        use wenlan_model::drawing::{FillRule, PaintedPath, Path, PathElement, Point, Stroke};
        let box_size = 10.;
        let x = self.x + 0.5;
        let y = self.y + 2.25;
        let bounds = Rect {
            x,
            y,
            width: box_size,
            height: box_size,
        };
        let anchor = Some(self.anchor(source));
        self.items.push(DrawItem {
            anchor: anchor.clone(),
            command: DrawCommand::Path(PaintedPath {
                path: crate::display::rect_path(bounds),
                fill: Some(Paint::Theme(if checked {
                    ColorToken::Primary
                } else {
                    ColorToken::Paper
                })),
                stroke: Some(Stroke {
                    width: 0.9,
                    paint: Paint::Theme(if checked {
                        ColorToken::Primary
                    } else {
                        ColorToken::ImportantText
                    }),
                }),
            }),
        });
        if checked {
            let point = |dx, dy| Point {
                x: x + dx,
                y: y + dy,
            };
            self.items.push(DrawItem {
                anchor,
                command: DrawCommand::Path(PaintedPath {
                    path: Path {
                        elements: vec![
                            PathElement::Move(point(1.8, 5.0)),
                            PathElement::Line(point(4.1, 7.3)),
                            PathElement::Line(point(8.3, 2.8)),
                        ],
                        rule: FillRule::NonZero,
                    },
                    fill: None,
                    stroke: Some(Stroke {
                        width: 1.3,
                        paint: Paint::Theme(ColorToken::OnPrimary),
                    }),
                }),
            });
        }
        self.line_height = self.line_height.max(box_size + 4.);
        self.x += box_size + 6.;
    }

    fn text(
        &mut self,
        text: &str,
        source: Range<usize>,
        logical: usize,
        style: &TextStyle,
        wrap: bool,
    ) -> io::Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let mut offset = 0;
        while offset < text.len() {
            let space = if wrap {
                Some((self.width - self.x).max(0.25) / 0.75)
            } else {
                None
            };
            let shaped = self.shaper.shape(&text[offset..], style, space)?;
            if self.x == 0.0 {
                for (i, l) in shaped.lines.iter().enumerate() {
                    if i > 0 {
                        self.newline(logical)
                    }
                    let anchor = if source.len() == text.len() {
                        self.anchor(
                            source.start + offset + l.range.start
                                ..source.start + offset + l.range.end,
                        )
                    } else {
                        self.anchor(source.clone())
                    };
                    self.items
                        .extend(line_items(l, self.x, self.y, Some(anchor)));
                    self.x += l.width * 0.75;
                    self.line_height = self.line_height.max(l.height * 0.75);
                }
                break;
            }
            let Some(l) = shaped.lines.first() else { break };
            if self.x > 0. && l.width * 0.75 > self.width - self.x && wrap {
                self.newline(logical);
                continue;
            }
            let anchor = if source.len() == text.len() {
                self.anchor(
                    source.start + offset + l.range.start..source.start + offset + l.range.end,
                )
            } else {
                self.anchor(source.clone())
            };
            self.items
                .extend(line_items(l, self.x, self.y, Some(anchor)));
            self.x += l.width * 0.75;
            self.line_height = self.line_height.max(l.height * 0.75);
            let advance = l
                .range
                .end
                .max(text[offset..].chars().next().map_or(0, char::len_utf8));
            offset += advance;
            if offset < text.len() {
                self.newline(logical)
            }
        }
        Ok(())
    }
}
impl Document {
    /// Bind an already-authorized, immutable asset; supplied dimensions are intrinsic typographic points.
    pub fn bind_image(
        &mut self,
        reference: &str,
        asset: wenlan_model::id::AssetId,
        width_pt: f64,
        height_pt: f64,
    ) -> io::Result<()> {
        if reference.is_empty()
            || !width_pt.is_finite()
            || !height_pt.is_finite()
            || width_pt <= 0.0
            || height_pt <= 0.0
        {
            return Err(invalid("invalid image binding"));
        }
        self.images
            .insert(reference.to_owned(), (asset, width_pt, height_pt));
        Ok(())
    }
    /// Render only requested blocks. Pass each caller-owned stable block ID to attach document source anchors.
    pub fn layout_block(
        &mut self,
        i: usize,
        id: DocumentId,
        block_id: BlockId,
        shaper: &mut Shaper,
        width_pt: f64,
        print: bool,
    ) -> io::Result<LayoutBlock> {
        if i >= self.blocks.len() || !width_pt.is_finite() || width_pt <= 0.0 {
            return Err(invalid("invalid layout viewport"));
        }
        let Some(p) = (if print {
            self.print_blocks(i..i + 1)
        } else {
            self.visible(i..i + 1)
        })?
        .pop() else {
            return Ok(LayoutBlock {
                list: DisplayList {
                    page: Rect {
                        x: 0.,
                        y: 0.,
                        width: width_pt,
                        height: 0.01,
                    },
                    items: vec![],
                },
                logical_lines: vec![],
                diagnostics: vec![],
                links: vec![],
            });
        };
        self.layout_projection(p, id, block_id, shaper, width_pt, print)
    }
    fn layout_projection(
        &self,
        p: Projection,
        id: DocumentId,
        block_id: BlockId,
        shaper: &mut Shaper,
        width: f64,
        print: bool,
    ) -> io::Result<LayoutBlock> {
        if p.kind == BlockKind::Table
            && (print || self.view.mode == super::Mode::Preview)
            && let Some(table) = self.layout_table(&p, id, block_id, shaper, width)?
        {
            return Ok(table);
        }
        let mut flow = Flow {
            shaper,
            width,
            x: 0.,
            y: 0.,
            items: vec![],
            lines: vec![],
            doc: id,
            block: block_id,
            line_height: 0.,
        };
        let mut diagnostics: Vec<_> = p.diagnostic.clone().into_iter().collect();
        let b = &self.blocks[p.block];
        let mut style = TextStyle::default();
        if let BlockKind::Heading(level) = b.kind {
            // Keep the hierarchy identical in the editable preview and exported PDF.
            style.size_pt = [22., 17., 14., 12.5, 12., 11.][usize::from(level.clamp(1, 6) - 1)];
        }
        let only_figure = (p.diagram.is_some() || p.math.is_some()) && !p.show_source;
        if !only_figure {
            if matches!(b.kind, BlockKind::Fence { .. }) && !p.folded {
                style.family = "'Cascadia Mono', Consolas, 'DejaVu Sans Mono', monospace".into();
                let first = if p.show_source || (!print && self.view.mode == super::Mode::Source) {
                    b.range.start
                } else {
                    b.body.start
                };
                for l in super::index::lines(&p.text)
                    .into_iter()
                    .filter(|l| l.start < l.next)
                {
                    let range = first + l.start..first + l.end;
                    let logical = self.line_at(range.start);
                    let spans = p.highlights.partition_point(|s| s.range.end <= range.start);
                    let mut at = range.start;
                    for span in &p.highlights[spans..] {
                        if span.range.start >= range.end {
                            break;
                        }
                        let start = span.range.start.max(range.start);
                        let end = span.range.end.min(range.end);
                        if start > at {
                            style.paint = Paint::Theme(ColorToken::Text);
                            flow.text(
                                &self.source[at..start],
                                at..start,
                                logical,
                                &style,
                                self.view.soft_wrap,
                            )?;
                        }
                        style.paint = Paint::Theme(span.color);
                        style.bold = matches!(
                            span.color,
                            ColorToken::SyntaxKeyword
                                | ColorToken::SyntaxFunction
                                | ColorToken::SyntaxType
                                | ColorToken::SyntaxNumber
                        );
                        style.italic = span.color == ColorToken::SyntaxComment;
                        flow.text(
                            &self.source[start..end],
                            start..end,
                            logical,
                            &style,
                            self.view.soft_wrap,
                        )?;
                        at = end;
                    }
                    if at < range.end {
                        style.paint = Paint::Theme(ColorToken::Text);
                        flow.text(
                            &self.source[at..range.end],
                            at..range.end,
                            logical,
                            &style,
                            self.view.soft_wrap,
                        )?;
                    }
                    flow.newline(logical);
                }
            } else {
                for piece in &p.pieces {
                    let logical = self.line_at(piece.source.start);
                    if let Some(checked) = piece.marks.iter().find_map(|mark| match mark {
                        InlineKind::Task(checked) => Some(*checked),
                        _ => None,
                    }) {
                        flow.checkbox(checked, piece.source.clone());
                        continue;
                    }
                    if let Some(url) = piece.marks.iter().find_map(|m| {
                        if let InlineKind::Image(s) = m {
                            Some(s)
                        } else {
                            None
                        }
                    }) {
                        if let Some(&(asset, w, h)) = self.images.get(url) {
                            let scale = (flow.width / w).min(1.0);
                            if flow.x + w * scale > flow.width && flow.x > 0.0 {
                                flow.newline(logical)
                            }
                            let destination = Rect {
                                x: flow.x,
                                y: flow.y,
                                width: w * scale,
                                height: h * scale,
                            };
                            flow.items.push(DrawItem {
                                command: DrawCommand::Image(wenlan_model::drawing::PlacedImage {
                                    asset,
                                    destination,
                                }),
                                anchor: Some(flow.anchor(piece.source.clone())),
                            });
                            flow.x += w * scale;
                            flow.line_height = flow.line_height.max(h * scale);
                            continue;
                        }
                        diagnostics
                            .push((piece.source.clone(), format!("unbound local image: {url}")));
                    }
                    if piece.marks.contains(&InlineKind::Math) {
                        match Formula::latex(&piece.text)
                            .and_then(|f| f.layout(flow.shaper, style.size_pt, style.paint))
                        {
                            Ok(bx) => {
                                if flow.x > 0. && flow.x + bx.width * 0.75 > flow.width {
                                    flow.newline(logical);
                                }
                                let anchor = flow.anchor(piece.source.clone());
                                flow.items
                                    .extend(math_items(&bx, flow.x, flow.y).into_iter().map(
                                        |mut op| {
                                            op.anchor = Some(anchor.clone());
                                            op
                                        },
                                    ));
                                flow.x += bx.width * 0.75;
                                flow.line_height = flow.line_height.max(bx.height * 0.75);
                                continue;
                            }
                            Err(e) => diagnostics.push((piece.source.clone(), e.to_string())),
                        }
                    }
                    style.bold = piece.marks.contains(&InlineKind::Strong)
                        || matches!(b.kind, BlockKind::Heading(_));
                    style.italic = piece.marks.contains(&InlineKind::Emphasis);
                    style.paint = Paint::Theme(
                        if piece
                            .marks
                            .iter()
                            .any(|m| matches!(m, InlineKind::Link(_) | InlineKind::Footnote(_)))
                        {
                            ColorToken::Link
                        } else {
                            ColorToken::Text
                        },
                    );
                    if piece.text == "\n" {
                        flow.newline(logical);
                        continue;
                    }
                    style.family = if piece.marks.contains(&InlineKind::Code) {
                        "'Cascadia Mono', Consolas, monospace".into()
                    } else {
                        TextStyle::default().family
                    };
                    let first = flow.items.len();
                    flow.text(&piece.text, piece.source.clone(), logical, &style, true)?;
                    let underline = piece.marks.contains(&InlineKind::Underline);
                    let highlight = piece.marks.contains(&InlineKind::Highlight);
                    if underline || highlight || piece.marks.contains(&InlineKind::Strike) {
                        let strikes: Vec<_> = flow.items[first..]
                            .iter()
                            .filter_map(|item| {
                                let DrawCommand::Glyphs(run) = &item.command else {
                                    return None;
                                };
                                let start = run
                                    .glyphs
                                    .iter()
                                    .map(|g| g.position.x)
                                    .fold(f64::INFINITY, f64::min);
                                let end = run
                                    .glyphs
                                    .iter()
                                    .map(|g| g.position.x + g.advance.x)
                                    .fold(f64::NEG_INFINITY, f64::max);
                                let glyph = run.glyphs.first()?;
                                (end > start).then(|| DrawItem {
                                    anchor: item.anchor.clone(),
                                    command: DrawCommand::Path(
                                        wenlan_model::drawing::PaintedPath {
                                            path: crate::display::rect_path(Rect {
                                                x: start,
                                                y: glyph.position.y
                                                    + run.size_pt
                                                        * if highlight {
                                                            -0.92
                                                        } else if underline {
                                                            0.10
                                                        } else {
                                                            -0.3
                                                        },
                                                width: end - start,
                                                height: if highlight {
                                                    run.size_pt * 1.16
                                                } else {
                                                    (run.size_pt / 16.).max(0.4)
                                                },
                                            }),
                                            fill: Some(if highlight {
                                                Paint::Theme(ColorToken::HighlightYellow)
                                            } else {
                                                run.paint
                                            }),
                                            stroke: None,
                                        },
                                    ),
                                })
                            })
                            .collect();
                        if highlight {
                            flow.items.splice(first..first, strikes);
                        } else {
                            flow.items.extend(strikes);
                        }
                    }
                }
                flow.newline(b.lines.start);
            }
        }
        if let Some(src) = p.math {
            match Formula::latex(&src)
                .and_then(|f| f.layout(flow.shaper, style.size_pt, style.paint))
            {
                Ok(bx) => {
                    let anchor = flow.anchor(b.body.clone());
                    flow.items
                        .extend(math_items(&bx, 0., flow.y).into_iter().map(|mut op| {
                            op.anchor = Some(anchor.clone());
                            op
                        }));
                    flow.y += bx.height * 0.75;
                }
                Err(e) => {
                    diagnostics.push((b.body.clone(), e.to_string()));
                    if only_figure {
                        flow.text(&src, b.body.clone(), b.lines.start, &style, true)?;
                        flow.newline(b.lines.start);
                    }
                }
            }
        }
        if let Some(d) = p.diagram {
            let list = d.display_list(&DefaultText)?;
            let scale = (width / list.page.width).min(1.0);
            let transform = Transform {
                a: scale,
                d: scale,
                e: -list.page.x * scale,
                f: flow.y - list.page.y * scale,
                ..Transform::IDENTITY
            };
            let anchor = Some(flow.anchor(b.body.clone()));
            for cmd in [DrawCommand::Save, DrawCommand::Transform(transform)] {
                flow.items.push(DrawItem {
                    command: cmd,
                    anchor: anchor.clone(),
                })
            }
            flow.items.extend(list.items);
            flow.items.push(DrawItem {
                command: DrawCommand::Restore,
                anchor,
            });
            flow.y += scale * list.page.height;
        }
        let mut links = Vec::new();
        for item in &flow.items {
            let Some(SourceAnchor::Text(anchor)) = &item.anchor else {
                continue;
            };
            let source = anchor.start as usize..anchor.end as usize;
            let Some(uri) = p.marks.iter().find_map(|m| match &m.kind {
                InlineKind::Link(uri)
                    if m.range.start <= source.start && source.end <= m.range.end =>
                {
                    Some(uri)
                }
                _ => None,
            }) else {
                continue;
            };
            let bounds = match &item.command {
                DrawCommand::Image(img) => img.destination,
                DrawCommand::Glyphs(g) => {
                    let Some(first) = g.glyphs.first() else {
                        continue;
                    };
                    let x = g
                        .glyphs
                        .iter()
                        .map(|ch| ch.position.x)
                        .fold(f64::INFINITY, f64::min);
                    let right = g
                        .glyphs
                        .iter()
                        .map(|ch| ch.position.x + ch.advance.x)
                        .fold(f64::NEG_INFINITY, f64::max);
                    Rect {
                        x,
                        y: first.position.y - g.size_pt,
                        width: (right - x).max(0.5),
                        height: g.size_pt * 1.25,
                    }
                }
                _ => continue,
            };
            links.push(LayoutLink {
                uri: uri.clone(),
                bounds,
                source,
            });
        }
        Ok(LayoutBlock {
            links,
            list: DisplayList {
                page: Rect {
                    x: 0.,
                    y: 0.,
                    width,
                    height: (flow.y + flow.line_height).max(0.01),
                },
                items: flow.items,
            },
            logical_lines: flow.lines,
            diagnostics,
        })
    }
}
