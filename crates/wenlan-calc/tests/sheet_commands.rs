use wenlan_calc::{
    edit::{WorksheetEditor, write_delimited},
    formula::AxisKind,
    rules::Rule,
    style::*,
    *,
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{Address, CellInput, MAX_COLUMNS, MAX_ROWS, Sheet, Workbook},
};

fn run(n: u128) -> AxisRunId {
    AxisRunId::from_u128(n).unwrap()
}
fn fixture() -> (WorksheetEditor, SheetId) {
    let id = SheetId::from_u128(1).unwrap();
    let s = Sheet::new(id, "工作表1", run(2), run(3)).unwrap();
    (WorksheetEditor::new(&Workbook::new(s)).unwrap(), id)
}
fn rect(t: u32, l: u32, b: u32, r: u32) -> Rect {
    Rect::new(t, l, b, r).unwrap()
}
fn formula(s: &str) -> Option<CellInput> {
    Some(CellInput::Formula(s.into()))
}
#[test]
fn rectangular_paste_moves_relative_refs_and_explicit_styles_then_fill_keeps_formats() {
    let (mut e, id) = fixture();
    e.write(
        id,
        vec![
            (0, 0, Some(CellInput::Number(3.))),
            (0, 1, formula("=A1+$A$1")),
            (1, 0, Some(CellInput::Number(4.))),
            (1, 1, formula("=A2")),
        ],
    )
    .unwrap();
    for r in 0..2 {
        for c in 0..2 {
            let (row, col) = e.book().ids_at(id, r, c).unwrap();
            e.styles.set(
                id,
                row,
                col,
                CellStyle {
                    bold: Some(true),
                    fill: Some([0xfe, 0xed, 0xac]),
                    number: Some(NumberFormat::Number),
                    ..Default::default()
                },
            );
        }
    }
    e.copy_rectangle(id, rect(0, 0, 1, 1), 3, 2).unwrap();
    assert_eq!(e.book().cell_input(id, 3, 3), formula("=C4+$A$1"));
    assert_eq!(e.book().cell_input(id, 4, 3), formula("=C5"));
    let (row, col) = e.book().ids_at(id, 3, 2).unwrap();
    let s = e.styles.local(id, row, col).unwrap();
    assert_eq!(s.fill, Some([0xfe, 0xed, 0xac]));
    assert_eq!(s.bold, Some(true));
    let (row, col) = e.book().ids_at(id, 4, 3).unwrap();
    assert_eq!(
        e.styles.local(id, row, col).unwrap().number,
        Some(NumberFormat::Number)
    );
    e.write(id, vec![(1, 0, formula("=$A1+$B$1"))]).unwrap();
    let (row, col) = e.book().ids_at(id, 1, 0).unwrap();
    e.styles.set(
        id,
        row,
        col,
        CellStyle {
            number: Some(NumberFormat::Percent),
            ..Default::default()
        },
    );
    e.copy_rectangle(id, rect(1, 0, 1, 0), 1, 1).unwrap();
    assert_eq!(e.book().cell_input(id, 1, 1), formula("=$A1+$B$1"));
    e.copy_rectangle(id, rect(1, 1, 1, 1), 2, 1).unwrap();
    assert_eq!(e.book().cell_input(id, 2, 1), formula("=$A2+$B$1"));
    let (r, c) = e.book().ids_at(id, 2, 1).unwrap();
    assert_eq!(
        e.styles.local(id, r, c).unwrap().number,
        Some(NumberFormat::Percent)
    );
    assert_eq!(NumberFormat::Percent.format(0.45), "45.00%");
    assert_eq!(NumberFormat::PercentWhole.format(0.45), "45%");
}
#[test]
fn borders_apply_only_to_displayed_rows_and_format_numbers() {
    let (e, id) = fixture();
    let mut styles = Styles::default();
    for r in [0, 2] {
        for c in 0..3 {
            let (row, col) = e.book().ids_at(id, r, c).unwrap();
            styles.set(
                id,
                row,
                col,
                CellStyle {
                    vertical: Some(Vertical::Top),
                    underline: Some(Underline::Double),
                    strike: Some(true),
                    number: Some(NumberFormat::GroupedDecimal),
                    ..Default::default()
                },
            );
        }
    }
    styles
        .borders(e.book(), id, &[0, 2], 0, 2, BorderMode::Outline)
        .unwrap();
    let pos = |r, c| e.book().ids_at(id, r, c).unwrap();
    let (r, c) = pos(0, 0);
    let style = styles.local(id, r, c).unwrap();
    assert_eq!(
        style
            .borders
            .as_ref()
            .unwrap()
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [Side::Left, Side::Top]
    );
    assert_eq!(style.borders.as_ref().unwrap()[&Side::Left], Border::Thin);
    assert_eq!(style.underline, Some(Underline::Double));
    assert_eq!(style.strike, Some(true));
    assert_eq!(style.vertical, Some(Vertical::Top));
    assert_eq!(style.number, Some(NumberFormat::GroupedDecimal));
    let (r, c) = pos(1, 1);
    assert!(styles.local(id, r, c).is_none());
    let (r, c) = pos(2, 1);
    assert_eq!(
        styles
            .local(id, r, c)
            .unwrap()
            .borders
            .as_ref()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        styles.local(id, r, c).unwrap().borders.as_ref().unwrap()[&Side::Bottom],
        Border::Thin
    );
    styles
        .borders(e.book(), id, &[2], 1, 1, BorderMode::All)
        .unwrap();
    assert_eq!(
        styles
            .local(id, r, c)
            .unwrap()
            .borders
            .as_ref()
            .unwrap()
            .len(),
        4
    );
    styles
        .borders(e.book(), id, &[2], 1, 1, BorderMode::None)
        .unwrap();
    assert!(styles.local(id, r, c).unwrap().borders.is_none());
    assert_eq!(NumberFormat::GroupedDecimal.format(12345.678), "12,345.68");
    assert_eq!(NumberFormat::Scientific.format(0.00341), "3.41E-03");
}
#[test]
fn inherited_blank_defaults_do_not_block_tail_but_local_styles_merges_notes_and_anchors_do() {
    for kind in [AxisKind::Row, AxisKind::Column] {
        let (mut e, id) = fixture();
        let (r, c) = e.book().ids_at(id, MAX_ROWS - 1, MAX_COLUMNS - 1).unwrap();
        let s = CellStyle {
            bold: Some(true),
            ..Default::default()
        };
        e.styles.set_row_default(id, r, s.clone());
        e.styles.set_column_default(id, c, s.clone());
        assert!(e.styles.protected_rects(e.book(), id).is_empty());
        let mut edit = e.insert_axis(id, kind, 2, 1, run(4)).unwrap();
        e.undo_axis(&mut edit).unwrap();
        e.styles.set(id, r, c, s);
        assert!(e.insert_axis(id, kind, 2, 1, run(5)).is_err());
        assert_eq!(
            e.book().ids_at(id, MAX_ROWS - 1, MAX_COLUMNS - 1),
            Some((r, c))
        );
        for rule in [
            Rule::Merge,
            Rule::Note {
                author: "李".into(),
                text: "检查".into(),
            },
            Rule::Anchor {
                label: "图表".into(),
            },
        ] {
            let (mut e, id) = fixture();
            let top = if rule == Rule::Merge {
                MAX_ROWS - 2
            } else {
                MAX_ROWS - 1
            };
            e.apply_rule(
                id,
                rect(top, MAX_COLUMNS - 1, MAX_ROWS - 1, MAX_COLUMNS - 1),
                rule,
            )
            .unwrap();
            assert!(e.insert_axis(id, kind, 0, 1, run(4)).is_err());
        }
    }
}

