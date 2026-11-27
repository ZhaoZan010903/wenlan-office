use super::{paint::*, *};
use std::{collections::VecDeque, ops::Range, sync::Arc};
use wenlan_model::drawing::{SourceAnchor, TextAnchor};

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Fields {
    pub total: usize,
    pub bookmarks: BTreeMap<String, (usize, String)>,
    pub headings: Vec<(u8, String, usize)>,
}
impl Fields {
    fn value(&self, f: &Field, page: usize) -> String {
        match f {
            Field::Page => page.to_string(),
            Field::NumPages => self.total.max(1).to_string(),
            Field::Ref(k) => self
                .bookmarks
                .get(k)
                .map(|v| v.1.clone())
                .unwrap_or_else(|| "[?]".into()),
            Field::PageRef(k) => self
                .bookmarks
                .get(k)
                .map(|v| v.0.to_string())
                .unwrap_or_else(|| "?".into()),
            Field::Toc => self
                .headings
                .iter()
                .map(|(level, text, page)| {
                    format!(
                        "{}{}  {}",
                        "  ".repeat(usize::from(level.saturating_sub(1))),
                        text,
                        page
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Cursor {
    pub section: usize,
    pub block: usize,
    byte: usize,
    row: usize,
    cell_bytes: Vec<Option<usize>>,
    paragraph_page: usize,
    shape_base: usize,
    shape_width: i64,
    section_first: usize,
    line_no: u32,
    pub notes: VecDeque<(BlockId, usize)>,
    endnotes: VecDeque<(BlockId, usize)>,
    pending_floats: Vec<(BlockId, FloatingBox)>,
    pub done: bool,
}
impl Cursor {
    fn advance(&mut self) {
        self.block += 1;
        self.byte = 0;
        self.row = 0;
        self.cell_bytes.clear();
        self.paragraph_page = 0;
        self.shape_base = 0;
        self.shape_width = 0
    }
}
#[derive(Clone)]
pub(super) struct Cached {
    pub page: Arc<LaidPage>,
    pub start: Cursor,
    pub end: Cursor,
    fields: BTreeMap<(Field, usize), String>,
    pub bookmarks: Vec<(String, String)>,
    pub headings: Vec<(u8, String)>,
    /// Highest block examined, including a paragraph kept with its successor.
    pub through: (usize, usize),
}
impl Cached {
    pub fn field_valid(&self, fields: &Fields) -> bool {
        self.fields
            .iter()
            .all(|((f, p), prior)| fields.value(f, *p) == *prior)
    }
}
struct Expanded {
    text: String,
    notes: Vec<(usize, BlockId)>,
    marks: Vec<(Range<usize>, bool)>,
    segments: Vec<(Range<usize>, Range<usize>, bool)>,
}
impl Expanded {
    /// A field/note occupies one U+FFFC in the editable story. Hidden revisions
    /// keep their source bytes, even when their projected width is zero.
    fn source_range(&self, display: Range<usize>) -> Range<usize> {
        let mut segments = self
            .segments
            .iter()
            .filter(|(r, _, _)| !r.is_empty() && r.start < display.end && display.start < r.end);
        let Some((r, src, object)) = segments.next() else {
            let pos = self.segments.last().map_or(0, |(_, s, _)| s.end);
            return pos..pos;
        };
        let start = if *object {
            src.start
        } else {
            src.start + display.start.saturating_sub(r.start)
        };
        let (r, src, object) = segments
            .last()
            .map(|(r, s, o)| (r, s, o))
            .unwrap_or((r, src, object));
        let end = if *object {
            src.end
        } else {
            src.start + (display.end.min(r.end) - r.start)
        };
        start..end
    }
}
fn expand(
    story: &Story,
    f: &Fields,
    page: usize,
    doc: &WordDocument,
    uses: &mut BTreeMap<(Field, usize), String>,
) -> Expanded {
    let mut x = Expanded {
        text: String::new(),
        notes: vec![],
        marks: vec![],
        segments: vec![],
    };
    let mut source = 0;
    for span in story {
        let from = x.text.len();
        let (length, object) = match span {
            Span::Text(s) | Span::Inserted(s) | Span::Deleted(s) => (s.len(), false),
            Span::Field(_) | Span::Note(_) => ('\u{fffc}'.len_utf8(), true),
        };
        match span {
            Span::Text(s) => x.text.push_str(s),
            Span::Deleted(s) | Span::Inserted(s) => {
                let del = matches!(span, Span::Deleted(_));
                if !del || doc.view == View::Markup {
                    let from = x.text.len();
                    x.text.push_str(s);
                    if doc.view == View::Markup {
                        x.marks.push((from..x.text.len(), del))
                    }
                }
            }
            Span::Field(field) => {
                let v = f.value(field, page);
                x.text.push_str(&v);
                uses.insert((field.clone(), page), v);
            }
            Span::Note(id) => {
                if let Some(n) = doc.notes.get(id) {
                    x.notes.push((x.text.len(), *id));
                    x.text.push_str(&format!("[{}]", n.number))
                }
            }
        }
        x.segments
            .push((from..x.text.len(), source..source + length, object));
        source += length;
    }
    x
}
fn leading(p: &Paragraph, h: i64) -> i64 {
    let h = match p.leading {
        Leading::Auto => h,
        Leading::Exact(h) => h,
        Leading::Multiple(m) => h * i64::from(m) / 1000,
    }
    .max(1);
    if let Some(grid) = p.line_grid {
        ((h + grid - 1) / grid) * grid
    } else {
        h
    }
}
struct NoteLine {
    id: BlockId,
    line: Line,
    text: String,
    source: Range<usize>,
}
struct Frame<'a, 's> {
    doc: &'a WordDocument,
    types: &'a mut Typesetter<'s>,
    fields: &'a Fields,
    cache: Cached,
    page: LaidPage,
    c: Cursor,
    cols: Vec<BoxEmu>,
    col: usize,
    y: i64,
    body_floor: i64,
    wrap: Vec<(BoxEmu, Wrap)>,
    notes: Vec<NoteLine>,
    note_h: i64,
    frame_top: i64,
}
enum Step {
    More,
    Column,
    Page,
}
impl Frame<'_, '_> {
    fn body(&self) -> BoxEmu {
        self.doc.sections[self.c.section].page.body()
    }
    fn column(&self) -> BoxEmu {
        self.cols[self.col]
    }
    fn ceiling(&self) -> i64 {
        self.column().bottom() - self.note_h
    }
    fn empty_column(&self) -> bool {
        self.y == self.frame_top
    }
    fn observe(&mut self, index: usize) {
        self.cache.through = self.cache.through.max((self.c.section, index))
    }
    fn add_notes(&mut self, limit: i64) -> io::Result<()> {
        while let Some(&(id, start)) = self.c.notes.front() {
            let n = &self.doc.notes[&id];
            let text = format!("[{}] {}", n.number, n.text);
            let lines = self
                .types
                .lines(&text, "SimSun, serif", 18, self.body().width)?;
            let Some(line) = lines.iter().find(|l| l.range.start == start) else {
                return Err(bad("invalid note continuation"));
            };
            // Empty lines have no glyphs but still consume physical height.
            let separator = if self.notes.is_empty() { pt(4) } else { 0 };
            let h = separator + line.height;
            if self.note_h + h > limit {
                break;
            }
            self.note_h += h;
            self.notes.push(NoteLine {
                id,
                line: line.clone(),
                text: text[line.range.clone()].into(),
                source: line.range.clone(),
            });
            let index = lines.partition_point(|l| l.range.start <= start);
            if index == lines.len() {
                self.c.notes.pop_front();
            } else {
                self.c.notes[0].1 = lines[index].range.start;
            }
        }
        Ok(())
    }
    fn draw_notes(&mut self) {
        let body = self.doc.sections[self.page.section].page.body();
        let mut y = body.bottom() - self.note_h;
        if !self.notes.is_empty() {
            rect(
                &mut self.page,
                BoxEmu {
                    x: body.x,
                    y: y + pt(1),
                    width: (body.width / 3).min(pt(100)),
                    height: twip(8),
                },
                Some(Paint::Theme(ColorToken::Text)),
                None,
            );
            y += pt(4)
        }
        for n in &self.notes {
            place(
                &mut self.page,
                &n.line,
                LineAt {
                    doc: self.doc.id,
                    block: Some(n.id),
                    role: Role::Footnote,
                    x: body.x,
                    y,
                    height: n.line.height,
                    text: &n.text,
                    source: n.source.clone(),
                    marks: &[],
                },
            );
            y += n.line.height;
        }
    }
    fn render_float(&mut self, id: BlockId, f: &FloatingBox) -> io::Result<()> {
        let col = self.column();
        let b = BoxEmu {
            x: f.offset.x
                + match f.horizontal {
                    HorizontalOrigin::Page => 0,
                    HorizontalOrigin::Margin => self.body().x,
                    HorizontalOrigin::Column => col.x,
                },
            y: f.offset.y
                + match f.vertical {
                    VerticalOrigin::Page => 0,
                    VerticalOrigin::Margin => self.body().y,
                    VerticalOrigin::Paragraph => self.y,
                },
            ..f.offset
        };
        // A wrapping paragraph-relative shape which fits on fresh paper but
        // cannot fit below this anchor is carried to the next physical page.
        // Page-relative and overlay shapes keep their authored coordinates.
        if f.vertical == VerticalOrigin::Paragraph
            && f.wrap != Wrap::Overlay
            && self.y > self.frame_top
            && b.bottom() > self.ceiling()
            && f.offset.bottom() <= self.body().height
        {
            self.c.pending_floats.push((id, f.clone()));
            return Ok(());
        }
        rect(
            &mut self.page,
            b,
            None,
            Some((Paint::Theme(ColorToken::Text), twip(10))),
        );
        self.page.placements.push(Placement {
            role: Role::Float,
            block: Some(id),
            bounds: b,
            text: f.text.clone(),
            source: 0..f.text.len(),
        });
        if !f.text.is_empty() {
            plain(
                &mut self.page,
                self.types,
                self.doc.id,
                Some(id),
                &f.text,
                b,
                Role::Float,
                18,
            )?
        }
        self.wrap.push((b, f.wrap));
        Ok(())
    }
    fn line_box(&self, y: i64, h: i64) -> (i64, i64, i64) {
        let c = self.column();
        let mut segments = vec![(c.x, c.right())];
        let mut bottom = y;
        for &(b, wrap) in &self.wrap {
            let gap = match wrap {
                Wrap::Overlay => continue,
                Wrap::Square { clearance } | Wrap::TopBottom { clearance } => clearance,
            };
            if b.y - gap >= y + h
                || b.bottom() + gap <= y
                || b.x - gap >= c.right()
                || b.right() + gap <= c.x
            {
                continue;
            }
            bottom = bottom.max(b.bottom() + gap);
            if matches!(wrap, Wrap::TopBottom { .. }) {
                segments.clear();
                break;
            }
            let mut lanes = vec![];
            for (l, r) in segments {
                if b.x - gap > l {
                    lanes.push((l, r.min(b.x - gap)))
                }
                if b.right() + gap < r {
                    lanes.push((l.max(b.right() + gap), r))
                }
            }
            segments = lanes;
        }
        let (l, r) = segments
            .into_iter()
            .max_by_key(|&(l, r)| r - l)
            .unwrap_or((c.x, c.x));
        (l, r - l, bottom)
    }
    fn paragraph(&mut self, p: &Paragraph, next: Option<&Block>) -> io::Result<Step> {
        let first = self.c.paragraph_page == 0;
        let anchor_page = if first {
            self.page.number
        } else {
            self.c.paragraph_page
        };
        let x = expand(
            &p.spans,
            self.fields,
            anchor_page,
            self.doc,
            &mut self.cache.fields,
        );
        let col = self.column();
        let estimated = leading(p, pt(i64::from(p.size_half_points)) / 2);
        if first {
            let full = self.types.paragraph_lines(&x.text, p, col.width)?;
            let mut need = if p.keep_lines || p.keep_next {
                full.iter().map(|l| leading(p, l.height)).sum()
            } else {
                leading(p, full[0].height)
            };
            if p.widow_control && full.len() > 1 {
                need = need.max(leading(p, full[0].height) + leading(p, full[1].height))
            }
            if p.keep_next {
                let mut n = self.c.block + 1;
                while let Some(Block::Paragraph(next)) =
                    self.doc.sections[self.c.section].blocks.get(n)
                {
                    self.observe(n);
                    let rest = expand(
                        &next.spans,
                        self.fields,
                        self.page.number,
                        self.doc,
                        &mut self.cache.fields,
                    );
                    let ls = self.types.paragraph_lines(&rest.text, next, col.width)?;
                    let keep = if next.keep_lines || next.keep_next {
                        ls.len()
                    } else if next.widow_control {
                        ls.len().min(2)
                    } else {
                        1
                    };
                    need += next.before
                        + ls.iter()
                            .take(keep)
                            .map(|l| leading(next, l.height))
                            .sum::<i64>();
                    if !next.keep_next {
                        break;
                    }
                    need += next.after;
                    n += 1;
                }
                if matches!(next, Some(Block::Table(_))) {
                    need += pt(16);
                    self.observe(self.c.block + 1)
                }
            }
            if !self.empty_column()
                && self.y + p.before + need > self.ceiling()
                && need <= col.height
            {
                return Ok(Step::Column);
            }
            if !self.empty_column() && self.y + p.before + estimated > self.ceiling() {
                return Ok(Step::Column);
            }
            self.y += p.before;
            self.c.paragraph_page = anchor_page;
            for f in &p.floats {
                self.render_float(p.id, f)?
            }
        }
        let (left, width, skip) = self.line_box(self.y, estimated);
        if width < estimated / 2 && skip > self.y {
            self.y = skip;
            return Ok(if self.y >= self.ceiling() {
                Step::Column
            } else {
                Step::More
            });
        }
        let w = width.max(1);
        if self.c.shape_width != w {
            self.c.shape_base = self.c.byte;
            self.c.shape_width = w
        }
        let base = self.c.shape_base;
        let lines = self.types.paragraph_lines(&x.text[base..], p, w)?;
        let i = lines.partition_point(|l| l.range.start + base < self.c.byte);
        let l = lines
            .get(i)
            .ok_or_else(|| bad("invalid paragraph continuation"))?;
        let height = leading(p, l.height);
        let available = self.ceiling() - self.y;
        if available < height {
            return if self.empty_column() && self.note_h == 0 {
                Err(bad("line taller than writable column"))
            } else {
                Ok(Step::Column)
            };
        }
        if p.widow_control
            && i > 0
            && i + 2 == lines.len()
            && !self.empty_column()
            && height + leading(p, lines[i + 1].height) > available
        {
            return Ok(Step::Column);
        }
        let start = base + l.range.start;
        let end = base + l.range.end;
        let next_byte = lines
            .get(i + 1)
            .map_or(x.text.len(), |l| base + l.range.start);
        // Reserve bottom space before committing the reference line. Earlier columns
        // set a hard floor so a late note cannot overlap already placed body lines.
        let limit = (col.bottom() - (self.y + height).max(self.body_floor)).min(col.height / 3);
        let new_notes = x
            .notes
            .iter()
            .filter(|(at, _)| *at >= start && *at < next_byte)
            .map(|(_, id)| *id)
            .collect::<Vec<_>>();
        if !new_notes.is_empty() {
            let old_queue = self.c.notes.clone();
            let old_end = self.c.endnotes.clone();
            let old_len = self.notes.len();
            let old_h = self.note_h;
            let mut missing = false;
            for id in new_notes {
                if self.doc.notes[&id].endnote {
                    self.c.endnotes.push_back((id, 0));
                    continue;
                }
                let previous_continuation = !self.c.notes.is_empty();
                self.c.notes.push_back((id, 0));
                self.add_notes(limit)?;
                // A preceding note may itself continue onto the following page.
                // Later notes stay in call-out order behind that continuation.
                missing |=
                    !previous_continuation && !self.notes[old_len..].iter().any(|n| n.id == id);
            }
            if missing {
                self.c.notes = old_queue;
                self.c.endnotes = old_end;
                self.notes.truncate(old_len);
                self.note_h = old_h;
                if self.empty_column() && old_h == 0 && self.body_floor <= self.frame_top {
                    return Err(bad("footnote and reference cannot fit on one page"));
                }
                return Ok(Step::Page);
            }
        }
        if start == 0 {
            if let Some(k) = &p.bookmark {
                self.cache.bookmarks.push((k.clone(), x.text.clone()))
            }
            if let Some(level) = p.heading {
                self.cache.headings.push((level, x.text.clone()))
            }
        }
        let number_mode = self.doc.sections[self.c.section].page.numbering;
        if number_mode != Numbering::None {
            self.c.line_no += 1;
            let n = self.c.line_no.to_string();
            let left_edge = col.x - pt(24);
            plain(
                &mut self.page,
                self.types,
                self.doc.id,
                Some(p.id),
                &n,
                BoxEmu {
                    x: left_edge,
                    y: self.y,
                    width: pt(22),
                    height: height.max(pt(18)),
                },
                Role::LineNumber,
                16,
            )?;
        }
        place(
            &mut self.page,
            l,
            LineAt {
                doc: self.doc.id,
                block: Some(p.id),
                role: Role::Body,
                x: left,
                y: self.y,
                height,
                text: &x.text[start..end],
                source: x.source_range(start..end),
                marks: &x
                    .marks
                    .iter()
                    .filter(|(r, _)| r.start < end && start < r.end)
                    .map(|(r, del)| (r.start.saturating_sub(start)..r.end.min(end) - start, *del))
                    .collect::<Vec<_>>(),
            },
        );
        self.y += height;
        self.body_floor = self.body_floor.max(self.y);
        if i + 1 == lines.len() {
            self.y += p.after;
            self.c.advance()
        } else {
            self.c.byte = next_byte
        }
        Ok(Step::More)
    }
    fn table_row(
        &mut self,
        t: &Table,
        index: usize,
        repeat: bool,
        after_header: bool,
    ) -> io::Result<Step> {
        let col = self.column();
        let cells = &t.rows[index];
        let n = cells.len() as i64;
        // Continuations store source offsets per cell. A line ordinal computed
        // in a narrow column would be invalid in a wider following column.
        let starts = if repeat || self.c.cell_bytes.is_empty() {
            vec![Some(0); cells.len()]
        } else {
            self.c.cell_bytes.clone()
        };
        let row_source = self.types.row_offset(t, index);
        let mut source = vec![row_source];
        for cell in cells {
            source.push(source.last().copied().unwrap_or(row_source) + cell.len() + 1);
        }
        let mut all = vec![];
        for (j, text) in cells.iter().enumerate() {
            let j = j as i64;
            let w = col.width * (j + 1) / n - col.width * j / n;
            if w <= pt(4) {
                return Err(bad("table cells too narrow"));
            }
            all.push(if let Some(byte) = starts[j as usize] {
                self.types
                    .lines(&text[byte..], "SimSun, serif", 20, w - pt(4))?
            } else {
                Arc::new(vec![])
            });
        }
        let rows = all.iter().map(|v| v.len()).max().unwrap_or(1);
        let heights = (0..rows)
            .map(|k| {
                all.iter()
                    .filter_map(|v| v.get(k))
                    .map(|l| l.height)
                    .max()
                    .unwrap_or(1)
                    + twip(20)
            })
            .collect::<Vec<_>>();
        let needed = heights.iter().sum::<i64>();
        // Rows that fit one writable column stay together. Oversize rows split at a
        // common line band across cells, preserving each cell's source range.
        if (repeat || needed <= col.height)
            && self.y + needed > self.ceiling()
            && !self.empty_column()
            && !after_header
        {
            return Ok(Step::Column);
        }
        let mut count = 0;
        for (k, h) in heights.into_iter().enumerate() {
            if self.y + h > self.ceiling() {
                if self.empty_column() && self.note_h == 0 {
                    return Err(bad("table line too tall"));
                }
                break;
            }
            for (j, ls) in all.iter().enumerate() {
                let x = col.x + col.width * j as i64 / n;
                let w = col.x + col.width * (j + 1) as i64 / n - x;
                let b = BoxEmu {
                    x,
                    y: self.y,
                    width: w,
                    height: h,
                };
                rect(
                    &mut self.page,
                    b,
                    None,
                    Some((Paint::Theme(ColorToken::StrongBorder), twip(8))),
                );
                if let Some(l) = ls.get(k) {
                    let pos = starts[j].unwrap_or(0);
                    let r = pos + l.range.start..pos + l.range.end;
                    place(
                        &mut self.page,
                        l,
                        LineAt {
                            doc: self.doc.id,
                            block: Some(t.id),
                            role: if repeat {
                                Role::RepeatedHeader
                            } else {
                                Role::TableCell
                            },
                            x: x + pt(2),
                            y: self.y,
                            height: h,
                            text: &cells[j][r.clone()],
                            source: source[j] + r.start..source[j] + r.end,
                            marks: &[],
                        },
                    )
                }
            }
            self.y += h;
            self.body_floor = self.body_floor.max(self.y);
            count += 1;
        }
        if repeat {
            return if count == rows {
                Ok(Step::More)
            } else {
                Err(bad("table header exceeds writable column"))
            };
        }
        if count < rows {
            if count > 0 {
                self.c.cell_bytes = all
                    .iter()
                    .zip(starts)
                    .map(|(lines, base)| {
                        lines
                            .get(count)
                            .map(|line| base.unwrap_or(0) + line.range.start)
                    })
                    .collect();
            }
            return Ok(Step::Column);
        }
        self.c.cell_bytes.clear();
        self.c.row += 1;
        if self.c.row == t.rows.len() {
            self.c.advance()
        }
        Ok(Step::More)
    }
    fn table(&mut self, t: &Table) -> io::Result<Step> {
        let repeated = self.empty_column() && t.header_rows > 0 && self.c.row >= t.header_rows;
        let begin = self.y;
        if repeated {
            for r in 0..t.header_rows {
                if !matches!(self.table_row(t, r, true, false)?, Step::More) {
                    return Err(bad("repeating header does not fit"));
                }
            }
        }
        let before = (self.c.row, self.c.cell_bytes.clone());
        let out = self.table_row(t, self.c.row, false, repeated)?;
        if repeated
            && matches!(out, Step::Column)
            && before.0 == self.c.row
            && before.1 == self.c.cell_bytes
            && self.y > begin
        {
            return Err(bad("table header leaves no room for a body row"));
        }
        Ok(out)
    }
    fn endnote(&mut self) -> io::Result<Step> {
        let (id, start) = self.c.endnotes[0];
        let n = &self.doc.notes[&id];
        let text = format!("[{}] {}", n.number, n.text);
        let col = self.column();
        let ls = self
            .types
            .lines(&text[start..], "SimSun, serif", 18, col.width)?;
        let l = &ls[0];
        if self.y + l.height > self.ceiling() {
            if self.empty_column() && self.note_h == 0 {
                return Err(bad("endnote line taller than page"));
            }
            return Ok(Step::Column);
        }
        let range = start + l.range.start..start + l.range.end;
        place(
            &mut self.page,
            l,
            LineAt {
                doc: self.doc.id,
                block: Some(id),
                role: Role::Endnote,
                x: col.x,
                y: self.y,
                height: l.height,
                text: &text[range.clone()],
                source: range,
                marks: &[],
            },
        );
        self.y += l.height;
        self.body_floor = self.body_floor.max(self.y);
        if ls.len() == 1 {
            self.c.endnotes.pop_front();
        } else {
            self.c.endnotes[0].1 = start + ls[1].range.start;
        }
        Ok(Step::More)
    }
    fn bands(&mut self, section_first: usize) -> io::Result<()> {
        let section = self.page.section;
        let s = &self.doc.sections[section];
        let spec = &s.page;
        let body = spec.body();
        let first = spec.title_page && self.page.number == section_first;
        let even = spec.even_bands && self.page.number.is_multiple_of(2);
        for header in [true, false] {
            let story = self.doc.sections[..=section].iter().rev().find_map(|s| {
                let bands = if header {
                    &s.page.header
                } else {
                    &s.page.footer
                };
                (if first {
                    &bands.first
                } else if even {
                    &bands.even
                } else {
                    &bands.default
                })
                .as_ref()
            });
            if let Some(spans) = story {
                let text = expand(
                    spans,
                    self.fields,
                    self.page.number,
                    self.doc,
                    &mut self.cache.fields,
                )
                .text;
                if text.is_empty() {
                    continue;
                }
                let height = self
                    .types
                    .lines(&text, "SimSun, serif", 18, body.width)?
                    .iter()
                    .map(|l| l.height)
                    .sum::<i64>();
                let y = if header {
                    spec.header_distance
                } else {
                    spec.height - spec.footer_distance - height
                };
                plain(
                    &mut self.page,
                    self.types,
                    self.doc.id,
                    None,
                    &text,
                    BoxEmu {
                        x: body.x,
                        y,
                        width: body.width,
                        height,
                    },
                    if header { Role::Header } else { Role::Footer },
                    18,
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn page(
    doc: &WordDocument,
    types: &mut Typesetter<'_>,
    fields: &Fields,
    start: &Cursor,
    number: usize,
) -> io::Result<Cached> {
    let mut c = start.clone();
    let s = &doc.sections[c.section];
    let spec = &s.page;
    let cols = spec.columns()?;
    let mut laid = LaidPage {
        number,
        section: c.section,
        display: DisplayList {
            page: point_rect(BoxEmu {
                x: 0,
                y: 0,
                width: spec.width,
                height: spec.height,
            }),
            items: vec![],
        },
        placements: vec![],
    };
    let paper = BoxEmu {
        x: 0,
        y: 0,
        width: spec.width,
        height: spec.height,
    };
    rect(&mut laid, paper, Some(spec.background), None);
    if let Some((paint, width)) = spec.border {
        let inset = pt(12).min(spec.width / 4).min(spec.height / 4);
        rect(
            &mut laid,
            BoxEmu {
                x: inset,
                y: inset,
                width: spec.width - 2 * inset,
                height: spec.height - 2 * inset,
            },
            None,
            Some((paint, width)),
        )
    }
    let new_section = c.section_first == 0;
    let parity_blank = new_section
        && c.section != 0
        && matches!(
            (s.start, number % 2),
            (SectionBreak::OddPage, 0) | (SectionBreak::EvenPage, 1)
        );
    if !parity_blank && new_section {
        c.section_first = number;
        if spec.numbering == Numbering::EachSection {
            c.line_no = 0
        }
    }
    if spec.numbering == Numbering::EachPage {
        c.line_no = 0
    }
    let top = cols[0].y;
    let cache = Cached {
        start: start.clone(),
        end: start.clone(),
        page: Arc::new(laid.clone()),
        fields: Default::default(),
        bookmarks: vec![],
        headings: vec![],
        through: (c.section, c.block),
    };
    if parity_blank {
        return Ok(cache);
    }
    let mut f = Frame {
        doc,
        types,
        fields,
        cache,
        page: laid,
        c,
        cols,
        col: 0,
        y: top,
        body_floor: top,
        wrap: vec![],
        notes: vec![],
        note_h: 0,
        frame_top: top,
    };
    // A fresh section can start on any physical page. This is distinct from first document page.
    let first = f.c.section_first;
    for (id, shape) in std::mem::take(&mut f.c.pending_floats) {
        f.render_float(id, &shape)?;
    }
    let only_notes = f.c.block >= s.blocks.len()
        && f.c.section + 1 == doc.sections.len()
        && f.c.endnotes.is_empty();
    f.add_notes(if only_notes {
        f.body().height
    } else {
        f.body().height / 3
    })?;
    if !f.c.notes.is_empty() && f.notes.is_empty() {
        return Err(bad("footnote line taller than note area"));
    }
    loop {
        let section = &doc.sections[f.c.section];
        let block = section.blocks.get(f.c.block);
        f.observe(f.c.block);
        let step = match block {
            Some(Block::Paragraph(p)) => {
                let start = f.c.clone();
                let at = (
                    f.page.display.items.len(),
                    f.page.placements.len(),
                    f.wrap.len(),
                    f.y,
                );
                let step = f.paragraph(p, section.blocks.get(f.c.block + 1))?;
                if start.paragraph_page == 0
                    && !matches!(step, Step::More)
                    && f.c.block == start.block
                    && f.c.byte == start.byte
                {
                    // Keep floating anchors with their first line when a footnote or
                    // an oversized line pushes the paragraph to the next column/page.
                    f.c = start;
                    f.page.display.items.truncate(at.0);
                    f.page.placements.truncate(at.1);
                    f.wrap.truncate(at.2);
                    f.y = at.3;
                }
                step
            }
            Some(Block::Table(t)) => f.table(t)?,
            Some(Block::Math {
                id,
                omath,
                size_half_points,
            }) => {
                let eq = crate::math::Formula::omath(omath)?.layout(
                    f.types.shaper,
                    f64::from(*size_half_points) / 2.,
                    Paint::Theme(ColorToken::Text),
                )?;
                let b = BoxEmu {
                    x: f.column().x,
                    y: f.y,
                    width: emu(eq.width),
                    height: emu(eq.height),
                };
                if b.bottom() > f.ceiling() {
                    if f.empty_column() && f.note_h == 0 {
                        return Err(bad("equation taller than writable column"));
                    }
                    Step::Column
                } else {
                    let anchor = SourceAnchor::Text(TextAnchor {
                        document: doc.id,
                        block: *id,
                        start: 0,
                        end: omath.len() as u64,
                    });
                    f.page.display.items.extend(
                        crate::display::math_items(&eq, points(b.x), points(b.y))
                            .into_iter()
                            .map(|mut item| {
                                item.anchor = Some(anchor.clone());
                                item
                            }),
                    );
                    f.page.placements.push(Placement {
                        role: Role::Equation,
                        block: Some(*id),
                        bounds: b,
                        text: omath.clone(),
                        source: 0..omath.len(),
                    });
                    f.y = b.bottom();
                    f.body_floor = f.body_floor.max(f.y);
                    f.c.advance();
                    Step::More
                }
            }
            Some(Block::PageBreak) => {
                f.c.advance();
                Step::Page
            }
            Some(Block::ColumnBreak) => {
                f.c.advance();
                Step::Column
            }
            None if section.page.endnotes_at_section_end && !f.c.endnotes.is_empty() => {
                f.endnote()?
            }
            None if f.c.section + 1 < doc.sections.len() => {
                // Finish pending footnotes on the current section's stock before switching.
                if !f.c.notes.is_empty() || !f.c.pending_floats.is_empty() {
                    Step::Page
                } else {
                    let next = &doc.sections[f.c.section + 1];
                    f.cache.through = f.cache.through.max((f.c.section + 1, 0));
                    let same_stock = section.page.width == next.page.width
                        && section.page.height == next.page.height
                        && section.page.margins == next.page.margins;
                    f.c.section += 1;
                    f.c.block = 0;
                    f.c.section_first = 0;
                    f.c.shape_base = 0;
                    f.c.shape_width = 0;
                    if next.start == SectionBreak::Continuous && same_stock {
                        f.c.section_first = number;
                        f.col = 0;
                        f.cols = next.page.columns()?;
                        f.y = f.body_floor.max(f.y);
                        f.frame_top = f.y;
                        if next.page.numbering == Numbering::EachSection {
                            f.c.line_no = 0
                        }
                        Step::More
                    } else {
                        Step::Page
                    }
                }
            }
            None if !f.c.endnotes.is_empty() => f.endnote()?,
            None => {
                if f.c.notes.is_empty() && f.c.pending_floats.is_empty() {
                    f.c.done = true
                }
                break;
            }
        };
        match step {
            Step::More => {}
            Step::Page => break,
            Step::Column => {
                if f.col + 1 == f.cols.len() {
                    break;
                }
                f.col += 1;
                f.y = f.frame_top;
            }
        }
    }
    f.draw_notes();
    f.bands(first)?;
    f.cache.end = f.c;
    f.cache.page = Arc::new(f.page);
    if !f.cache.end.done && f.cache.start == f.cache.end {
        return Err(bad("pagination made no progress"));
    }
    Ok(f.cache)
}
