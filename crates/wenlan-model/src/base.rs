//! Offline multidimensional tables. Views refer to a shared set of typed records.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{self, Write};

use crate::codec::{Decoder, Wire, invalid};
use crate::id::{FieldId, OptionId, RecordId, ViewId};
use crate::{ModelError, Validate};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Date {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}
wire_struct!(Date { year, month, day });

impl Validate for Date {
    fn validate(&self) -> Result<(), ModelError> {
        let year = self.year;
        let leap =
            year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match self.month {
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        };
        if (1..=9999).contains(&year) && (1..=days).contains(&self.day) {
            Ok(())
        } else {
            Err(ModelError::new("invalid Gregorian calendar date"))
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Choice {
    pub id: OptionId,
    pub label: String,
}
wire_struct!(Choice { id, label });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Arithmetic {
    Add,
    Subtract,
    Multiply,
    Divide,
}
wire_enum!(Arithmetic { Add=0, Subtract=1, Multiply=2, Divide=3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Computation {
    pub left: FieldId,
    pub operator: Arithmetic,
    pub right: FieldId,
}
wire_struct!(Computation {
    left,
    operator,
    right
});

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FieldKind {
    Text,
    Number,
    SingleSelect(Vec<Choice>),
    MultiSelect(Vec<Choice>),
    Person,
    Date,
    Checkbox,
    Relation,
    Formula(Computation),
}

impl FieldKind {
    pub fn options(&self) -> &[Choice] {
        match self {
            Self::SingleSelect(options) | Self::MultiSelect(options) => options,
            _ => &[],
        }
    }
}

impl Wire for FieldKind {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Text => 0u8.write_to(w),
            Self::Number => 1u8.write_to(w),
            Self::SingleSelect(options) => {
                2u8.write_to(w)?;
                options.write_to(w)
            }
            Self::MultiSelect(options) => {
                3u8.write_to(w)?;
                options.write_to(w)
            }
            Self::Person => 4u8.write_to(w),
            Self::Date => 5u8.write_to(w),
            Self::Checkbox => 6u8.write_to(w),
            Self::Relation => 7u8.write_to(w),
            Self::Formula(formula) => {
                8u8.write_to(w)?;
                formula.write_to(w)
            }
        }
    }

    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        match u8::read_from(r)? {
            0 => Ok(Self::Text),
            1 => Ok(Self::Number),
            2 => Ok(Self::SingleSelect(Vec::read_from(r)?)),
            3 => Ok(Self::MultiSelect(Vec::read_from(r)?)),
            4 => Ok(Self::Person),
            5 => Ok(Self::Date),
            6 => Ok(Self::Checkbox),
            7 => Ok(Self::Relation),
            8 => Ok(Self::Formula(Computation::read_from(r)?)),
            _ => Err(invalid("unknown multidimensional field type")),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    pub id: FieldId,
    pub name: String,
    pub kind: FieldKind,
}
wire_struct!(Field { id, name, kind });

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(f64),
    SingleSelect(OptionId),
    MultiSelect(Vec<OptionId>),
    Person(String),
    Date(Date),
    Checkbox(bool),
    Relation(Vec<RecordId>),
}
wire_variants!(Value {
    Text(String)=0, Number(f64)=1, SingleSelect(OptionId)=2, MultiSelect(Vec<OptionId>)=3,
    Person(String)=4, Date(Date)=5, Checkbox(bool)=6, Relation(Vec<RecordId>)=7
});

#[derive(Clone, Debug, PartialEq)]
pub struct FieldValue {
    pub field: FieldId,
    pub value: Value,
}
wire_struct!(FieldValue { field, value });

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub id: RecordId,
    /// Absent fields have no value, distinct from a stored zero, false, or empty string.
    pub values: Vec<FieldValue>,
}
wire_struct!(Record { id, values });

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ViewKind {
    Table,
    Board { group_by: Option<FieldId> },
    Calendar { date_field: Option<FieldId> },
}

impl Wire for ViewKind {
    fn write_to(&self, w: &mut dyn Write) -> io::Result<()> {
        match self {
            Self::Table => 0u8.write_to(w),
            Self::Board { group_by } => {
                1u8.write_to(w)?;
                group_by.write_to(w)
            }
            Self::Calendar { date_field } => {
                2u8.write_to(w)?;
                date_field.write_to(w)
            }
        }
    }

    fn read_from(r: &mut Decoder<'_>) -> io::Result<Self> {
        match u8::read_from(r)? {
            0 => Ok(Self::Table),
            1 => Ok(Self::Board {
                group_by: Option::read_from(r)?,
            }),
            2 => Ok(Self::Calendar {
                date_field: Option::read_from(r)?,
            }),
            _ => Err(invalid("unknown multidimensional view type")),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct View {
    pub id: ViewId,
    pub name: String,
    pub kind: ViewKind,
}
wire_struct!(View { id, name, kind });

#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    pub title_field: FieldId,
    pub fields: Vec<Field>,
    pub records: Vec<Record>,
    pub views: Vec<View>,
    pub active_view: ViewId,
}
wire_struct!(Base {
    title_field,
    fields,
    records,
    views,
    active_view
});

impl Base {
    pub fn new(title: FieldId, table_view: ViewId) -> Self {
        Self {
            title_field: title,
            fields: vec![Field {
                id: title,
                name: "名称".into(),
                kind: FieldKind::Text,
            }],
            records: Vec::new(),
            views: vec![View {
                id: table_view,
                name: "表格".into(),
                kind: ViewKind::Table,
            }],
            active_view: table_view,
        }
    }

    pub(crate) fn entity_ids(&self) -> Vec<u128> {
        let mut ids = Vec::new();
        for field in &self.fields {
            ids.push(field.id.get());
            ids.extend(field.kind.options().iter().map(|choice| choice.id.get()));
        }
        ids.extend(self.records.iter().map(|record| record.id.get()));
        ids.extend(self.views.iter().map(|view| view.id.get()));
        ids
    }
}

/// Topologically remove dependencies. A long formula chain requires no recursive calls.
fn validate_formulas(fields: &BTreeMap<FieldId, &FieldKind>) -> Result<(), ModelError> {
    let mut degrees = BTreeMap::<FieldId, usize>::new();
    let mut dependents = BTreeMap::<FieldId, Vec<FieldId>>::new();
    for (&id, kind) in fields {
        let FieldKind::Formula(formula) = kind else {
            continue;
        };
        let mut degree = 0;
        for operand in [formula.left, formula.right] {
            match fields.get(&operand) {
                Some(FieldKind::Number) => {}
                Some(FieldKind::Formula(_)) => {
                    dependents.entry(operand).or_default().push(id);
                    degree += 1;
                }
                _ => {
                    return Err(ModelError::new(
                        "formula operand must be a numeric field in this base",
                    ));
                }
            }
        }
        degrees.insert(id, degree);
    }
    let mut ready: VecDeque<_> = degrees
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut resolved = 0;
    while let Some(field) = ready.pop_front() {
        resolved += 1;
        if let Some(users) = dependents.get(&field) {
            for user in users {
                let degree = degrees
                    .get_mut(user)
                    .ok_or_else(|| ModelError::new("unknown dependent formula"))?;
                *degree -= 1;
                if *degree == 0 {
                    ready.push_back(*user);
                }
            }
        }
    }
    if resolved != degrees.len() {
        return Err(ModelError::new("cyclic multidimensional formula fields"));
    }
    Ok(())
}

fn validate_value(
    kind: &FieldKind,
    value: &Value,
    owns_option: impl Fn(&OptionId) -> bool,
    has_record: impl Fn(&RecordId) -> bool,
) -> Result<(), ModelError> {
    let compatible = match (kind, value) {
        (FieldKind::Text, Value::Text(_))
        | (FieldKind::Person, Value::Person(_))
        | (FieldKind::Checkbox, Value::Checkbox(_)) => true,
        (FieldKind::Number, Value::Number(n)) => n.is_finite(),
        (FieldKind::Date, Value::Date(date)) => return date.validate(),
        (FieldKind::SingleSelect(_), Value::SingleSelect(id)) => owns_option(id),
        (FieldKind::MultiSelect(_), Value::MultiSelect(ids)) => {
            let mut seen = BTreeSet::new();
            ids.iter().all(|id| seen.insert(*id) && owns_option(id))
        }
        (FieldKind::Relation, Value::Relation(ids)) => {
            let mut seen = BTreeSet::new();
            ids.iter().all(|id| seen.insert(*id) && has_record(id))
        }
        _ => false,
    };
    if compatible {
        Ok(())
    } else {
        Err(ModelError::new(
            "invalid value or reference for the record field",
        ))
    }
}

impl FieldKind {
    /// Validate one pending edit against a previously validated schema and its live record index.
    pub fn validate_edit(
        &self,
        value: &Value,
        has_record: impl Fn(&RecordId) -> bool,
    ) -> Result<(), ModelError> {
        validate_value(
            self,
            value,
            |id| self.options().iter().any(|choice| choice.id == *id),
            has_record,
        )
    }
}

impl Validate for Base {
    fn validate(&self) -> Result<(), ModelError> {
        let mut ids = BTreeSet::new();
        if !self.entity_ids().into_iter().all(|id| ids.insert(id)) {
            return Err(ModelError::new(
                "duplicate entity ID in multidimensional table",
            ));
        }
        let fields: BTreeMap<_, _> = self.fields.iter().map(|f| (f.id, &f.kind)).collect();
        if !matches!(fields.get(&self.title_field), Some(FieldKind::Text)) {
            return Err(ModelError::new("record title must refer to a text field"));
        }
        let mut option_owners = BTreeMap::new();
        for field in &self.fields {
            if field.name.trim().is_empty() {
                return Err(ModelError::new("empty field name"));
            }
            let mut labels = BTreeSet::new();
            for choice in field.kind.options() {
                option_owners.insert(choice.id, field.id);
                if choice.label.trim().is_empty() || !labels.insert(&choice.label) {
                    return Err(ModelError::new("empty or duplicated selection label"));
                }
            }
        }
        validate_formulas(&fields)?;
        let record_ids: BTreeSet<_> = self.records.iter().map(|r| r.id).collect();
        for record in &self.records {
            let mut used = BTreeSet::new();
            for entry in &record.values {
                let kind = fields
                    .get(&entry.field)
                    .ok_or_else(|| ModelError::new("record refers to missing field"))?;
                if !used.insert(entry.field) {
                    return Err(ModelError::new("duplicate value for one record field"));
                }
                validate_value(
                    kind,
                    &entry.value,
                    |id| option_owners.get(id) == Some(&entry.field),
                    |id| record_ids.contains(id),
                )?;
            }
        }
        if !self.views.iter().any(|v| v.id == self.active_view) {
            return Err(ModelError::new("missing active multidimensional view"));
        }
        for view in &self.views {
            let valid = match &view.kind {
                ViewKind::Board { group_by: Some(id) } => {
                    matches!(
                        fields.get(id),
                        Some(FieldKind::SingleSelect(_) | FieldKind::MultiSelect(_))
                    )
                }
                ViewKind::Calendar {
                    date_field: Some(id),
                } => matches!(fields.get(id), Some(FieldKind::Date)),
                _ => true,
            };
            if !valid || view.name.trim().is_empty() {
                return Err(ModelError::new("invalid view name or field binding"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fid(n: u128) -> FieldId {
        FieldId::from_u128(n).unwrap()
    }
    fn vid(n: u128) -> ViewId {
        ViewId::from_u128(n).unwrap()
    }
    fn oid(n: u128) -> OptionId {
        OptionId::from_u128(n).unwrap()
    }
    fn rid(n: u128) -> RecordId {
        RecordId::from_u128(n).unwrap()
    }
    fn field(n: u128, kind: FieldKind) -> Field {
        Field {
            id: fid(n),
            name: format!("字段{n}"),
            kind,
        }
    }
    fn entry(n: u128, value: Value) -> FieldValue {
        FieldValue {
            field: fid(n),
            value,
        }
    }
    fn choice(n: u128) -> Choice {
        Choice {
            id: oid(n),
            label: format!("标签{n}"),
        }
    }
    fn formula(a: u128, b: u128) -> FieldKind {
        FieldKind::Formula(Computation {
            left: fid(a),
            operator: Arithmetic::Add,
            right: fid(b),
        })
    }

    fn fixture() -> Base {
        let mut base = Base::new(fid(1), vid(10));
        base.fields.extend([
            field(2, FieldKind::Number),
            field(3, FieldKind::SingleSelect(vec![choice(15)])),
            field(4, FieldKind::MultiSelect(vec![choice(16), choice(17)])),
            field(5, FieldKind::Person),
            field(6, FieldKind::Date),
            field(7, FieldKind::Checkbox),
            field(8, FieldKind::Relation),
            field(9, formula(2, 2)),
            field(20, formula(9, 9)),
        ]);
        base.records.extend([
            Record {
                id: rid(13),
                values: vec![
                    entry(1, Value::Text("甲".into())),
                    entry(2, Value::Number(2.5)),
                    entry(3, Value::SingleSelect(oid(15))),
                    entry(4, Value::MultiSelect(vec![oid(17), oid(16)])),
                    entry(5, Value::Person("本地人员".into())),
                    entry(
                        6,
                        Value::Date(Date {
                            year: 2024,
                            month: 2,
                            day: 29,
                        }),
                    ),
                    entry(7, Value::Checkbox(false)),
                    entry(8, Value::Relation(vec![rid(14)])),
                ],
            },
            Record {
                id: rid(14),
                values: vec![entry(1, Value::Text("乙".into()))],
            },
        ]);
        base.views.extend([
            View {
                id: vid(11),
                name: "看板".into(),
                kind: ViewKind::Board {
                    group_by: Some(fid(3)),
                },
            },
            View {
                id: vid(12),
                name: "日历".into(),
                kind: ViewKind::Calendar {
                    date_field: Some(fid(6)),
                },
            },
        ]);
        base
    }

    #[test]
    fn all_field_types_and_three_views_share_record_ids_across_roundtrip() {
        let mut base = fixture();
        for active in [vid(10), vid(11), vid(12)] {
            base.active_view = active;
            let mut bytes = Vec::new();
            crate::encode(&base, &mut bytes).unwrap();
            let restored = crate::decode::<Base>(&bytes[..]).unwrap();
            assert_eq!(restored, base);
            assert_eq!(restored.records[0].id, rid(13));
        }
    }

    #[test]
    fn board_group_can_bind_a_multi_select_field_across_codec_roundtrip() {
        let mut base = fixture();
        base.views[1].kind = ViewKind::Board {
            group_by: Some(fid(4)),
        };
        let mut frame = Vec::new();
        crate::encode(&base, &mut frame).unwrap();
        assert_eq!(crate::decode::<Base>(&frame[..]).unwrap(), base);
        base.views[1].kind = ViewKind::Board {
            group_by: Some(fid(2)),
        };
        assert!(base.validate().is_err());
    }

    #[test]
    fn invalid_references_cycles_dates_and_duplicate_options_are_rejected() {
        let mut base = fixture();
        base.fields
            .iter_mut()
            .find(|field| field.id == fid(9))
            .unwrap()
            .kind = formula(20, 2);
        assert!(base.validate().is_err());
        let mut base = fixture();
        base.records.pop();
        assert!(base.validate().is_err());
        let mut base = fixture();
        base.records[0].values[3].value = Value::MultiSelect(vec![oid(16), oid(16)]);
        assert!(base.validate().is_err());
        let mut base = fixture();
        base.views[1].kind = ViewKind::Board {
            group_by: Some(fid(9)),
        };
        assert!(base.validate().is_err());
        let mut base = fixture();
        base.records[1].values.push(entry(9, Value::Number(5.0)));
        assert!(base.validate().is_err());
        assert!(
            Date {
                year: 1900,
                month: 2,
                day: 29
            }
            .validate()
            .is_err()
        );
        assert!(
            Date {
                year: 2000,
                month: 2,
                day: 29
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn local_values_cannot_borrow_other_fields_options_or_reference_missing_numeric_operands() {
        let mut base = fixture();
        base.records[0].values[2].value = Value::SingleSelect(oid(16));
        assert!(base.validate().is_err());
        base.records[0].values[2].value = Value::SingleSelect(oid(15));
        base.fields.push(field(21, formula(2, 100)));
        assert!(base.validate().is_err());
        base.fields.last_mut().unwrap().kind = formula(2, 1);
        assert!(base.validate().is_err());
        base.fields.last_mut().unwrap().kind = formula(2, 9);
        base.records[0]
            .values
            .push(entry(1, Value::Text("重复".into())));
        assert!(base.validate().is_err());
    }
}
