//! Record queries use the same validated table and revision in every view.
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use wenlan_model::{
    ModelError, Validate,
    base::{Arithmetic, Base, Date, Field, FieldKind, FieldValue, Record, Value, ViewKind},
    id::{FieldId, OptionId, RecordId, ViewId},
};

pub mod exchange;

#[derive(Clone, Debug, PartialEq)]
pub enum Projected {
    Blank,
    Text(String),
    Number(f64),
    Boolean(bool),
    Date(Date),
    CalculationError,
}

impl Projected {
    pub fn display(&self) -> String {
        match self {
            Self::Blank => String::new(),
            Self::Text(s) => s.clone(),
            Self::Number(n) => n.to_string(),
            Self::Boolean(b) => if *b { "是" } else { "否" }.into(),
            Self::Date(d) => format!("{:04}-{:02}-{:02}", d.year, d.month, d.day),
            Self::CalculationError => "计算错误".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Predicate {
    Contains(FieldId, String),
    Equals(FieldId, Projected),
    HasOption(FieldId, OptionId),
}

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub search: String,
    pub filters: Vec<Predicate>,
    /// Primary key first, with true for descending. Equal records retain source order.
    pub sort: Vec<(FieldId, bool)>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Groups {
    Table,
    Board(BTreeMap<Option<OptionId>, Vec<RecordId>>),
    Calendar(BTreeMap<Option<(u16, u8, u8)>, Vec<RecordId>>),
}
#[derive(Clone, Debug, PartialEq)]
pub struct ResultSet {
    pub revision: u64,
    pub records: Vec<RecordId>,
    pub groups: Groups,
}

pub struct BaseEngine {
    data: Base,
    revision: u64,
    fields: BTreeMap<FieldId, usize>,
    records: BTreeMap<RecordId, usize>,
    formula_order: Vec<FieldId>,
}

fn err(text: &str) -> ModelError {
    ModelError::new(text)
}

impl BaseEngine {
    pub fn new(data: Base) -> Result<Self, ModelError> {
        data.validate()?;
        let mut engine = Self {
            data,
            revision: 0,
            fields: BTreeMap::new(),
            records: BTreeMap::new(),
            formula_order: Vec::new(),
        };
        engine.reindex();
        Ok(engine)
    }
    pub fn model(&self) -> &Base {
        &self.data
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn reindex(&mut self) {
        self.fields = self
            .data
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| (f.id, i))
            .collect();
        self.records = self
            .data
            .records
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id, i))
            .collect();
        // Iterative postorder also handles imported forward references and long chains.
        let mut ordered = BTreeSet::new();
        self.formula_order.clear();
        for field in &self.data.fields {
            let mut work = vec![(field.id, false)];
            while let Some((id, exit)) = work.pop() {
                if ordered.contains(&id) {
                    continue;
                }
                if let FieldKind::Formula(c) = self.data.fields[self.fields[&id]].kind {
                    if !exit {
                        work.extend([(id, true), (c.right, false), (c.left, false)]);
                        continue;
                    }
                    self.formula_order.push(id);
                }
                ordered.insert(id);
            }
        }
    }

    fn field(&self, id: FieldId) -> Result<&Field, ModelError> {
        self.fields
            .get(&id)
            .map(|&i| &self.data.fields[i])
            .ok_or_else(|| err("unknown field"))
    }
    fn raw(record: &Record, id: FieldId) -> Option<&Value> {
        record
            .values
            .iter()
            .find(|v| v.field == id)
            .map(|v| &v.value)
    }
    fn title(&self, id: RecordId) -> &str {
        match Self::raw(&self.data.records[self.records[&id]], self.data.title_field) {
            Some(Value::Text(title)) if !title.is_empty() => title,
            _ => "未命名记录",
        }
    }
    fn computed(&self, record: &Record) -> BTreeMap<FieldId, Projected> {
        let mut values = BTreeMap::new();
        for &id in &self.formula_order {
            let FieldKind::Formula(f) = self.data.fields[self.fields[&id]].kind else {
                continue;
            };
            let operand = |field| match Self::raw(record, field) {
                Some(Value::Number(n)) => Projected::Number(*n),
                _ => values.get(&field).cloned().unwrap_or(Projected::Blank),
            };
            let value = match (operand(f.left), operand(f.right)) {
                (Projected::CalculationError, _) | (_, Projected::CalculationError) => {
                    Projected::CalculationError
                }
                (Projected::Number(a), Projected::Number(b)) => {
                    let n = match f.operator {
                        Arithmetic::Add => a + b,
                        Arithmetic::Subtract => a - b,
                        Arithmetic::Multiply => a * b,
                        Arithmetic::Divide => a / b,
                    };
                    if n.is_finite() {
                        Projected::Number(n)
                    } else {
                        Projected::CalculationError
                    }
                }
                _ => Projected::Blank,
            };
            values.insert(id, value);
        }
        values
    }
    fn project(
        &self,
        row: &Record,
        field: &Field,
        formulas: &BTreeMap<FieldId, Projected>,
    ) -> Projected {
        if let Some(value) = formulas.get(&field.id) {
            return value.clone();
        }
        let label = |id: &OptionId| {
            field
                .kind
                .options()
                .iter()
                .find(|o| o.id == *id)
                .map(|o| o.label.as_str())
                .unwrap_or_default()
        };
        match Self::raw(row, field.id) {
            Some(Value::Text(s) | Value::Person(s)) => Projected::Text(s.clone()),
            Some(Value::Number(n)) => Projected::Number(*n),
            Some(Value::Checkbox(b)) => Projected::Boolean(*b),
            Some(Value::Date(d)) => Projected::Date(*d),
            Some(Value::SingleSelect(id)) => Projected::Text(label(id).to_owned()),
            Some(Value::MultiSelect(ids)) => {
                Projected::Text(ids.iter().map(label).collect::<Vec<_>>().join("、"))
            }
            Some(Value::Relation(ids)) => Projected::Text(
                ids.iter()
                    .map(|id| self.title(*id))
                    .collect::<Vec<_>>()
                    .join("、"),
            ),
            None => Projected::Blank,
        }
    }
    fn display(
        &self,
        row: &Record,
        field: &Field,
        formulas: &BTreeMap<FieldId, Projected>,
    ) -> String {
        let value = self.project(row, field, formulas);
        if let (FieldKind::Formula(_), Projected::Number(n)) = (&field.kind, &value) {
            // Match the reference's 13 significant display digits without losing data in XLSX.
            return format!("{n:.12e}").parse::<f64>().unwrap_or(*n).to_string();
        }
        value.display()
    }

    pub fn value(&self, record: RecordId, field: FieldId) -> Result<Projected, ModelError> {
        let row = &self.data.records[*self
            .records
            .get(&record)
            .ok_or_else(|| err("unknown record"))?];
        Ok(self.project(row, self.field(field)?, &self.computed(row)))
    }
    pub fn display_matrix(&self) -> Vec<Vec<String>> {
        let mut rows = vec![self.data.fields.iter().map(|f| f.name.clone()).collect()];
        rows.extend(self.data.records.iter().map(|r| {
            let computed = self.computed(r);
            self.data
                .fields
                .iter()
                .map(|f| self.display(r, f, &computed))
                .collect()
        }));
        rows
    }
    /// Typed rectangular projection. Choice labels and link titles are text, dates stay dates.
    pub fn typed_matrix(&self) -> Vec<Vec<Projected>> {
        let mut rows = vec![
            self.data
                .fields
                .iter()
                .map(|f| Projected::Text(f.name.clone()))
                .collect(),
        ];
        rows.extend(self.data.records.iter().map(|r| {
            let computed = self.computed(r);
            self.data
                .fields
                .iter()
                .map(|f| self.project(r, f, &computed))
                .collect()
        }));
        rows
    }

    pub fn query(&self, view: ViewId, query: &Query) -> Result<ResultSet, ModelError> {
        let kind = &self
            .data
            .views
            .iter()
            .find(|v| v.id == view)
            .ok_or_else(|| err("unknown view"))?
            .kind;
        for (id, _) in &query.sort {
            self.field(*id)?;
        }
        for predicate in &query.filters {
            match predicate {
                Predicate::HasOption(id, option)
                    if !self
                        .field(*id)?
                        .kind
                        .options()
                        .iter()
                        .any(|o| o.id == *option) =>
                {
                    return Err(err("unknown filter option"));
                }
                Predicate::HasOption(..) => {}
                Predicate::Contains(id, _) | Predicate::Equals(id, _) => {
                    self.field(*id)?;
                }
            }
        }
        let needle = query.search.trim().to_lowercase();
        let mut selected = Vec::new();
        for row in &self.data.records {
            if needle.is_empty() && query.filters.is_empty() && query.sort.is_empty() {
                selected.push((row.id, Vec::new()));
                continue;
            }
            let computed = self.computed(row);
            if !needle.is_empty()
                && !self.data.fields.iter().any(|f| {
                    self.display(row, f, &computed)
                        .to_lowercase()
                        .contains(&needle)
                })
            {
                continue;
            }
            let pass = query.filters.iter().all(|p| match p {
                Predicate::HasOption(id, option) => match Self::raw(row, *id) {
                    Some(Value::SingleSelect(v)) => v == option,
                    Some(Value::MultiSelect(v)) => v.contains(option),
                    _ => false,
                },
                Predicate::Contains(id, q) => self
                    .display(row, &self.data.fields[self.fields[id]], &computed)
                    .to_lowercase()
                    .contains(&q.to_lowercase()),
                Predicate::Equals(id, q) => {
                    self.project(row, &self.data.fields[self.fields[id]], &computed) == *q
                }
            });
            if pass {
                selected.push((
                    row.id,
                    query
                        .sort
                        .iter()
                        .map(|(id, _)| {
                            self.project(row, &self.data.fields[self.fields[id]], &computed)
                        })
                        .collect(),
                ));
            }
        }
        if !query.sort.is_empty() {
            selected.sort_by(|(_, a), (_, b)| {
                query
                    .sort
                    .iter()
                    .enumerate()
                    .map(|(i, (_, desc))| compare(&a[i], &b[i], *desc))
                    .find(|o| *o != Ordering::Equal)
                    .unwrap_or(Ordering::Equal)
            });
        }
        let records: Vec<_> = selected.into_iter().map(|(id, _)| id).collect();
        let groups = match kind {
            ViewKind::Table => Groups::Table,
            ViewKind::Board { group_by } => {
                let mut groups = BTreeMap::<_, Vec<_>>::new();
                if let Some(field) = group_by {
                    for o in self.field(*field)?.kind.options() {
                        groups.insert(Some(o.id), Vec::new());
                    }
                }
                for &id in &records {
                    let row = &self.data.records[self.records[&id]];
                    match group_by.and_then(|f| Self::raw(row, f)) {
                        Some(Value::SingleSelect(o)) => {
                            groups.entry(Some(*o)).or_default().push(id)
                        }
                        Some(Value::MultiSelect(opts)) if !opts.is_empty() => {
                            for &o in opts {
                                groups.entry(Some(o)).or_default().push(id);
                            }
                        }
                        _ => groups.entry(None).or_default().push(id),
                    }
                }
                Groups::Board(groups)
            }
            ViewKind::Calendar { date_field } => {
                let mut dates = BTreeMap::<_, Vec<_>>::new();
                for &id in &records {
                    let key = match date_field
                        .and_then(|f| Self::raw(&self.data.records[self.records[&id]], f))
                    {
                        Some(Value::Date(d)) => Some((d.year, d.month, d.day)),
                        _ => None,
                    };
                    dates.entry(key).or_default().push(id);
                }
                Groups::Calendar(dates)
            }
        };
        Ok(ResultSet {
            revision: self.revision,
            records,
            groups,
        })
    }

    pub fn set(
        &mut self,
        record: RecordId,
        field: FieldId,
        value: Option<Value>,
    ) -> Result<(), ModelError> {
        let kind = &self.field(field)?.kind;
        if matches!(kind, FieldKind::Formula(_)) {
            return Err(err("computed field is read-only"));
        }
        let i = *self
            .records
            .get(&record)
            .ok_or_else(|| err("unknown record"))?;
        if let Some(v) = &value {
            kind.validate_edit(v, |id| self.records.contains_key(id))?;
        }
        if Self::raw(&self.data.records[i], field) == value.as_ref() {
            return Ok(());
        }
        let values = &mut self.data.records[i].values;
        if let Some(pos) = values.iter().position(|v| v.field == field) {
            if let Some(value) = value {
                values[pos].value = value;
            } else {
                values.remove(pos);
            }
        } else if let Some(value) = value {
            values.push(FieldValue { field, value });
        }
        self.revision += 1;
        Ok(())
    }
    /// Moving a multi-tag card replaces just the dragged membership. The ungrouped lane clears all tags.
    pub fn move_card(
        &mut self,
        view: ViewId,
        record: RecordId,
        from: Option<OptionId>,
        to: Option<OptionId>,
    ) -> Result<(), ModelError> {
        let Some(ViewKind::Board {
            group_by: Some(field),
        }) = self
            .data
            .views
            .iter()
            .find(|v| v.id == view)
            .map(|v| &v.kind)
        else {
            return Err(err("board needs a grouping field"));
        };
        let field = *field;
        let definition = self.field(field)?;
        if from
            .into_iter()
            .chain(to)
            .any(|id| !definition.kind.options().iter().any(|o| o.id == id))
        {
            return Err(err("unknown board option"));
        }
        let row = &self.data.records[*self
            .records
            .get(&record)
            .ok_or_else(|| err("unknown record"))?];
        let mut tags = match Self::raw(row, field) {
            Some(Value::MultiSelect(v)) => v.clone(),
            Some(Value::SingleSelect(v)) => vec![*v],
            _ => vec![],
        };
        if !from.map_or(tags.is_empty(), |o| tags.contains(&o)) {
            return Err(err("card no longer belongs to source lane"));
        }
        let value = match (&definition.kind, to) {
            (FieldKind::SingleSelect(_), Some(o)) => Some(Value::SingleSelect(o)),
            (FieldKind::MultiSelect(_), Some(o)) => {
                tags.retain(|v| Some(*v) != from);
                if !tags.contains(&o) {
                    tags.push(o);
                }
                Some(Value::MultiSelect(tags))
            }
            (_, None) => None,
            _ => return Err(err("unsupported grouping field")),
        };
        self.set(record, field, value)
    }
    pub fn set_active_view(&mut self, view: ViewId) -> Result<(), ModelError> {
        if !self.data.views.iter().any(|v| v.id == view) {
            return Err(err("unknown view"));
        }
        if self.data.active_view != view {
            self.data.active_view = view;
            self.revision += 1;
        }
        Ok(())
    }
    pub fn remove_field(&mut self, id: FieldId) -> Result<(), ModelError> {
        self.field(id)?;
        if id == self.data.title_field
            || self
                .data
                .fields
                .iter()
                .any(|f| matches!(f.kind,FieldKind::Formula(c) if c.left==id || c.right==id))
        {
            return Err(err("title or formula operand is in use"));
        }
        for r in &mut self.data.records {
            r.values.retain(|v| v.field != id);
        }
        for view in &mut self.data.views {
            match &mut view.kind {
                ViewKind::Board { group_by } if *group_by == Some(id) => *group_by = None,
                ViewKind::Calendar { date_field } if *date_field == Some(id) => *date_field = None,
                _ => {}
            }
        }
        self.data.fields.retain(|f| f.id != id);
        self.reindex();
        self.revision += 1;
        Ok(())
    }
    pub fn remove_record(&mut self, id: RecordId) -> Result<(), ModelError> {
        let i = *self.records.get(&id).ok_or_else(|| err("unknown record"))?;
        self.data.records.remove(i);
        for row in &mut self.data.records {
            row.values.retain_mut(|v| match &mut v.value {
                Value::Relation(ids) => {
                    ids.retain(|r| *r != id);
                    !ids.is_empty()
                }
                _ => true,
            });
        }
        self.reindex();
        self.revision += 1;
        Ok(())
    }
}

/// Natural order for local labels such as “项目2” and “项目10”. Digit runs can exceed u128.
fn natural_text(mut a: &str, mut b: &str) -> Ordering {
    while !a.is_empty() && !b.is_empty() {
        let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
        let (left, right) = (digits(a), digits(b));
        let order = if left > 0 && right > 0 {
            let x = a[..left].trim_start_matches('0');
            let y = b[..right].trim_start_matches('0');
            a = &a[left..];
            b = &b[right..];
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        } else {
            let x = a.chars().next().expect("nonempty text");
            let y = b.chars().next().expect("nonempty text");
            a = &a[x.len_utf8()..];
            b = &b[y.len_utf8()..];
            x.to_lowercase().cmp(y.to_lowercase())
        };
        if !order.is_eq() {
            return order;
        }
    }
    a.len().cmp(&b.len())
}
fn compare(a: &Projected, b: &Projected, descending: bool) -> Ordering {
    let last = |v: &Projected| matches!(v, Projected::Blank | Projected::CalculationError);
    if last(a) != last(b) {
        return last(a).cmp(&last(b));
    }
    let order = match (a, b) {
        (Projected::Number(a), Projected::Number(b)) => a.partial_cmp(b).unwrap_or(Ordering::Equal),
        (Projected::Text(a), Projected::Text(b)) => natural_text(a, b),
        (Projected::Date(a), Projected::Date(b)) => {
            (a.year, a.month, a.day).cmp(&(b.year, b.month, b.day))
        }
        (Projected::Boolean(a), Projected::Boolean(b)) => a.cmp(b),
        _ => a.display().cmp(&b.display()),
    };
    if descending { order.reverse() } else { order }
}
