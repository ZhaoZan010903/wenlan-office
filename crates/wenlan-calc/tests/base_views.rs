use std::{collections::BTreeSet, time::Instant};
use wenlan_calc::{
    base::{exchange::*, *},
    delimited,
};
use wenlan_model::{base::*, id::*};
fn f(id: u128) -> FieldId {
    FieldId::from_u128(id).unwrap()
}
fn r(id: u128) -> RecordId {
    RecordId::from_u128(id).unwrap()
}
fn o(id: u128) -> OptionId {
    OptionId::from_u128(id).unwrap()
}
fn v(id: u128) -> ViewId {
    ViewId::from_u128(id).unwrap()
}
fn cell(id: u128, value: Value) -> FieldValue {
    FieldValue {
        field: f(id),
        value,
    }
}
fn choices(names: &[&str], start: u128) -> Vec<Choice> {
    names
        .iter()
        .enumerate()
        .map(|(i, s)| Choice {
            id: o(start + i as u128),
            label: (*s).into(),
        })
        .collect()
}
fn fixture() -> Base {
    let mut b = Base::new(f(1), v(80));
    for (index, (name, kind)) in [
        (
            "状态",
            FieldKind::SingleSelect(choices(&["待开始", "进行中", "已完成"], 30)),
        ),
        ("日期", FieldKind::Date),
        ("数量", FieldKind::Number),
        ("单价", FieldKind::Number),
        (
            "总价",
            FieldKind::Formula(Computation {
                left: f(4),
                right: f(5),
                operator: Arithmetic::Multiply,
            }),
        ),
        ("经手人", FieldKind::Person),
        ("已核对", FieldKind::Checkbox),
        ("前序", FieldKind::Relation),
        (
            "标签",
            FieldKind::MultiSelect(choices(&["紧急", "采购", "复核"], 40)),
        ),
        ("说明", FieldKind::Text),
        ("附件名称", FieldKind::Text),
    ]
    .into_iter()
    .enumerate()
    {
        b.fields.push(Field {
            id: f(2 + index as u128),
            name: name.into(),
            kind,
        });
    }
    b.views.extend([
        View {
            id: v(81),
            name: "看板".into(),
            kind: ViewKind::Board {
                group_by: Some(f(2)),
            },
        },
        View {
            id: v(82),
            name: "日历".into(),
            kind: ViewKind::Calendar {
                date_field: Some(f(3)),
            },
        },
        View {
            id: v(83),
            name: "标签".into(),
            kind: ViewKind::Board {
                group_by: Some(f(10)),
            },
        },
    ]);
    b.records = vec![
        Record {
            id: r(60),
            values: vec![
                cell(1, Value::Text("方案, \"甲\"".into())),
                cell(2, Value::SingleSelect(o(30))),
                cell(
                    3,
                    Value::Date(Date {
                        year: 2028,
                        month: 2,
                        day: 29,
                    }),
                ),
                cell(4, Value::Number(3.)),
                cell(5, Value::Number(-1.5)),
                cell(8, Value::Checkbox(true)),
                cell(10, Value::MultiSelect(vec![o(40), o(41)])),
            ],
        },
        Record {
            id: r(61),
            values: vec![
                cell(1, Value::Text("采购".into())),
                cell(4, Value::Number(5.)),
                cell(5, Value::Number(2.125)),
                cell(7, Value::Person("王".into())),
                cell(9, Value::Relation(vec![r(60)])),
            ],
        },
    ];
    b
}
#[test]
fn typed_cells_relations_formulas_share_views_and_refresh_together() {
    let mut e = BaseEngine::new(fixture()).unwrap();
    e.set(r(60), f(1), Some(Value::Text("评审会".into())))
        .unwrap();
    e.set(r(60), f(5), Some(Value::Number(-2.25))).unwrap();
    e.move_card(v(81), r(60), Some(o(30)), Some(o(32))).unwrap();
    for view in [80, 81, 82] {
        let result = e
            .query(
                v(view),
                &Query {
                    search: "评审会".into(),
                    sort: vec![(f(6), false)],
                    ..Query::default()
                },
            )
            .unwrap();
        assert_eq!(result.records, [r(60), r(61)]);
        assert_eq!(result.revision, 3);
        let m = e.display_matrix();
        assert_eq!(&m[1][5..9], ["-6.75", "", "是", ""]);
        assert_eq!(m[2][8], "评审会");
        assert_eq!(m[1][2], "2028-02-29");
        assert_eq!(m[1][1], "已完成");
    }
    e.move_card(v(83), r(60), Some(o(40)), Some(o(42))).unwrap();
    let Groups::Board(groups) = e.query(v(83), &Query::default()).unwrap().groups else {
        panic!("board")
    };
    assert!(groups[&Some(o(40))].is_empty());
    assert_eq!(groups[&Some(o(41))], [r(60)]);
    assert_eq!(groups[&Some(o(42))], [r(60)]);
    let q = Query {
        filters: vec![
            Predicate::HasOption(f(10), o(42)),
            Predicate::Equals(f(6), Projected::Number(-6.75)),
        ],
        ..Query::default()
    };
    assert_eq!(e.query(v(80), &q).unwrap().records, [r(60)]);
    let date = Date {
        year: 2029,
        month: 3,
        day: 1,
    };
    e.set(r(60), f(3), Some(Value::Date(date))).unwrap();
    let Groups::Calendar(days) = e.query(v(82), &Query::default()).unwrap().groups else {
        panic!("calendar")
    };
    assert_eq!(days[&Some((2029, 3, 1))], [r(60)]);
    assert_eq!(e.typed_matrix()[1][2], Projected::Date(date));
    e.set(r(60), f(5), None).unwrap();
    assert_eq!(e.value(r(60), f(6)).unwrap(), Projected::Blank);
    let mut b = e.model().clone();
    let FieldKind::Formula(c) = &mut b.fields[5].kind else {
        panic!("formula")
    };
    c.operator = Arithmetic::Divide;
    let mut e = BaseEngine::new(b).unwrap();
    assert_eq!(e.display_matrix()[2][5], "2.352941176471");
    e.set(r(61), f(5), Some(Value::Number(0.))).unwrap();
    assert_eq!(e.display_matrix()[2][5], "计算错误");
}
#[test]
fn signed_decimals_sort_numerically_and_missing_values_last() {
    let mut b = fixture();
    b.records = [Some(-2.), Some(2.11), Some(-10.), Some(2.2), None]
        .into_iter()
        .enumerate()
        .map(|(i, n)| Record {
            id: r(100 + i as u128),
            values: n.map(|n| cell(5, Value::Number(n))).into_iter().collect(),
        })
        .collect();
    let e = BaseEngine::new(b).unwrap();
    for (desc, order) in [
        (false, [102, 100, 101, 103, 104]),
        (true, [103, 101, 100, 102, 104]),
    ] {
        assert_eq!(
            e.query(
                v(80),
                &Query {
                    sort: vec![(f(5), desc)],
                    ..Query::default()
                }
            )
            .unwrap()
            .records,
            order.map(r)
        );
    }
}
#[test]
fn field_and_record_removal_protect_formula_operands_and_clear_links() {
    let mut e = BaseEngine::new(fixture()).unwrap();
    assert!(e.remove_field(f(1)).is_err());
    assert!(e.remove_field(f(5)).is_err());
    assert_eq!(e.revision(), 0);
    for field in [6, 5, 2] {
        e.remove_field(f(field)).unwrap();
    }
    assert_eq!(e.model().views[1].kind, ViewKind::Board { group_by: None });
    assert!(
        e.model()
            .records
            .iter()
            .all(|r| r.values.iter().all(|v| v.field != f(5)))
    );
    e.remove_record(r(60)).unwrap();
    assert_eq!(e.model().records[0].id, r(61));
    assert_eq!(e.model().records.len(), 1);
    assert_eq!(e.value(r(61), f(9)).unwrap(), Projected::Blank);
}

