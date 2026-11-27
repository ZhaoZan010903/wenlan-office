use super::Id;
use super::content::{entity, packed, payloads};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, Transaction, params};
use std::collections::BTreeMap;
use wenlan_model::{base::*, id::*, parts, sheet::*};

pub(super) fn set_record_value(
    tx: &Transaction<'_>,
    doc: &Id,
    record: &Id,
    field: &Id,
    value: Option<Value>,
) -> Result<()> {
    use rusqlite::OptionalExtension;
    use wenlan_model::Validate;
    let field_bytes: Vec<u8> = tx.query_row(
        "SELECT payload FROM base_fields WHERE doc_id=? AND field_id=?",
        params![doc, field],
        |r| r.get(0),
    )?;
    let def = parts::decode::<Field>(field_bytes.as_slice())?;
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM base_records WHERE doc_id=? AND record_id=?)",
        params![doc, record],
        |r| r.get(0),
    )?;
    ensure!(
        exists && !matches!(def.kind, FieldKind::Formula(_)),
        "invalid record or read-only formula field"
    );
    if let Some(value) = value {
        let mut seen = std::collections::BTreeSet::new();
        let valid = match (&def.kind, &value) {
            (FieldKind::Text, Value::Text(_))
            | (FieldKind::Person, Value::Person(_))
            | (FieldKind::Checkbox, Value::Checkbox(_)) => true,
            (FieldKind::Number, Value::Number(n)) => n.is_finite(),
            (FieldKind::Date, Value::Date(d)) => {
                d.validate()?;
                true
            }
            (FieldKind::SingleSelect(_), Value::SingleSelect(id)) => tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM base_options WHERE field_id=? AND option_id=?)",
                params![field, id.to_bytes()],
                |r| r.get(0),
            )?,
            (FieldKind::MultiSelect(_), Value::MultiSelect(ids)) => {
                for id in ids {
                    let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM base_options WHERE field_id=? AND option_id=?)",params![field,id.to_bytes()],|r|r.get(0))?;
                    ensure!(
                        exists && seen.insert(id.get()),
                        "foreign or duplicate option"
                    );
                }
                true
            }
            (FieldKind::Relation, Value::Relation(ids)) => {
                for id in ids {
                    let exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM base_records WHERE doc_id=? AND record_id=?)",
                        params![doc, id.to_bytes()],
                        |r| r.get(0),
                    )?;
                    ensure!(
                        exists && seen.insert(id.get()),
                        "foreign or duplicate record relation"
                    );
                }
                true
            }
            _ => false,
        };
        ensure!(valid, "record value has wrong type or option");
        let entry = FieldValue {
            field: def.id,
            value,
        };
        tx.execute("INSERT INTO record_values(record_id,field_id,doc_id,order_key,payload) SELECT ?1,?2,?3,coalesce(max(order_key)+1,0),?4 FROM record_values WHERE record_id=?1 ON CONFLICT(record_id,field_id) DO UPDATE SET payload=excluded.payload",params![record,field,doc,packed(&entry)?])?;
        tx.execute(
            "DELETE FROM record_links WHERE record_id=? AND field_id=?",
            params![record, field],
        )?;
        if let Value::Relation(links) = entry.value {
            for id in links {
                tx.execute(
                    "INSERT INTO record_links VALUES(?,?,?,?)",
                    params![record, field, id.to_bytes(), doc],
                )?;
            }
        }
    } else {
        tx.execute(
            "DELETE FROM record_values WHERE record_id=? AND field_id=?",
            params![record, field],
        )?;
    }
    let title: Id = tx.query_row("SELECT title_field FROM bases WHERE doc_id=?", [doc], |r| {
        r.get(0)
    })?;
    let mut refresh = std::collections::BTreeSet::from([*record]);
    if *field == title {
        let mut q = tx.prepare("SELECT DISTINCT record_id FROM record_links WHERE target_id=?")?;
        for r in q.query_map([record], |r| r.get::<_, Id>(0))? {
            refresh.insert(r?);
        }
    }
    for id in refresh {
        let entries: Vec<FieldValue> = payloads(
            tx,
            "SELECT payload FROM record_values WHERE record_id=? ORDER BY order_key,field_id",
            &id,
        )?;
        let mut parts = Vec::new();
        let label = |o: OptionId| -> Result<String> {
            Ok(tx.query_row(
                "SELECT label FROM base_options WHERE option_id=?",
                [o.to_bytes()],
                |r| r.get(0),
            )?)
        };
        for e in entries {
            match e.value {
                Value::Text(s) | Value::Person(s) => parts.push(s),
                Value::Number(n) => parts.push(n.to_string()),
                Value::Date(d) => parts.push(format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)),
                Value::Checkbox(b) => parts.push(if b { "是" } else { "否" }.into()),
                Value::SingleSelect(o) => parts.push(label(o)?),
                Value::MultiSelect(os) => {
                    for o in os {
                        parts.push(label(o)?);
                    }
                }
                Value::Relation(rs) => {
                    for r in rs {
                        let title_data:Option<Vec<u8>>=tx.query_row("SELECT payload FROM record_values WHERE record_id=? AND field_id=?",params![r.to_bytes(),title],|r|r.get(0)).optional()?;
                        if let Some(bytes) = title_data {
                            if let Value::Text(s) =
                                wenlan_model::parts::decode::<FieldValue>(bytes.as_slice())?.value
                            {
                                parts.push(s);
                            }
                        }
                    }
                }
            }
        }
        tx.execute(
            "UPDATE base_records SET search_text=? WHERE record_id=?",
            params![parts.join("\n"), id],
        )?;
    }
    Ok(())
}

