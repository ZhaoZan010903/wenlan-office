use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;
use wenlan_model::{
    base,
    document::{Block, BlockContent, Document, Heading, TextRun},
    id::*,
    sheet::{Address, CellInput, Sheet, Workbook},
    workspace::PageContent,
};

pub(super) struct IdMap {
    pub entries: BTreeMap<(String, String, String), u128>,
    used: BTreeSet<u128>,
    namespace: String,
}
impl IdMap {
    pub fn new(namespace: String) -> Self {
        Self {
            entries: BTreeMap::new(),
            used: BTreeSet::new(),
            namespace,
        }
    }
    pub fn get(&mut self, kind: &str, scope: &str, key: &str) -> u128 {
        let tuple = (kind.to_owned(), scope.to_owned(), key.to_owned());
        if let Some(id) = self.entries.get(&tuple) {
            return *id;
        }
        let original = Uuid::parse_str(key)
            .ok()
            .map(|u| u.as_u128())
            .filter(|n| *n != 0 && !self.used.contains(n));
        let id = original.unwrap_or_else(|| {
            let mut h = Sha256::new();
            for part in [&self.namespace[..], kind, scope, key] {
                h.update((part.len() as u64).to_le_bytes());
                h.update(part.as_bytes());
            }
            let mut attempt = 0u64;
            loop {
                let mut d = h.clone();
                d.update(attempt.to_le_bytes());
                let digest = d.finalize();
                let mut b = [0; 16];
                b.copy_from_slice(&digest[..16]);
                let n = u128::from_be_bytes(b);
                if n != 0 && !self.used.contains(&n) {
                    return n;
                }
                attempt = attempt.wrapping_add(1);
                if attempt == 0 {
                    h.update(digest);
                }
            }
        });
        self.entries.insert(tuple, id);
        self.used.insert(id);
        id
    }
}

pub(super) fn required<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .with_context(|| format!("legacy string {key} missing"))
}
pub(super) fn array<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        _ => bail!("invalid {key} array"),
    }
}
pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

pub(super) fn content(page: &Value, scope: &str, ids: &mut IdMap) -> Result<PageContent> {
    let kind = required(page, "kind")?;
    let c = &page["content"];
    Ok(match kind {
        "spreadsheet" => PageContent::Spreadsheet(workbook(c, scope, ids)?),
        "database" => PageContent::Database(base_table(c, scope, ids)?),
        "canvas" => PageContent::Board(super::graphics::board(c, scope, ids)?),
        "presentation" => PageContent::Presentation(super::graphics::deck(c, scope, ids)?),
        "word" => PageContent::Document(word(c, scope, ids)?),
        "note" | "desk" | "journal" | "book" | "inbox" | "collection" | "txt" | "pdf" => {
            let mut doc = Document::default();
            if kind != "pdf" {
                let input = if kind == "txt" {
                    text(c, "text")
                } else {
                    required(page, "markdown")?
                };
                // Source slices remain byte-exact, including mixed newlines and a missing final newline.
                doc.blocks.push(Block {
                    id: BlockId::from_u128(ids.get("block", scope, "body"))?,
                    parent: None,
                    content: BlockContent::Source(input.to_owned()),
                });
            }
            PageContent::Document(doc)
        }
        _ => bail!("unsupported legacy page kind {kind}"),
    })
}