#[test]
fn visible_chart_anchor_blocks_tail_eviction_until_removed() {
    use wenlan_calc::chart::{Chart, Kind};
    use wenlan_model::id::SheetObjectId;
    let (mut e, id) = fixture();
    let model = e.book().to_model().unwrap();
    let sheet = &model.sheets[0];
    let mut chart = Chart::new(sheet, rect(0, 0, 5, 1), Kind::Line).unwrap();
    chart
        .place(
            sheet,
            rect(MAX_ROWS - 8, 4, MAX_ROWS - 1, 9),
            (0, 0),
            (0, 0),
        )
        .unwrap();
    let key = SheetObjectId::from_u128(42).unwrap();
    let mut bytes = Vec::new();
    wenlan_model::encode(&key, &mut bytes).unwrap();
    let restored = wenlan_model::decode(&bytes[..]).unwrap();
    assert_eq!(key, restored);
    e.set_chart(restored, chart).unwrap();
    assert!(e.insert_axis(id, AxisKind::Row, 1, 1, run(6)).is_err());
    assert!(e.remove_chart(key).is_some());
    e.insert_axis(id, AxisKind::Row, 1, 1, run(6)).unwrap();
}
#[test]
fn full_column_validation_moves_while_implicit_blank_tail_is_evicted_and_undo_restores_entries() {
    let (mut e, id) = fixture();
    for (a, labels) in [
        (rect(1, 0, MAX_ROWS - 1, 0), ["甲", "乙"]),
        (rect(3, 0, 5, 0), ["通过", "复核"]),
    ] {
        e.apply_rule(
            id,
            a,
            Rule::List {
                choices: labels.map(str::to_owned).to_vec(),
                allow_blank: true,
            },
        )
        .unwrap();
    }
    let input = Some(CellInput::Text("甲".into()));
    assert!(
        e.write(
            id,
            vec![(1, 0, input), (2, 0, Some(CellInput::Text("出错".into())))]
        )
        .is_err()
    );
    assert_eq!(e.book().cell_input(id, 1, 0), None);
    let mut edit = e.insert_axis(id, AxisKind::Row, 3, 1, run(4)).unwrap();
    let areas = |e: &WorksheetEditor| {
        let m = e.book().to_model().unwrap();
        e.rules(id)
            .unwrap()
            .entries()
            .iter()
            .map(|v| v.endpoints.resolve(&m.sheets[0]).unwrap())
            .collect::<Vec<_>>()
    };
    assert!(areas(&e).contains(&rect(4, 0, 6, 0)));
    assert!(areas(&e).contains(&rect(7, 0, MAX_ROWS - 1, 0)));
    e.undo_axis(&mut edit).unwrap();
    assert_eq!(
        areas(&e),
        [
            rect(1, 0, 2, 0),
            rect(6, 0, MAX_ROWS - 1, 0),
            rect(3, 0, 5, 0)
        ]
    );
    e.redo_axis(&mut edit).unwrap();
    assert!(areas(&e).contains(&rect(4, 0, 6, 0)));
}
#[test]
fn csv_tsv_escaped_text_trailing_fields_and_formula_results() {
    let rows = vec![
        vec!["事项", "费用", "说明"],
        vec!["包含,逗号", "3", "\"quoted\"\r\nnext"],
        vec!["乙", "0", ""],
    ]
    .into_iter()
    .map(|v| v.into_iter().map(str::to_owned).collect())
    .collect::<Vec<_>>();
    for d in [',', '\t'] {
        let s = delimited::encode(&rows, d).unwrap();
        assert_eq!(
            delimited::decode(&format!("\u{feff}{s}"), d, 10, 10).unwrap(),
            rows
        );
    }
    assert!(delimited::decode("\"unterminated", ',', 10, 10).is_err());
    let (mut e, id) = fixture();
    e.write(
        id,
        vec![
            (0, 0, Some(CellInput::Text("项目".into()))),
            (0, 1, Some(CellInput::Text("金额".into()))),
            (1, 0, Some(CellInput::Text("甲".into()))),
            (1, 1, Some(CellInput::Number(12.))),
            (2, 0, Some(CellInput::Text("乙".into()))),
            (2, 1, formula("=B2*2")),
        ],
    )
    .unwrap();
    e.recalculate();
    let mut bytes = Vec::new();
    write_delimited(e.book(), id, rect(0, 0, 2, 1), ',', &mut bytes).unwrap();
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        "项目,金额\r\n甲,12\r\n乙,24"
    );
    assert_eq!(Address::new(99, 26).unwrap().to_string(), "AA100");
    assert_eq!("HX200".parse::<Address>().unwrap().column(), 231);
}
#[test]
fn leading_zero_text_and_referenced_sum_survive_native_workspace_roundtrip() {
    let (mut editor, id) = fixture();
    editor
        .write(
            id,
            vec![
                (0, 0, Some(CellInput::Text("001".into()))),
                (0, 1, Some(CellInput::Number(3.))),
                (1, 1, Some(CellInput::Number(14.))),
            ],
        )
        .unwrap();
    let mut model = editor.book().to_model().unwrap();
    let report = SheetId::from_u128(4).unwrap();
    let mut sheet = Sheet::new(report, "汇总", run(5), run(6)).unwrap();
    sheet
        .set(Address::new(0, 0).unwrap(), formula("=SUM(工作表1!B1:B2)"))
        .unwrap();
    model.sheets.push(sheet);
    let mut bytes = vec![];
    wenlan_model::encode(&model, &mut bytes).unwrap();
    let rebuilt: Workbook = wenlan_model::decode(&bytes[..]).unwrap();
    let mut reopened = FormulaBook::from_model(&rebuilt).unwrap();
    reopened.recalculate();
    assert_eq!(reopened.cell(id, 0, 0), Scalar::Text("001".into()));
    assert_eq!(reopened.cell(report, 0, 0), Scalar::Number(17.));
    assert_eq!(reopened.sheet_ids(), [id, report]);
}

