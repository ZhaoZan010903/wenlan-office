//! Search, interchange and inspection for the active native worksheet.
use super::super::find::{Find, Location, Match};
use super::*;
use wenlan_calc::style::CellStyle;
use wenlan_ooxml::{
    csv,
    xlsx::{Conditional, Validation},
};

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;

fn rule_areas(ranges: &[Area]) -> String {
    ranges
        .iter()
        .map(|r| {
            let start = address((r.top, r.left));
            if r.top == r.bottom && r.left == r.right {
                start
            } else {
                format!("{start}:{}", address((r.bottom, r.right)))
            }
        })
        .collect::<Vec<_>>()
        .join("、")
}

fn rule_operator(operator: Option<&str>) -> &str {
    match operator.unwrap_or("") {
        "equal" => "=",
        "notEqual" => "≠",
        "lessThan" => "<",
        "greaterThan" => ">",
        "lessThanOrEqual" => "≤",
        "greaterThanOrEqual" => "≥",
        "between" => "介于",
        "notBetween" => "不介于",
        other => other,
    }
}
impl Book {
    pub(in crate::office) fn reveal_cell(&mut self, pos: Pos) {
        self.select(pos, false, false);
        let (row, col) = self.focus;
        let (frozen_rows, frozen_cols) = self
            .sheet()
            .pane
            .as_ref()
            .map_or((0, 0), |pane| (pane.rows, pane.columns));
        if row >= frozen_rows {
            self.top = row;
        }
        if col >= frozen_cols {
            self.left = col;
        }
    }
    fn search_value(data: &Data, cell: &Cell, formulas: bool) -> String {
        if formulas {
            raw(Some(cell))
        } else {
            super::super::sheets::formatted(
                cell,
                data.book.styles.get(cell.style),
                data.book.date1904,
            )
            .text
        }
    }
    pub(in crate::office) fn find_matches(&self, find: &Find, hits: &mut Vec<Match>) {
        for (&pos, cell) in &self.sheet().cells {
            find.collect(
                &Self::search_value(&self.data, cell, find.formulas),
                Location::Sheet(pos),
                hits,
            );
        }
    }
    pub(in crate::office) fn replace_matches(
        &mut self,
        hits: &[Match],
        replacement: &str,
        formulas: bool,
    ) -> io::Result<()> {
        let restricted = self.restricted;
        let d = &self.data;
        let i = self.active;
        let mut changes = Vec::new();
        for group in hits.chunk_by(|a, b| a.location == b.location) {
            let Location::Sheet(pos) = group[0].location else {
                return Err(invalid("工作表已改变"));
            };
            let cell = d.book.sheets[i]
                .cells
                .get(&pos)
                .ok_or_else(|| invalid("单元格已改变"))?;
            let mut value = Self::search_value(d, cell, formulas);
            for m in group.iter().rev() {
                if value.get(m.bytes.clone()).is_none() {
                    return Err(invalid("匹配内容已改变"));
                }
                value.replace_range(m.bytes.clone(), replacement);
            }
            // Text cells, including leading = and zeroes, retain their type.
            if matches!(cell.value, Scalar::Text(_)) && cell.formula.is_none() {
                value.insert(0, '\'');
            }
            let (v, k) = Self::prepare_cell(&d.book.sheets[i], pos, &value, restricted)?;
            changes.push((pos, v, k));
        }
        self.record_cells(changes)?;
        Ok(())
    }
    pub(in crate::office) fn import_csv(&mut self, input: impl Read) -> io::Result<()> {
        if self.restricted {
            return Err(invalid("宏工作簿的原包保护模式不支持新增工作表"));
        }
        let mut n = self.data.book.sheets.len() + 1;
        while self.data.book.sheets.iter().any(|s| {
            s.name == format!("CSV {n}") || s.part == format!("xl/worksheets/sheet{n}.xml")
        }) {
            n += 1;
        }
        let mut sheet = Worksheet::new(
            SheetId::from_bytes(*uuid::Uuid::now_v7().as_bytes()).map_err(invalid)?,
            format!("CSV {n}"),
            format!("xl/worksheets/sheet{n}.xml"),
        );
        let mut r = 0;
        csv::visit(
            input,
            Some(csv::Encoding::Utf8),
            csv::Delimiter::Comma,
            csv::Limits::default(),
            |row| {
                for (c, field) in row.fields.into_iter().enumerate() {
                    sheet
                        .cells
                        .insert((r, c as u32), Cell::new(Scalar::Text(field)));
                }
                r += 1;
                Ok(())
            },
        )?;
        self.append_sheet(sheet)?;
        self.event(SheetEvent::Tab(self.data.book.sheets.len() - 1))?;
        Ok(())
    }
    pub(in crate::office) fn export_csv(&self, bom: bool, out: impl io::Write) -> io::Result<()> {
        let sheet = self.sheet();
        let Some(bottom) = sheet.cells.keys().last().map(|p| p.0) else {
            return csv::Document {
                records: vec![],
                format: csv::Format {
                    bom,
                    ..Default::default()
                },
            }
            .write(out);
        };
        let right = sheet.cells.keys().map(|p| p.1).max().unwrap_or(0);
        // Export the calculated cache, including values supplied by producers with private functions.
        let mut values = sheet.clone();
        for cell in values.cells.values_mut() {
            cell.formula = None;
        }
        let mut model = Spreadsheet::new(values).formula_book()?;
        csv::export_sheet(
            &mut model,
            sheet.id,
            Area {
                top: 0,
                left: 0,
                bottom,
                right,
            },
            csv::Format {
                bom,
                ..Default::default()
            },
            Default::default(),
            out,
        )
    }
    pub(super) fn validation(&self, pos: Pos) -> Option<&Validation> {
        self.data
            .book
            .validation_rules(self.active)
            .iter()
            .find(|v| v.ranges.iter().any(|r| r.contains(pos.0, pos.1)))
    }
    pub(super) fn validation_choices(&self) -> Vec<String> {
        let Some(rule) = self.validation(self.focus).filter(|r| r.kind == "list") else {
            return vec![];
        };
        let f = rule
            .formula1
            .as_deref()
            .unwrap_or_default()
            .trim_start_matches('=');
        if let Some(items) = f.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            return items.split(',').map(|v| v.replace("\"\"", "\"")).collect();
        }
        let (sheet, area) = match f.rsplit_once('!') {
            Some((name, area)) => (
                self.data
                    .book
                    .sheets
                    .iter()
                    .find(|s| s.name == name.trim_matches('\'').replace("''", "'")),
                area,
            ),
            None => (Some(self.sheet()), f),
        };
        let Some(sheet) = sheet else {
            return vec![];
        };
        let clean = area.replace('$', "");
        let (a, b) = clean.split_once(':').unwrap_or((&clean, &clean));
        let (Ok(a), Ok(b)) = (a.parse::<Address>(), b.parse::<Address>()) else {
            return vec![];
        };
        sheet
            .cells
            .range((a.row(), 0)..=(b.row().max(a.row()), u32::MAX))
            .filter(|((_, c), _)| (a.column()..=b.column()).contains(c))
            .map(|(_, cell)| cell.value.to_string())
            .take(1024)
            .collect()
    }
    fn condition_operand(&self, token: &str, origin: Pos, pos: Pos) -> Option<Scalar> {
        let token = token.trim().trim_start_matches('=');
        if let Some(s) = token.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            return Some(Scalar::Text(s.replace("\"\"", "\"")));
        }
        if let Ok(n) = token.parse::<f64>() {
            return n.is_finite().then_some(Scalar::Number(n));
        }
        if token.eq_ignore_ascii_case("true") || token.eq_ignore_ascii_case("false") {
            return Some(Scalar::Boolean(token.eq_ignore_ascii_case("true")));
        }
        let (sheet, reference) = if let Some((name, reference)) = token.rsplit_once('!') {
            let name = name.trim_matches('\'').replace("''", "'");
            (
                self.data
                    .book
                    .sheets
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&name))?,
                reference,
            )
        } else {
            (self.sheet(), token)
        };
        let row_position = reference.find(|ch: char| ch.is_ascii_digit())?;
        let absolute_row = reference[..row_position].ends_with('$');
        let absolute_col = reference.starts_with('$');
        let address = reference.replace('$', "").parse::<Address>().ok()?;
        let adjust = |base: u32, fixed: bool, start: u32, target: u32| -> Option<u32> {
            if fixed {
                Some(base)
            } else {
                (i64::from(base) + i64::from(target) - i64::from(start))
                    .try_into()
                    .ok()
            }
        };
        let row = adjust(address.row(), absolute_row, origin.0, pos.0)?;
        let col = adjust(address.column(), absolute_col, origin.1, pos.1)?;
        if row >= MAX_ROWS || col >= MAX_COLUMNS {
            return None;
        }
        Some(
            sheet
                .cells
                .get(&(row, col))
                .map_or(Scalar::Blank, |c| c.value.clone()),
        )
    }
    pub(super) fn effective_colors(&self, pos: Pos, rules: &[&Conditional]) -> CellStyle {
        let cell = self.sheet().cells.get(&pos);
        let mut colors = CellStyle::default();
        for &rule in rules {
            if !rule.ranges.iter().any(|r| r.contains(pos.0, pos.1)) {
                continue;
            }
            if rule.kind == "colorScale" {
                if let Some(Cell {
                    value: Scalar::Number(value),
                    ..
                }) = cell
                    && let Some(color) = self
                        .data
                        .color_scales
                        .get(&(self.sheet().id, rule.priority))
                        .and_then(|scale| scale.color(*value))
                {
                    colors.fill = colors.fill.or(Some(color));
                    if rule.stop_if_true {
                        break;
                    }
                }
                continue;
            }
            let value = cell.map_or(&Scalar::Blank, |c| &c.value);
            let Some(anchor) = rule.ranges.first() else {
                continue;
            };
            let operand = |s: &str| self.condition_operand(s, (anchor.top, anchor.left), pos);
            let compare_values = |a: &Scalar, b: &Scalar| match (a, b) {
                (Scalar::Number(a), Scalar::Number(b)) => a.partial_cmp(b),
                (Scalar::Blank, Scalar::Number(b)) => 0f64.partial_cmp(b),
                (Scalar::Number(a), Scalar::Blank) => a.partial_cmp(&0.),
                (Scalar::Error(_), _) | (_, Scalar::Error(_)) => None,
                _ => Some(
                    a.to_string()
                        .to_lowercase()
                        .cmp(&b.to_string().to_lowercase()),
                ),
            };
            let compare = |i: usize| compare_values(value, &operand(rule.formulas.get(i)?)?);
            use std::cmp::Ordering::*;
            let matches = match rule.kind.as_str() {
                "cellIs" => match rule.operator.as_deref() {
                    Some("equal") => compare(0) == Some(Equal),
                    Some("notEqual") => matches!(compare(0), Some(Less | Greater)),
                    Some("lessThan") => compare(0) == Some(Less),
                    Some("greaterThan") => compare(0) == Some(Greater),
                    Some("lessThanOrEqual") => matches!(compare(0), Some(Less | Equal)),
                    Some("greaterThanOrEqual") => matches!(compare(0), Some(Greater | Equal)),
                    Some("between") => {
                        matches!(compare(0), Some(Greater | Equal))
                            && matches!(compare(1), Some(Less | Equal))
                    }
                    Some("notBetween") => compare(0) == Some(Less) || compare(1) == Some(Greater),
                    _ => false,
                },
                "expression" => rule
                    .formulas
                    .first()
                    .and_then(|formula| {
                        let formula = formula.trim_start_matches('=');
                        let index = formula.find(['<', '>', '=']);
                        if let Some(i) = index {
                            let (lhs, rest) = formula.split_at(i);
                            let op = ["<>", "<=", ">=", "<", ">", "="]
                                .into_iter()
                                .find(|op| rest.starts_with(op))?;
                            let order =
                                compare_values(&operand(lhs)?, &operand(&rest[op.len()..])?)?;
                            Some(match op {
                                "<>" => order != Equal,
                                "<=" => order != Greater,
                                ">=" => order != Less,
                                "<" => order == Less,
                                ">" => order == Greater,
                                _ => order == Equal,
                            })
                        } else {
                            Some(match operand(formula)? {
                                Scalar::Boolean(v) => v,
                                Scalar::Number(n) => n != 0.,
                                _ => false,
                            })
                        }
                    })
                    .unwrap_or(false),
                "containsBlanks" => value.to_string().trim().is_empty(),
                "notContainsBlanks" => !value.to_string().trim().is_empty(),
                "containsErrors" => matches!(value, Scalar::Error(_)),
                "notContainsErrors" => !matches!(value, Scalar::Error(_)),
                _ => false,
            };
            if matches {
                if let Some(style) = rule
                    .dxf
                    .and_then(|i| self.data.book.differential_styles.get(i))
                {
                    colors.fill = colors.fill.or(style.fill);
                    colors.color = colors.color.or(style.color);
                }
                if rule.stop_if_true {
                    break;
                }
            }
        }
        colors
    }
    pub(super) fn inspection<'a>(&'a self, ui: &'a UiTheme) -> Element<'a, Message> {
        use iced::widget::{Column, row};
        let sheet = self.sheet();
        let show = |section| self.analysis.is_none_or(|current| current == section);
        let mut cards = Column::new().spacing(9);
        let mut empty = true;
        for chart in self
            .chart_summaries()
            .iter()
            .filter(|_| show(Analysis::Charts))
        {
            use wenlan_ooxml::objects::ChartKind;
            empty = false;
            let kind = match chart.kind {
                ChartKind::Column => "柱形图",
                ChartKind::Bar => "条形图",
                ChartKind::Line => "折线图",
                ChartKind::Pie => "饼图",
            };
            let mut card = Column::new()
                .spacing(5)
                .push(ui.heading(chart.title.as_str(), 15.))
                .push(ui.label(kind, 11., T::SecondaryText));
            let max = chart
                .series
                .iter()
                .flat_map(|s| &s.values)
                .copied()
                .filter(|v| v.is_finite())
                .map(f64::abs)
                .fold(0., f64::max);
            for series in &chart.series {
                card = card.push(ui.label(
                    format!("{} · {} 个数据点", series.title, series.values.len()),
                    12.,
                    T::ImportantText,
                ));
                let ink = series
                    .color
                    .map(|[r, g, b]| iced::Color::from_rgb8(r, g, b))
                    .unwrap_or_else(|| ui.color(T::FileExcel));
                for (i, v) in series.values.iter().enumerate().take(8) {
                    let title = series
                        .labels
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| (i + 1).to_string());
                    let width = if max > 0. {
                        (v.abs() / max * 166.).clamp(0., 166.) as f32
                    } else {
                        0.
                    };
                    card = card
                        .push(row![
                            ui.label(title, 12., T::Text),
                            iced::widget::Space::new().width(Fill),
                            ui.label(v.to_string(), 12., T::ImportantText)
                        ])
                        .push(
                            container(iced::widget::Space::new())
                                .width(width)
                                .height(4)
                                .style(move |_| {
                                    iced::widget::container::Style::default().background(ink)
                                }),
                        );
                }
            }
            cards = cards.push(
                container(card)
                    .width(Fill)
                    .padding(9)
                    .style(move |_| ui.panel(T::Card, Some(T::Border), 6., false)),
            );
        }
        for p in self
            .data
            .book
            .objects
            .pivots
            .iter()
            .filter(|p| p.sheet == sheet.id && show(Analysis::Pivots))
        {
            empty = false;
            let summary = format!(
                "{}–{}  ·  {} 条缓存记录  ·  {} 个行字段",
                address((p.range.top, p.range.left)),
                address((p.range.bottom, p.range.right)),
                p.cached_records,
                p.definition.row_fields.len()
            );
            cards = cards.push(
                container(iced::widget::column![
                    ui.heading(format!("透视表  {}", p.name), 13.),
                    ui.label(summary, 12., T::SecondaryText)
                ])
                .width(Fill)
                .padding(6)
                .style(move |_| ui.panel(T::Card, Some(T::Border), 5., false)),
            );
        }
        for rule in self
            .data
            .book
            .conditional_rules(self.active)
            .iter()
            .filter(|_| show(Analysis::Conditions))
        {
            empty = false;
            cards = cards.push(ui.label(
                format!(
                    "{} · {} {} {}",
                    rule_areas(&rule.ranges),
                    match rule.kind.as_str() {
                        "cellIs" => "单元格值",
                        "expression" => "公式",
                        "colorScale" => "色阶",
                        other => other,
                    },
                    rule_operator(rule.operator.as_deref()),
                    rule.formulas.join(" 至 ")
                ),
                12.,
                T::Text,
            ));
        }
        for rule in self
            .data
            .book
            .validation_rules(self.active)
            .iter()
            .filter(|_| show(Analysis::Validations))
        {
            empty = false;
            let kind = match rule.kind.as_str() {
                "list" => "下拉列表",
                "whole" => "整数",
                "decimal" => "小数",
                "date" => "日期",
                "time" => "时间",
                "textLength" => "文本长度",
                "custom" => "自定义公式",
                other => other,
            };
            let operands = [rule.formula1.as_deref(), rule.formula2.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" 至 ");
            let area = rule_areas(&rule.ranges);
            let op = rule_operator(rule.operator.as_deref());
            cards = cards.push(ui.label(format!("{area} · {kind} {op} {operands}"), 12., T::Text));
        }
        if empty {
            cards = cards.push(ui.label("当前工作表没有相应的分析项目。", 12., T::SecondaryText));
        }
        container(iced::widget::column![
            row![
                ui.heading("工作表分析", 14.),
                iced::widget::Space::new().width(Fill),
                ui.action(
                    "关闭",
                    Message::Sheet(SheetEvent::Cmd(SheetCmd::Inspect)),
                    crate::ui::Button::Plain
                )
            ]
            .align_y(iced::Alignment::Center),
            scrollable(cards).height(Fill)
        ])
        .padding(10)
        .width(245)
        .height(Fill)
        .style(move |_| ui.panel(T::Sidebar, None, 0., false))
        .into()
    }
}
