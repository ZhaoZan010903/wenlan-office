use anyhow::Result;
use wenlan_calc::base::{BaseEngine, Groups, Projected, Query};
use wenlan_model::{base::*, id::*, workspace::PageContent};
use wenlan_storage::database::{Change, Database, read_page_content};

#[test]
fn sqlite_restart_retains_calendar_formula_multi_tags_and_dragged_membership() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("workspace.sqlite");
    let ws = 100u128.to_be_bytes();
    let doc = 101u128.to_be_bytes();
    let field = |n| FieldId::from_u128(n).unwrap();
    let view = |n| ViewId::from_u128(n).unwrap();
    let opt = |n| OptionId::from_u128(n).unwrap();
    let rec = RecordId::from_u128(30)?;
    let mut b = Base::new(field(1), view(10));
    b.fields.extend([
        Field {
            id: field(2),
            name: "标签".into(),
            kind: FieldKind::MultiSelect(vec![
                Choice {
                    id: opt(20),
                    label: "甲".into(),
                },
                Choice {
                    id: opt(21),
                    label: "乙".into(),
                },
            ]),
        },
        Field {
            id: field(3),
            name: "日期".into(),
            kind: FieldKind::Date,
        },
        Field {
            id: field(4),
            name: "数量".into(),
            kind: FieldKind::Number,
        },
        Field {
            id: field(5),
            name: "平方".into(),
            kind: FieldKind::Formula(Computation {
                left: field(4),
                right: field(4),
                operator: Arithmetic::Multiply,
            }),
        },
    ]);
    b.views.extend([
        View {
            id: view(11),
            name: "看板".into(),
            kind: ViewKind::Board {
                group_by: Some(field(2)),
            },
        },
        View {
            id: view(12),
            name: "日历".into(),
            kind: ViewKind::Calendar {
                date_field: Some(field(3)),
            },
        },
    ]);
    b.records.push(Record {
        id: rec,
        values: vec![
            FieldValue {
                field: field(1),
                value: Value::Text("采购".into()),
            },
            FieldValue {
                field: field(2),
                value: Value::MultiSelect(vec![opt(20)]),
            },
            FieldValue {
                field: field(3),
                value: Value::Date(Date {
                    year: 2028,
                    month: 2,
                    day: 29,
                }),
            },
            FieldValue {
                field: field(4),
                value: Value::Number(-3.),
            },
        ],
    });
    b.active_view = view(12);
    let mut e = BaseEngine::new(b)?;
    let mut db = Database::open(&path)?;
    db.create_workspace(ws)?;
    db.commit(
        ws,
        201u128.to_be_bytes(),
        0,
        &[
            Change::CreateDocument {
                id: doc,
                parent: None,
                title: "本地数据库".into(),
                order: 0,
                now: 1,
            },
            Change::content(doc, &PageContent::Database(e.model().clone()))?,
        ],
    )?;
    e.move_card(view(11), rec, Some(opt(20)), Some(opt(21)))?;
    db.commit(
        ws,
        202u128.to_be_bytes(),
        1,
        &[Change::field_value(
            doc,
            rec.to_bytes(),
            field(2).to_bytes(),
            Some(&Value::MultiSelect(vec![opt(21)])),
        )?],
    )?;
    drop(db);
    let reopened = Database::open(path)?;
    let PageContent::Database(b) = read_page_content(reopened.connection(), &doc)? else {
        panic!("expected base page")
    };
    let loaded = BaseEngine::new(b)?;
    assert_eq!(loaded.model(), e.model());
    assert_eq!(loaded.model().active_view, view(12));
    assert_eq!(loaded.value(rec, field(5))?, Projected::Number(9.));
    let Groups::Calendar(days) = loaded.query(view(12), &Query::default())?.groups else {
        panic!("expected a calendar")
    };
    assert_eq!(days[&Some((2028, 2, 29))], [rec]);
    Ok(())
}
