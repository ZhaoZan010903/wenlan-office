use std::{collections::BTreeMap, num::NonZeroU128};
use wenlan_calc::{
    FormulaBook, GridRead, Rect, Scalar,
    axis::AxisIndex,
    chart::{Chart, ChartCache, Kind},
    pivot::{Layout, Member, Pivot, ReportSpec, Reports, Slicer, Summary},
    print::{Order, PrintSetup, Scale},
    rules::{Compare, Condition, Rule, Rules},
    sort::{Filter, SortKey, sort_rect, sort_rows},
    style::{CellStyle, Styles},
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{Address, CellInput, MAX_ROWS, Sheet, Workbook},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn sheet(n: u128, name: &str) -> Result<Sheet> {
    Ok(Sheet::new(
        SheetId::from_u128(n)?,
        name,
        AxisRunId::from_u128(n + 100)?,
        AxisRunId::from_u128(n + 200)?,
    )?)
}
fn values(s: &mut Sheet, rows: &[&[&str]]) -> Result<()> {
    for (r, row) in rows.iter().enumerate() {
        for (c, &input) in row.iter().enumerate() {
            let cell = if input.is_empty() {
                None
            } else if input.starts_with('=') {
                Some(CellInput::Formula(input.into()))
            } else if let Ok(n) = input.parse::<f64>() {
                Some(CellInput::Number(n))
            } else {
                Some(CellInput::Text(input.into()))
            };
            s.set(Address::new(r as u32, c as u32)?, cell)?;
        }
    }
    Ok(())
}
fn book(sheets: &[Sheet]) -> Result<FormulaBook> {
    let mut b = Workbook::new(sheets[0].clone());
    b.sheets.extend_from_slice(&sheets[1..]);
    let mut engine = FormulaBook::from_model(&b)?;
    engine.recalculate();
    Ok(engine)
}
fn set(b: &mut FormulaBook, sheet: SheetId, rank: (u32, u32), n: f64) -> Result<()> {
    b.set_cell(sheet, rank.0, rank.1, Some(CellInput::Number(n)))?;
    b.recalculate();
    Ok(())
}

#[test]
fn excel_wps_pivot_roundtrip_milestones_and_typed_slicers_use_live_formula_results() -> Result<()> {
    let mut data = sheet(1, "数据")?;
    let target = sheet(2, "报告")?;
    let id = data.id;
    values(
        &mut data,
        &[
            &["区域", "城市", "季度", "销售", "人员"],
            &["东部", "上海", "Q1", "20", "甲"],
            &["东部", "苏州", "Q1", "15", "乙"],
            &["东部", "上海", "Q2", "30", "乙"],
            &["西部", "成都", "Q1", "42", "甲"],
            &["西部", "成都", "Q2", "21", "乙"],
        ],
    )?;
    let mut grid = book(&[data, target.clone()])?;
    let mut p = Pivot::new(id, Rect::new(0, 0, 5, 4)?, vec![0, 1], 3, Summary::Sum);
    p.column_field = Some(2);
    p.slicers.push(Slicer {
        field: 4,
        selected: Some(vec![Member::Text("甲".into())]),
    });
    let report = p.refresh(&grid)?;
    assert_eq!(report.grand_total, Scalar::Number(62.));
    let mut footprint = report.write_to(&mut grid, target.id, (0, 0), None)?;
    set(&mut grid, id, (2, 3), 18.)?;
    assert_eq!(p.refresh(&grid)?.grand_total, Scalar::Number(62.));
    set(&mut grid, id, (2, 3), 25.)?;
    p.slicers[0].selected = Some(vec![Member::Text("乙".into())]);
    let report = p.refresh(&grid)?;
    assert_eq!(report.grand_total, Scalar::Number(76.));
    footprint = report.write_to(&mut grid, target.id, (0, 0), Some(footprint))?;
    assert_eq!(grid.cell(target.id, 7, 4), Scalar::Number(76.));
    set(&mut grid, id, (5, 3), 23.)?;
    assert_eq!(p.refresh(&grid)?.grand_total, Scalar::Number(78.));
    p.slicers.clear();
    let final_report = p.refresh(&grid)?;
    assert_eq!(final_report.grand_total, Scalar::Number(140.));
    final_report.write_to(&mut grid, target.id, (0, 0), Some(footprint))?;
    // Multiple slicers intersect at the source rather than filtering a previous report.
    p.slicers = vec![
        Slicer {
            field: 0,
            selected: Some(vec![Member::Text("西部".into())]),
        },
        Slicer {
            field: 4,
            selected: Some(vec![Member::Text("乙".into())]),
        },
    ];
    assert_eq!(p.refresh(&grid)?.grand_total, Scalar::Number(23.));
    Ok(())
}
#[test]
fn compact_average_zero_blank_and_removed_members_match_pivot_axes() -> Result<()> {
    let mut s = sheet(1, "明细")?;
    values(
        &mut s,
        &[
            &["组", "成员", "季度", "金额", "类别"],
            &["东", "甲", "Q1", "10", "0"],
            &["东", "甲", "Q2", "20", ""],
            &["东", "乙", "Q1", "90", "0"],
            &["西", "丙", "Q1", "8", "x"],
        ],
    )?;
    let mut b = book(&[s.clone()])?;
    let id = s.id;
    let mut p = Pivot::new(id, Rect::new(0, 0, 4, 4)?, vec![0, 1], 3, Summary::Average);
    p.column_field = Some(2);
    p.layout = Layout::Compact;
    p.slicers.push(Slicer {
        field: 4,
        selected: Some(vec![Member::Number(0.)]),
    });
    let out = p.refresh(&b)?;
    assert_eq!(out.cells[5][2], Scalar::Number(50.));
    assert!(out.indent[3] > 0);
    p.slicers[0].selected = Some(vec![Member::Blank]);
    assert_eq!(p.refresh(&b)?.cells[4][2], Scalar::Number(20.));
    p.slicers[0].selected = Some(vec![Member::Number(0.)]);
    b.set_cells_atomic(
        id,
        vec![
            (1, 4, Some(CellInput::Text("新".into()))),
            (3, 4, Some(CellInput::Text("新".into()))),
        ],
    )?;
    b.recalculate();
    let out = p.refresh(&b)?;
    assert!(out.slicers[0].selected.is_none());
    assert_eq!(out.cells[7][3], Scalar::Number(32.));
    for (agg, value) in [
        (Summary::Count, 4.),
        (Summary::Sum, 128.),
        (Summary::Min, 8.),
        (Summary::Max, 90.),
    ] {
        p.summary = agg;
        assert_eq!(p.refresh(&b)?.grand_total, Scalar::Number(value));
    }
    Ok(())
}
#[test]
fn report_dependencies_reversed_source_order_refresh_cancel_cycles_and_collision_are_atomic()
-> Result<()> {
    let mut data = sheet(1, "明细")?;
    let d = sheet(2, "一")?;
    let s = sheet(3, "二")?;
    values(
        &mut data,
        &[&["地区", "金额"], &["东", "10"], &["西", "20"]],
    )?;
    let mut grid = book(&[data.clone(), d.clone(), s.clone()])?;
    let a = NonZeroU128::new(22).unwrap();
    let b = NonZeroU128::new(11).unwrap();
    let mut reports = Reports::default();
    let area = Rect::new(0, 0, 2, 1)?;
    reports.specs.insert(
        b,
        ReportSpec {
            target_sheet: s.id,
            anchor: (0, 0),
            pivot: Pivot::new(d.id, area, vec![0], 1, Summary::Sum),
            input_report: Some(a),
        },
    );
    reports.specs.insert(
        a,
        ReportSpec {
            target_sheet: d.id,
            anchor: (0, 0),
            pivot: Pivot::new(data.id, area, vec![0], 1, Summary::Sum),
            input_report: None,
        },
    );
    reports.refresh(&grid, None, || false)?;
    assert_eq!(reports.view(&grid).cell(s.id, 3, 1), Scalar::Number(30.));
    set(&mut grid, data.id, (1, 1), 15.)?;
    reports.refresh(&grid, Some(a), || false)?;
    assert_eq!(reports.result(a).unwrap().grand_total, Scalar::Number(35.));
    assert_eq!(reports.result(b).unwrap().grand_total, Scalar::Number(30.));
    let mut checks = 0;
    assert!(
        reports
            .refresh(&grid, None, || {
                checks += 1;
                checks >= 4
            })
            .is_err()
    );
    assert_eq!(reports.result(b).unwrap().grand_total, Scalar::Number(30.));
    reports.refresh(&grid, None, || false)?;
    assert_eq!(reports.result(b).unwrap().grand_total, Scalar::Number(35.));
    let first = reports.specs.get_mut(&a).unwrap();
    first.input_report = Some(b);
    first.pivot.source_sheet = s.id;
    assert!(reports.refresh(&grid, None, || false).is_err());
    assert_eq!(reports.result(a).unwrap().grand_total, Scalar::Number(35.));
    set(&mut grid, d.id, (0, 0), 123.)?;
    assert!(
        reports
            .result(a)
            .unwrap()
            .write_to(&mut grid, d.id, (0, 0), None)
            .is_err()
    );
    assert_eq!(grid.cell(d.id, 0, 0), Scalar::Number(123.));
    Ok(())
}
#[test]
fn list_replacement_merge_comments_conditional_rules_and_signed_chart_use_native_workbook()
-> Result<()> {
    let mut s = sheet(1, "甲'表")?;
    values(
        &mut s,
        &[
            &["月份", "收入", "成本"],
            &["三月", "90", "-35"],
            &["四月", "50", "16"],
        ],
    )?;
    let mut b = book(&[s.clone()])?;
    let mut rules = Rules::new(s.id);
    let area = Rect::new(0, 0, 2, 2)?;
    let list = |a: &str, b: &str| Rule::List {
        choices: vec![a.into(), b.into()],
        allow_blank: true,
    };
    rules.apply(&s, Rect::new(1, 3, MAX_ROWS - 1, 3)?, list("甲", "乙"))?;
    rules.apply(&s, Rect::new(3, 3, 5, 3)?, list("通过", "复核"))?;
    let rects: Vec<_> = rules
        .entries()
        .iter()
        .map(|r| r.endpoints.resolve(&s).unwrap())
        .collect();
    assert_eq!(
        rects,
        [
            Rect::new(1, 3, 2, 3)?,
            Rect::new(6, 3, MAX_ROWS - 1, 3)?,
            Rect::new(3, 3, 5, 3)?
        ]
    );
    assert!(
        rules
            .write_batch(
                &mut b,
                &s,
                vec![
                    (1, 3, Some(CellInput::Text("甲".into()))),
                    (2, 3, Some(CellInput::Text("错误".into())))
                ]
            )
            .is_err()
    );
    assert!(b.cell_input(s.id, 1, 3).is_none());
    let merged = Rect::new(1, 1, 3, 3)?;
    assert!(rules.apply(&s, merged, Rule::Merge).is_err());
    let empty = Rect::new(6, 6, 8, 8)?;
    rules.apply(&s, empty, Rule::Merge)?;
    assert!(rules.apply(&s, empty, Rule::Merge).is_err());
    assert!(rules.validate_write(&s, 8, 7, None).is_err());
    rules.apply(
        &s,
        Rect::new(1, 1, 1, 1)?,
        Rule::Note {
            author: "开发".into(),
            text: "核验".into(),
        },
    )?;
    rules.apply(
        &s,
        area,
        Rule::Conditional(Condition {
            compare: Compare::Greater,
            first: 60.,
            second: None,
            priority: 1,
            fill: Some([255, 221, 85]),
            stop_if_true: false,
        }),
    )?;
    assert_eq!(rules.fill(1, 1, &b.cell(s.id, 1, 1)), Some([255, 221, 85]));
    assert_eq!(rules.fill(2, 1, &b.cell(s.id, 2, 1)), None);
    assert!(rules.pins(&s)?.iter().all(|p| p.slice.count > 0));
    let filter = Filter::new(&s, area, BTreeMap::from([(0, vec!["三月".into()])]))?;
    assert_eq!(filter.visible_bands(&b, s.id)?, [(0, 1)]);
    let chart = Chart::new(&s, area, Kind::Column)?;
    let mut cache = ChartCache::default();
    cache.refresh(&chart, &s, &b, b.revision(), None, false)?;
    assert_eq!(cache.series[0].values, BTreeMap::from([(0, 90.), (1, 50.)]));
    assert_eq!(
        cache.series[1].values,
        BTreeMap::from([(0, -35.), (1, 16.)])
    );
    set(&mut b, s.id, (2, 1), 77.)?;
    assert_eq!(
        cache.refresh(
            &chart,
            &s,
            &b,
            b.revision(),
            Some(&[Rect::new(2, 1, 2, 1)?]),
            false
        )?,
        1
    );
    assert_eq!(cache.series[0].values[&1], 77.);
    Ok(())
}

#[test]
fn whole_row_identity_and_rectangular_relative_formula_and_local_style_sort() -> Result<()> {
    let mut s = sheet(1, "数据")?;
    values(
        &mut s,
        &[
            &["名称", "金额", "结果", "固定"],
            &["甲", "7", "=B2+$B$1", "外部甲"],
            &["乙", "2", "=B3", "外部乙"],
        ],
    )?;
    // Overwrite the heading used by the absolute component with a numeric factor.
    s.set("B1".parse()?, Some(CellInput::Number(10.)))?;
    let id = s.id;
    let area = Rect::new(1, 0, 2, 2)?;
    let keys = [SortKey {
        column: 1,
        descending: false,
    }];
    let original = s.ids_at("A2".parse()?).unwrap();
    let second = s.ids_at("A3".parse()?).unwrap();
    let mut full = book(&[s.clone()])?;
    sort_rows(&mut full, id, area, &keys)?;
    assert_eq!(full.ids_at(id, 2, 0), Some(original));
    assert_eq!(full.ids_at(id, 1, 0), Some(second));
    assert_eq!(full.cell(id, 2, 3), Scalar::Text("外部甲".into()));
    let mut b = book(&[s])?;
    let mut styles = Styles::default();
    let mark = CellStyle {
        bold: Some(true),
        ..Default::default()
    };
    styles.set(id, original.0, original.1, mark.clone());
    sort_rect(&mut b, &mut styles, id, area, &keys)?;
    assert_eq!(b.ids_at(id, 1, 0), Some(original));
    assert_eq!(b.cell(id, 1, 0), Scalar::Text("乙".into()));
    assert_eq!(
        b.cell_input(id, 2, 2),
        Some(CellInput::Formula("=B3+$B$1".into()))
    );
    assert_eq!(b.cell(id, 2, 2), Scalar::Number(17.));
    assert_eq!(b.cell(id, 1, 3), Scalar::Text("外部甲".into()));
    assert_eq!(styles.local(id, second.0, second.1), Some(&mark));
    assert!(styles.local(id, original.0, original.1).is_none());
    Ok(())
}

#[test]
fn pagination_reports_areas_titles_orientations_fit_hidden_rows_and_far_edge() -> Result<()> {
    let s = sheet(1, "打印")?;
    let mut rows = AxisIndex::from_model(&s.rows, 20)?;
    let cols = AxisIndex::from_model(&s.columns, 64)?;
    let mut settings = PrintSetup::default();
    settings.areas = (0..60)
        .map(|i| Rect::new(i, 0, i, 0))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let used = Rect::new(0, 0, 99, 10)?;
    let plan = settings.paginate(&rows, &cols, used)?;
    assert_eq!(plan.paper_mm, (210., 297.));
    assert_eq!(plan.page_count, 60);
    assert_eq!(plan.page(1).unwrap().rows.first, 1);
    assert_eq!(plan.page(2).unwrap().rows.first, 2);
    settings.areas = vec![Rect::new(0, 0, 140, 30)?];
    settings.repeat_rows = Some((0, 1));
    settings.repeat_columns = Some((0, 0));
    settings.order = Order::AcrossThenDown;
    let p = settings.paginate(&rows, &cols, used)?;
    assert_eq!(p.page(0).unwrap().columns.repeated, None);
    assert_eq!(p.page(1).unwrap().columns.repeated, Some((0, 0)));
    assert!(p.page_count > 3);
    assert!(p.page(p.page_count - 1).unwrap().rows.repeated == Some((0, 1)));
    rows.set_hidden(2, 80, true)?;
    settings.landscape = true;
    settings.scale = Scale::Fit {
        wide: Some(1),
        tall: Some(1),
    };
    settings.bind(&s)?;
    let restored = PrintSetup::decode(&settings.encode()?)?;
    let fit = restored.paginate(&rows, &cols, used)?;
    assert_eq!(fit.paper_mm, (297., 210.));
    assert_eq!(fit.page_count, 1);
    assert!(fit.page(0).unwrap().scale < 1.);
    let edge = Rect::new(1_048_575, 16_383, 1_048_575, 16_383)?;
    assert_eq!(
        PrintSetup::default()
            .paginate(&rows, &cols, edge)?
            .page(0)
            .unwrap()
            .rows
            .first,
        1_048_575
    );
    Ok(())
}

#[test]
fn typed_configuration_roundtrip_preserves_stable_sources_and_rejects_wrong_kind() -> Result<()> {
    let mut s = sheet(10, "范围")?;
    values(&mut s, &[&["类", "数量"], &["甲", "9"]])?;
    let area = Rect::new(0, 0, 1, 1)?;
    let pivot = Pivot::from_sheet(&s, area, vec![0], 1, Summary::Sum)?;
    let encoded = pivot.encode()?;
    assert!(Chart::decode(&encoded).is_err());
    let p = Pivot::decode(&encoded)?;
    let b = book(&[s.clone()])?;
    assert_eq!(p.refresh(&b)?.grand_total, Scalar::Number(9.));
    let chart = Chart::new(&s, area, Kind::Line)?;
    assert_eq!(Chart::decode(&chart.encode()?)?.area, chart.area);
    let filter = Filter::new(&s, area, BTreeMap::from([(0, vec!["甲".into()])]))?;
    assert_eq!(
        Filter::decode(&filter.encode()?)?.visible_bands(&b, s.id)?,
        [(0, 1)]
    );
    let rule = Rule::Anchor {
        label: "引用".into(),
    };
    assert_eq!(Rule::decode(&rule.encode()?)?, rule);
    let mut truncated = encoded.clone();
    truncated.truncate(20);
    assert!(Pivot::decode(&truncated).is_err());
    let mut trailing = encoded;
    trailing.push(78);
    assert!(Pivot::decode(&trailing).is_err());
    Ok(())
}

#[test]
fn stable_pivot_and_filter_fields_survive_unrelated_insert_delete_and_detect_removed_measure()
-> Result<()> {
    use wenlan_calc::formula::AxisKind;
    let mut s = sheet(1, "稳定列")?;
    values(
        &mut s,
        &[
            &["分类", "辅助", "金额", "状态"],
            &["甲", "说明", "7", "通过"],
            &["乙", "说明", "12", "通过"],
        ],
    )?;
    let area = Rect::new(0, 0, 2, 3)?;
    let p = Pivot::from_sheet(&s, area, vec![0], 2, Summary::Sum)?;
    let filter = Filter::new(&s, area, BTreeMap::from([(2, vec!["7".into()])]))?;
    let mut grid = book(&[s.clone()])?;
    grid.insert_axis(
        s.id,
        AxisKind::Column,
        1,
        1,
        AxisRunId::from_u128(800)?,
        &[],
    )?;
    assert_eq!(p.refresh(&grid)?.grand_total, Scalar::Number(19.));
    assert_eq!(filter.visible_bands(&grid, s.id)?, [(0, 1)]);
    // Remove the unrelated old source column. The selected amount still refers to its original ColId.
    grid.delete_axis(s.id, AxisKind::Column, 2, 1, AxisRunId::from_u128(801)?)?;
    grid.recalculate();
    assert_eq!(
        Pivot::decode(&p.encode()?)?.refresh(&grid)?.grand_total,
        Scalar::Number(19.)
    );
    grid.delete_axis(s.id, AxisKind::Column, 2, 1, AxisRunId::from_u128(802)?)?;
    assert!(p.refresh(&grid).is_err());
    assert!(filter.visible_bands(&grid, s.id).is_err());
    Ok(())
}

#[test]
fn print_manual_breaks_merge_clipping_selected_range_and_native_large_preview() -> Result<()> {
    let s = sheet(1, "打印样张")?;
    let mut rows = AxisIndex::from_model(&s.rows, 20)?;
    let mut cols = AxisIndex::from_model(&s.columns, 64)?;
    rows.resize(0, 1, 32)?;
    cols.resize(0, 1, 131)?;
    let area = Rect::new(0, 0, 131, 3)?;
    let mut setup = PrintSetup {
        areas: vec![area],
        repeat_rows: Some((0, 0)),
        landscape: true,
        ..Default::default()
    };
    let baseline = setup.paginate(&rows, &cols, area)?;
    assert_eq!(baseline.paper_mm, (297., 210.));
    assert!(baseline.page_count >= 3);
    assert_eq!(baseline.page(1).unwrap().rows.repeated, Some((0, 0)));
    let last = baseline.page(0).unwrap().rows.last;
    let merge = Rect::new(last - 1, 0, last + 2, 1)?;
    let kept = setup.paginate_with_merges(&rows, &cols, area, &[merge])?;
    assert_eq!(kept.page(0).unwrap().rows.last, last - 2);
    assert!(kept.page(1).unwrap().merge_fragments(merge)[0].includes_anchor);
    setup.row_breaks = vec![last];
    setup.bind(&s)?;
    let manual =
        PrintSetup::decode(&setup.encode()?)?.paginate_with_merges(&rows, &cols, area, &[merge])?;
    assert_eq!(manual.page(0).unwrap().rows.last, last - 1);
    let next = manual.page(1).unwrap();
    assert_eq!(next.rows.first, last);
    assert!(
        next.merge_fragments(merge)
            .iter()
            .all(|p| !p.includes_anchor)
    );
    assert_eq!(
        manual.selected(2, 3)?.map(|p| p.number).collect::<Vec<_>>(),
        [2, 3]
    );
    assert!(manual.selected(4, 2).is_err());
    assert!(manual.selected(0, 1).is_err());
    setup.scale = Scale::Fit {
        wide: Some(1),
        tall: Some(1),
    };
    assert!(setup.paginate(&rows, &cols, area).is_err());
    Ok(())
}

#[test]
fn million_row_chart_and_wide_disjoint_sort_only_read_stored_samples() -> Result<()> {
    let mut s = sheet(1, "疏网格")?;
    let id = s.id;
    let last = MAX_ROWS - 1;
    s.set(Address::new(0, 0)?, Some(CellInput::Text("组".into())))?;
    s.set(Address::new(0, 1)?, Some(CellInput::Text("金额".into())))?;
    s.set(Address::new(last, 0)?, Some(CellInput::Text("尾".into())))?;
    s.set(Address::new(last, 1)?, Some(CellInput::Number(-35.)))?;
    s.set(Address::new(last - 29999, 1)?, Some(CellInput::Number(90.)))?;
    let chart = Chart::new(&s, Rect::new(0, 0, last, 127)?, Kind::Line)?;
    let mut grid = book(&[s.clone()])?;
    let mut cache = ChartCache::default();
    assert!(cache.refresh(&chart, &s, &grid, grid.revision(), None, false)? <= 5);
    assert_eq!(cache.category_count, last);
    assert_eq!(cache.labels.len(), 1);
    assert_eq!(
        cache.series.iter().map(|s| s.values.len()).sum::<usize>(),
        2
    );
    let area = Rect::new(last - 30000, 0, last, 16_383)?;
    sort_rect(
        &mut grid,
        &mut Styles::default(),
        id,
        area,
        &[SortKey {
            column: 1,
            descending: false,
        }],
    )?;
    assert_eq!(grid.cell(id, area.top, 1), Scalar::Number(-35.));
    assert_eq!(grid.cell(id, area.top + 1, 1), Scalar::Number(90.));
    assert_eq!(grid.cell(id, last, 0), Scalar::Blank);
    cache.refresh(&chart, &s, &grid, grid.revision(), Some(&[area]), false)?;
    assert!(cache.series[0].values.get(&(last - 1)).is_none());
    assert_eq!(cache.series[0].values[&(area.top - 1)], -35.);
    Ok(())
}

#[test]
fn dashboard_theme_and_series_slicer_filter_tombstone_pins_survive_middle_column_deletion()
-> Result<()> {
    use wenlan_calc::formula::AxisKind;
    use wenlan_model::{
        drawing::{ColorToken, Rgba, Theme},
        sheet::PinRole,
    };
    let mut s = sheet(1, "选色")?;
    values(&mut s, &[&["分类", "销售", "人员"], &["甲", "12", "赵"]])?;
    let area = Rect::new(0, 0, 1, 2)?;
    let ordinary = Theme::corporate_clean_light();
    let theme = Theme::try_from_fn(|token| {
        if token == ColorToken::WorkspaceSheet {
            Rgba::rgb(18, 85, 48)
        } else {
            ordinary.color(token)
        }
    })?;
    let c = Chart::with_theme(&s, area, Kind::Column, &theme)?;
    assert_eq!(c.series[1].1, [18, 85, 48]);
    assert_eq!(Chart::decode(&c.encode()?)?.series[1].1, [18, 85, 48]);
    let mut p = Pivot::from_sheet(&s, area, vec![0], 1, Summary::Sum)?;
    p.slicers.push(Slicer {
        field: 1,
        selected: None,
    });
    let filter = Filter::new(&s, area, BTreeMap::from([(1, vec!["12".into()])]))?;
    let before = s.ids_at(Address::new(0, 1)?).unwrap().1;
    let mut grid = book(&[s.clone()])?;
    grid.delete_axis(s.id, AxisKind::Column, 1, 1, AxisRunId::from_u128(401)?)?;
    let after = &grid.to_model()?.sheets[0];
    for (pins, role) in [
        (p.pins(after)?, PinRole::Pivot),
        (p.pins(after)?, PinRole::Slicer),
        (c.pins(after)?, PinRole::Chart),
        (filter.pins(after)?, PinRole::Filter),
    ] {
        assert!(pins.iter().any(|p| p.role == role
            && p.slice.run == before.run
            && (p.slice.first_offset..p.slice.end().unwrap()).contains(&before.offset)));
    }
    Ok(())
}

#[test]
fn full_height_validation_shifts_clips_and_undo_redo_restores_exact_intervals() -> Result<()> {
    use wenlan_calc::{edit::WorksheetEditor, formula::AxisKind};
    let s = sheet(1, "验证")?;
    let mut edit = WorksheetEditor::new(&Workbook::new(s.clone()))?;
    for (area, items) in [
        (
            Rect::new(1, 0, MAX_ROWS - 1, 0)?,
            vec!["甲".into(), "乙".into()],
        ),
        (Rect::new(3, 0, 5, 0)?, vec!["通过".into(), "复核".into()]),
    ] {
        edit.apply_rule(
            s.id,
            area,
            Rule::List {
                choices: items,
                allow_blank: true,
            },
        )?;
    }
    let bands = |e: &WorksheetEditor| -> Result<Vec<(u32, u32)>> {
        let s = &e.book().to_model()?.sheets[0];
        Ok(e.rules(s.id)
            .unwrap()
            .entries()
            .iter()
            .map(|r| {
                let b = r.endpoints.resolve(s).unwrap();
                (b.top, b.bottom)
            })
            .collect())
    };
    let baseline = bands(&edit)?;
    let mut u = edit.insert_axis(s.id, AxisKind::Row, 3, 1, AxisRunId::from_u128(400)?)?;
    assert_eq!(bands(&edit)?, [(1, 2), (7, MAX_ROWS - 1), (4, 6)]);
    edit.undo_axis(&mut u)?;
    assert_eq!(bands(&edit)?, baseline);
    edit.redo_axis(&mut u)?;
    assert_eq!(bands(&edit)?[2], (4, 6));
    Ok(())
}

#[test]
fn sparse_pivot_cross_tab_keeps_only_populated_buckets() -> Result<()> {
    let mut s = sheet(1, "稀疏交叉")?;
    values(&mut s, &[&["行", "列", "数量"]])?;
    let rows = 2200;
    for i in 1..=rows {
        s.set(Address::new(i, 0)?, Some(CellInput::Number(i as f64)))?;
        s.set(Address::new(i, 1)?, Some(CellInput::Number(i as f64)))?;
        s.set(Address::new(i, 2)?, Some(CellInput::Number(1.)))?;
    }
    let grid = book(&[s.clone()])?;
    let mut p = Pivot::from_sheet(&s, Rect::new(0, 0, rows, 2)?, vec![0], 2, Summary::Sum)?;
    p.column_field = Some(1);
    let report = p.refresh(&grid)?;
    assert_eq!(report.grand_total, Scalar::Number(rows as f64));
    assert_eq!(report.columns, rows + 2);
    assert!(
        report
            .cells
            .iter()
            .map(|r| r.nonempty().count())
            .sum::<usize>()
            < (rows * 7) as usize
    );
    Ok(())
}

#[test]
fn drill_through_subtotals_and_grand_totals_preserve_source_fields_ids_and_slicers() -> Result<()> {
    use wenlan_calc::formula::AxisKind;
    let mut s = sheet(1, "销售明细")?;
    values(
        &mut s,
        &[
            &["区域", "城市", "季度", "销售", "人员", "合同编号"],
            &["东部", "上海", "Q1", "=10+2", "甲", "合同A"],
            &["东部", "苏州", "Q1", "0", "甲", "合同B"],
            &["东部", "上海", "Q2", "20", "甲", "合同C"],
            &["东部", "上海", "Q1", "50", "乙", "合同D"],
            &["西部", "成都", "Q1", "18", "甲", "合同E"],
        ],
    )?;
    let mut grid = book(&[s.clone()])?;
    let mut pivot = Pivot::from_sheet(&s, Rect::new(0, 0, 5, 5)?, vec![0, 1], 3, Summary::Sum)?;
    pivot.column_field = Some(2);
    pivot.slicers = vec![Slicer {
        field: 4,
        selected: Some(vec![Member::Text("甲".into())]),
    }];
    let find_subtotal = |report: &wenlan_calc::pivot::PivotReport| {
        report
            .cells
            .iter()
            .position(|r| r[0] == Scalar::Text("东部 汇总".into()))
            .unwrap()
    };
    let report = pivot.refresh(&grid)?;
    assert!(report.drill_target(0, 2).is_none());
    let subtotal = find_subtotal(&report);
    assert!(report.drill_target(subtotal, 0).is_none());
    let target = report.drill_target(subtotal, 2).unwrap();
    assert_eq!(target.row_path, [Member::Text("东部".into())]);
    assert_eq!(target.column, Some(Member::Text("Q1".into())));
    let first = report.drill_through(&grid, subtotal, 2, 0, 1)?;
    assert_eq!(
        first
            .fields
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["区域", "城市", "季度", "销售", "人员", "合同编号"]
    );
    assert_eq!(first.fields[5].id, grid.ids_at(s.id, 0, 5).unwrap().1);
    assert_eq!(first.rows.len(), 1);
    assert_eq!(first.rows[0].values[3], Scalar::Number(12.));
    assert_eq!(first.rows[0].values[5], Scalar::Text("合同A".into()));
    assert_eq!(first.rows[0].id, grid.ids_at(s.id, 1, 0).unwrap().0);
    let last = report.drill_through(&grid, subtotal, 2, first.next_offset.unwrap(), 1)?;
    assert_eq!(last.rows[0].values[3], Scalar::Number(0.));
    assert_eq!(last.rows[0].values[5], Scalar::Text("合同B".into()));
    assert_eq!(last.next_offset, None);
    let grand = report.drill_through(
        &grid,
        report.cells.len() - 1,
        report.columns as usize - 1,
        0,
        20,
    )?;
    assert_eq!(grand.rows.len(), 4);
    assert!(
        report
            .drill_through_cancellable(&grid, subtotal, 2, 0, 1, || true)
            .is_err()
    );
    grid.insert_axis(s.id, AxisKind::Row, 1, 1, AxisRunId::from_u128(481)?, &[])?;
    grid.insert_axis(
        s.id,
        AxisKind::Column,
        2,
        1,
        AxisRunId::from_u128(482)?,
        &[],
    )?;
    let moved = pivot.refresh(&grid)?;
    let detail = moved.drill_through(&grid, find_subtotal(&moved), 2, 0, 1)?;
    assert_eq!(detail.fields, first.fields);
    assert_eq!(detail.rows[0].id, first.rows[0].id);
    assert_eq!(detail.rows[0].rank, 2);
    Ok(())
}

#[test]
fn drawing_two_cell_anchor_is_independent_of_cross_sheet_series_and_migrates_v1() -> Result<()> {
    use wenlan_calc::formula::AxisKind;
    use wenlan_model::sheet::PinRole;
    let mut src = sheet(1, "数据")?;
    let host = sheet(2, "图表")?;
    values(
        &mut src,
        &[&["城市", "销售"], &["武汉", "20"], &["杭州", "30"]],
    )?;
    let mut chart = Chart::new(&src, Rect::new(0, 0, 2, 1)?, Kind::Column)?;
    let mut old = chart.clone();
    old.placement = None;
    let mut legacy = old.encode()?;
    assert_eq!(legacy.pop(), Some(0));
    legacy[4] = 1;
    let decoded = Chart::decode(&legacy)?;
    assert_eq!(
        decoded.placement_on(&src)?.resolve(&src)?,
        Rect::new(1, 2, 16, 10)?
    );
    chart.place(&host, Rect::new(3, 4, 8, 9)?, (123, 456), (789, 1000))?;
    let chart = Chart::decode(&chart.encode()?)?;
    let mut grid = book(&[src.clone(), host.clone()])?;
    grid.insert_axis(
        host.id,
        AxisKind::Row,
        2,
        2,
        AxisRunId::from_u128(511)?,
        &[],
    )?;
    grid.insert_axis(
        src.id,
        AxisKind::Column,
        0,
        1,
        AxisRunId::from_u128(512)?,
        &[],
    )?;
    let model = grid.to_model()?;
    let src = &model.sheets[0];
    let host = &model.sheets[1];
    assert_eq!(chart.area.resolve(src), Some(Rect::new(0, 1, 2, 2)?));
    assert!(chart.placement_on(src).is_err());
    let placed = chart.placement_on(host)?;
    assert_eq!(placed.resolve(host)?, Rect::new(5, 4, 10, 9)?);
    assert_eq!(placed.from_offset_emu, (123, 456));
    assert_eq!(placed.to_offset_emu, (789, 1000));
    let pins = chart.pins(host)?;
    assert_eq!(pins.len(), 4);
    assert!(
        pins.iter()
            .all(|p| p.role == PinRole::Anchor && p.slice.count == 1)
    );
    assert!(chart.pins(src)?.iter().all(|p| p.role == PinRole::Chart));
    let mut cache = ChartCache::default();
    cache.refresh(&chart, src, &grid, grid.revision(), None, true)?;
    assert_eq!(
        cache.series[0].values.values().copied().collect::<Vec<_>>(),
        [20., 30.]
    );
    Ok(())
}
