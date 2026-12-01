use super::*;
use wenlan_calc::pivot::{Layout, Pivot, Summary};
use wenlan_ooxml::xlsx::{SheetLink, SheetTable};
#[derive(Clone)]
pub(in crate::office) struct Form {
    pub tool: Tool,
    pub title: &'static str,
    pub labels: Vec<&'static str>,
    pub values: Vec<String>,
    pub names: Vec<(String, Option<SheetId>, String, String)>,
    pub scopes: Vec<(String, Option<SheetId>)>,
    pub original_scope: Option<SheetId>,
}
fn column(value: &str) -> io::Result<u32> {
    let s = value.trim().to_ascii_uppercase();
    format!("{s}1")
        .parse::<Address>()
        .map(|a| a.column())
        .map_err(invalid)
}
fn key_text(value: &Scalar) -> String {
    match value {
        Scalar::Blank => "b".into(),
        Scalar::Number(v) => format!("n{}", if *v == 0. { 0 } else { v.to_bits() }),
        Scalar::Text(s) => format!("t{}", s.to_lowercase()),
        Scalar::Boolean(v) => format!("l{v}"),
        Scalar::Error(e) => format!("e{e}"),
    }
}
impl Book {
    pub(super) fn new_form(&self, tool: Tool) -> Form {
        use Tool::*;
        let a = self.area();
        let col = super::super::super::sheets::column_name;
        let name = self.sheet().name.replace('\'', "''");
        let text = area_text(a);
        let (title, fields): (&str, Vec<(&str, String)>) = match tool {
            Sort => (
                "自定义排序",
                vec![
                    ("主要列", col(a.left)),
                    ("升序", "1".into()),
                    (
                        "次要列",
                        if a.right > a.left {
                            col(a.left + 1)
                        } else {
                            String::new()
                        },
                    ),
                    ("次列升序", "1".into()),
                    ("包含标题行", "1".into()),
                ],
            ),
            Deduplicate => (
                "删除重复项",
                vec![
                    ("用于判重的列（逗号分隔）", col(a.left)),
                    ("包含标题行", "1".into()),
                ],
            ),
            Split => ("分列", vec![("分隔符", ",".into())]),
            Note => (
                "单元格批注",
                vec![(
                    "内容",
                    self.sheet()
                        .notes
                        .get(&self.focus)
                        .map(|n| n.text.clone())
                        .unwrap_or_default(),
                )],
            ),
            Validation => (
                "数据有效性",
                vec![
                    ("规则", "序列".into()),
                    ("序列值或最小值", String::new()),
                    ("最大值", String::new()),
                    ("输入提示", String::new()),
                ],
            ),
            Name => (
                "名称管理器",
                vec![
                    ("名称", String::new()),
                    ("引用位置", format!("'{name}'!{text}")),
                    ("原名称", String::new()),
                    ("作用域", "整个工作簿".into()),
                ],
            ),
            Spark(_) => (
                "插入迷你图",
                vec![
                    ("数据范围", text.clone()),
                    (
                        "目标范围",
                        area_text(Area {
                            top: a.top,
                            bottom: a.bottom,
                            left: (a.right + 1).min(MAX_COLUMNS - 1),
                            right: (a.right + 1).min(MAX_COLUMNS - 1),
                        }),
                    ),
                ],
            ),
            Pivot => (
                "创建数据透视表",
                vec![
                    ("数据范围", text),
                    ("行字段列", col(a.left)),
                    ("求和字段列", col(a.right)),
                ],
            ),
            Link => ("插入超链接", vec![("链接地址或 #工作表!A1", String::new())]),
        };
        let (labels, values) = fields.into_iter().unzip();
        let mut scopes = Vec::new();
        if tool == Tool::Name {
            scopes.push(("整个工作簿".to_owned(), None));
            scopes.extend(
                self.data
                    .book
                    .sheets
                    .iter()
                    .map(|sheet| (format!("工作表 · {}", sheet.name), Some(sheet.id))),
            );
        }
        Form {
            tool,
            title,
            labels,
            values,
            names: self
                .data
                .book
                .defined_names
                .iter()
                .filter_map(|(scope, n, f)| {
                    let (label, _) = scopes.iter().find(|(_, id)| id == scope)?;
                    Some((
                        format!("{n} 〔{label}〕 = {f}"),
                        *scope,
                        n.clone(),
                        f.clone(),
                    ))
                })
                .collect(),
            scopes,
            original_scope: None,
        }
    }
    pub(super) fn make_table(&mut self) -> io::Result<bool> {
        let a = self.data_area();
        if a.top == a.bottom || self.sheet().tables.iter().any(|t| t.area.intersects(a)) {
            return Err(invalid("请选择含表头和数据且不与已有表格重叠的区域"));
        }
        let id = self
            .data
            .book
            .sheets
            .iter()
            .flat_map(|s| s.tables.iter().map(|t| t.id))
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(|| invalid("表格数量超限"))?;
        let mut used = BTreeSet::new();
        let mut names = vec![];
        for c in a.left..=a.right {
            let base = self
                .sheet()
                .cells
                .get(&(a.top, c))
                .map(|v| v.value.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("列{}", c - a.left + 1));
            let mut n = base.clone();
            let mut idx = 2;
            while !used.insert(n.to_lowercase()) {
                n = format!("{base}{idx}");
                idx += 1;
            }
            names.push(n);
        }
        self.change_layout(None, |d, i| {
            d.book.sheets[i].tables.push(SheetTable {
                id,
                name: format!("Table{id}"),
                area: a,
                columns: names,
                part: format!("xl/tables/table{id}.xml"),
                rid: format!("rIdWenlanTable{id}"),
            });
            Ok(())
        })
    }
    pub(super) fn apply_form(&mut self, form: Form) -> io::Result<bool> {
        let v = &form.values;
        let s = self.sheet();
        let a = self.data_area();
        let p = self.focus;
        match form.tool {
            Tool::Note => {
                if v[0].trim().is_empty() {
                    return Err(invalid("请输入批注内容"));
                }
                self.change_layout(None, |d, i| {
                    let notes = &mut d.book.sheets[i].notes;
                    let n = notes.entry(p).or_insert(Note {
                        author: "文澜".into(),
                        text: String::new(),
                    });
                    n.text = v[0].clone();
                    Ok(())
                })
            }
            Tool::Link => {
                let url = v[0].trim();
                if url.is_empty() {
                    return Err(invalid("链接地址不能为空"));
                }
                let link = if let Some(loc) = url.strip_prefix('#') {
                    SheetLink {
                        rid: None,
                        target: String::new(),
                        location: Some(loc.into()),
                    }
                } else {
                    SheetLink {
                        rid: Some(format!("rIdLink{}C{}", p.0, p.1)),
                        target: url.into(),
                        location: None,
                    }
                };
                if self
                    .sheet()
                    .cells
                    .get(&p)
                    .is_none_or(|c| c.formula.is_none() && c.value == Scalar::Blank)
                {
                    let mut cell = Cell::new(Scalar::Text(url.into()));
                    cell.style = self.sheet().cells.get(&p).map_or(0, |c| c.style);
                    validate_input(self.sheet(), p, &cell)?;
                    let mut history =
                        self.apply_cells(self.active, vec![(p, Some(cell), None)], None)?;
                    self.exchange_hyperlink(self.active, p, Some(link), &mut history);
                    self.remember(history);
                    return Ok(true);
                }
                self.change_layout(None, |d, i| {
                    d.book.sheets[i].hyperlinks.insert(p, link);
                    Ok(())
                })
            }
            Tool::Sort => {
                let key = column(&v[0])?;
                let second = if v[2].trim().is_empty() {
                    None
                } else {
                    Some((column(&v[2])?, v[3] == "1"))
                };
                if !(a.left..=a.right).contains(&key)
                    || second.is_some_and(|(k, _)| !(a.left..=a.right).contains(&k))
                {
                    return Err(invalid("排序列须位于选区内"));
                }
                self.sort_keys(a, key, v[1] == "1", second, Some(v[4] == "1"))
            }
            Tool::Deduplicate => {
                let keys = v[0]
                    .split([',', '，'])
                    .map(column)
                    .collect::<io::Result<Vec<_>>>()?;
                if keys.is_empty() || keys.iter().any(|k| !(a.left..=a.right).contains(k)) {
                    return Err(invalid("判重列须在选区内"));
                }
                self.check_data_area(a)?;
                let first = a.top + u32::from(v[1] == "1");
                let mut seen = BTreeSet::new();
                let mut to = first;
                let mut edits = Vec::new();
                for from in first..=a.bottom {
                    let key = keys
                        .iter()
                        .map(|&c| {
                            key_text(s.cells.get(&(from, c)).map_or(&Scalar::Blank, |v| &v.value))
                        })
                        .collect::<Vec<_>>();
                    if seen.insert(key) {
                        if from != to {
                            for c in a.left..=a.right {
                                let mut cell = s.cells.get(&(from, c)).cloned();
                                if let Some(x) = &mut cell
                                    && x.formula.is_some()
                                    && let Some(CellInput::Formula(f)) = self
                                        .data
                                        .calc
                                        .copy_formula(s.id, (from, c), (to, c))
                                        .map_err(invalid)?
                                {
                                    x.formula = Some(f);
                                }
                                edits.push(((to, c), cell, None));
                            }
                        }
                        to += 1;
                    }
                }
                for r in to..=a.bottom {
                    for c in a.left..=a.right {
                        if s.cells.contains_key(&(r, c)) {
                            edits.push(((r, c), None, None));
                        }
                    }
                }
                self.record_cells(edits)
            }
            Tool::Split => {
                let sep = match v[0].as_str() {
                    "制表符" | "\\t" => "\t",
                    "空格" => " ",
                    "逗号" => ",",
                    s => s,
                };
                if sep.is_empty() {
                    return Err(invalid("请输入分隔符"));
                }
                let a = self.area();
                let mut edits = vec![];
                for (&(r, c), cell) in s
                    .cells
                    .range((a.top, a.left)..=(a.bottom, a.left))
                    .filter(|((_, c), _)| *c == a.left)
                {
                    if cell.formula.is_some() {
                        return Err(invalid("分列源包含公式"));
                    }
                    let text = cell.value.to_string();
                    let fields = text.split(sep).collect::<Vec<_>>();
                    if fields.len() < 2 {
                        continue;
                    }
                    for (j, val) in fields.into_iter().enumerate() {
                        let dest = (
                            r,
                            c.checked_add(u32::try_from(j).map_err(invalid)?)
                                .filter(|n| *n < MAX_COLUMNS)
                                .ok_or_else(|| invalid("分列超出右侧边界"))?,
                        );
                        if j > 0
                            && s.cells
                                .get(&dest)
                                .is_some_and(|v| v.value != Scalar::Blank || v.formula.is_some())
                        {
                            return Err(invalid("分列将覆盖已有数据，请先腾空右侧单元格"));
                        }
                        let mut new = Cell::new(Scalar::Text(val.into()));
                        new.style = s.cells.get(&dest).map_or(cell.style, |c| c.style);
                        edits.push((dest, Some(new), None));
                        if edits.len() > 100_000 {
                            return Err(invalid("分列结果超出十万个单元格"));
                        }
                    }
                }
                self.record_cells(edits)
            }
            Tool::Validation => {
                let a = self.area();
                let (kind, f1, f2, op) = if v[0] == "数值" {
                    let min = v[1].parse::<f64>().map_err(invalid)?;
                    let max = v[2].parse::<f64>().map_err(invalid)?;
                    if !min.is_finite() || !max.is_finite() || min > max {
                        return Err(invalid("请检查数值上下限"));
                    }
                    (
                        "decimal",
                        v[1].clone(),
                        Some(v[2].clone()),
                        Some("between".into()),
                    )
                } else {
                    if v[1].trim().is_empty() {
                        return Err(invalid("请输入下拉序列"));
                    }
                    (
                        "list",
                        format!("\"{}\"", v[1].replace('，', ",").replace('"', "\"\"")),
                        None,
                        None,
                    )
                };
                self.change_layout(None, |d, i| {
                    let s = &mut d.book.sheets[i];
                    s.validations.retain(|v| v.ranges != vec![a]);
                    s.validations.push(Validation {
                        ranges: vec![a],
                        kind: kind.into(),
                        operator: op,
                        allow_blank: true,
                        formula1: Some(f1),
                        formula2: f2,
                    });
                    let k = if a.top == a.bottom && a.left == a.right {
                        address((a.top, a.left))
                    } else {
                        area_text(a)
                    };
                    s.validation_stops.insert(k.clone());
                    s.validation_prompts.remove(&k);
                    if !v[3].is_empty() {
                        s.validation_prompts.insert(k, v[3].clone());
                    }
                    Ok(())
                })
            }
            Tool::Name => {
                let old = v[2].trim();
                let name = v[0].trim();
                let scope = form
                    .scopes
                    .iter()
                    .find(|(s, _)| s == &v[3])
                    .ok_or_else(|| invalid("请选择有效作用域"))?
                    .1;
                let mut names = self.data.book.defined_names.clone();
                if !old.is_empty() {
                    let index = names
                        .iter()
                        .position(|(s, n, _)| {
                            *s == form.original_scope && n.eq_ignore_ascii_case(old)
                        })
                        .ok_or_else(|| invalid("找不到原名称"))?;
                    names.remove(index);
                }
                if !name.is_empty() {
                    if !name.starts_with(|c: char| c.is_alphabetic() || c == '_')
                        || !name
                            .chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '.')
                        || name.parse::<Address>().is_ok()
                        || names
                            .iter()
                            .any(|(sc, n, _)| *sc == scope && n.eq_ignore_ascii_case(name))
                    {
                        return Err(invalid("名称无效或重复"));
                    }
                    let (sheet, range) = v[1]
                        .rsplit_once('!')
                        .ok_or_else(|| invalid("引用须包含工作表名"))?;
                    parse_area(range)?;
                    if !self.data.book.sheets.iter().any(|s| {
                        s.name.eq_ignore_ascii_case(
                            &sheet
                                .trim_start_matches('=')
                                .trim_matches('\'')
                                .replace("''", "'"),
                        )
                    }) {
                        return Err(invalid("找不到引用的工作表"));
                    }
                    names.push((scope, name.into(), v[1].trim_start_matches('=').into()));
                } else if old.is_empty() {
                    return Err(invalid("请输入名称"));
                }
                let old = self.install_names(names);
                self.remember(History::Names(old));
                Ok(true)
            }
            Tool::Spark(kind) => {
                let (src_name, src_ref) = v[0]
                    .rsplit_once('!')
                    .map_or((s.name.clone(), v[0].as_str()), |(n, f)| {
                        (n.trim_matches('\'').replace("''", "'"), f)
                    });
                if !self.data.book.sheets.iter().any(|s| s.name == src_name) {
                    return Err(invalid("迷你图源工作表不存在"));
                }
                let src = parse_area(src_ref)?;
                let dest = parse_area(&v[1])?;
                let n = dest.bottom - dest.top + 1;
                let single = n == 1 && (src.left == src.right || src.top == src.bottom);
                if dest.left != dest.right
                    || n > 100_000
                    || !single && n != src.bottom - src.top + 1
                {
                    return Err(invalid("目标应为一个单元格或与源行数相同的一列"));
                }
                self.change_layout(None, |d, i| {
                    let sheet = &mut d.book.sheets[i];
                    for j in 0..n {
                        let r = if single {
                            src
                        } else {
                            Area {
                                top: src.top + j,
                                bottom: src.top + j,
                                ..src
                            }
                        };
                        sheet.sparklines.insert(
                            (dest.top + j, dest.left),
                            Sparkline {
                                kind,
                                source: format!(
                                    "'{}'!{}",
                                    src_name.replace('\'', "''"),
                                    area_text(r)
                                ),
                            },
                        );
                    }
                    Ok(())
                })
            }
            Tool::Pivot => {
                let src = parse_area(&v[0])?;
                let r = column(&v[1])?;
                let c = column(&v[2])?;
                if !(src.left..=src.right).contains(&r)
                    || !(src.left..=src.right).contains(&c)
                    || src.top == src.bottom
                {
                    return Err(invalid("透视字段须位于含标题的数据源内"));
                }
                let def = Pivot {
                    source_sheet: s.id,
                    source: src,
                    row_fields: vec![r - src.left],
                    column_field: None,
                    data_field: c - src.left,
                    summary: Summary::Sum,
                    slicers: vec![],
                    layout: Layout::Tabular,
                    subtotal_fields: None,
                    manual_order: BTreeMap::new(),
                    caption: None,
                    binding: None,
                };
                let id = SheetId::from_bytes(*uuid::Uuid::now_v7().as_bytes()).map_err(invalid)?;
                let mut n = self.sheet_count() + 1;
                while self.data.book.sheets.iter().any(|s| {
                    s.name == format!("透视表{n}")
                        || s.part == format!("xl/worksheets/sheet{n}.xml")
                }) {
                    n += 1;
                }
                let mut dest = Worksheet::new(
                    id,
                    format!("透视表{n}"),
                    format!("xl/worksheets/sheet{n}.xml"),
                );
                let mut pivot = wenlan_ooxml::objects::PivotTable::new(
                    id,
                    format!("PivotTable{n}"),
                    0,
                    0,
                    def,
                )?;
                let report = pivot
                    .definition
                    .refresh(self.data.calc.as_ref())
                    .map_err(invalid)?;
                let mut bottom = 0;
                let mut right = 0;
                for (r, row) in report.cells.iter().enumerate() {
                    for (c, val) in row.nonempty() {
                        bottom = bottom.max(r as u32);
                        right = right.max(c as u32);
                        dest.cells
                            .insert((r as u32, c as u32), Cell::new(val.clone()));
                    }
                }
                pivot.range = Area::new(0, 0, bottom, right).map_err(invalid)?;
                self.append_sheet(dest)?;
                Arc::make_mut(&mut self.data)
                    .book
                    .objects
                    .pivots
                    .push(pivot);
                self.active = self.sheet_count() - 1;
                self.select((0, 0), false, true);
                Ok(true)
            }
        }
    }
    fn check_data_area(&self, a: Area) -> io::Result<()> {
        if u64::from(a.bottom - a.top + 1) * u64::from(a.right - a.left + 1) > 100_000
            || self.sheet().merges.iter().any(|r| r.intersects(a))
        {
            Err(invalid("请选择十万格以内且无合并单元格的区域"))
        } else {
            Ok(())
        }
    }
}
