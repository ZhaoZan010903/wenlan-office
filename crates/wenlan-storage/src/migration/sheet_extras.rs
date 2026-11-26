//! Translate legacy ranges while the original axis coordinates still refer to stable initial runs.
use super::model::{IdMap, array, required};
use anyhow::{Context, Result, ensure};
use rusqlite::{Transaction, params};
use serde_json::Value;
use wenlan_model::sheet::Address;

struct SheetProjection<'a, 'conn> {
    tx: &'a Transaction<'conn>,
    doc: [u8; 16],
    sheet: [u8; 16],
    row_run: [u8; 16],
    col_run: [u8; 16],
    scope: String,
    ids: &'a mut IdMap,
}

impl SheetProjection<'_, '_> {
    fn range(
        &mut self,
        kind: &str,
        key: &str,
        first: Address,
        last: Address,
        payload: &Value,
    ) -> Result<()> {
        ensure!(
            first.row() <= last.row() && first.column() <= last.column(),
            "reversed legacy sheet range"
        );
        let id = self.ids.get(kind, &self.scope, key).to_be_bytes();
        self.tx.execute(
            "INSERT INTO entities VALUES(?,?,'sheet_range')",
            params![id, self.doc],
        )?;
        self.tx.execute(
            "INSERT INTO sheet_ranges VALUES(?,?,?,?,?,?,?,?,?,?,?,'fixed',?)",
            params![
                id,
                self.sheet,
                kind,
                self.row_run,
                first.row(),
                self.row_run,
                last.row(),
                self.col_run,
                first.column(),
                self.col_run,
                last.column(),
                serde_json::to_vec(payload)?
            ],
        )?;
        Ok(())
    }
    fn object(&mut self, kind: &str, value: &Value) -> Result<()> {
        let id = self
            .ids
            .get("sheet-property", &self.scope, kind)
            .to_be_bytes();
        self.tx.execute(
            "INSERT INTO entities VALUES(?,?,'sheet_object')",
            params![id, self.doc],
        )?;
        let title = value["title"]
            .as_str()
            .or_else(|| value["name"].as_str())
            .unwrap_or("");
        self.tx.execute(
            "INSERT INTO sheet_objects VALUES(?,?,?,?,?)",
            params![id, self.sheet, kind, serde_json::to_vec(value)?, title],
        )?;
        Ok(())
    }
}

fn corners(v: &Value) -> Result<(Address, Address)> {
    let offset = |key: &str| -> Result<u32> {
        Ok(u32::try_from(
            v[key].as_u64().context("missing range offset")?,
        )?)
    };
    Ok((
        Address::new(offset("top")?, offset("left")?)?,
        Address::new(offset("bottom")?, offset("right")?)?,
    ))
}

pub(super) fn project(
    tx: &Transaction<'_>,
    content: &Value,
    doc: [u8; 16],
    scope: &str,
    ids: &mut IdMap,
) -> Result<()> {
    for source in array(content, "sheets")? {
        let sheet = ids.get("sheet", scope, required(source, "id")?);
        let scope = format!("{sheet:032x}");
        let row_run = ids.get("rows", &scope, "default").to_be_bytes();
        let col_run = ids.get("columns", &scope, "default").to_be_bytes();
        let mut target = SheetProjection {
            tx,
            doc,
            sheet: sheet.to_be_bytes(),
            scope,
            row_run,
            col_run,
            ids,
        };
        for (kind, value) in source
            .as_object()
            .context("legacy sheet must be an object")?
        {
            match kind.as_str() {
                "id" | "name" | "cells" => (),
                "merges" | "validations" => {
                    for (i, item) in array(source, kind)?.iter().enumerate() {
                        let box_ = if kind == "merges" { item } else { &item["box"] };
                        let (first, last) = corners(box_)?;
                        target.range(kind, &i.to_string(), first, last, item)?;
                    }
                }
                "styles" | "notes" if !value.is_null() => {
                    for (key, style) in value
                        .as_object()
                        .context("invalid per-cell sheet attributes")?
                    {
                        let address: Address = key.parse()?;
                        target.range(kind, key, address, address, style)?;
                    }
                }
                "conditions" => {
                    for (i, rule) in array(source, kind)?.iter().enumerate() {
                        for (n, area) in required(rule, "ref")?.split_whitespace().enumerate() {
                            let (a, b) = area.split_once(':').unwrap_or((area, area));
                            target.range(
                                kind,
                                &format!("{i}/{n}"),
                                a.parse()?,
                                b.parse()?,
                                rule,
                            )?;
                        }
                    }
                }
                _ => target.object(kind, value)?,
            }
        }
    }
    Ok(())
}