pub(super) fn put_book(tx: &Transaction<'_>, doc: &Id, book: &Workbook) -> Result<()> {
    tx.execute(
        "INSERT INTO workbooks VALUES(?,?)",
        params![doc, book.active.to_bytes()],
    )?;
    for (order, sheet) in book.sheets.iter().enumerate() {
        let id = sheet.id.to_bytes();
        entity(tx, doc, &id, "sheet")?;
        tx.execute(
            "INSERT INTO sheets(sheet_id,doc_id,name,order_key) VALUES(?,?,?,?)",
            params![id, doc, sheet.name, order as i64],
        )?;
        for (axis, side) in [(0, &sheet.rows), (1, &sheet.columns)] {
            for (i, run) in side.runs.iter().enumerate() {
                let rid = run.id.to_bytes();
                entity(tx, doc, &rid, "axis")?;
                tx.execute("INSERT INTO axis_runs(run_id,sheet_id,doc_id,axis,length,order_key) VALUES(?,?,?,?,?,?)",params![rid,id,doc,axis,run.length,i as i64])?;
            }
            for (i, seg) in side.segments.iter().enumerate() {
                tx.execute("INSERT INTO axis_segments(sheet_id,axis,order_key,run_id,first_offset,count,visible) VALUES(?,?,?,?,?,?,?)",params![id,axis,i as i64,seg.run.to_bytes(),seg.first,seg.length,!seg.hidden])?;
            }
        }
        for ((row, col), input) in sheet.cells() {
            put_cell(tx, &id, *row, *col, Some(input))?;
        }
    }
    Ok(())
}

pub(super) fn put_cell(
    tx: &Transaction<'_>,
    sheet: &Id,
    row: RowId,
    col: ColId,
    input: Option<&CellInput>,
) -> Result<()> {
    use wenlan_model::Validate;
    let row_run = row.run.to_bytes();
    let col_run = col.run.to_bytes();
    for (axis, run, off) in [(0, &row_run, row.offset), (1, &col_run, col.offset)] {
        let active:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM axis_segments WHERE sheet_id=? AND axis=? AND run_id=? AND first_offset<=? AND first_offset+count>?)",params![sheet,axis,run,off,off],|r|r.get(0))?;
        ensure!(
            active,
            "cell uses a deleted coordinate or another sheet's run"
        );
    }
    let formula = if let Some(CellInput::Formula(source)) = input {
        Some(source.as_str())
    } else {
        None
    };
    tx.execute("DELETE FROM axis_pins WHERE owner_id IN (SELECT owner_id FROM projection_coverage WHERE row_run=? AND row_off=? AND col_run=? AND col_off=? AND bound_input IS NOT NULL AND bound_input IS NOT ?)",params![row_run,row.offset,col_run,col.offset,formula])?;
    tx.execute("UPDATE projection_coverage SET bound_input=NULL WHERE row_run=? AND row_off=? AND col_run=? AND col_off=? AND bound_input IS NOT NULL AND bound_input IS NOT ?",params![row_run,row.offset,col_run,col.offset,formula])?;
    if let Some(input) = input {
        input.validate()?;
        let (kind, text) = match input {
            CellInput::Text(t) => ("text", t.clone()),
            CellInput::Formula(t) => ("formula", t.clone()),
            CellInput::Number(n) => ("number", n.to_string()),
            CellInput::Boolean(b) => ("boolean", b.to_string()),
        };
        tx.execute("INSERT INTO cells(sheet_id,row_run,row_off,col_run,col_off,kind,payload,search_text) VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(sheet_id,row_run,row_off,col_run,col_off) DO UPDATE SET kind=excluded.kind,payload=excluded.payload,search_text=excluded.search_text",params![sheet,row_run,row.offset,col_run,col.offset,kind,packed(input)?,text])?;
    } else {
        tx.execute("DELETE FROM cells WHERE sheet_id=? AND row_run=? AND row_off=? AND col_run=? AND col_off=?",params![sheet,row_run,row.offset,col_run,col.offset])?;
    }
    Ok(())
}

