use super::*;
use wenlan_calc::GridRead;
fn setup() -> io::Result<(Book, Vec<u8>)> {
    let mut s = Worksheet::new(
        SheetId::from_u128(17).map_err(invalid)?,
        "预算",
        "xl/worksheets/sheet1.xml",
    );
    for (i, row) in [
        ["项目", "预算", "实际"],
        ["甲", "20", "15"],
        ["乙", "10", "13"],
        ["甲", "20", "12"],
        ["丙", "30", "17"],
    ]
    .iter()
    .enumerate()
    {
        for (j, x) in row.iter().enumerate() {
            s.cells.insert((i as u32, j as u32), parsed(x));
        }
    }
    let mut bytes = vec![];
    Spreadsheet::new(s).write(&mut bytes)?;
    Ok((Book::read(&bytes, false)?, bytes))
}
fn select(b: &mut Book, a: Pos, z: Pos) {
    b.select(a, false, false);
    b.select(z, true, false);
}
fn form(b: &mut Book, t: Tool, edits: &[(usize, &str)]) -> io::Result<()> {
    b.work(WorkAction::Open(t))?;
    for &(n, v) in edits {
        b.event(SheetEvent::Field(n, v.into()))?;
    }
    b.event(SheetEvent::ApplyTool)?;
    Ok(())
}
#[test]
fn duplicated_sheet_owns_distinct_tables_charts_and_spark_formulas_after_redo() -> io::Result<()> {
    let (mut b, src) = setup()?;
    select(&mut b, (0, 0), (4, 2));
    b.work(WorkAction::Table)?;
    b.work(WorkAction::Chart(ChartKind::Bar))?;
    form(
        &mut b,
        Tool::Spark(SparklineKind::Line),
        &[(0, "B2:C5"), (1, "D2:D5")],
    )?;
    let first_id = b.sheet().id;
    b.work(WorkAction::Duplicate)?;
    let copy_id = b.sheet().id;
    assert_ne!(first_id, copy_id);
    assert!(b.undo(false));
    assert_eq!(b.sheet_count(), 1);
    assert!(b.undo(true));
    assert_eq!(b.sheet().id, copy_id);
    let reopened = Book::read(&b.bytes(&src)?, false)?;
    let s = &reopened.data.book.sheets;
    assert_ne!(s[0].tables[0].part, s[1].tables[0].part);
    assert_ne!(s[0].tables[0].name, s[1].tables[0].name);
    assert_eq!(
        s[1].sparklines[&(1, 3)].source,
        format!("'{}'!B2:C2", s[1].name)
    );
    let chart = reopened
        .data
        .book
        .objects
        .charts
        .iter()
        .find(|chart| chart.sheet == s[1].id)
        .unwrap();
    assert_eq!(
        chart.series[0].value_ref,
        format!("'{}'!$B$2:$B$5", s[1].name)
    );
    Ok(())
}
#[test]
fn chart_native_anchor_multiseries_live_undo_and_reopen() -> io::Result<()> {
    let (mut b, src) = setup()?;
    select(&mut b, (0, 0), (4, 2));
    b.work(WorkAction::Chart(ChartKind::Line))?;
    let anchor = Anchor::TwoCell {
        from: Marker {
            col_offset: 9525,
            ..Marker::cell(2, 5)
        },
        to: Marker::cell(13, 9),
    };
    b.event(SheetEvent::ChartAnchor(0, anchor))?;
    b.select((1, 1), false, false);
    b.write("84")?;
    let mut pkg = Package::open(Cursor::new(b.bytes(&src)?), Default::default())?;
    assert!(pkg.names().any(|s| s.starts_with("xl/charts/chart")));
    assert!(pkg.names().any(|s| s.starts_with("xl/drawings/drawing")));
    let saved = Spreadsheet::read(&mut pkg)?;
    let c = &saved.objects.charts[0];
    assert_eq!(c.anchor, anchor);
    assert_eq!(c.series.len(), 2);
    assert_eq!(c.series[0].values[&0], 84.);
    assert_eq!(c.series[0].categories[&1], "乙");
    assert!(b.undo(false));
    assert!(b.undo(false));
    assert_ne!(b.data.book.objects.charts[0].anchor, anchor);
    assert!(b.undo(false));
    assert!(b.data.book.objects.charts.is_empty());
    Ok(())
}
#[test]
fn line_and_column_spark_groups_roundtrip_and_undo() -> io::Result<()> {
    let (mut b, src) = setup()?;
    form(
        &mut b,
        Tool::Spark(SparklineKind::Line),
        &[(0, "B2:C5"), (1, "D2:D5")],
    )?;
    form(
        &mut b,
        Tool::Spark(SparklineKind::Column),
        &[(0, "B2:B5"), (1, "E2")],
    )?;
    assert_eq!(b.sheet().sparklines.len(), 5);
    let out = b.bytes(&src)?;
    let mut p = Package::open(Cursor::new(&out), Default::default())?;
    let xml = String::from_utf8(p.bytes("xl/worksheets/sheet1.xml")?).map_err(invalid)?;
    assert!(xml.contains("x14:sparklineGroup") && xml.contains("<xm:sqref>E2</xm:sqref>"));
    let saved = Book::read(&out, false)?;
    assert_eq!(saved.sheet().sparklines[&(3, 3)].source, "'预算'!B4:C4");
    assert_eq!(
        saved.sheet().sparklines[&(1, 4)].kind,
        SparklineKind::Column
    );
    assert!(b.undo(false));
    assert_eq!(b.sheet().sparklines.len(), 4);
    assert!(
        form(
            &mut b,
            Tool::Spark(SparklineKind::Line),
            &[(0, "B2:C5"), (1, "F1:F2")]
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn filter_search_multi_select_clear_keeps_manual_hidden_and_saves_native_rows() -> io::Result<()> {
    let (mut b, src) = setup()?;
    Arc::make_mut(&mut b.data).book.sheets[0]
        .rows
        .entry(4)
        .or_default()
        .hidden = true;
    // Row 2 is hidden by both the author and the new filter; row 5 is filter-only.
    Arc::make_mut(&mut b.data).book.sheets[0]
        .rows
        .entry(2)
        .or_default()
        .hidden = true;
    b.select((5, 0), false, false);
    b.write("乙")?;
    select(&mut b, (0, 0), (5, 2));
    b.work(WorkAction::AutoFilter)?;
    b.event(SheetEvent::OpenFilter(0))?;
    b.event(SheetEvent::Field(0, "乙".into()))?;
    b.event(SheetEvent::FilterAll)?;
    b.event(SheetEvent::FilterApply)?;
    assert!(b.sheet().rows[&2].hidden);
    assert!(b.sheet().rows[&4].hidden);
    let mut saved = Book::read(&b.bytes(&src)?, false)?;
    let f = saved.sheet().filter.as_ref().unwrap();
    assert_eq!(f.values[&0].len(), 2);
    assert!(saved.sheet().rows[&2].hidden);
    saved.event(SheetEvent::OpenFilter(0))?;
    saved.event(SheetEvent::FilterClear)?;
    assert!(saved.sheet().rows[&2].hidden);
    assert!(!saved.sheet().rows.get(&5).is_some_and(|r| r.hidden));
    assert!(saved.sheet().rows[&4].hidden);
    Ok(())
}
#[test]
fn split_and_deduplicate_single_undo_preserve_types_and_preflight_collisions() -> io::Result<()> {
    let (mut b, _) = setup()?;
    select(&mut b, (0, 0), (4, 2));
    form(&mut b, Tool::Deduplicate, &[(0, "A,B")])?;
    assert_eq!(b.sheet().cells[&(3, 0)].value.to_string(), "丙");
    assert!(!b.sheet().cells.contains_key(&(4, 0)));
    assert!(b.undo(false));
    assert_eq!(b.sheet().cells[&(4, 2)].value, Scalar::Number(17.));
    b.select((0, 4), false, false);
    b.write("001|乙|")?;
    form(&mut b, Tool::Split, &[(0, "|")])?;
    assert_eq!(b.sheet().cells[&(0, 4)].value, Scalar::Text("001".into()));
    assert_eq!(b.sheet().cells[&(0, 5)].value.to_string(), "乙");
    assert!(b.undo(false));
    assert_eq!(b.value(), "001|乙|");
    b.select((0, 5), false, false);
    b.write("保留")?;
    b.select((0, 4), false, false);
    assert!(form(&mut b, Tool::Split, &[(0, "|")]).is_err());
    assert_eq!(b.value(), "001|乙|");
    Ok(())
}
#[test]
fn sort_primary_and_secondary_with_header_moves_complete_records() -> io::Result<()> {
    let (mut b, _) = setup()?;
    select(&mut b, (0, 0), (4, 2));
    form(
        &mut b,
        Tool::Sort,
        &[(0, "B"), (1, "1"), (2, "C"), (3, "0"), (4, "1")],
    )?;
    assert_eq!(b.sheet().cells[&(0, 1)].value.to_string(), "预算");
    let cells = &b.sheet().cells;
    assert_eq!(
        [
            cells[&(1, 2)].value.to_string(),
            cells[&(2, 2)].value.to_string(),
            cells[&(3, 2)].value.to_string()
        ],
        ["13", "15", "12"]
    );
    assert!(b.undo(false));
    Ok(())
}
#[test]
fn comments_navigation_edit_delete_and_passwordless_protection_roundtrip() -> io::Result<()> {
    let (mut b, src) = setup()?;
    b.select((2, 1), false, false);
    form(&mut b, Tool::Note, &[(0, "核对😀")])?;
    b.select((1, 0), false, false);
    form(&mut b, Tool::Note, &[(0, "草稿")])?;
    form(&mut b, Tool::Note, &[(0, "已复核")])?;
    b.work(WorkAction::NextNote(true))?;
    assert_eq!(b.focus, (2, 1));
    b.work(WorkAction::DeleteNote)?;
    assert!(b.undo(false));
    b.work(WorkAction::Protect)?;
    assert!(b.write("损坏").is_err());
    assert!(b.command(SheetCmd::Bold).is_err());
    assert!(b.paste("改写").is_err());
    let protected = b.bytes(&src)?;
    let mut loaded = Book::read(&protected, false)?;
    assert_eq!(loaded.sheet().notes[&(1, 0)].text, "已复核");
    assert_eq!(loaded.sheet().protection, SheetProtection::Simple);
    assert!(loaded.write("新值").is_err());
    loaded.work(WorkAction::Protect)?;
    loaded.write("新值")?;
    let unlocked = Book::read(&loaded.bytes(&protected)?, false)?;
    assert_eq!(unlocked.sheet().protection, SheetProtection::Off);
    assert_eq!(unlocked.value(), "新值");
    Ok(())
}
#[test]
fn external_protection_cannot_be_removed_through_app() -> io::Result<()> {
    let (mut b, _) = setup()?;
    Arc::make_mut(&mut b.data).book.sheets[0].protection =
        SheetProtection::External(BTreeMap::from([
            ("sheet".into(), "1".into()),
            ("password".into(), "A53F".into()),
        ]));
    assert!(b.work(WorkAction::Protect).is_err());
    assert!(b.write("x").is_err());
    Ok(())
}
#[test]
fn theme_recolors_linked_and_keeps_rgb_and_fonts_unchanged_after_second_save() -> io::Result<()> {
    let (mut b, src) = setup()?;
    b.command(SheetCmd::Swatch {
        fill: true,
        color: StyleColor::Theme {
            slot: 4,
            tint_milli: 0,
            rgb: b.theme_slots[4],
        },
    })?;
    b.select((1, 0), false, false);
    b.command(SheetCmd::Swatch {
        fill: true,
        color: StyleColor::Rgb([1, 2, 3]),
    })?;
    b.work(WorkAction::Theme(1))?;
    let first = b.bytes(&src)?;
    let mut loaded = Book::read(&first, false)?;
    assert_eq!(loaded.theme_slots, WORKBOOK_THEME_PRESETS[1].slots);
    assert_eq!(loaded.focus_style().style.fill, Some(loaded.theme_slots[4]));
    loaded.work(WorkAction::Theme(2))?;
    let second = loaded.bytes(&first)?;
    let mut reopened = Book::read(&second, false)?;
    assert_eq!(reopened.theme_slots, WORKBOOK_THEME_PRESETS[2].slots);
    reopened.select((1, 0), false, false);
    assert_eq!(reopened.focus_style().style.fill, Some([1, 2, 3]));
    assert!(loaded.undo(false));
    assert_eq!(loaded.theme_slots, WORKBOOK_THEME_PRESETS[1].slots);
    Ok(())
}
#[test]
fn names_create_modify_and_delete_drive_calc_and_reopen() -> io::Result<()> {
    let (mut b, src) = setup()?;
    form(&mut b, Tool::Name, &[(0, "Budget"), (1, "'预算'!B2:B5")])?;
    b.select((0, 4), false, false);
    b.write("=SUM(Budget)")?;
    assert_eq!(b.data.calc.cell(b.sheet().id, 0, 4), Scalar::Number(80.));
    form(
        &mut b,
        Tool::Name,
        &[(0, "Budget"), (1, "'预算'!B2:B3"), (2, "Budget")],
    )?;
    let saved = Book::read(&b.bytes(&src)?, false)?;
    assert_eq!(
        saved.data.calc.cell(saved.sheet().id, 0, 4),
        Scalar::Number(30.)
    );
    form(&mut b, Tool::Name, &[(0, ""), (2, "Budget")])?;
    assert!(b.data.book.defined_names.is_empty());
    assert!(b.undo(false));
    assert_eq!(b.data.book.defined_names.len(), 1);
    Ok(())
}
#[test]
fn scoped_names_shadow_globals_and_the_picker_only_removes_the_chosen_definition() -> io::Result<()>
{
    let (mut b, src) = setup()?;
    form(&mut b, Tool::Name, &[(0, "LocalBudget"), (1, "'预算'!B2")])?;
    form(
        &mut b,
        Tool::Name,
        &[(0, "LocalBudget"), (1, "'预算'!C2"), (3, "工作表 · 预算")],
    )?;
    b.select((0, 4), false, false);
    b.write("=LocalBudget")?;
    assert_eq!(b.data.calc.cell(b.sheet().id, 0, 4), Scalar::Number(15.));
    let mut reopened = Book::read(&b.bytes(&src)?, false)?;
    reopened.work(WorkAction::Open(Tool::Name))?;
    let label = reopened
        .workspace
        .form
        .as_ref()
        .unwrap()
        .names
        .iter()
        .find(|(_, s, _, _)| s.is_some())
        .unwrap()
        .0
        .clone();
    reopened.event(SheetEvent::ChooseName(label))?;
    reopened.event(SheetEvent::DeleteName)?;
    assert_eq!(reopened.data.book.defined_names.len(), 1);
    assert_eq!(
        reopened.data.calc.cell(reopened.sheet().id, 0, 4),
        Scalar::Number(20.)
    );
    Ok(())
}
#[test]
fn list_numeric_validation_and_prompts_survive_reopen() -> io::Result<()> {
    let (mut b, src) = setup()?;
    b.select((1, 4), false, false);
    form(
        &mut b,
        Tool::Validation,
        &[(1, "甲,乙"), (3, "请选一个部门")],
    )?;
    assert!(b.write("丙").is_err());
    b.write("乙")?;
    b.select((2, 4), false, false);
    form(
        &mut b,
        Tool::Validation,
        &[(0, "数值"), (1, "1"), (2, "10"), (3, "含上下限")],
    )?;
    assert!(b.write("11").is_err());
    b.write("10")?;
    let s = Book::read(&b.bytes(&src)?, false)?;
    assert_eq!(s.sheet().validation_prompts["E2"], "请选一个部门");
    assert_eq!(s.sheet().validations.len(), 2);
    Ok(())
}
#[test]
fn paper_print_area_grid_and_headers_affect_the_export_display_list() -> io::Result<()> {
    let (mut b, src) = setup()?;
    select(&mut b, (1, 1), (2, 2));
    for a in [
        WorkAction::Paper(297, 420),
        WorkAction::Landscape(true),
        WorkAction::Margins(12, 19),
        WorkAction::PrintArea(true),
        WorkAction::Fit,
    ] {
        b.work(a)?;
    }
    let before = b.print_document()?;
    let saved = b.bytes(&src)?;
    let mut b = Book::read(&saved, false)?;
    assert_eq!(
        b.sheet().print.areas,
        [Area::new(1, 1, 2, 2).map_err(invalid)?]
    );
    assert!(b.sheet().print.landscape);
    assert_eq!(before.pages.len(), 1);
    b.work(WorkAction::PrintLines)?;
    b.work(WorkAction::PrintHeaders)?;
    let after = b.print_document()?;
    assert!(after.pages[0].display.items.len() > before.pages[0].display.items.len());
    assert!(after.pages[0].display.page.width > after.pages[0].display.page.height);
    let reopened = Book::read(&b.bytes(&saved)?, false)?;
    assert!(reopened.sheet().print.show_axis_headers && reopened.sheet().print_gridlines);
    Ok(())
}
#[test]
fn table_hyperlink_pivot_and_preset_paths_write_native_parts() -> io::Result<()> {
    let (mut b, src) = setup()?;
    select(&mut b, (0, 0), (4, 2));
    b.work(WorkAction::Table)?;
    b.select((0, 4), false, false);
    form(&mut b, Tool::Link, &[(0, "https://example.org/budget")])?;
    assert_eq!(b.value(), "https://example.org/budget");
    assert!(b.undo(false));
    assert!(b.sheet().hyperlinks.is_empty() && b.value().is_empty());
    assert!(b.undo(true));
    assert_eq!(b.value(), "https://example.org/budget");
    b.command(SheetCmd::Preset(0))?;
    let out = b.bytes(&src)?;
    let saved = Book::read(&out, false)?;
    assert_eq!(
        saved.sheet().tables[0].area,
        Area::new(0, 0, 4, 2).map_err(invalid)?
    );
    assert_eq!(
        saved.sheet().hyperlinks[&(0, 4)].target,
        "https://example.org/budget"
    );
    assert_ne!(saved.sheet().cells[&(0, 4)].style, 0);
    select(&mut b, (0, 0), (4, 2));
    form(&mut b, Tool::Pivot, &[(0, "A1:C5"), (1, "A"), (2, "B")])?;
    assert_eq!(b.sheet_count(), 2);
    let saved = Book::read(&b.bytes(&src)?, false)?;
    assert_eq!(saved.data.book.objects.pivots.len(), 1);
    assert!(b.undo(false));
    assert_eq!(b.sheet_count(), 1);
    Ok(())
}