fn workbook(c: &Value, scope: &str, ids: &mut IdMap) -> Result<Workbook> {
    let fallback = [json!({"id":"sheet-1","name":"工作表1","cells":{}})];
    let rows: &[Value] = match c.get("sheets") {
        Some(Value::Array(a)) if !a.is_empty() => a,
        None | Some(Value::Array(_)) => &fallback,
        _ => bail!("invalid workbook sheets"),
    };
    let mut sheets = Vec::new();
    for s in rows {
        let key = required(s, "id")?;
        let id = SheetId::from_u128(ids.get("sheet", scope, key))?;
        let ss = id.to_string();
        let mut sheet = Sheet::new(
            id,
            required(s, "name")?,
            AxisRunId::from_u128(ids.get("rows", &ss, "default"))?,
            AxisRunId::from_u128(ids.get("columns", &ss, "default"))?,
        )?;
        let overlays = &c["preserved"]["edits"][sheet.name.as_str()];
        for (cells, is_overlay) in [
            (s.get("cells"), false),
            (overlays.is_object().then_some(overlays), true),
        ] {
            let Some(cells) = cells else { continue };
            for (addr, v) in cells.as_object().context("invalid spreadsheet cells")? {
                let a: Address = addr.parse()?;
                if is_overlay {
                    let raw = v.as_str().context("invalid preserved-workbook edit")?;
                    ensure!(
                        !raw.starts_with('='),
                        "preserved-workbook edit tried to replace a formula"
                    );
                    if raw.is_empty() {
                        sheet.set(a, None)?;
                        continue;
                    }
                }
                let input = match v {
                    Value::String(t) if t.starts_with('=') && t.len() > 1 => {
                        CellInput::Formula(t.clone())
                    }
                    Value::String(t) if t.starts_with('\'') => CellInput::Text(t[1..].to_owned()),
                    Value::String(t) => match t.trim().parse::<f64>() {
                        Ok(n) if n.is_finite() => CellInput::Number(n),
                        _ => CellInput::Text(t.clone()),
                    },
                    Value::Number(n) => {
                        CellInput::Number(n.as_f64().context("invalid cell number")?)
                    }
                    Value::Bool(b) => CellInput::Boolean(*b),
                    _ => bail!("unknown spreadsheet cell value"),
                };
                sheet.set(a, Some(input))?;
            }
        }
        sheets.push(sheet);
    }
    let active = match c["active"].as_str() {
        None => sheets[0].id,
        Some(k) => SheetId::from_u128(ids.get("sheet", scope, k))?,
    };
    Ok(Workbook { active, sheets })
}

fn base_table(c: &Value, scope: &str, ids: &mut IdMap) -> Result<base::Base> {
    use base::{
        Arithmetic, Choice, Computation, Date, Field, FieldKind as F, FieldValue, Record,
        Value as V, View, ViewKind,
    };
    let fallback = [
        json!({"id":"title","type":"text","name":"名称"}),
        json!({"id":"status","type":"select","options":["待开始","进行中","已完成"],"name":"状态"}),
        json!({"id":"due","type":"date","name":"日期"}),
    ];
    let fields_json: &[Value] = match c.get("fields") {
        None => &fallback,
        Some(v) => v.as_array().context("invalid fields")?,
    };
    let mut fields = vec![];
    let mut lookup = BTreeMap::new();
    for f in fields_json {
        let key = required(f, "id")?;
        let id = FieldId::from_u128(ids.get("field", scope, key))?;
        ensure!(
            lookup.insert(key, fields.len()).is_none(),
            "duplicate field"
        );
        let kind = match required(f, "type")? {
            "text" => F::Text,
            "number" => F::Number,
            "person" => F::Person,
            "date" => F::Date,
            "relation" => F::Relation,
            "checkbox" => F::Checkbox,
            "select" | "multiselect" => {
                let mut options = Vec::new();
                for o in array(f, "options")? {
                    let name = o.as_str().context("invalid option label")?;
                    options.push(Choice {
                        id: OptionId::from_u128(ids.get("option", &id.to_string(), name))?,
                        label: name.into(),
                    });
                }
                if f["type"] == "select" {
                    F::SingleSelect(options)
                } else {
                    F::MultiSelect(options)
                }
            }
            "formula" => F::Formula(Computation {
                left: FieldId::from_u128(ids.get("field", scope, required(f, "left")?))?,
                right: FieldId::from_u128(ids.get("field", scope, required(f, "right")?))?,
                operator: match required(f, "op")? {
                    "+" => Arithmetic::Add,
                    "-" => Arithmetic::Subtract,
                    "*" => Arithmetic::Multiply,
                    "/" => Arithmetic::Divide,
                    _ => bail!("invalid formula operation"),
                },
            }),
            _ => bail!("unknown legacy field type"),
        };
        fields.push(Field {
            id,
            name: required(f, "name")?.to_owned(),
            kind,
        });
    }
    let title_field = fields.first().context("table missing title field")?.id;
    let mut records = Vec::new();
    for row in array(c, "records")? {
        let id = RecordId::from_u128(ids.get("record", scope, required(row, "id")?))?;
        let mut values = Vec::new();
        for (key, val) in row["cells"].as_object().context("invalid record cells")? {
            let f = &fields[*lookup.get(key.as_str()).context("record field missing")?];
            let s = val.as_str().unwrap_or("");
            let value = match &f.kind {
                F::Text => V::Text(val.as_str().context("invalid text")?.into()),
                F::Person => V::Person(val.as_str().context("invalid person")?.into()),
                F::Checkbox => V::Checkbox(val.as_bool().context("invalid checkbox")?),
                _ if val.as_str() == Some("") => continue,
                F::Number => V::Number(if let Some(n) = val.as_f64() {
                    n
                } else {
                    s.parse()?
                }),
                F::Date => {
                    let parsed = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")?;
                    use chrono::Datelike;
                    V::Date(Date {
                        year: u16::try_from(parsed.year())?,
                        month: parsed.month() as u8,
                        day: parsed.day() as u8,
                    })
                }
                F::Relation => V::Relation(vec![RecordId::from_u128(ids.get("record", scope, s))?]),
                F::SingleSelect(options) => V::SingleSelect(
                    options
                        .iter()
                        .find(|v| v.label == s)
                        .context("unrecognized option")?
                        .id,
                ),
                F::MultiSelect(options) => V::MultiSelect(
                    val.as_array()
                        .context("invalid multiselect")?
                        .iter()
                        .map(|v| {
                            options
                                .iter()
                                .find(|o| Some(o.label.as_str()) == v.as_str())
                                .map(|o| o.id)
                                .context("unrecognized option")
                        })
                        .collect::<Result<_>>()?,
                ),
                F::Formula(_) => bail!("stored value in computed field"),
            };
            values.push(FieldValue { field: f.id, value });
        }
        records.push(Record { id, values });
    }
    let field_for = |s: &str| -> Result<Option<FieldId>> {
        c[s].as_str()
            .map(|k| {
                lookup
                    .get(k)
                    .map(|i| fields[*i].id)
                    .context("unknown view field")
            })
            .transpose()
    };
    let mut views = vec![];
    for (name, kind) in [
        ("表格", ViewKind::Table),
        (
            "看板",
            ViewKind::Board {
                group_by: field_for("groupField")?,
            },
        ),
        (
            "日历",
            ViewKind::Calendar {
                date_field: field_for("dateField")?,
            },
        ),
    ] {
        views.push(View {
            id: ViewId::from_u128(ids.get("view", scope, name))?,
            name: name.into(),
            kind,
        });
    }
    let active_view = views
        .iter()
        .find(|v| v.name == c["view"].as_str().unwrap_or("表格"))
        .context("invalid table view")?
        .id;
    Ok(base::Base {
        title_field,
        fields,
        records,
        views,
        active_view,
    })
}