pub(super) fn read_axis(conn: &Connection, id: &Id, axis: i64) -> Result<Axis> {
    let mut q = conn.prepare(
        "SELECT run_id,length FROM axis_runs WHERE sheet_id=? AND axis=? ORDER BY order_key,run_id",
    )?;
    let mut rows = q.query(params![id, axis])?;
    let mut runs = Vec::new();
    while let Some(r) = rows.next()? {
        runs.push(AxisRun {
            id: AxisRunId::from_bytes(r.get(0)?)?,
            length: r.get(1)?,
        });
    }
    let mut q=conn.prepare("SELECT run_id,first_offset,count,visible FROM axis_segments WHERE sheet_id=? AND axis=? ORDER BY order_key")?;
    let mut rows = q.query(params![id, axis])?;
    let mut segments = Vec::new();
    while let Some(r) = rows.next()? {
        segments.push(AxisSegment {
            run: AxisRunId::from_bytes(r.get(0)?)?,
            first: r.get(1)?,
            length: r.get(2)?,
            hidden: !r.get::<_, bool>(3)?,
        });
    }
    Ok(Axis { runs, segments })
}

pub(super) fn book(conn: &Connection, doc: &Id) -> Result<Workbook> {
    let active = SheetId::from_bytes(conn.query_row(
        "SELECT active_sheet FROM workbooks WHERE doc_id=?",
        [doc],
        |r| r.get(0),
    )?)?;
    let mut q = conn
        .prepare("SELECT sheet_id,name FROM sheets WHERE doc_id=? ORDER BY order_key,sheet_id")?;
    let mut rows = q.query([doc])?;
    let mut sheets = Vec::new();
    while let Some(r) = rows.next()? {
        let sheet: Id = r.get(0)?;
        let name = r.get(1)?;
        let mut cells = BTreeMap::new();
        let mut c = conn.prepare(
            "SELECT row_run,row_off,col_run,col_off,payload FROM cells WHERE sheet_id=?",
        )?;
        let mut entries = c.query([sheet])?;
        while let Some(e) = entries.next()? {
            let row = RowId {
                run: AxisRunId::from_bytes(e.get(0)?)?,
                offset: e.get(1)?,
            };
            let col = ColId {
                run: AxisRunId::from_bytes(e.get(2)?)?,
                offset: e.get(3)?,
            };
            cells.insert(
                (row, col),
                parts::decode::<CellInput>(e.get_ref(4)?.as_blob()?)?,
            );
        }
        sheets.push(Sheet::from_cells(
            SheetId::from_bytes(sheet)?,
            name,
            read_axis(conn, &sheet, 0)?,
            read_axis(conn, &sheet, 1)?,
            cells,
        )?);
    }
    Ok(Workbook { active, sheets })
}

fn field_name(kind: &FieldKind) -> &'static str {
    match kind {
        FieldKind::Text => "text",
        FieldKind::Number => "number",
        FieldKind::SingleSelect(_) => "select",
        FieldKind::MultiSelect(_) => "multi_select",
        FieldKind::Person => "person",
        FieldKind::Date => "date",
        FieldKind::Checkbox => "checkbox",
        FieldKind::Relation => "relation",
        FieldKind::Formula(_) => "formula",
    }
}

