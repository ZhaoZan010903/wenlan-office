use super::*;
use wenlan_calc::{
    edit::WorksheetEditor,
    formula::AxisKind,
    rules::{Compare, Condition, Rule},
};
use wenlan_model::sheet::{Axis, AxisSegment, MAX_COLUMNS, MAX_ROWS};

fn hidden_axis(
    axis: &mut Axis,
    hidden: impl Iterator<Item = (u32, u32)>,
    limit: u32,
) -> io::Result<()> {
    let mut intervals: Vec<_> = hidden.collect();
    intervals.sort_unstable();
    let mut spans: Vec<(u32, u32)> = Vec::new();
    for (a, b) in intervals {
        if a > b || b >= limit {
            return Err(bad("hidden axis span out of bounds"));
        }
        if let Some(last) = spans.last_mut()
            && a <= last.1 + 1
        {
            last.1 = last.1.max(b);
            continue;
        }
        spans.push((a, b))
    }
    let run = axis.runs[0].id;
    axis.segments.clear();
    let mut at = 0;
    for (a, b) in spans {
        if at < a {
            axis.segments.push(AxisSegment {
                run,
                first: at,
                length: a - at,
                hidden: false,
            })
        }
        axis.segments.push(AxisSegment {
            run,
            first: a,
            length: b - a + 1,
            hidden: true,
        });
        at = b + 1
    }
    if at < limit {
        axis.segments.push(AxisSegment {
            run,
            first: at,
            length: limit - at,
            hidden: false,
        })
    }
    Ok(())
}
pub(super) fn visibility(s: &mut Sheet, ws: &Worksheet) -> io::Result<()> {
    hidden_axis(
        &mut s.rows,
        ws.rows
            .iter()
            .filter(|(_, v)| v.hidden)
            .map(|(&r, _)| (r, r)),
        MAX_ROWS,
    )?;
    hidden_axis(
        &mut s.columns,
        ws.columns
            .iter()
            .filter(|v| v.hidden)
            .map(|v| (v.first, v.last)),
        MAX_COLUMNS,
    )
}
pub(super) fn metrics(b: &mut FormulaBook, ws: &Worksheet) -> io::Result<()> {
    for (&r, l) in &ws.rows {
        if let Some(h) = l.height {
            if !h.is_finite() || h < 0. {
                return Err(bad("bad row height"));
            }
            if h > 0. {
                b.resize(
                    ws.id,
                    AxisKind::Row,
                    r,
                    1,
                    (h * 96. / 72.).round().max(1.) as u32,
                )
                .map_err(bad)?;
            }
        }
    }
    for c in &ws.columns {
        if let Some(w) = c.width {
            if !w.is_finite() || !(0.0..=255.0).contains(&w) || c.first > c.last {
                return Err(bad("bad column width"));
            }
            if w > 0. {
                let px = ((256. * w + (128f64 / 7.).floor()) * 7. / 256.)
                    .floor()
                    .max(1.) as u32;
                b.resize(ws.id, AxisKind::Column, c.first, c.last - c.first + 1, px)
                    .map_err(bad)?;
            }
        }
    }
    Ok(())
}
impl Spreadsheet {
    /// Import styles, overlays and note annotations into the native command layer.
    pub fn editor(&self) -> io::Result<WorksheetEditor> {
        let mut e = WorksheetEditor::from_excel_model(&self.model()?).map_err(bad)?;
        for s in &self.sheets {
            let id = s.id;
            for (&(r, c), v) in &s.cells {
                if v.style != 0 {
                    let style = &self
                        .styles
                        .get(v.style)
                        .ok_or_else(|| bad("unknown style index"))?
                        .style;
                    let (row, col) = e
                        .book()
                        .ids_at(id, r, c)
                        .ok_or_else(|| bad("invalid cell"))?;
                    e.styles.set(id, row, col, style.clone());
                }
            }
            for (&r, h) in &s.rows {
                if let Some(ht) = h.height.filter(|v| *v > 0.) {
                    e.set_row_height(id, r, ht).map_err(bad)?
                }
                if let Some(style) = h.style {
                    let (row, _) = e
                        .book()
                        .ids_at(id, r, 0)
                        .ok_or_else(|| bad("invalid row style"))?;
                    e.styles.set_row_default(
                        id,
                        row,
                        self.styles
                            .get(style)
                            .ok_or_else(|| bad("invalid row style index"))?
                            .style
                            .clone(),
                    )
                }
            }
            for c in &s.columns {
                if c.first > c.last || c.last >= MAX_COLUMNS {
                    return Err(bad("column outside grid"));
                }
                for col in c.first..=c.last {
                    if let Some(w) = c.width.filter(|v| *v > 0.) {
                        e.set_column_width(id, col, w, 7).map_err(bad)?
                    }
                    if let Some(i) = c.style {
                        let (_, key) = e
                            .book()
                            .ids_at(id, 0, col)
                            .ok_or_else(|| bad("invalid column"))?;
                        e.styles.set_column_default(
                            id,
                            key,
                            self.styles
                                .get(i)
                                .ok_or_else(|| bad("invalid column style index"))?
                                .style
                                .clone(),
                        )
                    }
                }
            }
            if s.pane.as_ref().is_some_and(|p| p.rows > 0) {
                e.freeze_header(id, true).map_err(bad)?
            }
            for &r in &s.merges {
                e.apply_rule(id, r, Rule::Merge).map_err(bad)?
            }
            for (&(r, c), n) in &s.notes {
                e.apply_rule(
                    id,
                    Rect::new(r, c, r, c).map_err(bad)?,
                    Rule::Note {
                        author: n.author.clone(),
                        text: n.text.clone(),
                    },
                )
                .map_err(bad)?
            }
            for v in &s.validations {
                if v.kind != "list" {
                    continue;
                }
                let Some(f) = v
                    .formula1
                    .as_deref()
                    .and_then(|f| f.strip_prefix('"'))
                    .and_then(|f| f.strip_suffix('"'))
                else {
                    continue;
                };
                let choices = f
                    .replace("\"\"", "\"")
                    .split(',')
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                for &r in &v.ranges {
                    e.apply_rule(
                        id,
                        r,
                        Rule::List {
                            choices: choices.clone(),
                            allow_blank: v.allow_blank,
                        },
                    )
                    .map_err(bad)?
                }
            }
            for v in &s.conditions {
                if v.kind != "cellIs" {
                    continue;
                }
                let compare = match v.operator.as_deref() {
                    Some("lessThan") => Compare::Less,
                    Some("greaterThan") => Compare::Greater,
                    Some("equal") => Compare::Equal,
                    Some("notEqual") => Compare::NotEqual,
                    Some("lessThanOrEqual") => Compare::LessEqual,
                    Some("greaterThanOrEqual") => Compare::GreaterEqual,
                    Some("between") => Compare::Between,
                    Some("notBetween") => Compare::NotBetween,
                    _ => continue,
                };
                let Some(first) = v.formulas.first().and_then(|v| v.parse().ok()) else {
                    continue;
                };
                let second = v.formulas.get(1).and_then(|v| v.parse().ok());
                for &r in &v.ranges {
                    e.apply_rule(
                        id,
                        r,
                        Rule::Conditional(Condition {
                            compare,
                            first,
                            second,
                            priority: v.priority,
                            fill: v
                                .dxf
                                .and_then(|i| self.differential_styles.get(i))
                                .and_then(|s| s.fill),
                            stop_if_true: v.stop_if_true,
                        }),
                    )
                    .map_err(bad)?
                }
            }
        }
        e.recalculate();
        Ok(e)
    }
    /// Import an entire workbook. Sheet renames are calculated on bound references,
    /// so string literals containing a colliding worksheet name remain intact.
    pub fn append_sheets(&mut self, mut other: Spreadsheet) -> io::Result<()> {
        if self.restricted || other.restricted {
            return Err(bad(
                "signed or macro-enabled workbook cannot be merged into a rebuilt package",
            ));
        }
        let mut formulas = FormulaBook::from_model(&other.model()?).map_err(bad)?;
        let mut occupied: BTreeSet<_> = self.sheets.iter().map(|s| s.name.to_lowercase()).collect();
        let mut reserved = occupied.clone();
        reserved.extend(other.sheets.iter().map(|s| s.name.to_lowercase()));
        let mut ids: BTreeSet<_> = self.sheets.iter().map(|s| s.id).collect();
        ids.extend(other.sheets.iter().map(|s| s.id));
        let mut paths: BTreeSet<_> = self.sheets.iter().map(|s| s.part.clone()).collect();
        let mut next = 1u128;
        let mut npath = 1;
        let mut names = BTreeMap::new();
        let mut mapping = BTreeMap::new();
        for s in &mut other.sheets {
            s.source_number = None;
            s.source_relation = None;
            let old = s.name.clone();
            if occupied.contains(&s.name.to_lowercase()) {
                for n in 2u32.. {
                    let suffix = format!(" ({n})");
                    let mut prefix = old.clone();
                    while prefix.encode_utf16().count() + suffix.len() > 31 {
                        prefix.pop();
                    }
                    let proposed = prefix + &suffix;
                    if reserved.insert(proposed.to_lowercase()) {
                        s.name = proposed;
                        break;
                    }
                }
                formulas.rename_sheet(s.id, &s.name).map_err(bad)?;
            }
            occupied.insert(s.name.to_lowercase());
            names.insert(old, s.name.clone());
            let old = s.id;
            if self.sheets.iter().any(|x| x.id == old) {
                loop {
                    let id = SheetId::from_u128(next).map_err(bad)?;
                    next += 1;
                    if ids.insert(id) {
                        s.id = id;
                        break;
                    }
                }
            }
            mapping.insert(old, s.id);
            if !paths.insert(s.part.clone()) {
                loop {
                    let p = format!("xl/worksheets/sheet{npath}.xml");
                    npath += 1;
                    if paths.insert(p.clone()) {
                        s.part = p;
                        break;
                    }
                }
            }
        }
        let mut style_map = vec![];
        let mut all_styles = self.styles.clone();
        for st in &other.styles {
            let index = all_styles.iter().position(|s| s == st).unwrap_or_else(|| {
                all_styles.push(st.clone());
                all_styles.len() - 1
            });
            style_map.push(index)
        }
        let dxf_offset = self.differential_styles.len();
        let original_id: BTreeMap<_, _> = mapping.iter().map(|(&old, &new)| (new, old)).collect();
        for s in &mut other.sheets {
            let remap = |i: usize| {
                style_map
                    .get(i)
                    .copied()
                    .ok_or_else(|| bad("unknown source style"))
            };
            for (&(r, c), v) in &mut s.cells {
                v.style = remap(v.style)?;
                if v.formula.is_some()
                    && let Some(CellInput::Formula(f)) =
                        formulas.cell_input(original_id[&s.id], r, c)
                {
                    v.formula = Some(f)
                }
            }
            for x in &mut s.columns {
                x.style = x.style.map(remap).transpose()?
            }
            for x in s.rows.values_mut() {
                x.style = x.style.map(remap).transpose()?
            }
            for x in &mut s.conditions {
                if let Some(i) = x.dxf {
                    x.dxf = Some(i + dxf_offset)
                }
            }
        }
        self.objects.append(other.objects, &mapping, &names)?;
        self.styles = all_styles;
        self.differential_styles.extend(other.differential_styles);
        self.sheets.extend(other.sheets);
        Ok(())
    }
}

impl Cell {
    /// Stable formula-engine input, separate from the cached display result.
    pub fn formula_input(&self) -> Option<CellInput> {
        self.input()
    }
}

impl Clone for Spreadsheet {
    fn clone(&self) -> Self {
        Self {
            theme_colors: self.theme_colors,
            date1904: self.date1904,
            iteration: self.iteration,
            defined_names: self.defined_names.clone(),
            sheets: self.sheets.clone(),
            active: self.active,
            styles: self.styles.clone(),
            differential_styles: self.differential_styles.clone(),
            objects: self.objects.clone(),
            original: self.original,
            restricted: self.restricted,
            binding: self.binding,
        }
    }
}
