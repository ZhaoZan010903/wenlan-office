//! Print pagination over indexed row heights and column widths, in device-independent 96 dpi pixels.
use crate::{Rect, axis::AxisIndex};
use wenlan_model::ModelError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paper {
    A3,
    A4,
    A5,
    Letter,
    Legal,
}
impl Paper {
    fn mm(self) -> (f64, f64) {
        match self {
            Self::A3 => (297., 420.),
            Self::A4 => (210., 297.),
            Self::A5 => (148., 210.),
            Self::Letter => (215.9, 279.4),
            Self::Legal => (215.9, 355.6),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Margins {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}
impl Default for Margins {
    fn default() -> Self {
        Self {
            left: 0.7,
            right: 0.7,
            top: 0.75,
            bottom: 0.75,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Scale {
    Percent(u16),
    Fit {
        wide: Option<u32>,
        tall: Option<u32>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    AcrossThenDown,
    DownThenAcross,
}
#[derive(Clone, Debug)]
pub struct PrintSetup {
    pub paper: Paper,
    pub landscape: bool,
    pub margins_inches: Margins,
    pub areas: Vec<Rect>,
    pub repeat_rows: Option<(u32, u32)>,
    pub repeat_columns: Option<(u32, u32)>,
    /// A break starts a new body band at this zero-based logical rank.
    pub row_breaks: Vec<u32>,
    pub column_breaks: Vec<u32>,
    pub scale: Scale,
    pub show_axis_headers: bool,
    pub order: Order,
    pub horizontal_center: bool,
    pub vertical_center: bool,
    pub binding: Option<PrintBinding>,
}
#[derive(Clone, Debug)]
pub struct PrintBinding {
    pub sheet: wenlan_model::id::SheetId,
    pub areas: Vec<crate::rules::BoundRect>,
    pub rows: Option<(wenlan_model::sheet::RowId, wenlan_model::sheet::RowId)>,
    pub columns: Option<(wenlan_model::sheet::ColId, wenlan_model::sheet::ColId)>,
    pub row_breaks: Vec<wenlan_model::sheet::RowId>,
    pub column_breaks: Vec<wenlan_model::sheet::ColId>,
}
impl Default for PrintSetup {
    fn default() -> Self {
        Self {
            paper: Paper::A4,
            landscape: false,
            margins_inches: Margins::default(),
            areas: vec![],
            repeat_rows: None,
            repeat_columns: None,
            row_breaks: vec![],
            column_breaks: vec![],
            scale: Scale::Percent(100),
            show_axis_headers: false,
            order: Order::DownThenAcross,
            horizontal_center: false,
            vertical_center: false,
            binding: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub first: u32,
    pub last: u32,
    pub repeated: Option<(u32, u32)>,
}
#[derive(Clone, Copy, Debug)]
pub struct Page {
    /// One-based page number across all print areas, also when requesting a subrange.
    pub number: u64,
    pub area: usize,
    pub rows: Band,
    pub columns: Band,
    pub scale: f64,
}
#[derive(Clone, Debug)]
struct Group {
    start: u64,
    rows: Vec<Band>,
    cols: Vec<Band>,
    scale: f64,
}
#[derive(Clone, Debug)]
pub struct Pagination {
    pub paper_mm: (f64, f64),
    pub page_count: u64,
    order: Order,
    groups: Vec<Group>,
}
impl Pagination {
    /// Inclusive one-based print selection. Pages and their bands are resolved on demand.
    pub fn selected(
        &self,
        from: u64,
        to: u64,
    ) -> Result<impl Iterator<Item = Page> + '_, ModelError> {
        if from == 0 || from > to || to > self.page_count {
            return Err(err("invalid selected page range"));
        }
        Ok((from - 1..to).filter_map(|i| self.page(i)))
    }
    /// Resolve only page bands intersecting a visible rank rectangle, preserving print order.
    pub fn visible(&self, top: u32, bottom: u32, left: u32, right: u32) -> Vec<Page> {
        let mut pages = Vec::new();
        for g in &self.groups {
            let begin = g.rows.partition_point(|b| b.last < top);
            let first = g.cols.partition_point(|b| b.last < left);
            for (r, _) in g
                .rows
                .iter()
                .enumerate()
                .skip(begin)
                .take_while(|(_, b)| b.first <= bottom)
            {
                for (c, _) in g
                    .cols
                    .iter()
                    .enumerate()
                    .skip(first)
                    .take_while(|(_, b)| b.first <= right)
                {
                    let offset = match self.order {
                        Order::DownThenAcross => c * g.rows.len() + r,
                        Order::AcrossThenDown => r * g.cols.len() + c,
                    };
                    if let Some(p) = self.page(g.start + offset as u64) {
                        pages.push(p);
                    }
                }
            }
        }
        pages.sort_by_key(|p| p.number);
        pages
    }
    /// Index starts at zero. A page carries compact ranges and never expands an entire print area.
    pub fn page(&self, index: u64) -> Option<Page> {
        if index >= self.page_count {
            return None;
        }
        let area = self.groups.partition_point(|g| g.start <= index) - 1;
        let g = &self.groups[area];
        let n = index - g.start;
        let (r, c) = match self.order {
            Order::AcrossThenDown => (n / g.cols.len() as u64, n % g.cols.len() as u64),
            Order::DownThenAcross => (n % g.rows.len() as u64, n / g.rows.len() as u64),
        };
        Some(Page {
            number: index + 1,
            area,
            rows: g.rows[r as usize],
            columns: g.cols[c as usize],
            scale: g.scale,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MergeFragment {
    pub visible: Rect,
    pub includes_anchor: bool,
}
impl Page {
    /// The same merge can appear in body and title rectangles. Draw its text only in the rectangle that includes its anchor.
    pub fn merge_fragments(&self, merged: Rect) -> Vec<MergeFragment> {
        let mut pieces = vec![];
        for (top, bottom) in self
            .rows
            .repeated
            .into_iter()
            .chain([(self.rows.first, self.rows.last)])
        {
            for (left, right) in self
                .columns
                .repeated
                .into_iter()
                .chain([(self.columns.first, self.columns.last)])
            {
                if let Ok(visible) = Rect::new(
                    top.max(merged.top),
                    left.max(merged.left),
                    bottom.min(merged.bottom),
                    right.min(merged.right),
                ) {
                    pieces.push(MergeFragment {
                        visible,
                        includes_anchor: visible.contains(merged.top, merged.left),
                    });
                }
            }
        }
        pieces
    }
}
fn err(s: &str) -> ModelError {
    ModelError::new(s)
}
struct AxisPages<'a> {
    axis: &'a AxisIndex,
    start: u32,
    end: u32,
    titles: Option<(u32, u32)>,
    available: f64,
    head: f64,
    breaks: &'a [u32],
    merges: Vec<(u32, u32)>,
}
impl AxisPages<'_> {
    fn px(&self, r: u32) -> Result<f64, ModelError> {
        self.axis
            .pixel_at(r)
            .map(|n| n as f64)
            .ok_or_else(|| err("print position outside axis"))
    }
    fn bands(&self, scale: f64, limit: Option<u32>) -> Result<Vec<Band>, ModelError> {
        let mut result = Vec::new();
        let mut first = self.start;
        while first <= self.end {
            let repeated = self
                .titles
                .and_then(|(a, b)| (a < first).then(|| (a, b.min(first - 1))));
            let titles = match repeated {
                Some((a, b)) => self.px(b + 1)? - self.px(a)?,
                None => 0.,
            };
            let available = self.available / scale - self.head - titles;
            if available <= 0. {
                return Err(err("repeated titles or headings use the entire page"));
            }
            let boundary = self.px(first)? + available + 0.001;
            let mut last = if self.px(self.end + 1)? <= boundary {
                self.end
            } else {
                let mut lo = first;
                let mut hi = self.end + 1;
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if self.px(mid)? <= boundary {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                // Keep an individually oversized row or column on its own page.
                first.max(lo.saturating_sub(1))
            };
            let manual = self
                .breaks
                .get(self.breaks.partition_point(|&x| x <= first))
                .copied();
            if let Some(next) = manual.filter(|&n| n <= last + 1) {
                last = next - 1;
            } else {
                // A merge that fits on a fresh page moves intact. Oversized merges are clipped per page.
                loop {
                    let next = self
                        .merges
                        .iter()
                        .filter(|&&(a, b)| first < a && a <= last && last < b)
                        .map(|m| m.0 - 1)
                        .min();
                    match next {
                        Some(n) => last = n,
                        None => break,
                    }
                }
            }
            result.push(Band {
                first,
                last,
                repeated,
            });
            first = last + 1;
            if limit.is_some_and(|n| result.len() as u64 > u64::from(n)) {
                break;
            }
        }
        Ok(result)
    }
    fn fits(&self, scale: f64, limit: Option<u32>) -> bool {
        limit.is_none_or(|n| {
            self.bands(scale, Some(n))
                .is_ok_and(|b| b.len() as u64 <= u64::from(n))
        })
    }
}
impl PrintSetup {
    pub fn bind(&mut self, sheet: &wenlan_model::sheet::Sheet) -> Result<(), ModelError> {
        use crate::rules::BoundRect;
        use wenlan_model::sheet::Address;
        let pos = |r, c| {
            sheet
                .ids_at(Address::new(r, c)?)
                .ok_or_else(|| err("title outside worksheet"))
        };
        let areas = self
            .areas
            .iter()
            .map(|r| BoundRect::bind(sheet, *r))
            .collect::<Result<_, _>>()?;
        let rows = self
            .repeat_rows
            .map(|(a, b)| Ok::<_, ModelError>((pos(a, 0)?.0, pos(b, 0)?.0)))
            .transpose()?;
        let columns = self
            .repeat_columns
            .map(|(a, b)| Ok::<_, ModelError>((pos(0, a)?.1, pos(0, b)?.1)))
            .transpose()?;
        self.binding = Some(PrintBinding {
            sheet: sheet.id,
            areas,
            rows,
            columns,
            row_breaks: self
                .row_breaks
                .iter()
                .map(|&n| Ok::<_, ModelError>(pos(n, 0)?.0))
                .collect::<Result<_, _>>()?,
            column_breaks: self
                .column_breaks
                .iter()
                .map(|&n| Ok::<_, ModelError>(pos(0, n)?.1))
                .collect::<Result<_, _>>()?,
        });
        Ok(())
    }
    fn resolve(&self, rows: &AxisIndex, cols: &AxisIndex) -> Result<Self, ModelError> {
        let Some(b) = &self.binding else {
            return Ok(self.clone());
        };
        let r = |id: wenlan_model::sheet::RowId| {
            rows.rank(id.run, id.offset)
                .ok_or_else(|| err("detached print row"))
        };
        let c = |id: wenlan_model::sheet::ColId| {
            cols.rank(id.run, id.offset)
                .ok_or_else(|| err("detached print column"))
        };
        let mut out = self.clone();
        out.binding = None;
        out.row_breaks = b
            .row_breaks
            .iter()
            .copied()
            .map(r)
            .collect::<Result<_, _>>()?;
        out.column_breaks = b
            .column_breaks
            .iter()
            .copied()
            .map(c)
            .collect::<Result<_, _>>()?;
        out.areas = b
            .areas
            .iter()
            .map(|a| Rect::new(r(a.first.0)?, c(a.first.1)?, r(a.last.0)?, c(a.last.1)?))
            .collect::<Result<_, _>>()?;
        out.repeat_rows = b
            .rows
            .map(|(a, b)| Ok::<_, ModelError>((r(a)?, r(b)?)))
            .transpose()?;
        out.repeat_columns = b
            .columns
            .map(|(a, b)| Ok::<_, ModelError>((c(a)?, c(b)?)))
            .transpose()?;
        Ok(out)
    }
    pub fn pins(
        &self,
        sheet: &wenlan_model::sheet::Sheet,
    ) -> Result<Vec<wenlan_model::sheet::AxisPin>, ModelError> {
        use wenlan_model::sheet::{MAX_COLUMNS, MAX_ROWS, PinRole};
        if let Some(b) = &self.binding {
            if b.sheet != sheet.id {
                return Err(err("print sheet mismatch"));
            }
            return self
                .resolve(
                    &AxisIndex::from_model(&sheet.rows, 20)?,
                    &AxisIndex::from_model(&sheet.columns, 64)?,
                )?
                .pins(sheet);
        }
        let mut pins = Vec::new();
        for r in &self.areas {
            pins.extend(crate::rules::range_pins(sheet, *r, PinRole::Print)?);
        }
        let axes = [(self.repeat_rows, true), (self.repeat_columns, false)]
            .into_iter()
            .chain(self.row_breaks.iter().map(|&r| (Some((r, r)), true)))
            .chain(self.column_breaks.iter().map(|&c| (Some((c, c)), false)));
        for (title, rows) in axes {
            if let Some((a, b)) = title {
                let rect = if rows {
                    Rect::new(a, 0, b, 0)?
                } else {
                    Rect::new(0, a, 0, b)?
                };
                let axis = if rows { &sheet.rows } else { &sheet.columns };
                let limit = if rows { MAX_ROWS } else { MAX_COLUMNS };
                if a > b || b >= limit {
                    return Err(err("invalid repeated title axis"));
                }
                let axis_pins = crate::rules::range_pins(sheet, rect, PinRole::Print)?;
                let runs: std::collections::BTreeSet<_> = axis.runs.iter().map(|r| r.id).collect();
                pins.extend(
                    axis_pins
                        .into_iter()
                        .filter(|p| runs.contains(&p.slice.run)),
                );
            }
        }
        Ok(pins)
    }
    pub fn paginate(
        &self,
        rows: &AxisIndex,
        cols: &AxisIndex,
        used: Rect,
    ) -> Result<Pagination, ModelError> {
        self.paginate_with_merges(rows, cols, used, &[])
    }
    pub fn paginate_with_merges(
        &self,
        rows: &AxisIndex,
        cols: &AxisIndex,
        used: Rect,
        merges: &[Rect],
    ) -> Result<Pagination, ModelError> {
        if self.binding.is_some() {
            return self
                .resolve(rows, cols)?
                .paginate_with_merges(rows, cols, used, merges);
        }
        let mut row_breaks = self.row_breaks.clone();
        row_breaks.sort_unstable();
        row_breaks.dedup();
        let mut col_breaks = self.column_breaks.clone();
        col_breaks.sort_unstable();
        col_breaks.dedup();
        if row_breaks.last().is_some_and(|&r| r >= rows.len())
            || col_breaks.last().is_some_and(|&c| c >= cols.len())
        {
            return Err(err("manual break outside axes"));
        }
        let (mut w, mut h) = self.paper.mm();
        if self.landscape {
            std::mem::swap(&mut w, &mut h);
        }
        let m = self.margins_inches;
        if [m.left, m.right, m.top, m.bottom]
            .into_iter()
            .any(|v| !v.is_finite() || v < 0.)
        {
            return Err(err("invalid paper margins"));
        }
        let width = 96. * (w / 25.4 - m.left - m.right);
        let height = 96. * (h / 25.4 - m.top - m.bottom);
        if width < 10. || height < 10. {
            return Err(err("paper has no usable body"));
        }
        for (title, n) in [
            (self.repeat_rows, rows.len()),
            (self.repeat_columns, cols.len()),
        ] {
            if title.is_some_and(|(a, b)| a > b || b >= n) {
                return Err(err("invalid repeated titles"));
            }
        }
        let mut groups = vec![];
        let mut count = 0u64;
        let areas = if self.areas.is_empty() {
            std::slice::from_ref(&used)
        } else {
            &self.areas
        };
        for &area in areas {
            Rect::new(area.top, area.left, area.bottom, area.right)?;
            if area.bottom >= rows.len() || area.right >= cols.len() {
                return Err(err("print area outside sheet"));
            }
            let x = AxisPages {
                axis: cols,
                start: area.left,
                end: area.right,
                titles: self.repeat_columns,
                available: width,
                head: if self.show_axis_headers { 40. } else { 0. },
                breaks: &col_breaks,
                merges: merges
                    .iter()
                    .filter(|m| m.intersects(area))
                    .map(|m| (m.left, m.right))
                    .collect(),
            };
            let y = AxisPages {
                axis: rows,
                start: area.top,
                end: area.bottom,
                titles: self.repeat_rows,
                available: height,
                head: if self.show_axis_headers { 20. } else { 0. },
                breaks: &row_breaks,
                merges: merges
                    .iter()
                    .filter(|m| m.intersects(area))
                    .map(|m| (m.top, m.bottom))
                    .collect(),
            };
            let scale = match self.scale {
                Scale::Percent(v) if (10..=400).contains(&v) => f64::from(v) / 100.,
                Scale::Percent(_) => return Err(err("scale outside 10–400 percent")),
                Scale::Fit { wide, tall } => {
                    let wide = wide.filter(|v| *v > 0);
                    let tall = tall.filter(|v| *v > 0);
                    if x.fits(1., wide) && y.fits(1., tall) {
                        1.
                    } else {
                        let (mut low, mut high) = (0.1, 1.);
                        if !x.fits(low, wide) || !y.fits(low, tall) {
                            return Err(err(
                                "fit target incompatible with breaks or minimum scale",
                            ));
                        }
                        for _ in 0..24 {
                            let mid = (low + high) / 2.;
                            if x.fits(mid, wide) && y.fits(mid, tall) {
                                low = mid;
                            } else {
                                high = mid;
                            }
                        }
                        low
                    }
                }
            };
            let xs = x.bands(scale, None)?;
            let ys = y.bands(scale, None)?;
            let pages = (xs.len() as u64)
                .checked_mul(ys.len() as u64)
                .ok_or_else(|| err("page count overflow"))?;
            groups.push(Group {
                start: count,
                rows: ys,
                cols: xs,
                scale,
            });
            count = count
                .checked_add(pages)
                .ok_or_else(|| err("page count overflow"))?;
        }
        Ok(Pagination {
            paper_mm: (w, h),
            page_count: count,
            order: self.order,
            groups,
        })
    }
}
