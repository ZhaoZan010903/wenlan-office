//! Sparse pivot aggregation. Slicer selections are normalized against source members before any filters run.
mod detail;
use crate::{GridRead, Rect, Scalar, sort::display};
pub use detail::{DetailField, DetailPage, DetailRow, DrillTarget};
use std::collections::{BTreeMap, BTreeSet};
use wenlan_model::{
    ModelError,
    id::SheetId,
    sheet::{AxisPin, CellInput, PinRole, Sheet},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Member {
    Blank,
    Number(f64),
    Text(String),
    Boolean(bool),
    Error(String),
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Blank,
    Number(u64),
    Text(String),
    Boolean(bool),
    Error(String),
}
impl Member {
    fn from_scalar(v: &Scalar) -> Self {
        match v {
            Scalar::Blank => Self::Blank,
            Scalar::Number(n) => Self::Number(*n),
            Scalar::Text(s) if s.is_empty() => Self::Blank,
            Scalar::Text(s) => Self::Text(s.clone()),
            Scalar::Boolean(v) => Self::Boolean(*v),
            Scalar::Error(e) => Self::Error(e.to_string()),
        }
    }
    fn key(&self) -> Key {
        match self {
            Self::Blank => Key::Blank,
            Self::Number(n) => Key::Number(if *n == 0. { 0 } else { n.to_bits() }),
            Self::Text(s) if s.is_empty() => Key::Blank,
            Self::Text(s) => Key::Text(s.to_lowercase()),
            Self::Boolean(v) => Key::Boolean(*v),
            Self::Error(s) => Key::Error(s.clone()),
        }
    }
    fn label(&self) -> Scalar {
        match self {
            Self::Blank => Scalar::Text("(空白)".into()),
            Self::Number(n) => Scalar::Number(*n),
            Self::Text(s) | Self::Error(s) => Scalar::Text(s.clone()),
            Self::Boolean(v) => Scalar::Boolean(*v),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Slicer {
    pub field: u32,
    pub selected: Option<Vec<Member>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Summary {
    Sum,
    Count,
    Average,
    Min,
    Max,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Tabular,
    Compact,
}
#[derive(Clone, Debug)]
pub struct Pivot {
    pub source_sheet: SheetId,
    pub source: Rect,
    /// Zero-based column offsets within the source.
    pub row_fields: Vec<u32>,
    pub column_field: Option<u32>,
    pub data_field: u32,
    pub summary: Summary,
    pub slicers: Vec<Slicer>,
    pub layout: Layout,
    pub subtotal_fields: Option<Vec<u32>>,
    pub manual_order: BTreeMap<u32, Vec<Member>>,
    pub caption: Option<String>,
    pub binding: Option<crate::rules::SourceBinding>,
}
#[derive(Debug, Clone, Default)]
struct Stat {
    count: u64,
    numeric: u64,
    sum: f64,
    min: Option<f64>,
    max: Option<f64>,
}
impl Stat {
    fn add(&mut self, v: &Scalar) {
        if !matches!(v, Scalar::Blank) && !matches!(v,Scalar::Text(s) if s.is_empty()) {
            self.count += 1;
        }
        if let Scalar::Number(n) = v {
            self.numeric += 1;
            self.sum += n;
            self.min = Some(self.min.unwrap_or(*n).min(*n));
            self.max = Some(self.max.unwrap_or(*n).max(*n));
        }
    }
    fn value(&self, s: Summary) -> Scalar {
        let n = match s {
            Summary::Count => Some(self.count as f64),
            Summary::Sum => Some(self.sum),
            Summary::Min => self.min,
            Summary::Max => self.max,
            Summary::Average => (self.numeric > 0).then(|| self.sum / self.numeric as f64),
        };
        n.map(Scalar::Number).unwrap_or(Scalar::Blank)
    }
}
#[derive(Debug, Clone, Default)]
struct Branch {
    children: Vec<usize>,
    seen: BTreeSet<usize>,
    stats: BTreeMap<Option<usize>, Stat>,
}
impl Branch {
    fn add(&mut self, column: Option<usize>, v: &Scalar) {
        self.stats.entry(None).or_default().add(v);
        if let Some(c) = column {
            self.stats.entry(Some(c)).or_default().add(v);
        }
    }
}
#[derive(Clone, Debug)]
pub struct ReportRow {
    values: BTreeMap<usize, Scalar>,
    path: Option<Vec<usize>>,
}
impl ReportRow {
    fn labels(line: Vec<Scalar>) -> Self {
        Self {
            path: None,
            values: line
                .into_iter()
                .enumerate()
                .filter(|(_, v)| !matches!(v, Scalar::Blank))
                .collect(),
        }
    }
    pub fn nonempty(&self) -> impl Iterator<Item = (usize, &Scalar)> {
        self.values.iter().map(|(&i, v)| (i, v))
    }
    pub fn get(&self, col: usize) -> Option<&Scalar> {
        self.values.get(&col)
    }
}
impl std::ops::Index<usize> for ReportRow {
    type Output = Scalar;
    fn index(&self, col: usize) -> &Self::Output {
        self.values.get(&col).unwrap_or(&Scalar::Blank)
    }
}
#[derive(Clone, Debug)]
pub struct PivotReport {
    /// Includes column headings, group rows, subtotals and a final grand total.
    pub cells: Vec<ReportRow>,
    pub columns: u32,
    pub indent: Vec<u32>,
    pub members: Vec<Vec<Member>>,
    pub slicers: Vec<Slicer>,
    pub grand_total: Scalar,
    definition: Pivot,
    row_axes: Vec<u32>,
    column_axis: Option<u32>,
    column_members: Vec<usize>,
    label_width: usize,
}
fn error(message: &str) -> ModelError {
    ModelError::new(message)
}
impl Pivot {
    pub fn bind(&mut self, sheet: &Sheet) -> Result<(), ModelError> {
        if sheet.id != self.source_sheet {
            return Err(error("pivot source sheet mismatch"));
        }
        self.binding = Some(crate::rules::SourceBinding::new(sheet, self.source)?);
        Ok(())
    }
    pub fn from_sheet(
        sheet: &Sheet,
        area: Rect,
        rows: Vec<u32>,
        value: u32,
        summary: Summary,
    ) -> Result<Self, ModelError> {
        let mut p = Self::new(sheet.id, area, rows, value, summary);
        p.bind(sheet)?;
        Ok(p)
    }
    fn resolved(&self, area: Rect, cols: &[Option<u32>]) -> Result<Self, ModelError> {
        let col = |f: u32| {
            cols.get(f as usize)
                .copied()
                .flatten()
                .ok_or_else(|| error("invalid bound pivot field"))
        };
        let mut p = self.clone();
        p.binding = None;
        p.source = area;
        p.row_fields = p
            .row_fields
            .into_iter()
            .map(col)
            .collect::<Result<_, _>>()?;
        p.data_field = col(p.data_field)?;
        p.column_field = p.column_field.map(col).transpose()?;
        p.subtotal_fields = p
            .subtotal_fields
            .map(|fields| fields.into_iter().map(col).collect::<Result<_, _>>())
            .transpose()?;
        p.manual_order = p
            .manual_order
            .into_iter()
            .map(|(f, v)| Ok((col(f)?, v)))
            .collect::<Result<_, ModelError>>()?;
        for s in &mut p.slicers {
            s.field = col(s.field)?;
        }
        Ok(p)
    }
    pub fn pins(&self, sheet: &Sheet) -> Result<Vec<AxisPin>, ModelError> {
        if sheet.id != self.source_sheet {
            return Err(error("pivot sheet mismatch"));
        }
        if let Some(binding) = &self.binding {
            let mut out = binding.area.pins(sheet, PinRole::Pivot)?;
            for f in self
                .row_fields
                .iter()
                .copied()
                .chain(self.column_field)
                .chain([self.data_field])
                .chain(self.manual_order.keys().copied())
            {
                crate::rules::protect_column(&mut out, binding.field(f)?, PinRole::Pivot);
            }
            for slicer in &self.slicers {
                let c = binding.field(slicer.field)?;
                let a = crate::rules::BoundRect {
                    sheet: sheet.id,
                    first: (binding.area.first.0, c),
                    last: (binding.area.last.0, c),
                };
                out.extend(a.pins(sheet, PinRole::Slicer)?);
            }
            return Ok(out);
        }
        let mut pins = crate::rules::range_pins(sheet, self.source, PinRole::Pivot)?;
        for slicer in &self.slicers {
            let c = self
                .source
                .left
                .checked_add(slicer.field)
                .filter(|c| *c <= self.source.right)
                .ok_or_else(|| error("invalid slicer"))?;
            pins.extend(crate::rules::range_pins(
                sheet,
                Rect {
                    left: c,
                    right: c,
                    ..self.source
                },
                PinRole::Slicer,
            )?);
        }
        Ok(pins)
    }
    pub fn new(
        sheet: SheetId,
        source: Rect,
        row_fields: Vec<u32>,
        data_field: u32,
        summary: Summary,
    ) -> Self {
        Self {
            source_sheet: sheet,
            source,
            row_fields,
            column_field: None,
            data_field,
            summary,
            slicers: vec![],
            layout: Layout::Tabular,
            subtotal_fields: None,
            manual_order: BTreeMap::new(),
            caption: None,
            binding: None,
        }
    }
    pub fn refresh(&self, grid: &impl GridRead) -> Result<PivotReport, ModelError> {
        self.refresh_cancellable(grid, || false)
    }
    pub fn refresh_cancellable(
        &self,
        grid: &impl GridRead,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<PivotReport, ModelError> {
        if cancelled() {
            return Err(error("pivot refresh cancelled"));
        }
        if let Some(binding) = &self.binding {
            let (area, cols) =
                binding.project(|r, c| grid.stable_position(self.source_sheet, r, c))?;
            let mut report = self.resolved(area, &cols)?.refresh_cancellable_inner(
                grid,
                &mut cancelled,
                Some(&cols),
            )?;
            for (s, original) in report.slicers.iter_mut().zip(&self.slicers) {
                s.field = original.field;
            }
            report.definition = self.clone();
            return Ok(report);
        }
        self.refresh_cancellable_inner(grid, &mut cancelled, None)
    }
    fn refresh_cancellable_inner(
        &self,
        grid: &impl GridRead,
        cancelled: &mut dyn FnMut() -> bool,
        original: Option<&[Option<u32>]>,
    ) -> Result<PivotReport, ModelError> {
        let a = self.source;
        Rect::new(a.top, a.left, a.bottom, a.right)?;
        if a.top == a.bottom {
            return Err(error("pivot requires a header and data"));
        }
        let width = (a.right - a.left + 1) as usize;
        let axes: Vec<_> = self
            .row_fields
            .iter()
            .copied()
            .chain(self.column_field)
            .collect();
        if self.row_fields.is_empty()
            || axes.iter().copied().collect::<BTreeSet<_>>().len() != axes.len()
            || axes
                .iter()
                .chain([&self.data_field])
                .any(|f| *f as usize >= width)
        {
            return Err(error("invalid pivot axes or measure"));
        }
        let mut used: BTreeSet<_> = axes.iter().copied().collect();
        let mut slicer_fields = BTreeSet::new();
        for s in &self.slicers {
            if s.field as usize >= width || !slicer_fields.insert(s.field) {
                return Err(error("invalid or duplicate slicer"));
            }
            used.insert(s.field);
        }
        let headers: Vec<String> = (a.left..=a.right)
            .map(|col| {
                display(&grid.cell(self.source_sheet, a.top, col))
                    .trim()
                    .to_string()
            })
            .collect();
        let mut names = BTreeSet::new();
        let header_fields: Vec<u32> = match original {
            Some(cols) => cols.iter().copied().flatten().collect(),
            None => (0..width as u32).collect(),
        };
        if header_fields.into_iter().any(|f| {
            headers[f as usize].is_empty() || !names.insert(headers[f as usize].to_lowercase())
        }) {
            return Err(error("pivot requires unique nonempty headers"));
        }
        let mut data: BTreeMap<u32, BTreeMap<u32, Scalar>> = BTreeMap::new();
        let mut stopped = false;
        grid.visit_while(
            self.source_sheet,
            Rect {
                top: a.top + 1,
                ..a
            },
            &mut |row, col, v| {
                if cancelled() {
                    stopped = true;
                    return false;
                }
                let f = col - a.left;
                if used.contains(&f) || f == self.data_field {
                    data.entry(row).or_default().insert(f, v);
                }
                true
            },
        );
        if stopped {
            return Err(error("pivot refresh cancelled"));
        }
        // A span of entirely blank records contributes one blank member, zero to each aggregate.
        let mut first_gap = a.top + 1;
        for &row in data.keys() {
            if row != first_gap {
                break;
            }
            first_gap += 1;
        }
        if first_gap <= a.bottom {
            data.entry(first_gap).or_default();
        }
        let mut members = vec![Vec::new(); width];
        let mut indices = vec![BTreeMap::new(); width];
        for row in data.values() {
            if cancelled() {
                return Err(error("pivot refresh cancelled"));
            }
            for &f in &used {
                let value = Member::from_scalar(row.get(&f).unwrap_or(&Scalar::Blank));
                let key = value.key();
                if !indices[f as usize].contains_key(&key) {
                    indices[f as usize].insert(key, members[f as usize].len());
                    members[f as usize].push(value);
                }
            }
        }
        for (&f, order) in &self.manual_order {
            if f as usize >= width {
                return Err(error("pivot ordering references an invalid field"));
            }
            let map: BTreeMap<_, _> = order
                .iter()
                .enumerate()
                .map(|(i, m)| (m.key(), i))
                .collect();
            members[f as usize].sort_by_key(|m| map.get(&m.key()).copied().unwrap_or(usize::MAX));
            indices[f as usize] = members[f as usize]
                .iter()
                .enumerate()
                .map(|(i, m)| (m.key(), i))
                .collect();
        }
        let mut filters = vec![];
        let mut slicers = self.slicers.clone();
        for s in &mut slicers {
            if let Some(selected) = &s.selected {
                let keys: BTreeSet<_> = selected.iter().map(Member::key).collect();
                let live: Vec<_> = members[s.field as usize]
                    .iter()
                    .filter(|v| keys.contains(&v.key()))
                    .cloned()
                    .collect();
                s.selected = if live.is_empty() || live.len() == members[s.field as usize].len() {
                    None
                } else {
                    Some(live)
                };
            }
            if let Some(selected) = &s.selected {
                filters.push((
                    s.field,
                    selected.iter().map(Member::key).collect::<BTreeSet<_>>(),
                ));
            }
        }
        let mut tree: BTreeMap<Vec<usize>, Branch> = BTreeMap::new();
        tree.insert(vec![], Branch::default());
        let mut cols = Vec::new();
        let mut seen_cols = BTreeSet::new();
        for row in data.values() {
            if cancelled() {
                return Err(error("pivot refresh cancelled"));
            }
            let key = |field| Member::from_scalar(row.get(&field).unwrap_or(&Scalar::Blank)).key();
            if !filters
                .iter()
                .all(|(field, keys)| keys.contains(&key(*field)))
            {
                continue;
            }
            let val = row.get(&self.data_field).unwrap_or(&Scalar::Blank);
            let col = self.column_field.map(|f| indices[f as usize][&key(f)]);
            if let Some(c) = col {
                if seen_cols.insert(c) {
                    cols.push(c);
                }
            }
            let mut path = vec![];
            for &f in &self.row_fields {
                let b = tree.entry(path.clone()).or_default();
                b.add(col, val);
                let next = indices[f as usize][&key(f)];
                if b.seen.insert(next) {
                    b.children.push(next);
                }
                path.push(next);
            }
            tree.entry(path).or_default().add(col, val);
        }
        if self
            .column_field
            .is_some_and(|f| self.manual_order.contains_key(&f))
        {
            cols.sort_unstable();
        }
        let compact = self.layout == Layout::Compact;
        let nlabels = if compact { 1 } else { self.row_fields.len() };
        let report_width = nlabels + cols.len() + 1;
        if report_width > wenlan_model::sheet::MAX_COLUMNS as usize {
            return Err(error("pivot output exceeds worksheet width"));
        }
        let value_columns: BTreeMap<_, _> = cols
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i + nlabels))
            .collect();
        let caption = self.caption.clone().unwrap_or_else(|| {
            format!(
                "{}：{}",
                match self.summary {
                    Summary::Sum => "求和",
                    Summary::Count => "计数",
                    Summary::Average => "平均值",
                    Summary::Min => "最小值",
                    Summary::Max => "最大值",
                },
                headers[self.data_field as usize]
            )
        });
        let mut head = if compact {
            vec![Scalar::Text("行标签".into())]
        } else {
            self.row_fields
                .iter()
                .map(|&f| Scalar::Text(headers[f as usize].clone()))
                .collect()
        };
        let mut cells = vec![];
        if let Some(col) = self.column_field {
            let mut first = vec![Scalar::Blank; nlabels];
            first[0] = Scalar::Text(caption);
            first.push(Scalar::Text(if compact {
                "列标签".into()
            } else {
                headers[col as usize].clone()
            }));
            cells.push(ReportRow::labels(first));
            head.extend(cols.iter().map(|&c| members[col as usize][c].label()));
            head.push(Scalar::Text("总计".into()));
        } else {
            head.push(Scalar::Text(caption));
        }
        cells.push(ReportRow::labels(head));
        let mut indent = vec![0; cells.len()];
        let default_sub = self.row_fields[..self.row_fields.len() - 1].to_vec();
        let subtotals = self.subtotal_fields.as_deref().unwrap_or(&default_sub);
        // Iterative depth-first traversal also handles deeply nested user-selected axes.
        let mut stack = vec![(Vec::<usize>::new(), false)];
        let mut previous = vec![];
        while let Some((path, emit)) = stack.pop() {
            if cancelled() {
                return Err(error("pivot refresh cancelled"));
            }
            let node = &tree[&path];
            let depth = path.len();
            let leaf = depth == self.row_fields.len();
            if !emit && !leaf {
                let mut children = node.children.clone();
                if self.manual_order.contains_key(&self.row_fields[depth]) {
                    children.sort_unstable();
                }
                if !compact && depth > 0 && subtotals.contains(&self.row_fields[depth - 1]) {
                    stack.push((path.clone(), true));
                }
                for c in children.into_iter().rev() {
                    let mut child = path.clone();
                    child.push(c);
                    stack.push((child, false));
                }
                if !compact || depth == 0 {
                    continue;
                }
            }
            let mut labels = vec![Scalar::Blank; nlabels];
            if compact {
                labels[0] = members[self.row_fields[depth - 1] as usize][path[depth - 1]].label();
            } else {
                for (i, &member) in path.iter().enumerate() {
                    let label = members[self.row_fields[i] as usize][member].label();
                    if emit && i + 1 == depth {
                        labels[i] = Scalar::Text(format!("{} 汇总", display(&label)));
                    } else if previous.get(..=i) != Some(&path[..=i]) {
                        labels[i] = label;
                    }
                }
            }
            let show = leaf || subtotals.contains(&self.row_fields[depth - 1]);
            let mut row = ReportRow::labels(labels);
            if show {
                row.path = Some(path.clone());
                for (col, stats) in &node.stats {
                    let index = col.map_or(report_width - 1, |id| value_columns[&id]);
                    let v = stats.value(self.summary);
                    if !matches!(v, Scalar::Blank) {
                        row.values.insert(index, v);
                    }
                }
            }
            if cells.len() + 1 >= wenlan_model::sheet::MAX_ROWS as usize {
                return Err(error("pivot output exceeds worksheet height"));
            }
            cells.push(row);
            indent.push(if compact { depth as u32 - 1 } else { 0 });
            previous = path;
        }
        let root = &tree[&Vec::new()];
        let grand_total = root
            .stats
            .get(&None)
            .map(|s| s.value(self.summary))
            .unwrap_or(Scalar::Blank);
        let mut grand = vec![Scalar::Blank; nlabels];
        grand[0] = Scalar::Text("总计".into());
        for c in &cols {
            grand.push(
                root.stats
                    .get(&Some(*c))
                    .map(|s| s.value(self.summary))
                    .unwrap_or(Scalar::Blank),
            );
        }
        grand.push(grand_total.clone());
        let mut grand = ReportRow::labels(grand);
        grand.path = Some(Vec::new());
        cells.push(grand);
        indent.push(0);
        Ok(PivotReport {
            cells,
            columns: report_width as u32,
            indent,
            members,
            slicers,
            grand_total,
            definition: self.clone(),
            row_axes: self.row_fields.clone(),
            column_axis: self.column_field,
            column_members: cols,
            label_width: nlabels,
        })
    }
}

/// Store a computed result at its destination only after checking the complete new footprint.
/// Entries outside the previous report are never overwritten. Stale trailing report cells are cleared.
impl PivotReport {
    pub fn footprint(&self, anchor: (u32, u32)) -> Result<Rect, ModelError> {
        let h = u32::try_from(self.cells.len()).map_err(|_| error("report too tall"))?;
        let w = self.columns;
        if h == 0 || w == 0 {
            return Err(error("empty pivot result"));
        }
        Rect::new(
            anchor.0,
            anchor.1,
            anchor
                .0
                .checked_add(h - 1)
                .ok_or_else(|| error("report bottom overflow"))?,
            anchor
                .1
                .checked_add(w - 1)
                .ok_or_else(|| error("report right overflow"))?,
        )
    }
    pub fn write_to(
        &self,
        book: &mut crate::FormulaBook,
        target: SheetId,
        anchor: (u32, u32),
        old: Option<Rect>,
    ) -> Result<Rect, ModelError> {
        let area = self.footprint(anchor)?;
        if book
            .input_positions(target, area)
            .iter()
            .any(|&(r, c)| !old.is_some_and(|last| last.contains(r, c)))
        {
            return Err(error("pivot would overwrite an existing cell"));
        }
        let mut writes = BTreeMap::new();
        if let Some(last) = old {
            for pos in book.input_positions(target, last) {
                writes.insert(pos, None);
            }
        }
        for (r, row) in self.cells.iter().enumerate() {
            for (c, value) in row.nonempty() {
                let input = match value {
                    Scalar::Blank => None,
                    Scalar::Number(n) => Some(CellInput::Number(*n)),
                    Scalar::Text(s) => Some(CellInput::Text(s.clone())),
                    Scalar::Boolean(b) => Some(CellInput::Boolean(*b)),
                    Scalar::Error(e) => Some(CellInput::Text(e.to_string())),
                };
                if input.is_some() {
                    writes.insert((area.top + r as u32, area.left + c as u32), input);
                }
            }
        }
        book.set_cells_atomic(
            target,
            writes.into_iter().map(|((r, c), v)| (r, c, v)).collect(),
        )
        .map_err(|e| error(&e.to_string()))?;
        book.recalculate();
        Ok(area)
    }
}

use std::{num::NonZeroU128, sync::Arc};
pub type ReportId = NonZeroU128;
#[derive(Clone, Debug)]
pub struct ReportSpec {
    pub target_sheet: SheetId,
    pub anchor: (u32, u32),
    pub pivot: Pivot,
    /// An upstream report on the source sheet. This explicit relationship survives page and sheet renames.
    pub input_report: Option<ReportId>,
}
#[derive(Clone, Debug)]
struct Placed {
    area: Rect,
    target: SheetId,
    report: Arc<PivotReport>,
}
#[derive(Clone, Default, Debug)]
pub struct Reports {
    pub specs: BTreeMap<ReportId, ReportSpec>,
    outputs: BTreeMap<ReportId, Placed>,
}
pub struct ReportView<'a, G> {
    grid: &'a G,
    outputs: &'a BTreeMap<ReportId, Placed>,
}
impl<G: GridRead> GridRead for ReportView<'_, G> {
    fn stable_position(
        &self,
        sheet: SheetId,
        r: wenlan_model::sheet::RowId,
        c: wenlan_model::sheet::ColId,
    ) -> Option<(u32, u32)> {
        self.grid.stable_position(sheet, r, c)
    }
    fn cell(&self, sheet: SheetId, row: u32, col: u32) -> Scalar {
        if let Some(p) = self
            .outputs
            .values()
            .find(|p| p.target == sheet && p.area.contains(row, col))
        {
            return p.report.cells[(row - p.area.top) as usize]
                .get((col - p.area.left) as usize)
                .cloned()
                .unwrap_or(Scalar::Blank);
        }
        self.grid.cell(sheet, row, col)
    }
    fn visit(&self, sheet: SheetId, area: Rect, visitor: &mut dyn FnMut(u32, u32, Scalar)) {
        self.visit_while(sheet, area, &mut |r, c, v| {
            visitor(r, c, v);
            true
        });
    }
    fn visit_while(
        &self,
        sheet: SheetId,
        area: Rect,
        visitor: &mut dyn FnMut(u32, u32, Scalar) -> bool,
    ) {
        let placed: Vec<_> = self
            .outputs
            .values()
            .filter(|p| p.target == sheet && p.area.intersects(area))
            .collect();
        let mut active = true;
        self.grid.visit_while(sheet, area, &mut |r, c, v| {
            if !placed.iter().any(|p| p.area.contains(r, c)) {
                active = visitor(r, c, v);
            }
            active
        });
        if !active {
            return;
        }
        for p in placed {
            for r in area.top.max(p.area.top)..=area.bottom.min(p.area.bottom) {
                let row = &p.report.cells[(r - p.area.top) as usize];
                let start = area.left.max(p.area.left) - p.area.left;
                let end = area.right.min(p.area.right) - p.area.left;
                for (&off, v) in row.values.range(start as usize..=end as usize) {
                    if !visitor(r, p.area.left + off as u32, v.clone()) {
                        return;
                    }
                }
            }
        }
    }
}
impl Reports {
    pub fn result(&self, id: ReportId) -> Option<&PivotReport> {
        self.outputs.get(&id).map(|p| p.report.as_ref())
    }
    pub fn view<'a, G: GridRead>(&'a self, grid: &'a G) -> ReportView<'a, G> {
        ReportView {
            grid,
            outputs: &self.outputs,
        }
    }
    /// Refresh selected reports topologically; any failure or cancellation discards the staged generation.
    pub fn refresh(
        &mut self,
        grid: &impl GridRead,
        only: Option<ReportId>,
        mut cancel: impl FnMut() -> bool,
    ) -> Result<(), ModelError> {
        if only.is_some_and(|id| !self.specs.contains_key(&id)) {
            return Err(error("unknown pivot report"));
        }
        let mut targets: BTreeSet<_> = self
            .specs
            .keys()
            .copied()
            .filter(|id| only.is_none_or(|want| want == *id))
            .collect();
        let mut pending = BTreeMap::new();
        let mut waiting: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for &id in &targets {
            let s = &self.specs[&id];
            let source = if let Some(b) = &s.pivot.binding {
                b.project(|r, c| grid.stable_position(s.pivot.source_sheet, r, c))?
                    .0
            } else {
                s.pivot.source
            };
            let mut suppliers: BTreeSet<_> = self
                .specs
                .iter()
                .filter(|(_, u)| u.target_sheet == s.pivot.source_sheet)
                .filter(|(uid, u)| {
                    self.outputs.get(uid).map_or_else(
                        || source.contains(u.anchor.0, u.anchor.1),
                        |o| source.intersects(o.area),
                    )
                })
                .map(|(&uid, _)| uid)
                .collect();
            if let Some(up) = s.input_report {
                suppliers.insert(up);
            }
            let mut deps = 0u32;
            for up in suppliers {
                if self
                    .specs
                    .get(&up)
                    .is_none_or(|u| u.target_sheet != s.pivot.source_sheet)
                {
                    return Err(error("missing pivot source report"));
                }
                if targets.contains(&up) {
                    deps += 1;
                    waiting.entry(up).or_default().push(id);
                } else if !self.outputs.contains_key(&up) {
                    return Err(error("source report has not been refreshed"));
                }
            }
            pending.insert(id, deps);
        }
        let mut ready: Vec<_> = pending
            .iter()
            .filter(|&(_, n)| *n == 0)
            .map(|(&id, _)| id)
            .collect();
        let mut staged = self.outputs.clone();
        staged.retain(|id, _| self.specs.contains_key(id));
        let mut normalized = vec![];
        while let Some(id) = ready.pop() {
            let s = &self.specs[&id];
            let report = s.pivot.refresh_cancellable(
                &ReportView {
                    grid,
                    outputs: &staged,
                },
                &mut cancel,
            )?;
            let area = report.footprint(s.anchor)?;
            if staged.iter().any(|(&other, p)| {
                other != id && p.target == s.target_sheet && p.area.intersects(area)
            }) {
                return Err(error("overlapping pivot reports"));
            }
            let old = staged.get(&id);
            let mut collision = false;
            grid.visit(s.target_sheet, area, &mut |r, c, _| {
                if old.is_none_or(|p| !p.area.contains(r, c)) {
                    collision = true;
                }
            });
            if collision {
                return Err(error("pivot report would cover existing data"));
            }
            normalized.push((id, report.slicers.clone()));
            staged.insert(
                id,
                Placed {
                    area,
                    target: s.target_sheet,
                    report: Arc::new(report),
                },
            );
            targets.remove(&id);
            if let Some(children) = waiting.get(&id) {
                for child in children {
                    let n = pending.get_mut(child).expect("dependent report registered");
                    *n -= 1;
                    if *n == 0 {
                        ready.push(*child);
                    }
                }
            }
        }
        if !targets.is_empty() {
            return Err(error("cycle in pivot reports"));
        }
        if cancel() {
            return Err(error("pivot refresh cancelled"));
        }
        self.outputs = staged;
        for (id, slicers) in normalized {
            if let Some(spec) = self.specs.get_mut(&id) {
                spec.pivot.slicers = slicers;
            }
        }
        Ok(())
    }
}
