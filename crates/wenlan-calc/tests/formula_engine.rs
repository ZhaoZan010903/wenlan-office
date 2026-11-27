use std::sync::atomic::AtomicBool;
use wenlan_calc::{FormulaBook, FormulaError as E, GridRead, Rect, Scalar as V};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{CellInput as I, MAX_COLUMNS, MAX_ROWS, Sheet, Workbook},
};
fn run(n: u128) -> AxisRunId {
    AxisRunId::from_u128(n).unwrap()
}
fn book(other: &str) -> (FormulaBook, SheetId, SheetId) {
    let a = SheetId::from_u128(1).unwrap();
    let b = SheetId::from_u128(2).unwrap();
    let model = Workbook {
        active: a,
        sheets: vec![
            Sheet::new(a, "工作表1", run(3), run(4)).unwrap(),
            Sheet::new(b, other, run(5), run(6)).unwrap(),
        ],
    };
    (FormulaBook::from_model(&model).unwrap(), a, b)
}
fn f(s: &str) -> I {
    I::Formula(s.into())
}
fn t(s: &str) -> I {
    I::Text(s.into())
}
fn put(b: &mut FormulaBook, s: SheetId, values: impl IntoIterator<Item = (u32, u32, I)>) {
    b.set_cells_atomic(
        s,
        values
            .into_iter()
            .map(|(r, c, v)| (r, c, Some(v)))
            .collect(),
    )
    .unwrap();
}
fn formulas(b: &mut FormulaBook, s: SheetId, col: u32, values: &[&str]) {
    put(
        b,
        s,
        values
            .iter()
            .enumerate()
            .map(|(r, v)| (r as u32, col, f(v))),
    );
}
fn values(b: &FormulaBook, s: SheetId, c: u32, n: u32) -> Vec<V> {
    (0..n).map(|r| b.cell(s, r, c)).collect()
}
#[test]
fn baseline_conditional_aggregation_and_lazy_branches() {
    let (mut b, s, _) = book("列表");
    put(
        &mut b,
        s,
        [
            (0, 0, t("材料")),
            (1, 0, t("材料费")),
            (2, 0, t("服务")),
            (0, 1, I::Number(3.)),
            (1, 1, I::Number(7.)),
            (2, 1, I::Number(-2.)),
            (3, 1, t("未定")),
        ],
    );
    formulas(
        &mut b,
        s,
        2,
        &[
            r#"=IF(SUM(B1:B3)>5,"可""用",1/0)"#,
            "=IF(FALSE,C2,9)",
            r#"=SUMIF(A1:A3,"材料*",B1:B3)"#,
            r#"=COUNTIF(B1:B4,">0")"#,
            "=COUNTA(B1:B8)",
            r#"=COUNTIF(B1:B4,">="&B1)"#,
            r#"=IF(B3<0,"亏","盈")"#,
        ],
    );
    assert_eq!(b.recalculate().evaluated, 7);
    assert_eq!(
        values(&b, s, 2, 7),
        [
            V::Text("可\"用".into()),
            V::Number(9.),
            V::Number(10.),
            V::Number(2.),
            V::Number(4.),
            V::Number(2.),
            V::Text("亏".into())
        ]
    );
}
#[test]
fn baseline_lookup_multicriteria_and_all_error_contracts() {
    let (mut b, s, list) = book("价 目");
    put(
        &mut b,
        list,
        [
            (0, 0, I::Number(1.)),
            (1, 0, I::Number(2.)),
            (2, 0, I::Number(3.)),
            (0, 1, I::Number(20.)),
            (1, 1, I::Number(40.)),
            (2, 1, f("=1/0")),
            (0, 2, t("甲")),
            (1, 2, t("乙")),
            (2, 2, t("甲")),
        ],
    );
    formulas(
        &mut b,
        s,
        0,
        &[
            "=VLOOKUP(2,'价 目'!A1:C3,2,FALSE)",
            "=VLOOKUP(2.5,'价 目'!A1:C3,2,TRUE)",
            "=VLOOKUP(2,'价 目'!A1:C3,4,FALSE)",
            r#"=IFERROR(VLOOKUP(9,'价 目'!A1:C3,2,FALSE),"缺项")"#,
            r#"=SUMIFS('价 目'!B1:B3,'价 目'!A1:A3,"<3",'价 目'!C1:C3,"乙")"#,
            r#"=COUNTIFS('价 目'!C1:C3,"甲",'价 目'!A1:A3,">=1")"#,
            "=COUNTIFS('价 目'!A1:A3,1,'价 目'!B1:C1,1)",
            "=IFERROR(10,1/0)",
            r#"=IFERROR(#N/A,"缺项")"#,
            "=VLOOKUP(1,'价 目'!A1:C3,0,FALSE)",
            "=IFERROR(A11,0)",
            r#"=VLOOKUP("?",'价 目'!C1:C3,1,FALSE)"#,
        ],
    );
    b.recalculate();
    assert_eq!(
        values(&b, s, 0, 12),
        [
            V::Number(40.),
            V::Number(40.),
            V::Error(E::Ref),
            V::Text("缺项".into()),
            V::Number(40.),
            V::Number(2.),
            V::Error(E::Value),
            V::Number(10.),
            V::Text("缺项".into()),
            V::Error(E::Value),
            V::Error(E::Cycle),
            V::Text("甲".into())
        ]
    );
}
#[test]
fn baseline_quoted_sheets_numeric_precision_cycles_and_repair() {
    let (mut b, s, cost) = book("投入'成本");
    put(
        &mut b,
        cost,
        [
            (0, 1, I::Number(3.)),
            (1, 1, I::Number(7.)),
            (2, 1, t("总计")),
        ],
    );
    put(
        &mut b,
        s,
        [
            (0, 0, f("=SUM('投入''成本'!$B$1:B3)")),
            (0, 1, f("=A1*2+ROUND(2.55,1)")),
            (0, 2, f("=C2")),
            (1, 2, f("=C1")),
            (0, 3, f("=3/0")),
            (0, 4, f("=NOPE(A1)")),
            (0, 5, f("=123456789012345+1")),
        ],
    );
    b.recalculate();
    assert_eq!(
        (0..6).map(|c| b.cell(s, 0, c)).collect::<Vec<_>>(),
        [
            V::Number(10.),
            V::Number(22.6),
            V::Error(E::Cycle),
            V::Error(E::Div0),
            V::Error(E::Name),
            V::Number(123456789012346.)
        ]
    );
    b.set_cell(cost, 1, 1, Some(I::Number(10.))).unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 0, 0), V::Number(13.));
    b.rename_sheet(cost, "项目成本").unwrap();
    assert_eq!(b.cell_input(s, 0, 0), Some(f("=SUM('项目成本'!$B$1:B3)")));
    b.set_cell(s, 1, 2, Some(f("=8"))).unwrap();
    assert_eq!(b.recalculate().evaluated, 2);
    assert_eq!(b.cell(s, 0, 2), V::Number(8.));
}
#[test]
fn structural_baseline_multiple_undo_redo_and_sheet_removal() {
    let (mut b, s, remote) = book("外部");
    put(
        &mut b,
        s,
        [
            (0, 0, I::Number(2.)),
            (1, 0, I::Number(3.)),
            (2, 0, I::Number(4.)),
            (3, 2, f("=SUM($A$1:A3)")),
            (3, 3, f("=A1")),
        ],
    );
    put(&mut b, remote, [(0, 0, f("=工作表1!A2"))]);
    let original = b.ids_at(s, 0, 0);
    let mut a = b.delete_rows(s, 0, 1, run(7)).unwrap();
    b.recalculate();
    assert_eq!(b.cell_input(s, 2, 2), Some(f("=SUM($A$1:A2)")));
    assert_eq!(b.cell_input(s, 2, 3), Some(f("=#REF!")));
    assert_eq!(b.cell(remote, 0, 0), V::Number(3.));
    let mut c = b.insert_cols(s, 0, 1, run(8)).unwrap();
    b.recalculate();
    assert_eq!(b.cell_input(s, 2, 3), Some(f("=SUM($B$1:B2)")));
    assert_eq!(b.cell(s, 2, 3), V::Number(7.));
    b.undo_structure(&mut c).unwrap();
    b.undo_structure(&mut a).unwrap();
    assert_eq!(b.ids_at(s, 0, 0), original);
    assert_eq!(b.cell_input(s, 3, 3), Some(f("=A1")));
    b.redo_structure(&mut a).unwrap();
    b.redo_structure(&mut c).unwrap();
    let mut del = b.remove_sheet(s).unwrap();
    b.recalculate();
    assert_eq!(b.cell_input(remote, 0, 0), Some(f("=#REF!")));
    assert_eq!(b.cell(remote, 0, 0), V::Error(E::Ref));
    b.undo_remove_sheet(&mut del).unwrap();
    b.recalculate();
    assert_eq!(b.cell(remote, 0, 0), V::Number(3.));
    b.redo_remove_sheet(&mut del).unwrap();
    b.undo_remove_sheet(&mut del).unwrap();
    b.undo_structure(&mut c).unwrap();
    assert!(b.insert_rows(remote, 0, 1, run(8)).is_err());
    b.insert_rows(remote, 0, 1, run(9)).unwrap();
    assert!(b.redo_structure(&mut c).is_err());
}
#[test]
fn copy_formula_mixed_absolute_offsets_cancel_and_atomic_batch() {
    let (mut b, s, _) = book("表");
    put(
        &mut b,
        s,
        [
            (0, 1, f("=A1+$A$1")),
            (1, 1, f("=A2")),
            (1, 0, f("=$A1+$B$1")),
        ],
    );
    assert_eq!(
        b.copy_formula(s, (0, 1), (3, 3)).unwrap(),
        Some(f("=C4+$A$1"))
    );
    assert_eq!(b.copy_formula(s, (1, 1), (4, 3)).unwrap(), Some(f("=C5")));
    assert_eq!(
        b.copy_formula(s, (1, 0), (2, 1)).unwrap(),
        Some(f("=$A2+$B$1"))
    );
    assert_eq!(
        b.copy_formula(s, (0, 1), (0, 0)).unwrap(),
        Some(f("=#REF!+$A$1"))
    );
    assert!(
        b.set_cells_atomic(s, vec![(3, 0, Some(I::Number(5.))), (MAX_ROWS, 0, None)])
            .is_err()
    );
    assert_eq!(b.cell_input(s, 3, 0), None);
    let rev = b.revision();
    assert!(b.recalculate_at(rev, &AtomicBool::new(true)).is_err());
    assert!(b.recalculate_at(rev - 1, &AtomicBool::new(false)).is_err());
    assert_eq!(b.recalculate().evaluated, 3);
}
#[test]
fn whole_axis_holes_sparse_bounds_fifteen_functions_and_wildcard_escape() {
    let (mut b, s, other) = book("记录");
    let n = MAX_ROWS;
    put(
        &mut b,
        other,
        [
            (0, 0, t("*")),
            (17, 0, t("?")),
            (n - 1, 0, t("~")),
            (n - 1, MAX_COLUMNS - 1, I::Number(5.)),
            (n - 1, 1, I::Number(-4.)),
            (n - 2, 1, I::Number(2.)),
        ],
    );
    formulas(
        &mut b,
        s,
        0,
        &[
            r#"=COUNTIF(记录!A:A,"")"#,
            r#"=COUNTIF(记录!A:A,"~*")"#,
            r#"=COUNTIF(记录!A:A,"~?")"#,
            r#"=COUNTIF(记录!A:A,"~~")"#,
            "=SUM(记录!XFD1048576,记录!B:B)",
            "=COUNT(记录!B:B)",
            "=AVERAGE(记录!B:B)",
            "=MIN(记录!B:B)",
            "=MAX(记录!B:B)",
            "=ABS(-4)",
            "=ROUND(-2.5,0)",
            "=SUM(记录!1048576:1048576)",
            "=IFERROR(#NULL!,42)",
            "=IFERROR(#LIMIT!,42)",
            "=10^999",
            "=SUM('missing'!A1)",
        ],
    );
    b.recalculate();
    assert_eq!(
        values(&b, s, 0, 16),
        [
            V::Number(f64::from(n - 3)),
            V::Number(1.),
            V::Number(1.),
            V::Number(1.),
            V::Number(3.),
            V::Number(2.),
            V::Number(-1.),
            V::Number(-4.),
            V::Number(2.),
            V::Number(4.),
            V::Number(-3.),
            V::Number(1.),
            V::Number(42.),
            V::Error(E::Limit),
            V::Error(E::Num),
            V::Error(E::Ref)
        ]
    );
    assert_eq!(b.cell_input(s, 15, 0), Some(f("=SUM('missing'!A1)")));
    assert_eq!(
        b.input_positions(other, Rect::new(0, 0, n - 1, MAX_COLUMNS - 1).unwrap())
            .len(),
        6
    );
}
#[test]
fn branch_switch_activates_exact_latest_inputs_and_recovers_from_real_cycle() {
    let (mut b, s, _) = book("表");
    put(
        &mut b,
        s,
        [
            (0, 0, I::Boolean(false)),
            (0, 1, I::Number(9.)),
            (0, 2, I::Number(42.)),
            (0, 3, f("=IF(A1,B1,C1)")),
            (0, 4, f("=D1+1")),
            (0, 5, f("=IFERROR(4,F1)")),
        ],
    );
    b.recalculate();
    b.set_cell(s, 0, 1, Some(I::Number(71.))).unwrap();
    assert_eq!(b.recalculate().evaluated, 0);
    assert_eq!(b.cell(s, 0, 3), V::Number(42.));
    b.set_cell(s, 0, 0, Some(I::Boolean(true))).unwrap();
    assert_eq!(b.recalculate().evaluated, 2);
    assert_eq!(b.cell(s, 0, 4), V::Number(72.));
    b.set_cell(s, 0, 2, Some(I::Number(200.))).unwrap();
    assert_eq!(b.recalculate().evaluated, 0);
    b.set_cell(s, 0, 1, Some(f("=E1+1"))).unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 0, 3), V::Error(E::Cycle));
    b.set_cell(s, 0, 0, Some(I::Boolean(false))).unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 0, 3), V::Number(200.));
    assert_eq!(b.cell(s, 0, 1), V::Number(202.));
}
#[test]
fn cancelled_or_obsolete_completed_worker_result_cannot_publish() {
    let (mut b, s, _) = book("表");
    let cancel = AtomicBool::new(false);
    put(&mut b, s, [(0, 0, I::Number(4.)), (0, 1, f("=A1*2"))]);
    b.recalculate();
    b.set_cell(s, 0, 0, Some(I::Number(5.))).unwrap();
    let first = b.prepare_calculation(b.revision(), &cancel).unwrap();
    assert_eq!(b.cell(s, 0, 1), V::Number(8.));
    b.set_cell(s, 0, 0, Some(I::Number(6.))).unwrap();
    assert!(b.publish_calculation(first, &cancel).is_err());
    let second = b.prepare_calculation(b.revision(), &cancel).unwrap();
    cancel.store(true, std::sync::atomic::Ordering::Release);
    assert!(b.publish_calculation(second, &cancel).is_err());
    assert_eq!(b.cell(s, 0, 1), V::Number(8.));
    assert_eq!(b.recalculate().evaluated, 1);
    assert_eq!(b.cell(s, 0, 1), V::Number(12.));
}
#[test]
fn bound_projection_survives_deleted_cell_rename_and_reopening_without_rebinding() {
    use wenlan_model::sheet::{AxisSlice, PinRole};
    let (mut b, s, other) = book("旧 表");
    let source = "=  '旧 表'!$A$2 + SUM('旧 表'!B:B)";
    put(
        &mut b,
        other,
        [(1, 0, I::Number(8.)), (5, 1, I::Number(9.))],
    );
    put(&mut b, s, [(0, 0, f(source))]);
    let id = b.ids_at(other, 1, 0).unwrap().0;
    let first = b.formula_projection(s, 0, 0).unwrap().unwrap();
    assert_eq!(first.source, source);
    assert_eq!(first.syntax_version, 1);
    assert!(first.pins.iter().any(|p| p.role == PinRole::Formula
        && p.slice
            == AxisSlice {
                run: id.run,
                first_offset: id.offset,
                count: 1
            }));
    assert!(first.pins.iter().all(|p| p.slice.count == 1)); // whole-column semantics pins B; row insertions remain legal
    b.rename_sheet(other, "新 表").unwrap();
    b.delete_rows(other, 1, 1, run(41)).unwrap();
    let saved = b.formula_projection(s, 0, 0).unwrap().unwrap();
    assert_eq!(saved.source, source);
    assert!(
        saved
            .pins
            .iter()
            .any(|p| p.slice.run == id.run && p.slice.first_offset == id.offset)
    );
    let mut reopened = FormulaBook::from_model(&b.to_model().unwrap()).unwrap();
    reopened.restore_formula(s, 0, 0, &saved).unwrap();
    reopened.recalculate();
    assert_eq!(reopened.cell(s, 0, 0), V::Error(E::Ref));
    assert_eq!(
        reopened.formula_projection(s, 0, 0).unwrap(),
        Some(saved.clone())
    );
    let mut corrupt = saved;
    corrupt.bindings.push(0);
    let rev = reopened.revision();
    assert!(reopened.restore_formula(s, 0, 0, &corrupt).is_err());
    assert_eq!(reopened.revision(), rev);
    assert!(reopened.release_detached_targets(s, 0, 0).unwrap());
    assert!(!reopened.release_detached_targets(s, 0, 0).unwrap());
    let permanent = reopened.formula_projection(s, 0, 0).unwrap().unwrap();
    assert!(permanent.pins.iter().all(|p| p.slice.run != id.run));
    assert_eq!(permanent.current_source, "=  #REF! + SUM('新 表'!B:B)");
    reopened.restore_formula(s, 0, 0, &permanent).unwrap();
    reopened.recalculate();
    assert_eq!(reopened.cell(s, 0, 0), V::Error(E::Ref));
}
#[test]
fn blank_tail_source_references_shrink_or_detach_and_undo_resolves_the_same_ids() {
    let (mut b, s, other) = book("记录");
    formulas(
        &mut b,
        s,
        0,
        &[
            "=记录!A1048576",
            "=SUM(记录!B:B)",
            "=SUM(记录!A1048573:A1048576)",
            "=SUM(记录!3:3)",
            "=记录!XFD1",
            "=SUM(记录!B1:XFD1)",
        ],
    );
    put(
        &mut b,
        other,
        [(MAX_ROWS - 4, 0, I::Number(8.)), (3, 1, I::Number(6.))],
    );
    let row = b.ids_at(other, MAX_ROWS - 1, 0).unwrap().0;
    let col = b.ids_at(other, 0, MAX_COLUMNS - 1).unwrap().1;
    let mut edit = b.insert_rows(other, 1, 2, run(99)).unwrap();
    b.recalculate();
    assert_eq!(b.cell(s, 0, 0), V::Error(E::Ref));
    assert_eq!(b.cell_input(s, 0, 0), Some(f("=#REF!")));
    assert_eq!(b.cell_input(s, 1, 0), Some(f("=SUM(记录!B:B)")));
    assert_eq!(b.cell(s, 1, 0), V::Number(6.));
    assert_eq!(
        b.cell_input(s, 2, 0),
        Some(f("=SUM(记录!A1048575:A1048576)"))
    );
    assert_eq!(b.cell(s, 2, 0), V::Number(8.));
    assert!(
        b.formula_pins(s, 0, 0)
            .unwrap()
            .iter()
            .any(|p| p.slice.run == row.run
                && p.slice.first_offset == row.offset
                && p.slice.count == 1)
    );
    b.undo_structure(&mut edit).unwrap();
    b.recalculate();
    assert_eq!(b.ids_at(other, MAX_ROWS - 1, 0).unwrap().0, row);
    assert_eq!(b.cell(s, 0, 0), V::Number(0.));
    let mut edit = b.insert_cols(other, 1, 1, run(100)).unwrap();
    b.recalculate();
    assert_eq!(b.cell_input(s, 3, 0), Some(f("=SUM(记录!3:3)")));
    assert_eq!(b.cell(s, 4, 0), V::Error(E::Ref));
    assert_eq!(b.cell_input(s, 5, 0), Some(f("=SUM(记录!C1:XFD1)")));
    b.undo_structure(&mut edit).unwrap();
    assert_eq!(b.ids_at(other, 0, MAX_COLUMNS - 1).unwrap().1, col);
    put(&mut b, other, [(MAX_ROWS - 1, 0, I::Number(4.))]);
    assert!(b.insert_rows(other, 1, 2, run(101)).is_err());
}
#[test]
fn full_sheet_has_one_range_subscription_and_no_per_cell_dependency() {
    let (mut b, s, other) = book("记录");
    formulas(&mut b, s, 0, &["=SUM(记录!A1:XFD1048576)"]);
    b.recalculate();
    let stats = b.dependency_stats();
    assert_eq!(stats.point_edges, 0);
    assert_eq!(stats.range_subscriptions, 1);
    assert_eq!(stats.range_segments, 1);
    put(
        &mut b,
        other,
        [(MAX_ROWS - 1, MAX_COLUMNS - 1, I::Number(12.))],
    );
    assert_eq!(b.recalculate().evaluated, 1);
    assert_eq!(b.cell(s, 0, 0), V::Number(12.));
}
#[test]
fn structural_invalidation_tracks_changed_range_members_and_active_cross_sheet_users() {
    let (mut b, s, other) = book("记录");
    put(
        &mut b,
        other,
        [
            (0, 0, I::Number(1.)),
            (1, 0, I::Number(2.)),
            (2, 0, I::Number(3.)),
        ],
    );
    formulas(
        &mut b,
        s,
        0,
        &[
            "=SUM(记录!A1:A3)",
            "=A1*2",
            "=记录!A1",
            "=100/4",
            "=IF(FALSE,记录!A2,6)",
        ],
    );
    b.recalculate();
    // All referenced identities survive a translation. No cached result changes.
    let mut translated = b.insert_rows(other, 0, 1, run(61)).unwrap();
    assert_eq!(b.recalculate().evaluated, 0);
    assert_eq!(b.cell_input(s, 0, 0), Some(f("=SUM(记录!A2:A4)")));
    // Insertion strictly inside a range expands its members and its dependent.
    let mut inner = b.insert_rows(other, 2, 1, run(62)).unwrap();
    assert_eq!(b.recalculate().evaluated, 2);
    assert_eq!(b.cell(s, 1, 0), V::Number(12.));
    b.undo_structure(&mut inner).unwrap();
    assert_eq!(b.recalculate().evaluated, 2);
    b.undo_structure(&mut translated).unwrap();
    assert_eq!(b.recalculate().evaluated, 0);
    b.delete_rows(other, 1, 1, run(63)).unwrap();
    assert_eq!(b.recalculate().evaluated, 2);
    assert_eq!(b.cell(s, 1, 0), V::Number(8.));
    let mut d = b.remove_sheet(other).unwrap();
    assert_eq!(b.recalculate().evaluated, 3);
    b.undo_remove_sheet(&mut d).unwrap();
    assert_eq!(b.recalculate().evaluated, 3);
    assert_eq!(b.cell(s, 3, 0), V::Number(25.));
    assert_eq!(b.cell(s, 4, 0), V::Number(6.));
}
#[test]
fn flattened_single_criteria_accept_literals_and_preserve_error_and_shape_semantics() {
    let (mut b, s, _) = book("记录");
    put(
        &mut b,
        s,
        [
            (0, 0, I::Number(1.)),
            (0, 1, I::Number(2.)),
            (0, 2, I::Number(7.)),
            (1, 2, I::Number(11.)),
        ],
    );
    formulas(
        &mut b,
        s,
        3,
        &[
            "=COUNTIF(7,7)",
            "=SUMIF(A1:B1,2,C1:C2)",
            "=SUMIF(7,7,8)",
            "=SUMIF(A1:B1,2,C1:C3)",
            "=COUNTIF(#N/A,1)",
        ],
    );
    b.recalculate();
    assert_eq!(
        values(&b, s, 3, 5),
        [
            V::Number(1.),
            V::Number(11.),
            V::Number(8.),
            V::Error(E::Value),
            V::Error(E::Na)
        ]
    );
}