pub(super) fn put_base(tx: &Transaction<'_>, doc: &Id, base: &Base) -> Result<()> {
    let mut labels = BTreeMap::new();
    tx.execute(
        "INSERT INTO bases VALUES(?,?,?)",
        params![
            doc,
            base.title_field.to_bytes(),
            base.active_view.to_bytes()
        ],
    )?;
    for (i, field) in base.fields.iter().enumerate() {
        let id = field.id.to_bytes();
        entity(tx, doc, &id, "field")?;
        let mut attrs = field.clone();
        let opts = match &mut attrs.kind {
            FieldKind::SingleSelect(options) | FieldKind::MultiSelect(options) => {
                std::mem::take(options)
            }
            _ => Vec::new(),
        };
        tx.execute("INSERT INTO base_fields(field_id,doc_id,name,kind,order_key,payload) VALUES(?,?,?,?,?,?)",params![id,doc,field.name,field_name(&field.kind),i as i64,packed(&attrs)?])?;
        for (pos, opt) in opts.iter().enumerate() {
            let oid = opt.id.to_bytes();
            entity(tx, doc, &oid, "option")?;
            labels.insert(opt.id, opt.label.clone());
            tx.execute("INSERT INTO base_options(option_id,doc_id,field_id,label,order_key) VALUES(?,?,?,?,?)",params![oid,doc,id,opt.label,pos as i64])?;
        }
    }
    let titles: BTreeMap<_, _> = base
        .records
        .iter()
        .map(|r| {
            (
                r.id,
                r.values
                    .iter()
                    .find_map(|f| match &f.value {
                        Value::Text(s) if f.field == base.title_field => Some(s.as_str()),
                        _ => None,
                    })
                    .unwrap_or(""),
            )
        })
        .collect();
    for (i, record) in base.records.iter().enumerate() {
        let id = record.id.to_bytes();
        entity(tx, doc, &id, "record")?;
        let mut search = Vec::new();
        for v in &record.values {
            match &v.value {
                Value::Text(s) | Value::Person(s) => search.push(s.clone()),
                Value::Number(n) => search.push(n.to_string()),
                Value::Date(d) => search.push(format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)),
                Value::Checkbox(b) => search.push(if *b { "是" } else { "否" }.into()),
                Value::SingleSelect(o) => {
                    search.push(labels.get(o).context("missing select option")?.clone())
                }
                Value::MultiSelect(os) => {
                    for o in os {
                        search.push(
                            labels
                                .get(o)
                                .context("missing multi-select option")?
                                .clone(),
                        );
                    }
                }
                Value::Relation(rs) => {
                    for r in rs {
                        search.push(titles.get(r).context("missing related record")?.to_string());
                    }
                }
            }
        }
        tx.execute(
            "INSERT INTO base_records(record_id,doc_id,order_key,search_text) VALUES(?,?,?,?)",
            params![id, doc, i as i64, search.join("\n")],
        )?;
        for (pos, v) in record.values.iter().enumerate() {
            let fid = v.field.to_bytes();
            tx.execute("INSERT INTO record_values(record_id,field_id,doc_id,order_key,payload) VALUES(?,?,?,?,?)",params![id,fid,doc,pos as i64,packed(v)?])?;
            if let Value::Relation(links) = &v.value {
                for target in links {
                    tx.execute("INSERT INTO record_links(record_id,field_id,target_id,doc_id) VALUES(?,?,?,?)",params![id,fid,target.to_bytes(),doc])?;
                }
            }
        }
    }
    for (i, view) in base.views.iter().enumerate() {
        let id = view.id.to_bytes();
        entity(tx, doc, &id, "view")?;
        let kind = match view.kind {
            ViewKind::Table => "table",
            ViewKind::Board { .. } => "board",
            ViewKind::Calendar { .. } => "calendar",
        };
        tx.execute("INSERT INTO base_views(view_id,doc_id,name,kind,order_key,payload) VALUES(?,?,?,?,?,?)",params![id,doc,view.name,kind,i as i64,packed(view)?])?;
    }
    Ok(())
}

pub(super) fn base(conn: &Connection, doc: &Id) -> Result<Base> {
    let (title, view): (Id, Id) = conn.query_row(
        "SELECT title_field,active_view FROM bases WHERE doc_id=?",
        [doc],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut fields = payloads::<Field>(
        conn,
        "SELECT payload FROM base_fields WHERE doc_id=? ORDER BY order_key,field_id",
        doc,
    )?;
    for f in &mut fields {
        if let FieldKind::SingleSelect(options) | FieldKind::MultiSelect(options) = &mut f.kind {
            let mut q=conn.prepare("SELECT option_id,label FROM base_options WHERE field_id=? ORDER BY order_key,option_id")?;
            let mut rows = q.query([f.id.to_bytes()])?;
            while let Some(r) = rows.next()? {
                options.push(Choice {
                    id: OptionId::from_bytes(r.get(0)?)?,
                    label: r.get(1)?,
                });
            }
        }
    }
    let mut q = conn.prepare(
        "SELECT record_id FROM base_records WHERE doc_id=? ORDER BY order_key,record_id",
    )?;
    let mut rows = q.query([doc])?;
    let mut records = Vec::new();
    while let Some(r) = rows.next()? {
        let id: Id = r.get(0)?;
        records.push(Record {
            id: RecordId::from_bytes(id)?,
            values: payloads::<FieldValue>(
                conn,
                "SELECT payload FROM record_values WHERE record_id=? ORDER BY order_key,field_id",
                &id,
            )?,
        });
    }
    let views = payloads::<View>(
        conn,
        "SELECT payload FROM base_views WHERE doc_id=? ORDER BY order_key,view_id",
        doc,
    )?;
    Ok(Base {
        title_field: FieldId::from_bytes(title)?,
        fields,
        records,
        views,
        active_view: ViewId::from_bytes(view)?,
    })
}
