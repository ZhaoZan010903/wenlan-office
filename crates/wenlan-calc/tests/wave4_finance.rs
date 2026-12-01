use std::time::Instant;
use wenlan_calc::{
    FormulaBook, FormulaError as E, GridRead, Scalar as V, number_format::format_cell,
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{CellInput as I, Sheet, Workbook},
};
fn book() -> (FormulaBook, SheetId) {
    let s = SheetId::from_u128(1).unwrap();
    let sheet = Sheet::new(
        s,
        "财报",
        AxisRunId::from_u128(2).unwrap(),
        AxisRunId::from_u128(3).unwrap(),
    )
    .unwrap();
    (
        FormulaBook::from_excel_model(&Workbook::new(sheet)).unwrap(),
        s,
    )
}
#[test]
fn rectangles_spill_obstruction_and_downstream() {
    let (mut b, s) = book();
    let f = |s: &str| Some(I::Formula(s.into()));
    b.set_cells_atomic(
        s,
        vec![
            (0, 4, f("=SUM(A1:B3)")),
            (0, 0, f("=SEQUENCE(3,2,2,2)")),
            (1, 1, Some(I::Number(99.))),
        ],
    )
    .unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 0, 0), V::Error(E::Spill));
    b.set_cell(s, 1, 1, None).unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 2, 1), V::Number(12.));
    assert_eq!(b.cell(s, 0, 4), V::Number(42.));
    assert_eq!(b.spill_owner(s, 1, 0), Some((0, 0)));
    assert!(b.set_cell(s, 1, 0, Some(I::Number(4.))).is_err());
    b.set_cell(s, 0, 0, f("=SEQUENCE(2)")).unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 2, 1), V::Blank);
    assert_eq!(b.cell(s, 0, 4), V::Number(3.));
}
#[test]
fn array_composition_and_multi_column_lookup() {
    let (mut b, s) = book();
    let input = [3., 2., 3., 1.];
    for (r, v) in input.iter().enumerate() {
        b.set_cell(s, r as u32, 0, Some(I::Number(*v))).unwrap();
        b.set_cell(s, r as u32, 1, Some(I::Number(10. * v)))
            .unwrap();
    }
    for (col, formula) in [
        (3, "=SORT(UNIQUE(A1:A4))"),
        (5, "=FILTER(A1:B4,A1:A4>2)"),
        (8, "=SORTBY(A1:B4,B1:B4,-1)"),
        (11, "=XLOOKUP(2,A1:A4,A1:B4)"),
        (14, r#"=TEXTSPLIT("甲,乙|丙,丁",",","|")"#),
    ] {
        b.set_cell(s, 0, col, Some(I::Formula(formula.into())))
            .unwrap();
    }
    b.recalculate();
    for (r, c, n) in [(2, 3, 3.), (1, 6, 30.), (3, 9, 10.), (0, 12, 20.)] {
        assert_eq!(b.cell(s, r, c), V::Number(n));
    }
    assert_eq!(b.cell(s, 1, 15), V::Text("丁".into()));
}
#[test]
fn names_volatility_and_optional_cycle_iteration() {
    let (mut b, s) = book();
    b.set_defined_names(&[
        (None, "余额".into(), "'财报'!$A$1:$A$2".into()),
        (Some(s), "余额".into(), "'财报'!$A$2".into()),
    ]);
    for (r, v) in [2., 4.].into_iter().enumerate() {
        b.set_cell(s, r as u32, 0, Some(I::Number(v))).unwrap();
    }
    for (c, f) in [(1, "=SUM(余额)+A1"), (2, "=RAND()"), (3, "=(D1+10)/2")] {
        b.set_cell(s, 0, c, Some(I::Formula(f.into()))).unwrap();
    }
    b.recalculate();
    assert_eq!(b.cell(s, 0, 1), V::Number(6.));
    assert_eq!(b.cell(s, 0, 3), V::Error(E::Cycle));
    let first = b.cell(s, 0, 2);
    assert_eq!(b.recalculate_volatile().evaluated, 1);
    assert_ne!(first, b.cell(s, 0, 2));
    b.set_iteration(Some((100, 0.000001))).unwrap();
    b.recalculate();
    assert!(matches!(b.cell(s,0,3),V::Number(v) if (v-10.).abs()<0.00001));
}
#[test]
fn accounting_format_and_epochs() {
    let f = |n, code| format_cell(&V::Number(n), 0, Some(code), false);
    assert_eq!(
        f(-1234.5, "#,##0.00;[Red](#,##0.00);零;@").text,
        "(1,234.50)"
    );
    assert_eq!(f(-2., "0;[Red]0").ink, Some([255, 0, 0]));
    assert_eq!(f(12.3, r#"0.00"万元""#).text, "12.30万元");
    assert_eq!(
        format_cell(&V::Number(0.), 0, Some("yyyy-mm-dd"), true).text,
        "1904-01-01"
    );
    assert_eq!(f(0.5, "hh:mm:ss").text, "12:00:00");
    assert_eq!(f(61.75 / 86400., "mm:ss.0").text, "01:01.8");
    assert_eq!(f(0.125 / 86400., "hh:mm:ss.000").text, "00:00:00.125");
    assert_eq!(f(45292., "dddd, mmmm d").text, "Monday, January 1");
    assert_eq!(f(5., r#"0"[Red]""#).text, "5[Red]");
    assert_eq!(f(0.25, "0%").text, "25%");
}
#[test]
fn cross_column_subscriptions_at_xfd() {
    let (mut b, s) = book();
    let mut edits = vec![];
    for r in 0..2000 {
        let end = if r == 1999 { "XFD" } else { "XFC" };
        edits.push((r, 0, Some(I::Formula(format!("=SUM(B4000:{end}4000)")))));
    }
    b.set_cells_atomic(s, edits).unwrap();
    b.recalculate();
    let mut ms = vec![];
    for i in 0..30 {
        let t = Instant::now();
        b.set_cell(s, 3999, 16383, Some(I::Number(i as f64)))
            .unwrap();
        assert_eq!(b.recalculate().evaluated, 1);
        ms.push(t.elapsed().as_secs_f64() * 1000.);
    }
    ms.sort_by(f64::total_cmp);
    eprintln!(
        "2,000 wide ranges XFD edit + recalc, 30 samples: P50 {:.4} ms, P95 {:.4} ms",
        ms[14], ms[28]
    );
}

#[test]
fn structural_splices_move_spills_without_losing_stable_readers() {
    let (mut book, sheet) = book();
    book.set_cell(sheet, 1, 0, Some(I::Formula("=SEQUENCE(3)".into())))
        .unwrap();
    book.set_cell(sheet, 0, 5, Some(I::Formula("=A3".into())))
        .unwrap();
    book.recalculate();
    let mut edit = book
        .insert_rows(sheet, 2, 1, AxisRunId::from_u128(77).unwrap())
        .unwrap();
    book.recalculate();
    assert_eq!(book.cell(sheet, 2, 0), V::Number(2.));
    assert_eq!(book.cell(sheet, 0, 5), V::Number(3.));
    assert_eq!(book.cell(sheet, 4, 0), V::Blank);
    book.undo_structure(&mut edit).unwrap();
    book.recalculate();
    assert_eq!(book.cell(sheet, 0, 5), V::Number(2.));
    let mut removal = book
        .delete_rows(sheet, 1, 1, AxisRunId::from_u128(78).unwrap())
        .unwrap();
    book.recalculate();
    assert!(book.spill_owner(sheet, 2, 0).is_none());
    book.undo_structure(&mut removal).unwrap();
    book.recalculate();
    assert_eq!(book.spill_owner(sheet, 2, 0), Some((1, 0)));
}

#[test]
fn omitted_array_arguments_unicode_delimiters_and_empty_filter_results() {
    let (mut b, s) = book();
    for (col, formula) in [
        (0, "=SEQUENCE(2,,10)"),
        (3, r#"=TEXTSPLIT("甲X乙x丙",,"x",FALSE,1)"#),
        (6, "=FILTER(A1:A2,A1:A2>20)"),
    ] {
        b.set_cell(s, 0, col, Some(I::Formula(formula.into())))
            .unwrap();
    }
    b.recalculate();
    assert_eq!(b.cell(s, 1, 0), V::Number(11.));
    assert_eq!(b.cell(s, 1, 3), V::Text("乙".into()));
    assert_eq!(b.cell(s, 2, 3), V::Text("丙".into()));
    assert_eq!(b.cell(s, 0, 6), V::Error(E::Calc));
}

#[test]
fn new_formulas_use_stable_local_names_after_sheet_rename_axis_deletion_and_undo() {
    let (mut b, s) = book();
    b.set_defined_names(&[(Some(s), "金額".into(), "'财报'!$A$2:$A$4".into())]);
    for r in 0..5 {
        b.set_cell(s, r, 0, Some(I::Number(f64::from(r)))).unwrap();
    }
    b.rename_sheet(s, "预算 表").unwrap();
    b.delete_rows(s, 1, 1, AxisRunId::from_u128(603).unwrap())
        .unwrap();
    assert_eq!(
        b.defined_name_expression(Some(s), "金額").as_deref(),
        Some("'预算 表'!$A$2:$A$3")
    );
    b.set_cell(s, 0, 2, Some(I::Formula("=SUM(金額)".into())))
        .unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 0, 2), V::Number(5.));
    // Undo replays just the structural transaction (after undoing the intervening input).
    let (mut b, s) = book();
    b.set_defined_names(&[(Some(s), "金額".into(), "'财报'!$A$2:$A$4".into())]);
    let mut change = b
        .delete_rows(s, 1, 1, AxisRunId::from_u128(604).unwrap())
        .unwrap();
    b.undo_structure(&mut change).unwrap();
    assert_eq!(
        b.defined_name_expression(Some(s), "金額").as_deref(),
        Some("'财报'!$A$2:$A$4")
    );
}
