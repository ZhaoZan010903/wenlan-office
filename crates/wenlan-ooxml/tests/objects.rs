use std::{collections::BTreeMap, io::Cursor};
use wenlan_calc::{
    Rect, Scalar,
    pivot::{Layout, Member, Pivot, Slicer, Summary},
};
use wenlan_model::id::SheetId;
use wenlan_ooxml::{
    objects::{Chart, ChartKind, PivotTable},
    opc::{Limits, Package},
    xlsx::{Cell, Conditional, Filter, Spreadsheet, Validation, Worksheet},
};
fn area(t: u32, l: u32, b: u32, r: u32) -> Rect {
    Rect::new(t, l, b, r).unwrap()
}
fn sheet(n: u32, name: &str) -> Worksheet {
    Worksheet::new(
        SheetId::from_u128(n.into()).unwrap(),
        name,
        format!("xl/worksheets/sheet{n}.xml"),
    )
}
fn text(s: &str) -> Scalar {
    Scalar::Text(s.into())
}
fn number(n: i32) -> Scalar {
    Scalar::Number(n.into())
}
fn fill(s: &mut Worksheet, r: u32, values: Vec<Scalar>) {
    for (c, v) in values.into_iter().enumerate() {
        if v != Scalar::Blank {
            s.cells.insert((r, c as u32), Cell::new(v));
        }
    }
}
fn reload(book: &Spreadsheet) -> (Vec<u8>, Spreadsheet) {
    let mut data = vec![];
    book.export_new(&mut data).unwrap();
    let mut pkg = Package::open(Cursor::new(&data), Limits::default()).unwrap();
    let out = Spreadsheet::read(&mut pkg).unwrap();
    (data, out)
}
fn value(s: &Worksheet, a: &str) -> Scalar {
    s.cell(a)
        .unwrap()
        .map(|c| c.value.clone())
        .unwrap_or(Scalar::Blank)
}
#[test]
fn sheet_rules_3_roundtrips_double_series_with_filter_conditional_and_validation() {
    let mut s = sheet(1, "甲'表");
    fill(&mut s, 0, vec![text("月份"), text("收入"), text("成本")]);
    fill(&mut s, 1, vec![text("三月"), number(90), number(-35)]);
    fill(&mut s, 2, vec![text("四月"), number(50), number(16)]);
    s.filter = Some(Filter {
        area: area(0, 0, 2, 2),
        values: BTreeMap::from([(0, vec!["三月".into()])]),
        blanks: Default::default(),
    });
    s.validations.push(Validation {
        ranges: vec![area(1, 3, 1048575, 3)],
        kind: "list".into(),
        operator: None,
        allow_blank: true,
        formula1: Some("\"计划,完成\"".into()),
        formula2: None,
    });
    s.conditions.push(Conditional {
        ranges: vec![area(1, 1, 2, 2)],
        kind: "cellIs".into(),
        priority: 1,
        operator: Some("greaterThan".into()),
        dxf: Some(0),
        formulas: vec!["60".into()],
        stop_if_true: false,
    });
    let chart = Chart::from_range(
        &s,
        area(0, 0, 2, 2),
        ChartKind::Column,
        &[[51, 119, 175], [242, 95, 67]],
    )
    .unwrap();
    let mut b = Spreadsheet::new(s);
    b.differential_styles.push(wenlan_calc::style::CellStyle {
        fill: Some([255, 221, 85]),
        ..Default::default()
    });
    b.objects.charts.push(chart);
    let (bytes, again) = reload(&b);
    let series = &again.objects.charts[0].series;
    assert_eq!(
        series[0].values.values().copied().collect::<Vec<_>>(),
        [90., 50.]
    );
    assert_eq!(
        series[1].values.values().copied().collect::<Vec<_>>(),
        [-35., 16.]
    );
    assert_eq!(series[0].category_ref, "'甲''表'!$A$2:$A$3");
    assert_eq!(series[1].color, Some([242, 95, 67]));
    assert_eq!(series[0].categories[&1], "四月");
    assert_eq!(again.sheets[0].filter, b.sheets[0].filter);
    assert_eq!(again.sheets[0].validations, b.sheets[0].validations);
    assert_eq!(again.sheets[0].conditions, b.sheets[0].conditions);
    assert_eq!(again.differential_styles[0].fill, Some([255, 221, 85]));
    let mut pkg = Package::open(Cursor::new(bytes), Limits::default()).unwrap();
    let xml = String::from_utf8(pkg.bytes("xl/charts/chart1.xml").unwrap()).unwrap();
    assert!(xml.contains("<a:srgbClr"));
    assert_eq!(xml.matches("<c:ser>").count(), 2);
}
fn hierarchy() -> Spreadsheet {
    let mut s = sheet(1, "明细");
    fill(
        &mut s,
        0,
        ["组", "成员", "季度", "金额", "类别"].map(text).into(),
    );
    for (i, (region, name, q, n, tag)) in [
        ("东", "甲", "Q1", 10, number(0)),
        ("东", "甲", "Q2", 20, Scalar::Blank),
        ("东", "乙", "Q1", 90, number(0)),
        ("西", "丙", "Q1", 8, text("x")),
    ]
    .into_iter()
    .enumerate()
    {
        fill(
            &mut s,
            i as u32 + 1,
            vec![text(region), text(name), text(q), number(n), tag],
        );
    }
    let chart = Chart::from_range(
        &s,
        area(0, 0, 4, 4),
        ChartKind::Column,
        &[[16, 122, 195]; 4],
    )
    .unwrap();
    let mut def = Pivot::new(s.id, area(0, 0, 4, 4), vec![0, 1], 3, Summary::Average);
    def.column_field = Some(2);
    def.layout = Layout::Compact;
    def.slicers = vec![Slicer {
        field: 4,
        selected: Some(vec![Member::Number(0.)]),
    }];
    let mut b = Spreadsheet::new(s);
    b.objects.charts.push(chart);
    let dest = sheet(2, "报表");
    let mut table = PivotTable::new(dest.id, "Report1", 0, 0, def).unwrap();
    b.sheets.push(dest);
    let report = table.refresh(&mut b.sheets).unwrap();
    assert!(report.indent[3] > 0);
    b.objects.pivots.push(table);
    b
}
#[test]
fn pivot_axes_1_keeps_zero_and_blank_distinct_and_refreshes_removed_members() {
    let b = hierarchy();
    assert_eq!(value(&b.sheets[1], "C6"), number(50));
    let (bytes, mut again) = reload(&b);
    if let Some(path) = std::env::var_os("WENLAN_TEST_NATIVE_OBJECT_OUTPUT") {
        std::fs::write(path, &bytes).unwrap()
    }
    let p = &mut again.objects.pivots[0];
    assert_eq!(p.cached_records, 4);
    assert_eq!(p.definition.layout, Layout::Compact);
    assert_eq!(
        p.definition.slicers[0].selected,
        Some(vec![Member::Number(0.)])
    );
    assert_eq!(p.definition.source_sheet, again.sheets[0].id);
    p.definition.slicers[0].selected = Some(vec![Member::Blank]);
    p.refresh(&mut again.sheets).unwrap();
    assert_eq!(value(&again.sheets[1], "C5"), number(20));
    p.definition.slicers[0].selected = Some(vec![Member::Number(0.)]);
    for addr in ["E2", "E4"] {
        again.sheets[0].set(addr, Cell::new(text("新"))).unwrap()
    }
    p.refresh(&mut again.sheets).unwrap();
    assert_eq!(p.definition.slicers[0].selected, None);
    assert_eq!(value(&again.sheets[1], "D8"), number(32));
    let mut zip = Package::open(Cursor::new(bytes), Limits::default()).unwrap();
    for part in [
        "xl/pivotCache/pivotCacheDefinition1.xml",
        "xl/pivotCache/pivotCacheRecords1.xml",
        "xl/pivotTables/pivotTable1.xml",
        "xl/slicers/slicer1.xml",
        "xl/slicerCaches/slicerCache1_1.xml",
    ] {
        assert!(!zip.bytes(part).unwrap().is_empty())
    }
}
#[test]
fn pivot_vba_2_native_fields_cache_and_refreshed_average_survive_reopen() {
    let mut s = sheet(1, "明细");
    fill(&mut s, 0, vec![text("地区"), text("金额")]);
    fill(&mut s, 1, vec![text("东"), number(20)]);
    fill(&mut s, 2, vec![text("西"), number(30)]);
    fill(&mut s, 3, vec![text("东"), number(15)]);
    let def = Pivot::new(s.id, area(0, 0, 3, 1), vec![0], 1, Summary::Sum);
    let mut b = Spreadsheet::new(s);
    let dest = sheet(2, "透视");
    let mut table = PivotTable::new(dest.id, "Pivot1", 0, 0, def).unwrap();
    b.sheets.push(dest);
    table.refresh(&mut b.sheets).unwrap();
    b.objects.pivots.push(table);
    assert_eq!(value(&b.sheets[1], "B4"), number(65));
    assert!(b.objects.check_remove_sheet(b.sheets[0].id).is_err());
    let (_, mut opened) = reload(&b);
    assert_eq!(
        opened.objects.pivots[0].definition.source_sheet,
        opened.sheets[0].id
    );
    opened.sheets[0].set("B2", Cell::new(number(25))).unwrap();
    let p = &mut opened.objects.pivots[0];
    p.definition.summary = Summary::Average;
    p.definition.caption = None;
    p.refresh(&mut opened.sheets).unwrap();
    let (bytes, opened) = reload(&opened);
    assert_eq!(value(&opened.sheets[1], "B2"), number(20));
    assert_eq!(
        opened.objects.pivots[0].definition.summary,
        Summary::Average
    );
    let mut pkg = Package::open(Cursor::new(bytes), Limits::default()).unwrap();
    let records =
        String::from_utf8(pkg.bytes("xl/pivotCache/pivotCacheRecords1.xml").unwrap()).unwrap();
    assert!(records.contains("<n v=\"25\""));
    let mut extreme = opened.objects.pivots[0].clone();
    extreme.definition.source = area(0, 0, 1, 16383);
    assert!(extreme.refresh(&mut opened.sheets.clone()).is_err());
}
#[test]
fn chart_kinds_emulated_geometry_and_values_survive_a_second_save() {
    use wenlan_ooxml::objects::{Anchor, Marker};
    let mut b = hierarchy();
    b.objects.pivots.clear();
    b.objects.charts.clear();
    let s = &b.sheets[0];
    let placements = [
        Anchor::default(),
        Anchor::OneCell {
            from: Marker::cell(2, 5),
            width: 1800000,
            height: 800000,
        },
        Anchor::Absolute {
            x: 600,
            y: 1500,
            width: 1600000,
            height: 900000,
        },
    ];
    for (i, kind) in [ChartKind::Bar, ChartKind::Line, ChartKind::Pie]
        .into_iter()
        .enumerate()
    {
        let mut c = Chart::from_range(s, area(0, 2, 4, 3), kind, &[[30, 64, 175]]).unwrap();
        c.anchor = placements[i];
        c.title = "预算 <周期>".into();
        b.objects.charts.push(c)
    }
    b.sheets[0]
        .set("D2", Cell::formula("=60+20", number(80)))
        .unwrap();
    let (_, b) = reload(&b);
    for (i, c) in b.objects.charts.iter().enumerate() {
        assert_eq!(c.kind, [ChartKind::Bar, ChartKind::Line, ChartKind::Pie][i]);
        assert_eq!(c.anchor, placements[i]);
        assert_eq!(c.title, "预算 <周期>");
        assert_eq!(c.series[0].values[&0], 80.);
        assert_eq!(c.series[0].color, Some([30, 64, 175]))
    }
}
#[test]
fn patch_preserves_slicer_cache_records_chart_and_refuses_a_pivot_output() {
    use wenlan_ooxml::preserve::{CellEdit, Constant, patch_constants};
    let (bytes, _) = reload(&hierarchy());
    let mut pkg = Package::open(Cursor::new(bytes), Limits::default()).unwrap();
    let digest = pkg.digest();
    let edit = |s: &str, a: &str| CellEdit {
        sheet: s.into(),
        address: a.into(),
        value: Constant::Number(125.),
    };
    let mut out = vec![];
    patch_constants(&mut pkg, digest, &[edit("明细", "D3")], &mut out).unwrap();
    let mut after = Package::open(Cursor::new(out), Limits::default()).unwrap();
    for n in pkg.names().map(str::to_owned).collect::<Vec<_>>() {
        if !["xl/workbook.xml", "xl/worksheets/sheet1.xml"].contains(&n.as_str()) {
            assert_eq!(pkg.bytes(&n).unwrap(), after.bytes(&n).unwrap(), "{n}")
        }
    }
    let mut untouched = vec![];
    assert!(patch_constants(&mut pkg, digest, &[edit("报表", "B2")], &mut untouched).is_err());
    assert!(untouched.is_empty());
}
#[test]
fn malformed_pivot_cache_rejected_and_loose_slicer_requires_the_original() {
    use wenlan_ooxml::opc::Parts;
    let (bytes, _) = reload(&hierarchy());
    let mut pkg = Package::open(Cursor::new(&bytes), Limits::default()).unwrap();
    let mut extra = Parts::new();
    extra
        .put(
            "xl/slicerCaches/orphan.xml",
            b"<slicerCacheDefinition/>".to_vec(),
        )
        .unwrap();
    extra
        .content_type(
            "xl/slicerCaches/orphan.xml",
            "application/vnd.ms-excel.slicerCache+xml",
        )
        .unwrap();
    let mut advanced = vec![];
    pkg.rewrite(extra, &mut advanced).unwrap();
    let mut p = Package::open(Cursor::new(&advanced), Limits::default()).unwrap();
    let book = Spreadsheet::read(&mut p).unwrap();
    assert!(
        book.objects
            .unsupported
            .iter()
            .any(|n| n == "xl/slicerCaches/orphan.xml")
    );
    assert!(book.export_new(Vec::new()).is_err());
    let changes = [wenlan_ooxml::preserve::CellEdit {
        sheet: "明细".into(),
        address: "D3".into(),
        value: wenlan_ooxml::preserve::Constant::Number(125.),
    }];
    let mut changed = vec![];
    book.save_original(&mut p, &changes, &mut changed).unwrap();
    let mut after = Package::open(Cursor::new(changed), Limits::default()).unwrap();
    assert_eq!(
        after.bytes("xl/slicerCaches/orphan.xml").unwrap(),
        b"<slicerCacheDefinition/>"
    );
    let part = "xl/pivotCache/pivotCacheRecords1.xml";
    let original = String::from_utf8(pkg.bytes(part).unwrap()).unwrap();
    for broken in [
        original.replacen("<x v=\"0\"/>", "<x v=\"999\"/>", 1),
        original.replacen("count=\"4\"", "count=\"999\"", 1),
        original.replacen("<x v=\"0\"/>", "", 1),
    ] {
        assert_ne!(broken, original);
        let mut edits = Parts::new();
        edits.put(part, broken.into_bytes()).unwrap();
        let mut out = vec![];
        pkg.rewrite(edits, &mut out).unwrap();
        assert!(
            Spreadsheet::read(&mut Package::open(Cursor::new(out), Limits::default()).unwrap())
                .is_err()
        );
    }
}
#[test]
fn imported_objects_remap_chart_formula_names_and_disambiguate_native_report_names() {
    let mut b = hierarchy();
    let mut incoming = b.objects.clone();
    let old = b.sheets[0].id;
    let dest = b.sheets[1].id;
    let new = SheetId::from_u128(51).unwrap();
    let newdest = SheetId::from_u128(52).unwrap();
    b.objects
        .append(
            std::mem::take(&mut incoming),
            &BTreeMap::from([(old, new), (dest, newdest)]),
            &BTreeMap::from([("明细".into(), "明细 (2)".into())]),
        )
        .unwrap();
    assert_eq!(b.objects.pivots[1].name, "Report1_2");
    assert_eq!(b.objects.pivots[1].definition.source_sheet, new);
    assert_eq!(
        b.objects.charts[1].series[0].category_ref,
        "'明细 (2)'!$A$2:$A$5"
    );
}
