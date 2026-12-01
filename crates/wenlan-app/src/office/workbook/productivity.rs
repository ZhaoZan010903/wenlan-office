use super::*;
use crate::ui::{
    color_picker::apply_ooxml_tint,
    wps_menus::{
        CELL_STYLE_PRESETS, FilterChecklistItem, WORKBOOK_THEME_PRESETS, matching_filter_indices,
    },
};
use wenlan_calc::print::{Paper as PaperSize, Scale};
use wenlan_ooxml::{
    objects::{Anchor, Chart as NativeChart, ChartKind, Marker},
    xlsx::{Note, SheetProtection, Sparkline, SparklineKind, Validation},
};
mod filter;
mod forms;
#[cfg(test)]
mod tests;
pub(super) use filter::{Checklist, rejected};
use forms::Form;

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum ViewFlag {
    FormulaBar,
    Gridlines,
    Headings,
    Breaks,
    Formulas,
}
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Tool {
    Note,
    Sort,
    Split,
    Deduplicate,
    Validation,
    Name,
    Spark(SparklineKind),
    Pivot,
    Link,
}
#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum WorkAction {
    View(ViewFlag),
    PagePreview(bool),
    Protect,
    NextNote(bool),
    DeleteNote,
    Open(Tool),
    FilterList,
    AutoFilter,
    FreezeHere,
    AutoWidth,
    Duplicate,
    Chart(ChartKind),
    Theme(usize),
    Margins(u16, u16),
    Paper(u16, u16),
    Landscape(bool),
    PrintArea(bool),
    Fit,
    PrintLines,
    PrintHeaders,
    Zoom100,
    Table,
    Condition,
}
#[derive(Clone)]
pub(super) struct Workspace {
    pub(super) formula_bar: bool,
    pub(super) gridlines: bool,
    pub(super) headings: bool,
    pub(super) breaks: bool,
    pub(super) formulas: bool,
    pub(super) hover_note: Option<Pos>,
    pub(super) page_preview: bool,
    pub(super) chart: Option<usize>,
    pub(super) form: Option<Form>,
    pub(super) filter: Option<Checklist>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            hover_note: None,
            formula_bar: true,
            gridlines: true,
            headings: true,
            breaks: false,
            formulas: false,
            page_preview: false,
            chart: None,
            form: None,
            filter: None,
        }
    }
}
impl Workspace {
    pub(super) fn close(&mut self) {
        self.form = None;
        self.filter = None;
    }
    fn flag(&mut self, f: ViewFlag) -> &mut bool {
        match f {
            ViewFlag::FormulaBar => &mut self.formula_bar,
            ViewFlag::Gridlines => &mut self.gridlines,
            ViewFlag::Headings => &mut self.headings,
            ViewFlag::Breaks => &mut self.breaks,
            ViewFlag::Formulas => &mut self.formulas,
        }
    }
}
pub(super) fn area_text(r: Area) -> String {
    format!(
        "{}:{}",
        address((r.top, r.left)),
        address((r.bottom, r.right))
    )
}
pub(super) fn parse_area(value: &str) -> io::Result<Area> {
    let s = value.trim().replace('$', "");
    let (a, b) = s.split_once(':').unwrap_or((&s, &s));
    let a = a.parse::<Address>().map_err(invalid)?;
    let b = b.parse::<Address>().map_err(invalid)?;
    Area::new(a.row(), a.column(), b.row(), b.column()).map_err(invalid)
}
pub(super) fn refresh_formula_views(data: &mut Data, stats: wenlan_calc::formula::RecalcStats) {
    super::super::sheets::update_formula_values(&mut data.book.sheets, &data.calc);
    if !data.color_scales.is_empty() {
        color_scale::refresh(&mut data.color_scales, &data.book.sheets);
    }
    if data.book.objects.charts.is_empty() {
        return;
    }
    let edits = stats
        .evaluated_cells
        .into_iter()
        .filter_map(|(sheet, row, col)| {
            data.calc
                .address_of(sheet, row, col)
                .map(|pos| (sheet, pos))
        })
        .collect();
    refresh_charts(data, &edits);
    for cache in &mut data.summaries {
        cache.take();
    }
}
pub(super) fn refresh_charts(data: &mut Data, edits: &BTreeSet<(SheetId, Pos)>) {
    let sheets = &data.book.sheets;
    let changed = |source: &str| {
        let Some((name, address)) = source.rsplit_once('!') else {
            return false;
        };
        let name = name
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or(name)
            .replace("''", "'");
        let Some(sheet) = sheets.iter().find(|s| s.name.eq_ignore_ascii_case(&name)) else {
            return false;
        };
        let Ok(a) = parse_area(address) else {
            return false;
        };
        edits
            .range((sheet.id, (a.top, a.left))..=(sheet.id, (a.bottom, a.right)))
            .any(|(_, (r, c))| a.contains(*r, *c))
    };
    for chart in &mut data.book.objects.charts {
        if chart.series.iter().any(|s| {
            changed(&s.category_ref)
                || changed(&s.value_ref)
                || s.title_ref.as_deref().is_some_and(changed)
        }) {
            // A foreign series can be a defined name or external source. Preserve its original cache.
            let mut updated = chart.clone();
            if updated.refresh(sheets).is_ok() {
                *chart = updated;
            }
        }
    }
}
fn resolve(color: StyleColor, slots: [[u8; 3]; 10]) -> StyleColor {
    if let StyleColor::Theme {
        slot, tint_milli, ..
    } = color
        && let Some(base) = slots.get(usize::from(slot))
    {
        StyleColor::Theme {
            slot,
            tint_milli,
            rgb: apply_ooxml_tint(*base, tint_milli),
        }
    } else {
        color
    }
}
pub(super) fn apply_preset(
    xf: &mut Xf,
    n: usize,
    slots: [[u8; 3]; 10],
    area: Area,
    pos: Pos,
) -> io::Result<()> {
    let p = CELL_STYLE_PRESETS
        .get(n)
        .ok_or_else(|| invalid("未知单元格样式"))?;
    xf.set_swatch(true, resolve(document_color(p.fill), slots));
    xf.set_swatch(false, resolve(document_color(p.font), slots));
    xf.style.bold = Some(p.bold);
    if let Some(n) = p.font_size {
        xf.style.size = Some(f64::from(n));
    }
    if p.bottom_double || p.bottom_thin {
        (if p.bottom_double {
            Edges::DoubleBottom
        } else {
            Edges::Bottom
        })
        .apply(&mut xf.style, area, pos);
    }
    Ok(())
}
impl Book {
    pub(in crate::office) fn check_unlocked(&self) -> io::Result<()> {
        if self.sheet().protection != SheetProtection::Off {
            Err(invalid("工作表已保护，请先在审阅中取消保护。"))
        } else {
            Ok(())
        }
    }
    pub(super) fn install_theme(&mut self, authored: Option<[[u8; 3]; 10]>, slots: [[u8; 3]; 10]) {
        self.theme_slots = slots;
        let d = Arc::make_mut(&mut self.data);
        d.book.theme_colors = authored;
        for xf in &mut d.book.styles {
            for fill in [false, true] {
                let col = xf.swatch(fill);
                if matches!(col, StyleColor::Theme { .. }) {
                    xf.set_swatch(fill, resolve(col, slots));
                }
            }
        }
    }
    pub(super) fn install_names(
        &mut self,
        names: Vec<(Option<SheetId>, String, String)>,
    ) -> Vec<(Option<SheetId>, String, String)> {
        let d = Arc::make_mut(&mut self.data);
        let previous = std::mem::replace(&mut d.book.defined_names, names);
        let calc = Arc::make_mut(&mut d.calc);
        calc.set_defined_names(&d.book.defined_names);
        let stats = calc.recalculate();
        refresh_formula_views(d, stats);
        previous
    }
    pub(super) fn work_active(&self, a: WorkAction) -> bool {
        use WorkAction::*;
        let s = self.sheet();
        let w = &self.workspace;
        match a {
            View(f) => match f {
                ViewFlag::FormulaBar => w.formula_bar,
                ViewFlag::Gridlines => w.gridlines,
                ViewFlag::Headings => w.headings,
                ViewFlag::Breaks => w.breaks,
                ViewFlag::Formulas => w.formulas,
            },
            PagePreview(v) => w.page_preview == v,
            Protect => s.protection != SheetProtection::Off,
            PrintLines => s.print_gridlines,
            PrintHeaders => s.print.show_axis_headers,
            Landscape(v) => s.print.landscape == v,
            Fit => matches!(
                s.print.scale,
                Scale::Fit {
                    wide: Some(1),
                    tall: Some(1)
                }
            ),
            AutoFilter => s.filter.is_some(),
            _ => false,
        }
    }
    pub(super) fn work(&mut self, a: WorkAction) -> io::Result<bool> {
        use WorkAction::*;
        let pos = self.focus;
        let area = self.area();
        match a {
            View(f) => {
                let flag = self.workspace.flag(f);
                *flag = !*flag;
                return Ok(false);
            }
            PagePreview(v) => {
                self.workspace.page_preview = v;
                return Ok(false);
            }
            Zoom100 => {
                self.zoom = 100;
                return Ok(false);
            }
            NextNote(next) => {
                let notes = &self.sheet().notes;
                let key = if next {
                    notes
                        .range((std::ops::Bound::Excluded(pos), std::ops::Bound::Unbounded))
                        .next()
                        .or_else(|| notes.first_key_value())
                } else {
                    notes
                        .range(..pos)
                        .next_back()
                        .or_else(|| notes.last_key_value())
                };
                if let Some((&p, _)) = key {
                    self.select(p, false, true);
                }
                return Ok(false);
            }
            FilterList => return self.open_filter(pos.1),
            _ => {}
        }
        if self.restricted {
            return Err(invalid("宏工作簿仅允许受限常量编辑"));
        }
        if a != Protect {
            self.check_unlocked()?;
        }
        match a {
            Open(tool) => {
                self.workspace.close();
                self.workspace.form = Some(self.new_form(tool));
                Ok(false)
            }
            Chart(kind) => {
                let mut chart =
                    NativeChart::from_range(self.sheet(), area, kind, &self.theme_slots[4..])?;
                let r = area.top.saturating_add(1).min(MAX_ROWS - 12);
                let c = (area.right + 3).min(MAX_COLUMNS - 6);
                chart.anchor = Anchor::TwoCell {
                    from: Marker::cell(r, c),
                    to: Marker::cell(r + 10, c + 4),
                };
                chart.title = chart
                    .series
                    .first()
                    .map(|s| s.title.clone())
                    .unwrap_or_default();
                let d = Arc::make_mut(&mut self.data);
                let old = d.book.objects.charts.clone();
                self.workspace.chart = Some(d.book.objects.charts.len());
                d.book.objects.charts.push(chart);
                d.summaries[self.active].take();
                self.remember(History::Charts(old));
                Ok(true)
            }
            Theme(n) => {
                let slots = WORKBOOK_THEME_PRESETS
                    .get(n)
                    .ok_or_else(|| invalid("未知主题"))?
                    .slots;
                if self.theme_slots == slots {
                    return Ok(false);
                }
                self.remember(History::Theme(
                    self.data.book.theme_colors,
                    self.theme_slots,
                ));
                self.install_theme(Some(slots), slots);
                Ok(true)
            }
            AutoWidth => {
                let width = self
                    .sheet()
                    .cells
                    .iter()
                    .filter(|(p, _)| p.1 == pos.1)
                    .map(|(_, c)| {
                        c.value
                            .to_string()
                            .chars()
                            .map(|ch| if ch.is_ascii() { 1 } else { 2 })
                            .sum::<usize>()
                    })
                    .max()
                    .unwrap_or(8);
                self.event(SheetEvent::Resize(
                    true,
                    pos.1,
                    ((width + 2).clamp(3, 250) * 7 + 5) as f32,
                ))
            }
            Duplicate => {
                let mut n = self.sheet_count() + 1;
                while self.data.book.sheets.iter().any(|s| {
                    s.name == format!("工作表{n}")
                        || s.part == format!("xl/worksheets/sheet{n}.xml")
                }) {
                    n += 1;
                }
                let mut copy = self.sheet().copy_as(
                    SheetId::from_bytes(*uuid::Uuid::now_v7().as_bytes()).map_err(invalid)?,
                    format!("工作表{n}"),
                    format!("xl/worksheets/sheet{n}.xml"),
                );
                let mut table_id = self
                    .data
                    .book
                    .sheets
                    .iter()
                    .flat_map(|s| s.tables.iter().map(|t| t.id))
                    .max()
                    .unwrap_or(0);
                for table in &mut copy.tables {
                    table_id = table_id
                        .checked_add(1)
                        .ok_or_else(|| invalid("表格数量超限"))?;
                    table.id = table_id;
                    table.name = format!("Table{table_id}");
                    table.part = format!("xl/tables/table{table_id}.xml");
                    table.rid = format!("rIdWenlanTable{table_id}");
                }
                let old = self.sheet();
                let new_id = copy.id;
                let rename = |f: &mut String| {
                    if let Some((name, range)) = f.rsplit_once('!')
                        && name.trim_matches('\'').replace("''", "'") == old.name
                    {
                        *f = format!("'{}'!{range}", copy.name.replace('\'', "''"));
                    }
                };
                for spark in copy.sparklines.values_mut() {
                    rename(&mut spark.source);
                }
                let charts = self
                    .data
                    .book
                    .objects
                    .charts
                    .iter()
                    .filter(|c| c.sheet == old.id)
                    .cloned()
                    .map(|mut c| {
                        c.sheet = new_id;
                        for s in &mut c.series {
                            rename(&mut s.category_ref);
                            rename(&mut s.value_ref);
                            if let Some(f) = &mut s.title_ref {
                                rename(f);
                            }
                        }
                        c
                    })
                    .collect::<Vec<_>>();
                let pivots = self
                    .data
                    .book
                    .objects
                    .pivots
                    .iter()
                    .filter(|p| p.sheet == old.id)
                    .cloned()
                    .map(|mut p| {
                        p.sheet = new_id;
                        p.name = format!("{}_{}", p.name, n);
                        if p.definition.source_sheet == old.id {
                            p.definition.source_sheet = new_id;
                            p.definition.binding = None;
                        }
                        for v in &mut p.slicer_views {
                            v.name = format!("{}_{}", v.name, n);
                            v.cache_name = format!("{}_{}", v.cache_name, n);
                        }
                        p
                    })
                    .collect::<Vec<_>>();
                self.append_sheet(copy)?;
                let d = Arc::make_mut(&mut self.data);
                d.book.objects.charts.extend(charts);
                d.book.objects.pivots.extend(pivots);
                self.active = self.sheet_count() - 1;
                self.select((0, 0), false, true);
                Ok(true)
            }
            AutoFilter => self.toggle_filter(),
            Table => self.make_table(),
            Condition => self.change_layout(None, |d, i| {
                let s = &mut d.book.sheets[i];
                let priority = s.conditions.iter().map(|c| c.priority).max().unwrap_or(0) + 1;
                let id = d.book.differential_styles.len();
                d.book
                    .differential_styles
                    .push(wenlan_calc::style::CellStyle {
                        bold: Some(true),
                        color: Some(crate::ui::color_picker::STANDARD_COLORS[0].1),
                        ..Default::default()
                    });
                s.conditions.push(wenlan_ooxml::xlsx::Conditional {
                    ranges: vec![area],
                    kind: "cellIs".into(),
                    operator: Some("lessThan".into()),
                    priority,
                    dxf: Some(id),
                    formulas: vec!["0".into()],
                    stop_if_true: false,
                });
                Ok(())
            }),
            _ => self.change_layout(None, |d, i| {
                let s = &mut d.book.sheets[i];
                match a {
                    Protect => {
                        s.protection = match &s.protection {
                            SheetProtection::Off => SheetProtection::Simple,
                            SheetProtection::Simple => SheetProtection::Off,
                            SheetProtection::External(_) => {
                                return Err(invalid(
                                    "该工作表使用外部保护策略，请在原应用中解除保护",
                                ));
                            }
                        }
                    }
                    DeleteNote => {
                        s.notes.remove(&pos);
                    }
                    FreezeHere => {
                        s.pane = Some(FrozenPane {
                            rows: pos.0,
                            columns: pos.1,
                            top_left: Some(address(pos)),
                        })
                    }
                    Margins(v, h) => {
                        let m = &mut s.print.margins_inches;
                        m.top = f64::from(v) / 25.4;
                        m.bottom = m.top;
                        m.left = f64::from(h) / 25.4;
                        m.right = m.left;
                    }
                    Paper(w, h) => {
                        s.print.paper = match (w, h) {
                            (297, 420) => PaperSize::A3,
                            (148, 210) => PaperSize::A5,
                            (216, 279) => PaperSize::Letter,
                            (216, 356) => PaperSize::Legal,
                            _ => PaperSize::A4,
                        }
                    }
                    Landscape(v) => s.print.landscape = v,
                    PrintArea(on) => {
                        s.print.areas = if on { vec![area] } else { vec![] };
                        s.print.binding = None;
                    }
                    Fit => {
                        s.print.scale = if matches!(
                            s.print.scale,
                            Scale::Fit {
                                wide: Some(1),
                                tall: Some(1)
                            }
                        ) {
                            Scale::Percent(100)
                        } else {
                            Scale::Fit {
                                wide: Some(1),
                                tall: Some(1),
                            }
                        }
                    }
                    PrintLines => s.print_gridlines = !s.print_gridlines,
                    PrintHeaders => s.print.show_axis_headers = !s.print.show_axis_headers,
                    _ => return Err(invalid("命令不适用于当前工作表")),
                }
                Ok(())
            }),
        }
    }
    pub(super) fn tool_event(&mut self, e: SheetEvent) -> io::Result<bool> {
        use SheetEvent::*;
        match e {
            OpenFilter(c) => self.open_filter(c),
            ChooseName(label) => {
                if let Some(f) = &mut self.workspace.form
                    && let Some((_, scope, name, expr)) =
                        f.names.iter().find(|(key, ..)| key == &label)
                    && let Some((scope_label, _)) = f.scopes.iter().find(|(_, id)| id == scope)
                {
                    f.original_scope = *scope;
                    f.values = vec![
                        name.clone(),
                        expr.clone(),
                        name.clone(),
                        scope_label.clone(),
                    ];
                }
                Ok(false)
            }
            DeleteName => {
                if let Some(f) = &mut self.workspace.form {
                    f.values[0].clear();
                }
                self.tool_event(ApplyTool)
            }
            Field(i, v) => {
                if let Some(f) = &mut self.workspace.filter {
                    f.search = v;
                } else if let Some(f) = &mut self.workspace.form
                    && let Some(field) = f.values.get_mut(i)
                {
                    *field = v;
                }
                Ok(false)
            }
            CloseTool => {
                self.workspace.close();
                Ok(false)
            }
            ApplyTool => {
                self.check_unlocked()?;
                let f = self
                    .workspace
                    .form
                    .clone()
                    .ok_or_else(|| invalid("没有打开的设置"))?;
                let changed = self.apply_form(f)?;
                self.workspace.close();
                Ok(changed)
            }
            FilterItem(i) => {
                if let Some(f) = &mut self.workspace.filter
                    && let Some(it) = f.items.get_mut(i)
                {
                    it.checked = !it.checked;
                }
                Ok(false)
            }
            FilterAll => {
                if let Some(f) = &mut self.workspace.filter {
                    let visible = matching_filter_indices(&f.items, &f.search);
                    let next = !visible.iter().all(|&i| f.items[i].checked);
                    for i in visible {
                        f.items[i].checked = next;
                    }
                }
                Ok(false)
            }
            FilterClear | FilterApply | FilterSort(_) => self.finish_filter(e),
            SelectChart(i) => {
                self.workspace.chart = Some(i);
                Ok(false)
            }
            ChartAnchor(i, anchor) => {
                self.check_unlocked()?;
                let d = Arc::make_mut(&mut self.data);
                let old = d.book.objects.charts.clone();
                let c = d
                    .book
                    .objects
                    .charts
                    .get_mut(i)
                    .ok_or_else(|| invalid("图表不存在"))?;
                if c.sheet != d.book.sheets[self.active].id {
                    return Err(invalid("图表位于其他工作表"));
                }
                c.anchor = anchor;
                d.summaries[self.active].take();
                self.remember(History::Charts(old));
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

pub(super) fn validate_input(s: &Worksheet, pos: Pos, c: &Cell) -> io::Result<()> {
    if c.formula.is_some() || s.validation_stops.is_empty() {
        return Ok(());
    }
    for rule in s
        .validations
        .iter()
        .filter(|v| v.ranges.iter().any(|r| r.contains(pos.0, pos.1)))
    {
        let key = rule
            .ranges
            .iter()
            .map(|&a| {
                if a.top == a.bottom && a.left == a.right {
                    address((a.top, a.left))
                } else {
                    area_text(a)
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        if !s.validation_stops.contains(&key) || c.value == Scalar::Blank && rule.allow_blank {
            continue;
        }
        let first = rule.formula1.as_deref().unwrap_or("");
        let valid = match rule.kind.as_str() {
            "list" if first.starts_with('"') && first.ends_with('"') && first.len() >= 2 => first
                [1..first.len() - 1]
                .split(',')
                .any(|v| v == c.value.to_string()),
            "decimal" | "whole" if rule.operator.as_deref().unwrap_or("between") == "between" => {
                let (Ok(a), Some(b)) = (
                    first.parse::<f64>(),
                    rule.formula2.as_ref().and_then(|s| s.parse::<f64>().ok()),
                ) else {
                    continue;
                };
                matches!(c.value,Scalar::Number(n) if n>=a && n<=b && (rule.kind!="whole" || n.fract()==0.))
            }
            _ => true,
        };
        if !valid {
            return Err(invalid("输入值不符合此单元格的数据有效性规则"));
        }
    }
    Ok(())
}
