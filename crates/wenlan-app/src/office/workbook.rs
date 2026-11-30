use super::*;
use std::collections::{BTreeSet, VecDeque};
use wenlan_calc::{
    Rect as Area, Scalar,
    style::{Horizontal, NumberFormat},
};
use wenlan_model::{
    id::SheetId,
    sheet::{Address, CellInput, MAX_COLUMNS, MAX_ROWS},
};
use wenlan_ooxml::{
    opc::Package,
    preserve::{CellEdit, Constant},
    xlsx::{Cell, ColumnLayout, Filter as SheetFilter, FrozenPane, Spreadsheet, Worksheet, Xf},
};
mod clipboard;
mod color_scale;
mod grid;
#[path = "sheet_edit.rs"]
mod sheet_edit;
mod structure;
pub type Pos = (u32, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Analysis {
    Charts,
    Pivots,
    Conditions,
    Validations,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetCmd {
    Bold,
    Left,
    Center,
    Right,
    Merge,
    FontColor(OfficeColor),
    Fill(OfficeColor),
    Currency,
    Percent,
    MoreDecimal,
    LessDecimal,
    Sum,
    Average,
    Count,
    SortUp,
    SortDown,
    Filter,
    FreezeRow,
    FreezeColumn,
    Add,
    Rename,
    Delete,
    Vba,
    ZoomIn,
    ZoomOut,
    Inspect,
    Analysis(Analysis),
    Functions,
    ClearStyle,
    Axis { column: bool, insert: bool },
}
#[derive(Clone, Debug)]
pub enum SheetEvent {
    Select(Pos, bool),
    Edit(bool),
    Navigate(i32, i32, bool),
    Address(String),
    Jump,
    Scroll(i32, i32),
    Tab(usize),
    Cmd(SheetCmd),
    Name(String),
    Rename,
    Resize(bool, u32, f32),
    FillTo(Pos),
    Commit,
    Cancel,
    Zoom(u16),
    ValidationValue(String),
    Function(&'static str),
}
struct Data {
    book: Spreadsheet,
    summaries: Vec<std::sync::OnceLock<Vec<wenlan_ooxml::xlsx::ChartSummary>>>,
    color_scales: BTreeMap<(SheetId, u32), color_scale::Scale>,
    constants: BTreeMap<(String, String), Constant>,
}
impl Clone for Data {
    fn clone(&self) -> Self {
        // Snapshots hold editable projections. Saving always reopens the original OPC package.
        let mut book = Spreadsheet::new(self.book.sheets[0].clone());
        book.sheets.extend_from_slice(&self.book.sheets[1..]);
        book.styles = self.book.styles.clone();
        book.differential_styles = self.book.differential_styles.clone();
        book.objects = self.book.objects.clone();
        book.active = self.book.active;
        Self {
            summaries: Vec::new(),
            book,
            color_scales: self.color_scales.clone(),
            constants: self.constants.clone(),
        }
    }
}
#[derive(Clone)]
pub struct Book {
    data: Arc<Data>,
    inspecting: bool,
    analysis: Option<Analysis>,
    functions: bool,
    pub active: usize,
    anchor: Pos,
    pub focus: Pos,
    top: u32,
    left: u32,
    name: String,
    pub inline: bool,
    rename: Option<String>,
    pub(super) zoom: u16,
    past: VecDeque<(Arc<Data>, usize)>,
    future: Vec<(Arc<Data>, usize)>,
    restricted: bool,
    vba: Option<Arc<String>>,
    show_vba: bool,
}
fn address((r, c): Pos) -> String {
    Address::new(r, c)
        .map(|a| a.to_string())
        .unwrap_or_default()
}
fn raw(cell: Option<&Cell>) -> String {
    cell.map(|c| c.formula.clone().unwrap_or_else(|| c.value.to_string()))
        .unwrap_or_default()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_recalculates_and_decimal_controls_roundtrip_currency_and_percent() -> io::Result<()> {
        let mut sheet = Worksheet::new(
            SheetId::from_u128(1).map_err(invalid)?,
            "预算",
            "xl/worksheets/sheet1.xml",
        );
        sheet.set("A1", Cell::formula("=1/8", Scalar::Number(12.)))?;
        sheet.set(
            "B1",
            Cell::formula("=MY_PRIVATE_UDF()", Scalar::Number(42.)),
        )?;
        let mut bytes = Vec::new();
        Spreadsheet::new(sheet).write(&mut bytes)?;
        let mut b = Book::read(&bytes, false)?;
        assert_eq!(b.sheet().cells[&(0, 0)].value, Scalar::Number(0.125));
        assert_eq!(b.sheet().cells[&(0, 1)].value, Scalar::Number(42.));
        for (unit, action, expected) in [
            (SheetCmd::Percent, SheetCmd::LessDecimal, "12.5%"),
            (SheetCmd::Currency, SheetCmd::MoreDecimal, "¥0.125"),
        ] {
            b.command(unit)?;
            b.command(action)?;
            let saved = Book::read(&b.bytes(&bytes)?, false)?;
            assert!(saved.active_command(unit));
            let cell = &saved.sheet().cells[&(0, 0)];
            assert_eq!(
                super::super::sheets::cell_value(cell, saved.data.book.styles.get(cell.style)),
                expected
            );
        }
        b.select((1, 2), true, false);
        b.command(SheetCmd::Merge)?;
        assert_eq!(b.focus, (0, 0));
        b.event(SheetEvent::Navigate(0, 1, false))?;
        assert_eq!(b.focus, (0, 3));
        b.event(SheetEvent::Navigate(0, -1, false))?;
        b.event(SheetEvent::Navigate(1, 0, false))?;
        assert_eq!(b.focus, (2, 0));
        Ok(())
    }
    #[test]
    fn sorting_a_cell_sorts_its_records_and_moves_relative_formulas() -> io::Result<()> {
        let mut bytes = vec![];
        Spreadsheet::new(Worksheet::new(
            SheetId::from_u128(1).map_err(invalid)?,
            "Sheet1",
            "xl/worksheets/sheet1.xml",
        ))
        .write(&mut bytes)?;
        let mut b = Book::read(&bytes, false)?;
        b.paste("项目\t预算\t税额\n乙\t20\t=B2*2\n甲\t10\t=B3*2")?;
        b.select((1, 1), false, false);
        b.command(SheetCmd::SortUp)?;
        assert_eq!(b.sheet().cells[&(0, 1)].value.to_string(), "预算");
        assert_eq!(b.sheet().cells[&(1, 0)].value.to_string(), "甲");
        assert_eq!(b.sheet().cells[&(1, 2)].formula.as_deref(), Some("=B2*2"));
        assert_eq!(b.sheet().cells[&(1, 2)].value, Scalar::Number(20.));
        assert!(b.undo(false));
        assert_eq!(b.sheet().cells[&(1, 0)].value.to_string(), "乙");
        Ok(())
    }

    #[test]
    fn formulas_fills_formatting_and_sheet_edits_survive_reopen() -> io::Result<()> {
        let sheet = Worksheet::new(
            SheetId::from_u128(1).map_err(invalid)?,
            "Sheet1",
            "xl/worksheets/sheet1.xml",
        );
        let mut bytes = Vec::new();
        Spreadsheet::new(sheet).write(&mut bytes)?;
        let mut b = Book::read(&bytes, false)?;
        b.write("4")?;
        b.select((1, 0), false, true);
        b.write("=A1*2")?;
        assert_eq!(b.sheet().cells[&(1, 0)].value, Scalar::Number(8.));
        b.event(SheetEvent::FillTo((2, 0)))?;
        assert_eq!(b.sheet().cells[&(2, 0)].value, Scalar::Number(16.));
        b.command(SheetCmd::Bold)?;
        b.command(SheetCmd::Add)?;
        b.command(SheetCmd::Rename)?;
        b.event(SheetEvent::Name("报告".into()))?;
        b.event(SheetEvent::Rename)?;
        let out = b.bytes(&bytes)?;
        let saved = Book::read(&out, false)?;
        assert_eq!(saved.data.book.sheets[1].name, "报告");
        assert_eq!(
            saved.data.book.sheets[0].cells[&(2, 0)].formula.as_deref(),
            Some("=A2*2")
        );
        Ok(())
    }
}
fn parsed(value: &str) -> Cell {
    if value.starts_with('=') {
        Cell::formula(value, Scalar::Blank)
    } else if value.is_empty() {
        Cell::new(Scalar::Blank)
    } else if let Ok(n) = value.parse::<f64>()
        && n.is_finite()
    {
        Cell::new(Scalar::Number(n))
    } else if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
        Cell::new(Scalar::Boolean(value.eq_ignore_ascii_case("true")))
    } else {
        Cell::new(Scalar::Text(
            value.strip_prefix('\'').unwrap_or(value).into(),
        ))
    }
}
impl Book {
    pub fn read(bytes: &[u8], macros: bool) -> io::Result<Self> {
        let mut pkg = Package::open(Cursor::new(bytes), Default::default())?;
        let mut book = Spreadsheet::read(&mut pkg)?;
        if book.sheets.is_empty() {
            return Err(invalid("没有可打开的工作表"));
        }
        super::sheets::calculate(&mut book)?;
        let vba = if macros {
            Some(Arc::new(
                match wenlan_ooxml::preserve::vba_project(&mut pkg) {
                    Ok(Some(project)) => project
                        .modules
                        .iter()
                        .map(|m| {
                            format!(
                                "{}\n{}",
                                m.name,
                                m.source.as_deref().unwrap_or("模块源代码受保护")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n"),
                    Ok(None) => "此工作簿未嵌入 VBA 项目".into(),
                    Err(e) => format!("无法读取 VBA 项目：{e}"),
                },
            ))
        } else {
            None
        };
        let active = book.active.min(book.sheets.len() - 1);
        let color_scales = color_scale::read(&mut pkg, &book.sheets)?;
        Ok(Self {
            data: Arc::new(Data {
                summaries: (0..book.sheets.len()).map(|_| Default::default()).collect(),
                book,
                color_scales,
                constants: BTreeMap::new(),
            }),
            inspecting: false,
            analysis: None,
            functions: false,
            active,
            anchor: (0, 0),
            focus: (0, 0),
            top: 0,
            left: 0,
            name: "A1".into(),
            inline: false,
            rename: None,
            zoom: 100,
            past: VecDeque::new(),
            future: vec![],
            restricted: macros,
            vba,
            show_vba: false,
        })
    }
    pub(super) fn restricted(&self) -> bool {
        self.restricted
    }
    pub(super) fn close_function_library(&mut self) {
        self.functions = false;
    }
    pub fn chart_summaries(&self) -> &[wenlan_ooxml::xlsx::ChartSummary] {
        self.data.summaries[self.active].get_or_init(|| self.data.book.chart_summaries(self.active))
    }
    pub fn sheet_count(&self) -> usize {
        self.data.book.sheets.len()
    }
    fn sheet(&self) -> &Worksheet {
        &self.data.book.sheets[self.active]
    }
    pub(super) fn contains_selection(&self, pos: Pos) -> bool {
        self.area().contains(pos.0, pos.1)
    }
    fn area(&self) -> Area {
        Area {
            top: self.anchor.0.min(self.focus.0),
            bottom: self.anchor.0.max(self.focus.0),
            left: self.anchor.1.min(self.focus.1),
            right: self.anchor.1.max(self.focus.1),
        }
    }
    fn change(
        &mut self,
        calculate: bool,
        f: impl FnOnce(&mut Data, usize) -> io::Result<()>,
    ) -> io::Result<bool> {
        let mut next = (*self.data).clone();
        next.book.active = self.active;
        f(&mut next, self.active)?;
        next.book.active = next.book.active.min(next.book.sheets.len() - 1);
        if calculate {
            let calc = next.book.formula_book()?;
            super::sheets::update_formula_values(&mut next.book.sheets, &calc);
        }
        color_scale::refresh(&mut next.color_scales, &next.book.sheets);
        next.summaries
            .resize_with(next.book.sheets.len(), Default::default);
        self.past.push_back((self.data.clone(), self.active));
        if self.past.len() > 40 {
            self.past.pop_front();
        }
        self.future.clear();
        self.data = Arc::new(next);
        self.active = self.active.min(self.data.book.sheets.len() - 1);
        Ok(true)
    }
    pub fn undo(&mut self, redo: bool) -> bool {
        let state = if redo {
            self.future
                .pop()
                .inspect(|_| self.past.push_back((self.data.clone(), self.active)))
        } else {
            self.past
                .pop_back()
                .inspect(|_| self.future.push((self.data.clone(), self.active)))
        };
        if let Some((s, active)) = state {
            self.data = s;
            self.active = active.min(self.data.book.sheets.len() - 1);
            true
        } else {
            false
        }
    }
    pub fn bytes(&self, original: &[u8]) -> io::Result<Arc<[u8]>> {
        let mut pkg = Package::open(Cursor::new(original), Default::default())?;
        let mut model = Spreadsheet::read(&mut pkg)?;
        let mut bytes = Vec::new();
        if self.restricted {
            let edits = self
                .data
                .constants
                .iter()
                .map(|((sheet, address), value)| CellEdit {
                    sheet: sheet.clone(),
                    address: address.clone(),
                    value: value.clone(),
                })
                .collect::<Vec<_>>();
            model.save_original(&mut pkg, &edits, &mut bytes)?;
        } else {
            model.sheets = self.data.book.sheets.clone();
            model.styles = self.data.book.styles.clone();
            model.objects = self.data.book.objects.clone();
            model.active = self.active;
            model.save(&mut pkg, &mut bytes)?;
        }
        Ok(bytes.into())
    }
    fn select(&mut self, pos: Pos, extend: bool, reveal: bool) {
        let pos = self
            .sheet()
            .merges
            .iter()
            .find(|r| r.contains(pos.0, pos.1))
            .map_or(pos, |a| (a.top, a.left));
        self.focus = pos;
        if !extend {
            self.anchor = pos;
        }
        self.name = address(pos);
        if reveal {
            if pos.0 < self.top || pos.0 >= self.top.saturating_add(16) {
                self.top = pos.0.saturating_sub(5);
            }
            if pos.1 < self.left || pos.1 >= self.left.saturating_add(8) {
                self.left = pos.1.saturating_sub(2);
            }
        }
    }
    pub fn value(&self) -> String {
        raw(self.sheet().cells.get(&self.focus))
    }
    pub fn write(&mut self, text: &str) -> io::Result<bool> {
        let pos = self.focus;
        if text == self.value() {
            return Ok(false);
        }
        let restricted = self.restricted;
        self.change(true, |d, i| Self::set_cell(d, i, pos, text, restricted))
    }
    fn set_cell(d: &mut Data, i: usize, pos: Pos, text: &str, restricted: bool) -> io::Result<()> {
        let sheet = &mut d.book.sheets[i];
        let old = sheet.cells.get(&pos);
        let mut cell = parsed(text);
        cell.style = old.map_or(0, |v| v.style);
        if restricted {
            if cell.formula.is_some() || old.is_some_and(|c| c.formula.is_some()) {
                return Err(invalid("宏工作簿的原包保护模式仅允许编辑常量单元格"));
            }
            let value = match &cell.value {
                Scalar::Blank => Constant::Blank,
                Scalar::Number(v) => Constant::Number(*v),
                Scalar::Boolean(v) => Constant::Bool(*v),
                Scalar::Text(v) => Constant::Text(v.clone()),
                _ => return Err(invalid("无法保存这个值")),
            };
            d.constants
                .insert((sheet.name.clone(), address(pos)), value);
        }
        if cell.value == Scalar::Blank && cell.formula.is_none() && cell.style == 0 {
            sheet.cells.remove(&pos);
        } else {
            sheet.cells.insert(pos, cell);
        }
        Ok(())
    }
    pub(super) fn active_command(&self, cmd: SheetCmd) -> bool {
        let s = self.sheet();
        let cell = s.cells.get(&self.focus);
        let xf = cell.and_then(|c| self.data.book.styles.get(c.style));
        let style = xf.map(|x| &x.style);
        match cmd {
            SheetCmd::FreezeRow => s.pane.as_ref().is_some_and(|p| p.rows > 0),
            SheetCmd::FreezeColumn => s.pane.as_ref().is_some_and(|p| p.columns > 0),
            SheetCmd::Filter => s.filter.is_some(),
            SheetCmd::Merge => s
                .merges
                .iter()
                .any(|r| r.contains(self.focus.0, self.focus.1)),
            SheetCmd::Bold => style.is_some_and(|s| s.bold == Some(true)),
            SheetCmd::Left | SheetCmd::Center | SheetCmd::Right => {
                style.and_then(|s| s.horizontal)
                    == Some(match cmd {
                        SheetCmd::Left => Horizontal::Left,
                        SheetCmd::Center => Horizontal::Center,
                        _ => Horizontal::Right,
                    })
            }
            SheetCmd::Percent | SheetCmd::Currency => cell
                .zip(xf)
                .and_then(|(cell, xf)| super::sheets::decimal_format(xf, &cell.value))
                .is_some_and(|(unit, _)| {
                    unit == if cmd == SheetCmd::Percent {
                        NumberFormat::Percent
                    } else {
                        NumberFormat::Currency
                    }
                }),
            SheetCmd::Inspect => self.inspecting,
            SheetCmd::Vba => self.show_vba,
            _ => false,
        }
    }
    pub fn status(&self) -> String {
        let a = self.area();
        let (mut sum, mut count, mut nums) = (0., 0, 0);
        for (&(r, c), v) in self.sheet().cells.range((a.top, 0)..=(a.bottom, u32::MAX)) {
            if a.contains(r, c) && v.value != Scalar::Blank {
                count += 1;
                if let Scalar::Number(n) = v.value {
                    nums += 1;
                    sum += n;
                }
            }
        }
        format!(
            "平均值 {}    计数 {count}    求和 {sum}",
            if nums == 0 {
                "—".into()
            } else {
                format!("{:.2}", sum / f64::from(nums))
            }
        )
    }
    fn sort(&mut self, ascending: bool) -> io::Result<bool> {
        let sheet = self.sheet();
        let key = self.focus.1;
        let mut range = self.area();
        if self.anchor == self.focus {
            if !sheet.cells.contains_key(&self.focus) {
                return Ok(false);
            }
            // With a single active cell, expand to the adjacent data region.
            while range.top > 0 && sheet.cells.contains_key(&(range.top - 1, key)) {
                range.top -= 1;
            }
            while range.bottom + 1 < MAX_ROWS && sheet.cells.contains_key(&(range.bottom + 1, key))
            {
                range.bottom += 1;
            }
            let has_col =
                |col| (range.top..=range.bottom).any(|row| sheet.cells.contains_key(&(row, col)));
            while range.left > 0 && has_col(range.left - 1) {
                range.left -= 1;
            }
            while range.right + 1 < MAX_COLUMNS && has_col(range.right + 1) {
                range.right += 1;
            }
        }
        if range.top == range.bottom {
            return Ok(false);
        }
        if u64::from(range.bottom - range.top + 1) * u64::from(range.right - range.left + 1)
            > 100_000
        {
            return Err(invalid("请缩小排序范围至十万个单元格以内"));
        }
        if sheet.merges.iter().any(|r| r.intersects(range)) {
            return Err(invalid("请先取消排序区域内的合并单元格"));
        }
        let header = sheet.cells.get(&(range.top, key)).is_some_and(|c| {
            matches!(c.value, Scalar::Text(_))
                && (self
                    .data
                    .book
                    .styles
                    .get(c.style)
                    .is_some_and(|xf| xf.style.bold == Some(true))
                    || sheet.cells.get(&(range.top + 1, key)).is_some_and(|next| {
                        matches!(next.value, Scalar::Number(_) | Scalar::Boolean(_))
                    }))
        });
        let first = range.top + u32::from(header);
        let mut rows: Vec<_> = (first..=range.bottom).collect();
        rows.sort_by(|a, b| {
            let x = sheet.cells.get(&(*a, key)).map(|c| &c.value);
            let y = sheet.cells.get(&(*b, key)).map(|c| &c.value);
            let ord = match (x, y) {
                (None | Some(Scalar::Blank), None | Some(Scalar::Blank)) => {
                    return std::cmp::Ordering::Equal;
                }
                (None | Some(Scalar::Blank), _) => return std::cmp::Ordering::Greater,
                (_, None | Some(Scalar::Blank)) => return std::cmp::Ordering::Less,
                (Some(Scalar::Number(a)), Some(Scalar::Number(b))) => a.total_cmp(b),
                (Some(a), Some(b)) => a.to_string().cmp(&b.to_string()),
            };
            if ascending { ord } else { ord.reverse() }
        });
        if rows.iter().copied().eq(first..=range.bottom) {
            return Ok(false);
        }
        let original = self.data.clone();
        let calc = original.book.formula_book()?;
        self.change(true, |data, i| {
            let target = &mut data.book.sheets[i];
            for (to, from) in (first..=range.bottom).zip(rows) {
                for col in range.left..=range.right {
                    if let Some(mut value) =
                        original.book.sheets[i].cells.get(&(from, col)).cloned()
                    {
                        if value.formula.is_some()
                            && let Some(CellInput::Formula(formula)) = calc
                                .copy_formula(target.id, (from, col), (to, col))
                                .map_err(invalid)?
                        {
                            value.formula = Some(formula);
                        }
                        target.cells.insert((to, col), value);
                    } else {
                        target.cells.remove(&(to, col));
                    }
                }
            }
            Ok(())
        })
    }
    fn command(&mut self, cmd: SheetCmd) -> io::Result<bool> {
        use SheetCmd::*;
        match cmd {
            Inspect => {
                self.inspecting = !self.inspecting;
                self.analysis = None;
                return Ok(false);
            }
            Analysis(section) => {
                self.inspecting = !(self.inspecting && self.analysis == Some(section));
                self.analysis = Some(section);
                return Ok(false);
            }
            Functions if !self.restricted => {
                self.functions = !self.functions;
                return Ok(false);
            }
            Vba => {
                self.show_vba = !self.show_vba;
                return Ok(false);
            }
            ZoomIn | ZoomOut => {
                self.zoom = if cmd == ZoomIn {
                    (self.zoom + 10).min(200)
                } else {
                    self.zoom.saturating_sub(10).max(50)
                };
                return Ok(false);
            }
            _ if self.restricted => {
                return Err(invalid(
                    "此宏工作簿使用原包保护模式。可以编辑单元格常量并查看 VBA。",
                ));
            }
            Axis { column, insert } => return self.edit_axis(column, insert),
            ClearStyle => {
                let area = self.area();
                return self.change(false, |d, i| {
                    for (&(r, c), cell) in &mut d.book.sheets[i].cells {
                        if area.contains(r, c) {
                            cell.style = 0;
                        }
                    }
                    Ok(())
                });
            }
            SortUp | SortDown => return self.sort(cmd == SortUp),
            Rename => {
                self.rename = Some(self.sheet().name.clone());
                return Ok(false);
            }
            Add => {
                let mut n = self.data.book.sheets.len() + 1;
                while self.data.book.sheets.iter().any(|s| {
                    s.name == format!("工作表{n}")
                        || s.part == format!("xl/worksheets/sheet{n}.xml")
                }) {
                    n += 1;
                }
                self.change(false, |d, _| {
                    d.book.sheets.push(Worksheet::new(
                        SheetId::from_bytes(*uuid::Uuid::now_v7().as_bytes()).map_err(invalid)?,
                        format!("工作表{n}"),
                        format!("xl/worksheets/sheet{n}.xml"),
                    ));
                    Ok(())
                })?;
                self.active = self.data.book.sheets.len() - 1;
                self.select((0, 0), false, true);
                return Ok(true);
            }
            Delete => {
                if self.data.book.sheets.len() == 1 {
                    return Err(invalid("至少保留一个工作表"));
                }
                return self.change(true, |d, i| {
                    d.book.delete_sheet(i)?;
                    Ok(())
                });
            }
            _ => {}
        }
        let a = self.area();
        let pos = self.focus;
        let name = self.sheet().name.clone();
        let count = u64::from(a.bottom - a.top + 1) * u64::from(a.right - a.left + 1);
        if count > 100_000 {
            return Err(invalid("请选择十万个以内的单元格执行此操作"));
        }
        if matches!(cmd, Sum | Average | Count) {
            let first = if a.top == a.bottom && a.left == a.right {
                (0, pos.1)
            } else {
                (a.top, a.left)
            };
            let last = if a.top == a.bottom && a.left == a.right {
                (pos.0.saturating_sub(1), pos.1)
            } else {
                (a.bottom, a.right)
            };
            if first == pos && last == pos && pos.0 == 0 {
                return Err(invalid("请先选中需要汇总的数据"));
            }
            if a.top != a.bottom || a.left != a.right {
                if a.bottom + 1 >= MAX_ROWS {
                    return Err(invalid("下方没有空行"));
                }
                self.select((a.bottom + 1, a.left), false, true);
            }
            let fun = if cmd == Sum {
                "SUM"
            } else if cmd == Average {
                "AVERAGE"
            } else {
                "COUNT"
            };
            return self.write(&format!("={fun}({}:{})", address(first), address(last)));
        }
        let bold = self.active_command(Bold);
        if cmd == Merge && count == 1 && !self.active_command(Merge) {
            return Ok(false);
        }
        self.change(false, |d, i| {
            let s = &mut d.book.sheets[i];
            match cmd {
                FreezeRow | FreezeColumn => {
                    let pane = s.pane.get_or_insert_with(FrozenPane::default);
                    if cmd == FreezeRow {
                        pane.rows = u32::from(pane.rows == 0);
                    } else {
                        pane.columns = u32::from(pane.columns == 0);
                    }
                    pane.top_left = Some(address((pane.rows, pane.columns)));
                    if pane.rows + pane.columns == 0 {
                        s.pane = None;
                    }
                }
                Merge => {
                    if let Some(idx) = s.merges.iter().position(|m| m.contains(pos.0, pos.1)) {
                        s.merges.remove(idx);
                    } else if count > 1 {
                        if s.merges.iter().any(|m| a.intersects(*m)) {
                            return Err(invalid("选区与已有合并单元格交叠"));
                        }
                        s.merges.push(a);
                    }
                }
                Filter => {
                    if s.filter.is_some() {
                        s.filter = None;
                    } else {
                        let bottom = s.cells.keys().map(|c| c.0).max().unwrap_or(pos.0);
                        let end = s.cells.keys().map(|c| c.1).max().unwrap_or(pos.1);
                        let area = Area::new(0, 0, bottom, end).map_err(invalid)?;
                        let value = s
                            .cells
                            .get(&pos)
                            .map(|v| v.value.to_string())
                            .unwrap_or_default();
                        s.filter = Some(SheetFilter {
                            area,
                            values: BTreeMap::from([(pos.1, vec![value])]),
                            blanks: BTreeSet::new(),
                        });
                    }
                }
                _ => {
                    for row in a.top..=a.bottom {
                        for col in a.left..=a.right {
                            let cell = s
                                .cells
                                .entry((row, col))
                                .or_insert_with(|| Cell::new(Scalar::Blank));
                            let mut xf = d.book.styles.get(cell.style).cloned().unwrap_or_default();
                            match cmd {
                                Bold => xf.style.bold = Some(!bold),
                                Left | Center | Right => {
                                    xf.style.horizontal = Some(match cmd {
                                        Center => Horizontal::Center,
                                        Right => Horizontal::Right,
                                        _ => Horizontal::Left,
                                    })
                                }
                                FontColor(color) => xf.style.color = color.rgb(),
                                Fill(color) => xf.style.fill = color.rgb(),
                                Currency | Percent => {
                                    xf.style.number = Some(if cmd == Currency {
                                        NumberFormat::Currency
                                    } else {
                                        NumberFormat::Percent
                                    });
                                    xf = Xf::new(xf.style);
                                }
                                MoreDecimal | LessDecimal => {
                                    let (unit, digits) =
                                        super::sheets::decimal_format(&xf, &cell.value)
                                            .ok_or_else(|| {
                                                invalid("请先选择数字、货币或百分比格式")
                                            })?;
                                    let n = if cmd == MoreDecimal {
                                        (digits + 1).min(15)
                                    } else {
                                        digits.saturating_sub(1)
                                    };
                                    let mut code = if unit == NumberFormat::Currency {
                                        "\"¥\"0"
                                    } else {
                                        "0"
                                    }
                                    .to_owned();
                                    if n > 0 {
                                        code.push('.');
                                        code.push_str(&"0".repeat(n));
                                    }
                                    if unit == NumberFormat::Percent {
                                        code.push('%');
                                    }
                                    xf.num_fmt = match d
                                        .book
                                        .styles
                                        .iter()
                                        .find(|s| s.format_code.as_ref() == Some(&code))
                                    {
                                        Some(s) => s.num_fmt,
                                        None => d
                                            .book
                                            .styles
                                            .iter()
                                            .map(|s| s.num_fmt)
                                            .max()
                                            .unwrap_or(0)
                                            .max(163)
                                            .checked_add(1)
                                            .ok_or_else(|| invalid("数字格式已达上限"))?,
                                    };
                                    xf.format_code = Some(code);
                                    xf.style.number = Some(unit);
                                }
                                _ => return Err(invalid(format!("{name} 无法执行此操作"))),
                            }
                            cell.style = d
                                .book
                                .styles
                                .iter()
                                .position(|x| *x == xf)
                                .unwrap_or_else(|| {
                                    d.book.styles.push(xf);
                                    d.book.styles.len() - 1
                                });
                        }
                    }
                }
            }
            Ok(())
        })?;
        if cmd == Merge {
            self.select((a.top, a.left), false, true);
        }
        Ok(true)
    }
    pub fn event(&mut self, e: SheetEvent) -> io::Result<bool> {
        match e {
            SheetEvent::ValidationValue(s) if s.starts_with(['=', '\'']) => {
                return self.write(&format!("'{s}"));
            }
            SheetEvent::ValidationValue(s) => return self.write(&s),
            SheetEvent::Cmd(c) => return self.command(c),
            SheetEvent::Select(p, extend) => self.select(p, extend, false),
            SheetEvent::Navigate(r, c, extend) => {
                let (mut row, mut col) = self.focus;
                if let Some(merged) = self.sheet().merges.iter().find(|m| m.contains(row, col)) {
                    if r > 0 {
                        row = merged.bottom;
                    }
                    if c > 0 {
                        col = merged.right;
                    }
                }
                self.select(
                    (
                        row.saturating_add_signed(r).min(MAX_ROWS - 1),
                        col.saturating_add_signed(c).min(MAX_COLUMNS - 1),
                    ),
                    extend,
                    true,
                );
            }
            SheetEvent::Scroll(r, c) => {
                self.top = self.top.saturating_add_signed(r).min(MAX_ROWS - 1);
                self.left = self.left.saturating_add_signed(c).min(MAX_COLUMNS - 1);
            }
            SheetEvent::Address(s) => self.name = s,
            SheetEvent::Zoom(percent) => self.zoom = percent.clamp(50, 200),
            SheetEvent::Jump => {
                let a = self.name.trim().parse::<Address>().map_err(invalid)?;
                self.select((a.row(), a.column()), false, true);
            }
            SheetEvent::Tab(i) if i < self.data.book.sheets.len() => {
                self.active = i;
                self.top = 0;
                self.left = 0;
                self.rename = None;
                self.select((0, 0), false, false);
            }
            SheetEvent::Name(s) => self.rename = Some(s),
            SheetEvent::Rename => {
                if let Some(name) = &self.rename {
                    let name = name.trim().to_string();
                    if name.is_empty()
                        || name.encode_utf16().count() > 31
                        || name.contains(['[', ']', '*', '?', ':', '/', '\\'])
                        || self
                            .data
                            .book
                            .sheets
                            .iter()
                            .enumerate()
                            .any(|(i, s)| i != self.active && s.name.eq_ignore_ascii_case(&name))
                    {
                        return Err(invalid("工作表名称无效或已存在"));
                    }
                    self.change(true, |d, i| {
                        let mut calc = d.book.formula_book()?;
                        let id = d.book.sheets[i].id;
                        calc.rename_sheet(id, &name).map_err(invalid)?;
                        d.book.sheets[i].name = name;
                        for s in &mut d.book.sheets {
                            for (&(r, c), cell) in &mut s.cells {
                                if cell.formula.is_some()
                                    && let Some(CellInput::Formula(f)) = calc.cell_input(s.id, r, c)
                                {
                                    cell.formula = Some(f);
                                }
                            }
                        }
                        Ok(())
                    })?;
                    self.rename = None;
                    return Ok(true);
                }
            }
            SheetEvent::Resize(column, rank, size) => {
                if self.restricted {
                    return Err(invalid("此工作簿已启用结构保护"));
                }
                return self.change(false, |d, i| {
                    let s = &mut d.book.sheets[i];
                    if column {
                        let mut layout = Vec::new();
                        for old in &s.columns {
                            if !(old.first..=old.last).contains(&rank) {
                                layout.push(old.clone());
                                continue;
                            }
                            if old.first < rank {
                                let mut left = old.clone();
                                left.last = rank - 1;
                                layout.push(left);
                            }
                            if old.last > rank {
                                let mut right = old.clone();
                                right.first = rank + 1;
                                layout.push(right);
                            }
                        }
                        layout.push(ColumnLayout {
                            first: rank,
                            last: rank,
                            width: Some(((f64::from(size) - 5.) / 7.).clamp(1., 250.)),
                            hidden: false,
                            style: None,
                        });
                        layout.sort_by_key(|c| c.first);
                        s.columns = layout;
                    } else {
                        s.rows.entry(rank).or_default().height =
                            Some((f64::from(size) * 0.75).clamp(5., 409.));
                    }
                    Ok(())
                });
            }
            SheetEvent::FillTo(end) => {
                if self.restricted {
                    return Err(invalid("宏工作簿仅支持直接编辑常量"));
                }
                let start = self.focus;
                let col_range = start.1.min(end.1)..=start.1.max(end.1);
                let row_range = start.0.min(end.0)..=start.0.max(end.0);
                if u64::from(col_range.end() - col_range.start() + 1)
                    * u64::from(row_range.end() - row_range.start() + 1)
                    > 100_000
                {
                    return Err(invalid("填充范围过大"));
                }
                self.change(true, |d, i| {
                    let calc = d.book.formula_book()?;
                    let s = &mut d.book.sheets[i];
                    let origin = s.cells.get(&start).cloned();
                    for r in row_range {
                        for c in col_range.clone() {
                            if let Some(mut cell) = origin.clone() {
                                if cell.formula.is_some()
                                    && let Some(CellInput::Formula(f)) =
                                        calc.copy_formula(s.id, start, (r, c)).map_err(invalid)?
                                {
                                    cell.formula = Some(f);
                                }
                                s.cells.insert((r, c), cell);
                            } else {
                                s.cells.remove(&(r, c));
                            }
                        }
                    }
                    Ok(())
                })?;
                self.select(end, true, false);
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }
}
