//! Sorting moves either axis identities or a rectangular selection. Filters are read-only views.
use crate::{FormulaBook, GridRead, Rect, Scalar, style::Styles};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};
use wenlan_model::{ModelError, id::SheetId};

pub(crate) fn display(v: &Scalar) -> String {
    match v {
        Scalar::Blank => String::new(),
        Scalar::Number(n) => n.to_string(),
        Scalar::Text(s) => s.clone(),
        Scalar::Boolean(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        Scalar::Error(e) => e.to_string(),
    }
}
pub(crate) fn compare(a: &Scalar, b: &Scalar) -> Ordering {
    fn rank(v: &Scalar) -> u8 {
        match v {
            Scalar::Number(_) => 0,
            Scalar::Text(_) => 1,
            Scalar::Boolean(_) => 2,
            Scalar::Error(_) => 3,
            Scalar::Blank => 4,
        }
    }
    match (a, b) {
        (Scalar::Number(a), Scalar::Number(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
        (Scalar::Text(a), Scalar::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
        (Scalar::Boolean(a), Scalar::Boolean(b)) => a.cmp(b),
        (Scalar::Error(a), Scalar::Error(b)) => a.to_string().cmp(&b.to_string()),
        _ => rank(a).cmp(&rank(b)),
    }
}
#[derive(Clone, Copy, Debug)]
pub struct SortKey {
    pub column: u32,
    pub descending: bool,
}

fn validate_sort(area: Rect, keys: &[SortKey]) -> Result<(), ModelError> {
    Rect::new(area.top, area.left, area.bottom, area.right)?;
    if keys.is_empty()
        || keys
            .iter()
            .any(|k| k.column < area.left || k.column > area.right)
    {
        return Err(ModelError::new("sort key outside selection"));
    }
    let mut columns = BTreeSet::new();
    if keys.iter().any(|k| !columns.insert(k.column)) {
        return Err(ModelError::new("duplicate sort key"));
    }
    Ok(())
}

/// Run-length permutation in destination order. Each half-open range is a
/// consecutive sequence of absolute pre-sort row ranks. The inverse index
/// has one entry per range and supports moving an individual stored cell.
pub struct RowOrder {
    sources: Vec<Range<u32>>,
    by_source: Vec<(u32, u32)>,
    extent: Range<u32>,
}
impl RowOrder {
    pub fn source_spans(&self) -> &[Range<u32>] {
        &self.sources
    }
    /// Capacity of the two owned permutation buffers, excluding allocator overhead.
    pub fn buffer_bytes(&self) -> usize {
        self.sources.capacity() * std::mem::size_of::<Range<u32>>()
            + self.by_source.capacity() * std::mem::size_of::<(u32, u32)>()
    }
    pub fn destination(&self, source: u32) -> Option<u32> {
        if !self.extent.contains(&source) {
            return None;
        }
        let i = self
            .by_source
            .partition_point(|(start, _)| *start <= source);
        let (start, dest) = self.by_source[i - 1];
        Some(dest + (source - start))
    }
    fn identity(&self) -> bool {
        self.sources.len() == 1
    }
}

pub fn row_order(
    grid: &impl GridRead,
    sheet: SheetId,
    area: Rect,
    keys: &[SortKey],
) -> Result<RowOrder, ModelError> {
    validate_sort(area, keys)?;
    Ok(build_order(grid, sheet, area, keys))
}
fn build_order(grid: &impl GridRead, sheet: SheetId, area: Rect, keys: &[SortKey]) -> RowOrder {
    let mut columns = BTreeMap::new();
    let mut keyed = BTreeSet::new();
    for k in keys {
        let mut vals = BTreeMap::new();
        grid.visit(
            sheet,
            Rect {
                left: k.column,
                right: k.column,
                ..area
            },
            &mut |r, _, v| {
                if v != Scalar::Blank {
                    vals.insert(r, v);
                    keyed.insert(r);
                }
            },
        );
        columns.insert(k.column, vals);
    }
    let mut order: Vec<_> = keyed.iter().copied().collect();
    order.sort_by(|a, b| {
        for k in keys {
            let col = &columns[&k.column];
            let v = col.get(a).unwrap_or(&Scalar::Blank);
            let w = col.get(b).unwrap_or(&Scalar::Blank);
            let mut cmp = compare(v, w);
            if k.descending && !matches!(v, Scalar::Blank) && !matches!(w, Scalar::Blank) {
                cmp = cmp.reverse();
            }
            if !cmp.is_eq() {
                return cmp;
            }
        }
        Ordering::Equal
    });
    let extent = area.top..area.bottom + 1;
    let mut sources = Vec::<Range<u32>>::new();
    let mut append = |r: Range<u32>| {
        if r.is_empty() {
            return;
        }
        if let Some(last) = sources.last_mut()
            && last.end == r.start
        {
            last.end = r.end;
        } else {
            sources.push(r);
        }
    };
    for row in order {
        append(row..row + 1);
    }
    // Blank keys sort last in either direction. Their stable order consists
    // precisely of the gaps between occupied key rows.
    let mut cursor = extent.start;
    for row in keyed {
        append(cursor..row);
        cursor = row + 1;
    }
    append(cursor..extent.end);
    let mut dest = extent.start;
    let mut by_source: Vec<_> = sources
        .iter()
        .map(|r| {
            let location = (r.start, dest);
            dest += r.end - r.start;
            location
        })
        .collect();
    by_source.sort_unstable_by_key(|(start, _)| *start);
    RowOrder {
        sources,
        by_source,
        extent,
    }
}
/// Explicitly materialize every source rank for clients requiring a dense permutation.
pub fn sorted_rows(
    grid: &impl GridRead,
    sheet: SheetId,
    area: Rect,
    keys: &[SortKey],
) -> Result<Vec<u32>, ModelError> {
    Ok(row_order(grid, sheet, area, keys)?
        .sources
        .into_iter()
        .flatten()
        .collect())
}
fn current_order(
    book: &mut FormulaBook,
    sheet: SheetId,
    area: Rect,
    keys: &[SortKey],
) -> Result<RowOrder, ModelError> {
    validate_sort(area, keys)?;
    if book.rows(sheet).is_none() {
        return Err(ModelError::new("unknown worksheet"));
    }
    book.recalculate();
    Ok(build_order(book, sheet, area, keys))
}
pub fn sort_rows(
    book: &mut FormulaBook,
    sheet: SheetId,
    area: Rect,
    keys: &[SortKey],
) -> Result<(), ModelError> {
    let order = current_order(book, sheet, area, keys)?;
    if order.identity() {
        return Ok(());
    }
    let axis = book.rows(sheet).expect("validated worksheet");
    let mut slices = Vec::new();
    for ranks in order.source_spans() {
        slices.extend(axis.slices(ranks.start, ranks.end - ranks.start)?);
    }
    book.reorder_row_slices(sheet, area.top, &slices)?;
    book.recalculate();
    Ok(())
}
pub fn sort_rect(
    book: &mut FormulaBook,
    styles: &mut Styles,
    sheet: SheetId,
    area: Rect,
    keys: &[SortKey],
) -> Result<(), ModelError> {
    let order = current_order(book, sheet, area, keys)?;
    if order.identity() {
        return Ok(());
    }
    let mut patch = BTreeMap::new();
    for (r, c) in book.input_positions(sheet, area) {
        let dest = order.destination(r).expect("cell within permutation");
        if dest == r {
            continue;
        }
        // A destination written by an earlier source must survive this clear.
        patch.entry((r, c)).or_insert(None);
        let copied = book.copy_formula(sheet, (r, c), (dest, c))?;
        patch.insert((dest, c), copied);
    }
    let staged = styles.prepare_permutation(book, sheet, area, |r| order.destination(r))?;
    book.set_cells_atomic(
        sheet,
        patch.into_iter().map(|((r, c), v)| (r, c, v)).collect(),
    )?;
    styles.apply_permutation(sheet, staged);
    book.recalculate();
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Filter {
    pub area: Rect,
    /// Absolute column -> admitted displayed values.
    pub columns: BTreeMap<u32, Vec<String>>,
    pub binding: Option<crate::rules::SourceBinding>,
}
impl Filter {
    pub fn new(
        sheet: &wenlan_model::sheet::Sheet,
        area: Rect,
        columns: BTreeMap<u32, Vec<String>>,
    ) -> Result<Self, ModelError> {
        if columns.keys().any(|c| *c < area.left || *c > area.right) {
            return Err(ModelError::new("invalid filter field"));
        }
        Ok(Self {
            area,
            columns,
            binding: Some(crate::rules::SourceBinding::new(sheet, area)?),
        })
    }
    fn resolved(&self, area: Rect, cols: &[Option<u32>]) -> Result<Self, ModelError> {
        let mut columns = BTreeMap::new();
        for (&c, items) in &self.columns {
            let k = c
                .checked_sub(self.area.left)
                .and_then(|f| cols.get(f as usize).copied().flatten())
                .ok_or_else(|| ModelError::new("invalid bound filter field"))?;
            columns.insert(area.left + k, items.clone());
        }
        Ok(Self {
            area,
            columns,
            binding: None,
        })
    }
    pub fn pins(
        &self,
        sheet: &wenlan_model::sheet::Sheet,
    ) -> Result<Vec<wenlan_model::sheet::AxisPin>, ModelError> {
        if let Some(b) = &self.binding {
            if b.area.sheet != sheet.id {
                return Err(ModelError::new("filter sheet mismatch"));
            }
            let role = wenlan_model::sheet::PinRole::Filter;
            let mut out = b.area.pins(sheet, role)?;
            for c in self.columns.keys() {
                let i = c
                    .checked_sub(self.area.left)
                    .ok_or_else(|| ModelError::new("invalid filter field"))?;
                crate::rules::protect_column(&mut out, b.field(i)?, role);
            }
            return Ok(out);
        }
        crate::rules::range_pins(sheet, self.area, wenlan_model::sheet::PinRole::Filter)
    }
    /// The header is always visible. Implicit blanks are evaluated in contiguous runs.
    pub fn visible_bands(
        &self,
        grid: &impl GridRead,
        sheet: SheetId,
    ) -> Result<Vec<(u32, u32)>, ModelError> {
        if let Some(b) = &self.binding {
            if b.area.sheet != sheet {
                return Err(ModelError::new("filter sheet mismatch"));
            }
            let (area, cols) = b.project(|r, c| grid.stable_position(sheet, r, c))?;
            return self.resolved(area, &cols)?.visible_bands(grid, sheet);
        }
        let a = self.area;
        Rect::new(a.top, a.left, a.bottom, a.right)?;
        if self.columns.keys().any(|c| *c < a.left || *c > a.right) {
            return Err(ModelError::new("invalid filter column"));
        }
        let mut columns = vec![];
        let mut occupied = BTreeSet::new();
        for (&c, choices) in &self.columns {
            let mut rows = BTreeMap::new();
            grid.visit(
                sheet,
                Rect {
                    left: c,
                    right: c,
                    ..a
                },
                &mut |r, _, v| {
                    if r > a.top {
                        occupied.insert(r);
                        rows.insert(r, display(&v).to_lowercase());
                    }
                },
            );
            columns.push((
                choices
                    .iter()
                    .map(|s| s.to_lowercase())
                    .collect::<BTreeSet<_>>(),
                rows,
            ));
        }
        let blank = columns.iter().all(|(choices, _)| choices.contains(""));
        let mut spans: Vec<(u32, u32)> = vec![(a.top, a.top)];
        let mut add = |start: u32, end: u32| {
            if start > end {
                return;
            }
            if let Some(last) = spans.last_mut()
                && last.1.checked_add(1) == Some(start)
            {
                last.1 = end;
            } else {
                spans.push((start, end));
            }
        };
        let mut cursor = a.top + 1;
        for row in occupied {
            if blank {
                add(cursor, row - 1);
            }
            if columns.iter().all(|(choices, data)| {
                choices.contains(data.get(&row).map(String::as_str).unwrap_or(""))
            }) {
                add(row, row);
            }
            cursor = row + 1;
        }
        if blank {
            add(cursor, a.bottom);
        }
        Ok(spans)
    }
}