#[test]
fn merged_title_style_authored_width_and_height_follow_stable_ids() {
    let (mut e, id) = fixture();
    let range = rect(1, 1, 3, 3);
    e.set_column_width(id, 1, 24.5, 7).unwrap();
    e.set_row_height(id, 1, 44.).unwrap();
    e.freeze_header(id, true).unwrap();
    let (row, col) = e.book().ids_at(id, 1, 1).unwrap();
    let style = CellStyle {
        bold: Some(true),
        italic: Some(true),
        font: Some("宋体".into()),
        size: Some(18.),
        color: Some([0x22, 0x44, 0x66]),
        fill: Some([0xdd, 0xff, 0xff]),
        horizontal: Some(Horizontal::Center),
        ..Default::default()
    };
    e.styles.set(id, row, col, style.clone());
    e.write(
        id,
        vec![
            (1, 1, Some(CellInput::Text("标题".into()))),
            (1, 2, Some(CellInput::Text("保留".into()))),
        ],
    )
    .unwrap();
    assert!(e.apply_rule(id, range, Rule::Merge).is_err());
    e.write(id, vec![(1, 2, None)]).unwrap();
    e.apply_rule(id, range, Rule::Merge).unwrap();
    assert!(e.apply_rule(id, range, Rule::Merge).is_err());
    assert!(
        e.write(id, vec![(2, 3, Some(CellInput::Text("隐藏的值".into())))])
            .is_err()
    );
    e.insert_axis(id, AxisKind::Row, 0, 1, run(4)).unwrap();
    let m = e.book().to_model().unwrap();
    assert_eq!(
        e.rules(id).unwrap().entries()[0]
            .endpoints
            .resolve(&m.sheets[0]),
        Some(rect(2, 1, 4, 3))
    );
    assert_eq!(e.book().address_of(id, row, col), Some((2, 1)));
    assert_eq!(e.styles.local(id, row, col), Some(&style));
    let dimensions = e.dimensions(id).unwrap();
    assert_eq!(dimensions.widths[&col], 24.5);
    assert_eq!(dimensions.heights[&row], 44.);
    assert!(dimensions.freeze_header);
    assert_eq!(
        SheetDimensions::decode(&dimensions.encode().unwrap()).unwrap(),
        *dimensions
    );
    let (r8, c8) = e.book().ids_at(id, 7, 7).unwrap();
    let authored = CellStyle {
        fill: Some([0x11, 0x22, 0x33]),
        number: Some(NumberFormat::Percent),
        ..Default::default()
    };
    e.styles.set(id, r8, c8, authored.clone());
    for (key, v) in e.styles.definitions(id) {
        assert_eq!(key.pins().len(), 2);
        assert_eq!(CellStyle::decode(&v.encode().unwrap()).unwrap(), *v);
    }
    let (rows, cols) = (e.book().rows(id).unwrap(), e.book().columns(id).unwrap());
    assert_eq!(rows.pixel_at(3).unwrap() - rows.pixel_at(2).unwrap(), 59);
    assert_eq!(cols.pixel_at(2).unwrap() - cols.pixel_at(1).unwrap(), 171);
}
