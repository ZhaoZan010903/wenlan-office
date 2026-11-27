use super::*;

struct Entry {
    bytes: Range<usize>,
    acp: Range<usize>,
    caret: Box2,
    glyph: Option<Box2>,
}
pub(super) struct AcpTable {
    entries: Vec<Entry>,
    scalar_stops: Vec<usize>,
}
impl AcpTable {
    pub(super) fn build(text: &str, layout: &Layout<()>) -> Self {
        let mut entries = Vec::new();
        let mut scalar_stops = vec![0];
        let mut acp = 0;
        for (start, g) in text.grapheme_indices(true) {
            let from = acp;
            for c in g.chars() {
                acp += c.len_utf16();
                scalar_stops.push(acp);
            }
            entries.push(Entry {
                bytes: start..start + g.len(),
                acp: from..acp,
                caret: Box2::default(),
                glyph: None,
            });
        }
        for line in layout.lines() {
            let m = line.metrics();
            let mut x = m.offset;
            for run in line.runs() {
                // Visual order can run backwards in bidi text. Locate the first
                // cluster once then advance the grapheme cursor within the run.
                let mut slot = None;
                for cluster in run.visual_clusters() {
                    let bytes = cluster.text_range();
                    let left = x;
                    x += cluster.advance();
                    if bytes.is_empty() || bytes.start >= text.len() {
                        continue;
                    }
                    let i = slot.get_or_insert_with(|| {
                        entries.partition_point(|e| e.bytes.end <= bytes.start)
                    });
                    while *i > 0 && entries[*i].bytes.start > bytes.start {
                        *i -= 1
                    }
                    while entries[*i].bytes.end <= bytes.start {
                        *i += 1
                    }
                    let hard_break = cluster.is_hard_line_break();
                    let width = if hard_break {
                        (m.ascent + m.descent) * 0.25
                    } else {
                        x - left
                    };
                    let bounds = Box2 {
                        x: left,
                        y: m.min_coord,
                        width: width.max(1.),
                        height: m.max_coord - m.min_coord,
                    };
                    let caret = Box2 {
                        x: if cluster.is_rtl() { x } else { left },
                        width: 1.,
                        ..bounds
                    };
                    for e in &mut entries[*i..] {
                        if e.bytes.start >= bytes.end {
                            break;
                        }
                        if bytes.start <= e.bytes.start || e.glyph.is_none() {
                            e.caret = caret;
                        }
                        e.glyph = Some(e.glyph.map_or(bounds, |previous| previous.union(bounds)));
                    }
                }
            }
        }
        let end = geometry(
            Cursor::from_byte_index(layout, text.len(), Affinity::Upstream).geometry(layout, 1.),
        );
        entries.push(Entry {
            bytes: text.len()..text.len(),
            acp: acp..acp,
            caret: end,
            glyph: Some(end),
        });
        Self {
            entries,
            scalar_stops,
        }
    }
    pub(super) fn iter(
        &self,
        focus: Mark,
        active: Box2,
    ) -> impl ExactSizeIterator<Item = (Range<usize>, Box2, Box2)> + '_ {
        self.entries.iter().map(move |e| {
            let caret = if focus.byte == e.bytes.start {
                active
            } else {
                e.caret
            };
            (e.acp.clone(), caret, e.glyph.unwrap_or(caret))
        })
    }
    pub(super) fn rect(&self, r: Range<usize>, focus: Mark, active: Box2) -> Option<Box2> {
        if r.start > r.end
            || self.scalar_stops.binary_search(&r.start).is_err()
            || self.scalar_stops.binary_search(&r.end).is_err()
        {
            return None;
        }
        let i = self
            .entries
            .partition_point(|e| !e.acp.is_empty() && e.acp.end <= r.start);
        let first = self.entries.get(i)?;
        if r.is_empty() {
            return Some(if first.bytes.start == focus.byte {
                active
            } else {
                first.caret
            });
        }
        self.entries[i..]
            .iter()
            .take_while(|e| e.acp.start < r.end)
            .map(|e| e.glyph.unwrap_or(e.caret))
            .reduce(Box2::union)
    }
}
