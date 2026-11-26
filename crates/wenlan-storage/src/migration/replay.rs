use anyhow::{Context, Result, bail, ensure};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Map, Value, value::RawValue};
use std::{collections::BTreeSet, fs::File, io::BufReader, path::Path};

pub(super) struct Legacy {
    pub metadata: Value,
    pub pages: Vec<Value>,
    pub commits: Vec<(i64, String, String)>,
    pub db_version: u32,
}

#[derive(Deserialize)]
struct Splice<'a> {
    start: usize,
    removed: usize,
    #[serde(borrow)]
    inserted: &'a RawValue,
}

// Deserialize escaped code units independently. An old splice can contain only the
// low surrogate of a character whose high surrogate is already present in the buffer.
fn units(raw: &str) -> Result<Vec<u16>> {
    let body = raw
        .trim()
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .context("expected JSON string")?;
    let mut iter = body.chars();
    let mut output = Vec::new();
    while let Some(c) = iter.next() {
        let ch = if c == '\\' {
            match iter.next().context("incomplete escape")? {
                'u' => {
                    let mut unit = 0u16;
                    for _ in 0..4 {
                        unit = (unit << 4)
                            | iter
                                .next()
                                .and_then(|c| c.to_digit(16))
                                .context("invalid UTF-16 escape")?
                                as u16;
                    }
                    output.push(unit);
                    continue;
                }
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                'b' => '\u{0008}',
                'f' => '\u{000c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                _ => bail!("invalid escape in legacy text"),
            }
        } else {
            ensure!(c >= ' ' && c != '"', "invalid literal in JSON body");
            c
        };
        output.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
    }
    Ok(output)
}

fn edit(text: &mut Vec<u16>, raw: &str) -> Result<()> {
    let delta: Splice<'_> = serde_json::from_str(raw)?;
    let end = delta
        .start
        .checked_add(delta.removed)
        .context("legacy splice overflow")?;
    ensure!(end <= text.len(), "legacy splice outside text");
    text.splice(delta.start..end, units(delta.inserted.get())?);
    Ok(())
}

#[derive(Deserialize)]
struct TxtPatch<'a> {
    set: Map<String, Value>,
    unset: Vec<String>,
    #[serde(borrow)]
    text: Option<&'a RawValue>,
    #[serde(borrow, rename = "lineMap")]
    lines: Option<&'a RawValue>,
}

fn edit_txt(content: &mut Value, raw: &str) -> Result<()> {
    let patch: TxtPatch<'_> = serde_json::from_str(raw)?;
    let obj = content
        .as_object_mut()
        .context("TXT patch without an object")?;
    ensure!(
        !patch.set.contains_key("text") && !patch.set.contains_key("lineMap"),
        "invalid TXT set"
    );
    obj.extend(patch.set);
    for key in patch.unset {
        obj.remove(&key);
    }
    for (key, delta) in [("text", patch.text), ("lineMap", patch.lines)] {
        if let Some(delta) = delta {
            let val = obj
                .entry(key)
                .or_insert_with(|| Value::String(String::new()));
            let text = val.as_str().context("TXT property is not text")?;
            let mut buf = text.encode_utf16().collect();
            edit(&mut buf, delta.get())?;
            *val = Value::String(String::from_utf16(&buf)?);
        }
    }
    Ok(())
}

fn page(db: &Connection, id: &str, version: u32) -> Result<Value> {
    let raw: String = db.query_row("SELECT body FROM pages WHERE id=?", [id], |r| r.get(0))?;
    let mut original = units(&raw)?;
    let mut body_edits =
        db.prepare_cached("SELECT splice FROM text_edits WHERE doc=? ORDER BY revision")?;
    let mut cursor = body_edits.query([id])?;
    while let Some(row) = cursor.next()? {
        edit(&mut original, &row.get::<_, String>(0)?)?;
    }
    let mut data = serde_json::json!({"id":id,"markdown":String::from_utf16(&original)?});
    let mut fields = db.prepare_cached("SELECT name,value FROM fields WHERE doc=?")?;
    let mut cursor = fields.query([id])?;
    while let Some(row) = cursor.next()? {
        let key: String = row.get(0)?;
        ensure!(key != "id" && key != "markdown", "reserved legacy field");
        data[key] = serde_json::from_str(&row.get::<_, String>(1)?)?;
    }
    if version == 2 {
        let mut edits =
            db.prepare_cached("SELECT patch FROM txt_edits WHERE doc=? ORDER BY revision")?;
        let mut cursor = edits.query([id])?;
        while let Some(row) = cursor.next()? {
            ensure!(data["kind"] == "txt", "TXT patch on non-text page");
            edit_txt(&mut data["content"], &row.get::<_, String>(0)?)?;
        }
    }
    Ok(data)
}

pub(super) fn load(snapshot: Option<&Path>, json: Option<&Path>) -> Result<Legacy> {
    let db = if let Some(file) = snapshot {
        let db = Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA trusted_schema=OFF")?;
        ensure!(
            db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))? == "ok",
            "legacy SQLite integrity check failed"
        );
        Some(db)
    } else {
        None
    };
    let version = db
        .as_ref()
        .map(|db| db.query_row("PRAGMA user_version", [], |r| r.get(0)))
        .transpose()?
        .unwrap_or(0);
    match version {
        0 => {
            if let Some(db) = db {
                let count: i64 = db.query_row(
                    "SELECT count(*) FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'",
                    [],
                    |r| r.get(0),
                )?;
                ensure!(count == 0, "nonempty unversioned legacy database");
            }
            let mut doc = if let Some(json) = json {
                serde_json::from_reader(BufReader::new(File::open(json)?))?
            } else {
                serde_json::json!({"schemaVersion":1,"revision":0,"activeId":null,"collapsedIds":[],"pages":[]})
            };
            let rows = doc
                .as_object_mut()
                .and_then(|d| d.remove("pages"))
                .context("missing pages in legacy JSON")?;
            let Value::Array(pages) = rows else {
                bail!("invalid legacy JSON pages")
            };
            Ok(Legacy {
                metadata: doc,
                pages,
                commits: vec![],
                db_version: version,
            })
        }
        1 | 2 => {
            let db = db.context("missing legacy database")?;
            ensure!(
                db.prepare("PRAGMA foreign_key_check")?
                    .query([])?
                    .next()?
                    .is_none(),
                "broken legacy foreign key"
            );
            let (meta, order): (String, String) =
                db.query_row("SELECT meta,ordering FROM workspace WHERE id=1", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            let keys: Vec<String> = serde_json::from_str(&order)?;
            let count: i64 = db.query_row("SELECT count(*) FROM pages", [], |r| r.get(0))?;
            ensure!(
                count == i64::try_from(keys.len())?
                    && keys.iter().collect::<BTreeSet<_>>().len() == keys.len(),
                "invalid legacy ordering"
            );
            // Prove all tables exist even for a DB containing no pages.
            for table in ["fields", "text_edits", "commits"] {
                db.prepare(&format!("SELECT * FROM {table} LIMIT 0"))?;
            }
            if version == 2 {
                db.prepare("SELECT doc,revision,patch FROM txt_edits LIMIT 0")?;
            }
            let pages = keys
                .iter()
                .map(|id| page(&db, id, version))
                .collect::<Result<_>>()?;
            let mut st =
                db.prepare("SELECT revision,operation_id,digest FROM commits ORDER BY revision")?;
            let commits = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Legacy {
                metadata: serde_json::from_str(&meta)?,
                pages,
                commits,
                db_version: version,
            })
        }
        _ => bail!("unsupported legacy SQLite user_version {version}"),
    }
}