#[test]
fn natural_label_order_preserves_source_order_when_numeric_parts_tie() {
    let mut model = fixture();
    model.records = [
        "项目10",
        "项目02",
        "项目2",
        "项目202611271234567890123456789012345678901234567890",
    ]
    .into_iter()
    .enumerate()
    .map(|(index, label)| Record {
        id: r(400 + index as u128),
        values: vec![cell(1, Value::Text(label.into()))],
    })
    .collect();
    let engine = BaseEngine::new(model).unwrap();
    let q = Query {
        sort: vec![(f(1), false)],
        ..Query::default()
    };
    assert_eq!(
        engine.query(v(80), &q).unwrap().records,
        [r(401), r(402), r(400), r(403)]
    );
}
#[test]
fn json_and_csv_interchange_preserve_types_or_display_and_validate_limits() {
    let e = BaseEngine::new(fixture()).unwrap();
    assert_eq!(from_json(&to_json(&e)).unwrap().model(), e.model());
    let matrix = e.display_matrix();
    let csv = delimited::encode(&matrix, ',').unwrap();
    let limits = MatrixLimits {
        rows: 5000,
        fields: 64,
        utf16_per_cell: 32767,
    };
    let mut n = 200;
    let mut next = || {
        n += 1;
        n
    };
    let rows = delimited::decode(&format!("\u{feff}{csv}"), ',', 5001, 64).unwrap();
    assert_eq!(
        from_matrix(&rows, limits, &mut next)
            .unwrap()
            .display_matrix(),
        matrix
    );
    let whole = "标题\n".to_owned() + &vec!["一条记录"; 5000].join("\n");
    let rows = delimited::decode(&whole, ',', 5001, 64).unwrap();
    assert_eq!(
        from_matrix(&rows, limits, &mut next)
            .unwrap()
            .model()
            .records
            .len(),
        5000
    );
    assert!(delimited::decode(&(whole + "\n超出"), ',', 5001, 64).is_err());
    assert!(from_matrix(&[vec!["列".into(); 65]], limits, &mut next).is_err());
    assert!(
        from_matrix(
            &[vec!["列".into()], vec!["X".repeat(32768)]],
            limits,
            &mut next
        )
        .is_err()
    );
}
#[test]
fn corrupt_typed_imports_and_edits_fail_atomically() {
    let mut e = BaseEngine::new(fixture()).unwrap();
    let before = e.model().clone();
    for (field, value) in [
        (
            3,
            Value::Date(Date {
                year: 2026,
                month: 2,
                day: 29,
            }),
        ),
        (5, Value::Text("abc".into())),
        (8, Value::Text("是".into())),
        (9, Value::Relation(vec![r(999)])),
        (2, Value::SingleSelect(o(41))),
        (6, Value::Number(2.)),
    ] {
        assert!(e.set(r(60), f(field), Some(value.clone())).is_err());
        let mut b = before.clone();
        let values = &mut b.records[0].values;
        values.retain(|v| v.field != f(field));
        values.push(cell(field, value));
        assert!(BaseEngine::new(b).is_err());
    }
    assert_eq!(e.revision(), 0);
    assert_eq!(e.model(), &before);
    let j = to_json(&e);
    for damaged in [
        j.replace("2028-02-29", "2026-02-29"),
        j.replace(",2.125]", ",\"abc\"]"),
        j.replace(",true]", ",\"是\"]"),
        j.replace("\"version\":1", "\"version\":2"),
        j.replace("\"version\":1", "\"version\":1,\"version\":1"),
        j.replace("采购", r"\udc00"),
    ] {
        assert_ne!(damaged, j);
        assert!(from_json(&damaged).is_err());
    }
    let escaped = j.replace("采购", r"\ud83c\udf0a\u0000");
    assert!(to_json(&from_json(&escaped).unwrap()).contains(r"🌊\u0000"));
}
#[test]
fn workspace_view_and_typed_values_survive_close_and_reopen() {
    let mut e = BaseEngine::new(fixture()).unwrap();
    e.set_active_view(v(82)).unwrap();
    e.set(r(61), f(7), Some(Value::Person("钱".into())))
        .unwrap();
    let mut bytes = Vec::new();
    wenlan_model::encode(e.model(), &mut bytes).unwrap();
    let reopened = BaseEngine::new(wenlan_model::decode(&bytes[..]).unwrap()).unwrap();
    assert_eq!(reopened.model(), e.model());
    assert_eq!(reopened.model().active_view, v(82));
    assert_eq!(from_json(&to_json(&e)).unwrap().model(), e.model());
}
#[test]
fn ten_thousand_records_twelve_fields_same_ids_in_three_views() {
    let mut b = fixture();
    b.records.clear();
    for i in 0..10_000 {
        b.records.push(Record {
            id: r(1000 + i),
            values: vec![
                cell(1, Value::Text(format!("项目{i}"))),
                cell(2, Value::SingleSelect(o(30 + i % 3))),
                cell(
                    3,
                    Value::Date(Date {
                        year: 2026,
                        month: 11,
                        day: 1 + (i % 28) as u8,
                    }),
                ),
                cell(4, Value::Number(i as f64)),
                cell(5, Value::Number(-1.5)),
                cell(7, Value::Person("王".into())),
                cell(8, Value::Checkbox(i % 2 == 0)),
                cell(9, Value::Relation(vec![r(1000)])),
                cell(10, Value::MultiSelect(vec![o(40), o(41)])),
                cell(11, Value::Text("说明".into())),
                cell(12, Value::Text("清单".into())),
            ],
        });
    }
    assert_eq!(b.fields.len(), 12);
    let e = BaseEngine::new(b).unwrap();
    let ids: BTreeSet<_> = e.model().records.iter().map(|r| r.id).collect();
    for view in [80, 81, 82] {
        let mut samples = Vec::new();
        for _ in 0..30 {
            let start = Instant::now();
            let result = e.query(v(view), &Query::default()).unwrap();
            samples.push(start.elapsed().as_micros());
            assert_eq!(result.revision, 0);
            let actual = match result.groups {
                Groups::Table => result.records.into_iter().collect(),
                Groups::Board(g) => g.into_values().flatten().collect(),
                Groups::Calendar(g) => g.into_values().flatten().collect(),
            };
            assert_eq!(ids, actual);
        }
        samples.sort_unstable();
        eprintln!(
            "base 10000x12 view={view} n=30 p50={}us p95={}us max={}us",
            samples[14], samples[28], samples[29]
        );
    }
}
