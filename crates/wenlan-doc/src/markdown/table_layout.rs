use super::{Document, InlineKind, LayoutBlock, LayoutLink, Projection, commands::cells};
use crate::{
    display::{line_items, rect_path},
    shaping::{Shaper, TextStyle},
};
use std::io;
use wenlan_model::{
    drawing::{
        ColorToken, DisplayList, DrawCommand, DrawItem, Paint, PaintedPath, Rect, SourceAnchor,
        Stroke, TextAnchor,
    },
    id::{BlockId, DocumentId},
};

impl Document {
    /// Delimiters define the table layout but retain their original bytes in the document.
    pub(super) fn layout_table(
        &self,
        p: &Projection,
        document: DocumentId,
        block: BlockId,
        shaper: &mut Shaper,
        width: f64,
    ) -> io::Result<Option<LayoutBlock>> {
        let Some(b) = self.blocks().get(p.block) else {
            return Ok(None);
        };
        if b.lines.len() < 2 {
            return Ok(None);
        }
        let Some(delimiter) = self.line_range(b.lines.start + 1) else {
            return Ok(None);
        };
        let row = &self.source[delimiter];
        let parts = cells(row);
        let n = parts.len();
        if n == 0
            || !parts.iter().all(|r| {
                let v = row[r.clone()].trim().trim_matches(':');
                v.len() >= 3 && v.bytes().all(|c| c == b'-')
            })
        {
            return Ok(None);
        }
        let align: Vec<_> = parts
            .iter()
            .map(|r| {
                let token = row[r.clone()].trim();
                (token.starts_with(':'), token.ends_with(':'))
            })
            .collect();
        let cell_width = width / n as f64;
        let pad = 3f64.min(cell_width / 4.0);
        let content = (cell_width - 2.0 * pad).max(0.01);
        let mut items = Vec::new();
        let mut y = 0.;
        let mut logical_lines = Vec::new();
        let mut links = Vec::new();
        for line in b.lines.clone() {
            if line == b.lines.start + 1 {
                continue;
            }
            let Some(bytes) = self.line_range(line) else {
                return Ok(None);
            };
            let raw = &self.source[bytes.clone()];
            let cols = cells(raw);
            let mut row_height = 15.0f64;
            let mut ink = Vec::new();
            for (col, r) in cols.iter().enumerate().take(n) {
                let source = bytes.start + r.start..bytes.start + r.end;
                let start = p
                    .pieces
                    .partition_point(|piece| piece.source.end <= source.start);
                let pieces: Vec<_> = p.pieces[start..]
                    .iter()
                    .take_while(|piece| piece.source.start < source.end)
                    .collect();
                let label = pieces.iter().map(|pc| pc.text.as_str()).collect::<String>();
                let style = TextStyle {
                    bold: line == b.lines.start,
                    ..Default::default()
                };
                let shaped = shaper.shape(&label, &style, Some(content / 0.75))?;
                let mut cy = y + pad;
                let x = col as f64 * cell_width + pad;
                for l in &shaped.lines {
                    let extra = (content - l.width * 0.75).max(0.0);
                    let inset = match align[col] {
                        (true, true) => extra / 2.,
                        (false, true) => extra,
                        _ => 0.,
                    };
                    let rect = Rect {
                        x: x + inset,
                        y: cy,
                        width: l.width * 0.75,
                        height: l.height * 0.75,
                    };
                    let anchor = SourceAnchor::Text(TextAnchor {
                        document,
                        block,
                        start: source.start as u64,
                        end: source.end as u64,
                    });
                    ink.extend(line_items(l, rect.x, cy, Some(anchor)));
                    cy += rect.height;
                    if let Some(url) = pieces.iter().find_map(|piece| {
                        piece.marks.iter().find_map(|m| {
                            if let InlineKind::Link(url) = m {
                                Some(url)
                            } else {
                                None
                            }
                        })
                    }) {
                        links.push(LayoutLink {
                            uri: url.clone(),
                            bounds: rect,
                            source: source.clone(),
                        });
                    }
                }
                row_height = row_height.max(cy - y + pad);
            }
            for col in 0..n {
                let r = Rect {
                    x: cell_width * col as f64,
                    y,
                    width: cell_width,
                    height: row_height,
                };
                items.push(DrawItem {
                    command: DrawCommand::Path(PaintedPath {
                        path: rect_path(r),
                        fill: (line == b.lines.start).then_some(Paint::Theme(ColorToken::AppShell)),
                        stroke: Some(Stroke {
                            width: 0.5,
                            paint: Paint::Theme(ColorToken::Border),
                        }),
                    }),
                    anchor: None,
                });
            }
            items.extend(ink);
            y += row_height;
            logical_lines.push(line);
        }
        Ok(Some(LayoutBlock {
            list: DisplayList {
                page: Rect {
                    x: 0.,
                    y: 0.,
                    width,
                    height: y.max(0.01),
                },
                items,
            },
            logical_lines,
            links,
            diagnostics: vec![],
        }))
    }
}
