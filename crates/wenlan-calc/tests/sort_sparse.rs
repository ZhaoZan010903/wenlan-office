use wenlan_calc::{
    FormulaBook, GridRead, Rect, Scalar,
    formula::AxisKind,
    sort::{SortKey, row_order, sort_rect, sort_rows, sorted_rows},
    style::{CellStyle, Styles},
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{CellInput, MAX_COLUMNS, MAX_ROWS, Sheet, Workbook},
};

fn fixture() -> (FormulaBook, SheetId) {
    let id = SheetId::from_u128(1).unwrap();
    let sheet = Sheet::new(
        id,
        "预算",
        AxisRunId::from_u128(2).unwrap(),
        AxisRunId::from_u128(3).unwrap(),
    )
    .unwrap();
    let mut b = FormulaBook::from_model(&Workbook::new(sheet)).unwrap();
    let number = CellInput::Number;
    let data = [
        (43, 0, number(1.)),
        (89, 0, number(5.)),
        (89, 1, number(2.)),
        (17, 1, number(4.)),
        (500000, 0, CellInput::Formula("=C500001".into())),
        (500000, 2, number(5.)),
        (500000, 1, number(6.)),
        (999999, 0, number(5.)),
        (999999, 1, number(6.)),
        (6, 2, number(3.)),
        (MAX_ROWS - 1, 2, number(7.)),
    ];
    b.set_cells_atomic(
        id,
        data.into_iter().map(|(r, c, v)| (r, c, Some(v))).collect(),
    )
    .unwrap();
    (b, id)
}
fn keys() -> [SortKey; 2] {
    [
        SortKey {
            column: 0,
            descending: false,
        },
        SortKey {
            column: 1,
            descending: true,
        },
    ]
}
fn area() -> Rect {
    Rect::new(0, 0, MAX_ROWS - 1, 1).unwrap()
}
#[test]
fn million_row_whole_sort_preserves_ids_blank_order_row_dimensions_and_dependent_formula() {
    let (mut b, id) = fixture();
    let sorted = [43, 500000, 999999, 89, 17, 0, 1, 2, 3, 4, 5, 6];
    let old = sorted.map(|r| b.ids_at(id, r, 0).unwrap().0);
    b.set_cell(id, 3, 3, Some(CellInput::Formula("=C500001".into())))
        .unwrap();
    b.resize(id, AxisKind::Row, 500000, 1, 75).unwrap();
    b.set_hidden(id, AxisKind::Row, 999999, 1, true).unwrap();
    let all = Rect::new(0, 0, MAX_ROWS - 1, MAX_COLUMNS - 1).unwrap();
    sort_rows(&mut b, id, all, &keys()).unwrap();
    for (dest, expected) in old.into_iter().enumerate() {
        assert_eq!(b.ids_at(id, dest as u32, 0).unwrap().0, expected);
    }
    let axis = b.rows(id).unwrap();
    assert_eq!(axis.pixel_at(2).unwrap() - axis.pixel_at(1).unwrap(), 75);
    assert_eq!(axis.pixel_at(3), axis.pixel_at(2));
    assert!(
        axis.segment_count() <= 12,
        "implicit rows are persisted as intervals"
    );
    assert_eq!(
        b.cell_input(id, 8, 3),
        Some(CellInput::Formula("=C2".into()))
    );
    assert_eq!(b.cell(id, 8, 3), Scalar::Number(5.));
    assert_eq!(b.cell(id, MAX_ROWS - 1, 2), Scalar::Number(7.));
    assert_eq!(b.cell(id, 11, 2), Scalar::Number(3.));
}
#[test]
fn million_row_rectangle_moves_only_selected_inputs_and_styles_and_translates_formulas() {
    let (mut b, id) = fixture();
    let mut styles = Styles::default();
    let ids = |b: &FormulaBook, r, c| b.ids_at(id, r, c).unwrap();
    let row0 = ids(&b, 0, 0).0;
    let far = ids(&b, 500000, 1);
    let plain = ids(&b, 6, 1);
    let outside = ids(&b, 500000, 2);
    let bold = CellStyle {
        bold: Some(true),
        ..Default::default()
    };
    let italic = CellStyle {
        italic: Some(true),
        ..Default::default()
    };
    styles.set(id, far.0, far.1, bold.clone());
    styles.set(id, plain.0, plain.1, italic.clone());
    styles.set(id, outside.0, outside.1, italic.clone());
    styles.set_row_default(id, row0, bold.clone());
    sort_rect(&mut b, &mut styles, id, area(), &keys()).unwrap();
    assert_eq!(ids(&b, 0, 0).0, row0);
    assert_eq!(
        b.cell_input(id, 1, 0),
        Some(CellInput::Formula("=C2".into()))
    );
    assert_eq!(b.cell(id, 1, 0), Scalar::Number(0.));
    assert_eq!(b.cell(id, 500000, 2), Scalar::Number(5.));
    let a = ids(&b, 1, 1);
    assert_eq!(styles.local(id, a.0, a.1), Some(&bold));
    let a = ids(&b, 11, 1);
    assert_eq!(styles.local(id, a.0, a.1), Some(&italic));
    assert_eq!(styles.local(id, far.0, far.1), None);
    assert_eq!(styles.local(id, plain.0, plain.1), None);
    assert_eq!(styles.local(id, outside.0, outside.1), Some(&italic));
    assert_eq!(styles.resolved(id, row0, far.1), bold);
    assert_eq!(styles.definitions(id).count(), 4);
    assert_eq!(b.input_positions(id, area()).len(), 8);
}
#[test]
fn working_permutation_storage_scales_with_keyed_rows_not_logical_height() {
    let (mut b, id) = fixture();
    b.recalculate();
    let order = row_order(&b, id, area(), &keys()).unwrap();
    assert!(order.source_spans().len() <= 11);
    assert!(order.buffer_bytes() <= 512);
    println!(
        "{} logical rows, 5 keyed rows: {} source runs, {} bytes of permutation buffers",
        MAX_ROWS,
        order.source_spans().len(),
        order.buffer_bytes()
    );
    assert_eq!(
        order
            .source_spans()
            .iter()
            .map(|r| r.end - r.start)
            .sum::<u32>(),
        MAX_ROWS
    );
    assert_eq!(order.destination(500000), Some(1));
    assert_eq!(order.destination(6), Some(11));
    assert_eq!(order.destination(MAX_ROWS), None);
    let small = Rect::new(10, 0, 299, 1).unwrap();
    let mut expected = vec![43, 89, 17];
    expected.extend((10..=299).filter(|r| ![43, 89, 17].contains(r)));
    assert_eq!(sorted_rows(&b, id, small, &keys()).unwrap(), expected);
    let empty = Rect::new(0, 12, MAX_ROWS - 1, 12).unwrap();
    let plan = row_order(
        &b,
        id,
        empty,
        &[SortKey {
            column: 12,
            descending: true,
        }],
    )
    .unwrap();
    assert_eq!(plan.source_spans(), &[0..MAX_ROWS]);
    assert_eq!(plan.destination(MAX_ROWS - 1), Some(MAX_ROWS - 1));
}