fn word(c: &Value, scope: &str, ids: &mut IdMap) -> Result<Document> {
    fn block(
        doc: &mut Document,
        node: &Value,
        path: &str,
        parent: Option<BlockId>,
        scope: &str,
        ids: &mut IdMap,
    ) -> Result<()> {
        let id = BlockId::from_u128(ids.get("block", scope, path))?;
        let tp = required(node, "type")?;
        let children = array(node, "content")?;
        let mut runs = Vec::new();
        for child in children
            .iter()
            .filter(|n| n["type"] == "text" || n["type"] == "hardBreak")
        {
            let mut run = TextRun {
                text: if child["type"] == "hardBreak" {
                    "\n".into()
                } else {
                    required(child, "text")?.into()
                },
                ..Default::default()
            };
            for mark in array(child, "marks")? {
                match text(mark, "type") {
                    "bold" => run.bold = true,
                    "italic" => run.italic = true,
                    "underline" => run.underline = true,
                    "link" => run.link = mark["attrs"]["href"].as_str().map(str::to_owned),
                    _ => (),
                }
            }
            runs.push(run);
        }
        let content = match tp {
            "image"
                if node["attrs"]["src"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("data:image/")) =>
            {
                BlockContent::Image(wenlan_model::document::Image {
                    asset: AssetId::from_u128(ids.get("word-image", scope, path))?,
                    alt: node["attrs"]["alt"].as_str().unwrap_or("").into(),
                })
            }
            "paragraph" => BlockContent::Paragraph(runs),
            "blockquote" => BlockContent::Quote(runs),
            "heading" => BlockContent::Heading(Heading {
                level: node["attrs"]["level"].as_u64().unwrap_or(1).try_into()?,
                runs,
            }),
            "listItem" => BlockContent::Bullet(runs),
            // Keep structured nodes with no Step 1 projection as raw source.
            _ => BlockContent::Source(serde_json::to_string(node)?),
        };
        doc.blocks.push(Block {
            id,
            parent,
            content,
        });
        for (i, child) in children.iter().enumerate() {
            if child["type"] != "text" && child["type"] != "hardBreak" {
                block(doc, child, &format!("{path}/{i}"), Some(id), scope, ids)?;
            }
        }
        Ok(())
    }
    let mut doc = Document::default();
    for (i, node) in array(&c["doc"], "content")?.iter().enumerate() {
        block(&mut doc, node, &i.to_string(), None, scope, ids)?;
    }
    Ok(doc)
}
