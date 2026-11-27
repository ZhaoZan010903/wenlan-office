//! JSON retains typed values and identities. A display matrix imports as new text fields.
use super::{BaseEngine, err};
use crate::json::{self, Json};
use std::collections::BTreeMap;
use wenlan_model::{
    ModelError,
    base::*,
    id::{FieldId, OptionId, RecordId, ViewId},
};

fn string(s: impl ToString) -> Json {
    Json::Str(s.to_string())
}
fn object<const N: usize>(values: [(&str, Json); N]) -> Json {
    Json::Map(values.into_iter().map(|(k, v)| (k.into(), v)).collect())
}
fn bits(v: &Json) -> Result<u128, ModelError> {
    let s = v.string()?;
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(err("expected a 128-bit ID string"));
    }
    u128::from_str_radix(s, 16).map_err(|_| err("invalid ID"))
}
fn optional_id(v: Option<FieldId>) -> Json {
    v.map_or(Json::Null, string)
}
fn field_id(v: &Json) -> Result<Option<FieldId>, ModelError> {
    match v {
        Json::Null => Ok(None),
        v => FieldId::from_u128(bits(v)?).map(Some),
    }
}
fn kind_name(k: &FieldKind) -> &'static str {
    match k {
        FieldKind::Text => "text",
        FieldKind::Number => "number",
        FieldKind::SingleSelect(_) => "select",
        FieldKind::MultiSelect(_) => "multiSelect",
        FieldKind::Person => "person",
        FieldKind::Date => "date",
        FieldKind::Checkbox => "checkbox",
        FieldKind::Relation => "relation",
        FieldKind::Formula(_) => "formula",
    }
}
fn field_json(f: &Field) -> Json {
    let settings = match &f.kind {
        FieldKind::SingleSelect(opts) | FieldKind::MultiSelect(opts) => Json::List(
            opts.iter()
                .map(|o| object([("id", string(o.id)), ("label", string(&o.label))]))
                .collect(),
        ),
        FieldKind::Formula(c) => object([
            ("left", string(c.left)),
            ("right", string(c.right)),
            (
                "operator",
                string(match c.operator {
                    Arithmetic::Add => "+",
                    Arithmetic::Subtract => "-",
                    Arithmetic::Multiply => "*",
                    Arithmetic::Divide => "/",
                }),
            ),
        ]),
        _ => Json::Null,
    };
    object([
        ("id", string(f.id)),
        ("name", string(&f.name)),
        ("type", string(kind_name(&f.kind))),
        ("settings", settings),
    ])
}
fn value_json(v: &Value) -> Json {
    match v {
        Value::Text(s) | Value::Person(s) => string(s),
        Value::Number(n) => Json::Number(*n),
        Value::SingleSelect(o) => string(o),
        Value::MultiSelect(opts) => Json::List(opts.iter().map(string).collect()),
        Value::Date(d) => string(format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)),
        Value::Checkbox(b) => Json::Bool(*b),
        Value::Relation(ids) => Json::List(ids.iter().map(string).collect()),
    }
}
pub fn to_json(engine: &BaseEngine) -> String {
    let b = engine.model();
    let views = b
        .views
        .iter()
        .map(|v| {
            let (t, binding) = match v.kind {
                ViewKind::Table => ("table", None),
                ViewKind::Board { group_by } => ("board", group_by),
                ViewKind::Calendar { date_field } => ("calendar", date_field),
            };
            object([
                ("id", string(v.id)),
                ("name", string(&v.name)),
                ("kind", string(t)),
                ("field", optional_id(binding)),
            ])
        })
        .collect();
    let records = b
        .records
        .iter()
        .map(|r| {
            object([
                ("id", string(r.id)),
                (
                    "values",
                    Json::List(
                        r.values
                            .iter()
                            .map(|v| Json::List(vec![string(v.field), value_json(&v.value)]))
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    let doc = object([
        ("version", Json::Number(1.)),
        ("titleField", string(b.title_field)),
        ("activeView", string(b.active_view)),
        (
            "fields",
            Json::List(b.fields.iter().map(field_json).collect()),
        ),
        ("views", Json::List(views)),
        ("records", Json::List(records)),
    ]);
    let mut out = String::new();
    doc.render(&mut out);
    out
}
fn read_field(v: &Json) -> Result<Field, ModelError> {
    let settings = v.get("settings")?;
    let kind = match v.get("type")?.string()? {
        "text" => FieldKind::Text,
        "number" => FieldKind::Number,
        "person" => FieldKind::Person,
        "checkbox" => FieldKind::Checkbox,
        "date" => FieldKind::Date,
        "relation" => FieldKind::Relation,
        name @ ("select" | "multiSelect") => {
            let options = settings
                .list()?
                .iter()
                .map(|o| {
                    Ok(Choice {
                        id: OptionId::from_u128(bits(o.get("id")?)?)?,
                        label: o.get("label")?.string()?.into(),
                    })
                })
                .collect::<Result<_, ModelError>>()?;
            if name == "select" {
                FieldKind::SingleSelect(options)
            } else {
                FieldKind::MultiSelect(options)
            }
        }
        "formula" => FieldKind::Formula(Computation {
            left: FieldId::from_u128(bits(settings.get("left")?)?)?,
            right: FieldId::from_u128(bits(settings.get("right")?)?)?,
            operator: match settings.get("operator")?.string()? {
                "+" => Arithmetic::Add,
                "-" => Arithmetic::Subtract,
                "*" => Arithmetic::Multiply,
                "/" => Arithmetic::Divide,
                _ => return Err(err("unknown arithmetic operation")),
            },
        }),
        _ => return Err(err("unknown base field type")),
    };
    Ok(Field {
        id: FieldId::from_u128(bits(v.get("id")?)?)?,
        name: v.get("name")?.string()?.into(),
        kind,
    })
}
fn read_value(kind: &FieldKind, v: &Json) -> Result<Value, ModelError> {
    Ok(match kind {
        FieldKind::Text => Value::Text(v.string()?.into()),
        FieldKind::Person => Value::Person(v.string()?.into()),
        FieldKind::Number => Value::Number(v.number()?),
        FieldKind::Checkbox => {
            if let Json::Bool(b) = v {
                Value::Checkbox(*b)
            } else {
                return Err(err("expected boolean"));
            }
        }
        FieldKind::SingleSelect(_) => Value::SingleSelect(OptionId::from_u128(bits(v)?)?),
        FieldKind::MultiSelect(_) => Value::MultiSelect(
            v.list()?
                .iter()
                .map(|v| OptionId::from_u128(bits(v)?))
                .collect::<Result<_, _>>()?,
        ),
        FieldKind::Relation => Value::Relation(
            v.list()?
                .iter()
                .map(|v| RecordId::from_u128(bits(v)?))
                .collect::<Result<_, _>>()?,
        ),
        FieldKind::Formula(_) => return Err(err("formula value cannot be imported as data")),
        FieldKind::Date => {
            let s = v.string()?;
            if s.len() != 10
                || !s.bytes().enumerate().all(|(i, c)| {
                    if i == 4 || i == 7 {
                        c == b'-'
                    } else {
                        c.is_ascii_digit()
                    }
                })
            {
                return Err(err("invalid ISO date"));
            }
            Value::Date(Date {
                year: s[..4].parse().map_err(|_| err("invalid year"))?,
                month: s[5..7].parse().map_err(|_| err("invalid month"))?,
                day: s[8..].parse().map_err(|_| err("invalid day"))?,
            })
        }
    })
}
pub fn from_json(input: &str) -> Result<BaseEngine, ModelError> {
    let doc = json::parse(input)?;
    if doc.get("version")?.number()? != 1. {
        return Err(err("unknown base JSON version"));
    }
    let title_field = FieldId::from_u128(bits(doc.get("titleField")?)?)?;
    let active_view = ViewId::from_u128(bits(doc.get("activeView")?)?)?;
    let fields = doc
        .get("fields")?
        .list()?
        .iter()
        .map(read_field)
        .collect::<Result<Vec<_>, _>>()?;
    let kinds: BTreeMap<_, _> = fields.iter().map(|f| (f.id, &f.kind)).collect();
    let mut views = Vec::new();
    for v in doc.get("views")?.list()? {
        let field = field_id(v.get("field")?)?;
        let kind = match v.get("kind")?.string()? {
            "table" if field.is_none() => ViewKind::Table,
            "board" => ViewKind::Board { group_by: field },
            "calendar" => ViewKind::Calendar { date_field: field },
            _ => return Err(err("invalid view type")),
        };
        views.push(View {
            id: ViewId::from_u128(bits(v.get("id")?)?)?,
            name: v.get("name")?.string()?.into(),
            kind,
        });
    }
    let mut records = Vec::new();
    for r in doc.get("records")?.list()? {
        let mut values = Vec::new();
        for pair in r.get("values")?.list()? {
            let [fid, v] = pair.list()? else {
                return Err(err("expected field ID and value"));
            };
            let field = FieldId::from_u128(bits(fid)?)?;
            let value = read_value(
                kinds
                    .get(&field)
                    .ok_or_else(|| err("unknown record field"))?,
                v,
            )?;
            values.push(FieldValue { field, value });
        }
        records.push(Record {
            id: RecordId::from_u128(bits(r.get("id")?)?)?,
            values,
        });
    }
    BaseEngine::new(Base {
        title_field,
        active_view,
        fields,
        records,
        views,
    })
}

/// Import budgets are supplied by the caller, so old exchange profiles can keep their limits.
#[derive(Clone, Copy, Debug)]
pub struct MatrixLimits {
    pub rows: usize,
    pub fields: usize,
    pub utf16_per_cell: usize,
}
pub fn from_matrix(
    rows: &[Vec<String>],
    limits: MatrixLimits,
    mut next_id: impl FnMut() -> u128,
) -> Result<BaseEngine, ModelError> {
    let header = rows
        .first()
        .filter(|row| !row.is_empty())
        .ok_or_else(|| err("missing table header"))?;
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    if width > limits.fields
        || rows.len() - 1 > limits.rows
        || rows
            .iter()
            .flatten()
            .any(|v| v.encode_utf16().count() > limits.utf16_per_cell)
    {
        return Err(err("matrix exceeds import limits"));
    }
    let fields = (0..width)
        .map(|i| {
            Ok(Field {
                id: FieldId::from_u128(next_id())?,
                name: header
                    .get(i)
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| format!("字段 {}", i + 1), str::to_owned),
                kind: FieldKind::Text,
            })
        })
        .collect::<Result<Vec<_>, ModelError>>()?;
    let mut base = Base::new(fields[0].id, ViewId::from_u128(next_id())?);
    base.fields = fields;
    for row in &rows[1..] {
        base.records.push(Record {
            id: RecordId::from_u128(next_id())?,
            values: row
                .iter()
                .zip(&base.fields)
                .map(|(v, f)| FieldValue {
                    field: f.id,
                    value: Value::Text(v.clone()),
                })
                .collect(),
        });
    }
    BaseEngine::new(base)
}
