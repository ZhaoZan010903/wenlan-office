//! Wave 3 formula accuracy & 100,000-row sparse recalculation benchmark tests.
use std::collections::BTreeSet;
use std::time::Instant;
use wenlan_calc::{
    GridRead,
    formula::{FormulaBook, FormulaError as E, SUPPORTED_FUNCTIONS, Scalar},
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{Address, CellInput, Sheet, Workbook},
};

fn eval_sheet(setup: &[(&str, CellInput)], formula: &str) -> Scalar {
    let sid = SheetId::from_u128(1).unwrap();
    let sheet = Sheet::new(
        sid,
        "Sheet1",
        AxisRunId::from_u128(2).unwrap(),
        AxisRunId::from_u128(3).unwrap(),
    )
    .unwrap();
    let wb = Workbook::new(sheet);
    let mut fb = FormulaBook::from_excel_model(&wb).unwrap();
    let mut edits = Vec::new();
    for &(addr, ref input) in setup {
        let a: Address = addr.parse().unwrap();
        edits.push((a.row(), a.column(), Some(input.clone())));
    }
    edits.push((0, 25, Some(CellInput::Formula(formula.into())))); // Z1
    fb.set_cells_atomic(sid, edits).unwrap();
    fb.recalculate();
    fb.cell(sid, 0, 25)
}

fn assert_num(actual: Scalar, expected: f64, eps: f64) {
    match actual {
        Scalar::Number(v) => assert!(
            (v - expected).abs() <= eps,
            "expected {expected} ± {eps}, got {v}"
        ),
        other => panic!("expected Number({expected}), got {other:?}"),
    }
}

#[test]
fn catalog_covers_wave3_target_and_each_name_reaches_the_evaluator() {
    let unique: BTreeSet<&str> = SUPPORTED_FUNCTIONS.iter().copied().collect();
    assert_eq!(
        unique.len(),
        SUPPORTED_FUNCTIONS.len(),
        "duplicate function names in SUPPORTED_FUNCTIONS"
    );
    assert!(
        unique.len() >= 202,
        "expected at least 202 functions, got {}",
        unique.len()
    );
    for name in unique {
        let value = eval_sheet(&[], &format!("={name}(1)"));
        assert_ne!(
            value,
            Scalar::Error(E::Name),
            "missing evaluator for {name}"
        );
    }
}

#[test]
fn financial_functions_match_excel_precision() {
    // PMT(8%/12, 10, 10000) = -1037.032089
    assert_num(
        eval_sheet(&[], "=PMT(0.08/12,10,10000)"),
        -1037.032089,
        1e-4,
    );
    // FV(6%/12, 10, -200, -500, 1) = 2581.403374
    assert_num(
        eval_sheet(&[], "=FV(0.06/12,10,-200,-500,1)"),
        2581.403374,
        1e-4,
    );
    // PV(8%/12, 240, 500, 0, 0) = -59777.14585
    assert_num(
        eval_sheet(&[], "=PV(0.08/12,240,500,0,0)"),
        -59777.14585,
        1e-3,
    );
    // NPER(12%/12, -100, -1000, 10000, 1) = 59.67386567
    assert_num(
        eval_sheet(&[], "=NPER(0.12/12,-100,-1000,10000,1)"),
        59.67386567,
        1e-4,
    );
    // RATE(48, -200, 8000) = 0.007701472
    assert_num(eval_sheet(&[], "=RATE(48,-200,8000)"), 0.007701472, 1e-6);

    // NPV & IRR & MIRR
    let cf = [
        ("A1", CellInput::Number(-70000.0)),
        ("A2", CellInput::Number(12000.0)),
        ("A3", CellInput::Number(15000.0)),
        ("A4", CellInput::Number(18000.0)),
        ("A5", CellInput::Number(21000.0)),
        ("A6", CellInput::Number(26000.0)),
    ];
    assert_num(eval_sheet(&cf, "=IRR(A1:A6)"), 0.086630948, 1e-5);
    assert_num(eval_sheet(&cf, "=NPV(0.1,A2:A6)+A1"), -2683.311495, 1e-2);
    assert_num(eval_sheet(&cf, "=MIRR(A1:A6,0.1,0.12)"), 0.0986703, 1e-4);

    // IPMT + PPMT == PMT for both type=0 and type=1
    let pmt0 = eval_sheet(&[], "=PMT(0.1/12,36,8000)");
    let sum0 = eval_sheet(&[], "=IPMT(0.1/12,5,36,8000)+PPMT(0.1/12,5,36,8000)");
    if let (Scalar::Number(a), Scalar::Number(b)) = (pmt0, sum0) {
        assert!((a - b).abs() < 1e-9);
    } else {
        panic!("expected numbers for IPMT+PPMT type=0");
    }
    let pmt1 = eval_sheet(&[], "=PMT(0.1,3,1000,0,1)");
    let sum1 = eval_sheet(&[], "=IPMT(0.1,2,3,1000,0,1)+PPMT(0.1,2,3,1000,0,1)");
    if let (Scalar::Number(a), Scalar::Number(b)) = (pmt1, sum1) {
        assert!((a - b).abs() < 1e-9);
    } else {
        panic!("expected numbers for IPMT+PPMT type=1");
    }
    assert_num(eval_sheet(&[], "=IPMT(0.1,1,3,1000,0,1)"), 0.0, 1e-12);

    // Depreciation & Effective/Nominal
    assert_num(eval_sheet(&[], "=SLN(30000,7500,10)"), 2250.0, 1e-9);
    assert_num(eval_sheet(&[], "=SYD(30000,7500,10,1)"), 4090.909091, 1e-5);
    assert_num(
        eval_sheet(&[], "=DB(1000000,100000,6,1,7)"),
        186083.333333,
        1e-3,
    );
    assert_num(eval_sheet(&[], "=DDB(2400,300,10,2)"), 384.0, 1e-9);
    assert_num(eval_sheet(&[], "=EFFECT(0.0525,4)"), 0.053542667, 1e-6);
    assert_num(eval_sheet(&[], "=NOMINAL(0.053542667,4)"), 0.0525, 1e-5);
}

#[test]
fn modern_text_and_conversion_functions() {
    assert_eq!(
        eval_sheet(&[], r#"=TEXTBEFORE("WenLan-Office-Wave3","-")"#),
        Scalar::Text("WenLan".into())
    );
    assert_eq!(
        eval_sheet(&[], r#"=TEXTBEFORE("WenLan-Office-Wave3","-",2)"#),
        Scalar::Text("WenLan-Office".into())
    );
    assert_eq!(
        eval_sheet(&[], r#"=TEXTAFTER("WenLan-Office-Wave3","-",-1)"#),
        Scalar::Text("Wave3".into())
    );
    assert_eq!(
        eval_sheet(&[], r#"=TEXTBEFORE("WenLan-Office","X",1,0,0,"missing")"#),
        Scalar::Text("missing".into())
    );
    assert_eq!(
        eval_sheet(&[], r#"=TEXTSPLIT("alpha,beta,gamma",",")"#),
        Scalar::Text("alpha".into())
    );
    assert_eq!(
        eval_sheet(&[], r#"=VALUETOTEXT("Hello",1)"#),
        Scalar::Text("\"Hello\"".into())
    );
    assert_eq!(
        eval_sheet(
            &[
                ("A1", CellInput::Text("Wen".into())),
                ("B1", CellInput::Number(2026.0)),
            ],
            "=ARRAYTOTEXT(A1:B1,1)"
        ),
        Scalar::Text("{\"Wen\",2026}".into())
    );
    assert_num(
        eval_sheet(&[], r#"=NUMBERVALUE("1 234,56%",","," ")"#),
        12.3456,
        1e-9,
    );
    assert_eq!(
        eval_sheet(&[], "=UNICHAR(25991)"),
        Scalar::Text("文".into())
    );
    assert_num(eval_sheet(&[], r#"=UNICODE("文澜")"#), 25991.0, 1e-9);
    assert_eq!(
        eval_sheet(&[], "=DOLLAR(-1234.567,2)"),
        Scalar::Text("($1,234.57)".into())
    );
    assert_eq!(
        eval_sheet(&[], "=BASE(255,16,4)"),
        Scalar::Text("00FF".into())
    );
    assert_num(eval_sheet(&[], r#"=DECIMAL("FF",16)"#), 255.0, 1e-9);
}

#[test]
fn statistical_regression_and_info_functions() {
    let data = [
        ("A1", CellInput::Number(1.0)),
        ("A2", CellInput::Number(2.0)),
        ("A3", CellInput::Number(3.0)),
        ("A4", CellInput::Number(4.0)),
        ("B1", CellInput::Number(3.0)),
        ("B2", CellInput::Number(5.0)),
        ("B3", CellInput::Number(7.0)),
        ("B4", CellInput::Number(9.0)),
        ("C1", CellInput::Number(10.0)),
        ("C2", CellInput::Number(20.0)),
        ("C3", CellInput::Number(20.0)),
        ("C4", CellInput::Number(30.0)),
        ("D1", CellInput::Text("txt".into())),
        ("D2", CellInput::Boolean(true)),
        ("D3", CellInput::Number(5.0)),
        ("E1", CellInput::Formula("=SUM(A1:A4)".into())),
    ];
    // y = 2x + 1
    assert_num(eval_sheet(&data, "=CORREL(A1:A4,B1:B4)"), 1.0, 1e-12);
    assert_num(eval_sheet(&data, "=PEARSON(A1:A4,B1:B4)"), 1.0, 1e-12);
    assert_num(eval_sheet(&data, "=RSQ(B1:B4,A1:A4)"), 1.0, 1e-12);
    assert_num(eval_sheet(&data, "=SLOPE(B1:B4,A1:A4)"), 2.0, 1e-12);
    assert_num(eval_sheet(&data, "=INTERCEPT(B1:B4,A1:A4)"), 1.0, 1e-12);
    assert_num(eval_sheet(&data, "=FORECAST(10,B1:B4,A1:A4)"), 21.0, 1e-12);
    assert_num(
        eval_sheet(&data, "=FORECAST.LINEAR(10,B1:B4,A1:A4)"),
        21.0,
        1e-12,
    );
    assert_num(eval_sheet(&data, "=COVARIANCE.P(A1:A4,B1:B4)"), 2.5, 1e-12);
    assert_num(
        eval_sheet(&data, "=COVARIANCE.S(A1:A4,B1:B4)"),
        10.0 / 3.0,
        1e-12,
    );
    // RANK.AVG ties: 30->1, 20->2.5, 10->4
    assert_num(eval_sheet(&data, "=RANK.AVG(20,C1:C4)"), 2.5, 1e-12);
    assert_num(eval_sheet(&data, "=AVERAGEA(D1:D3)"), 2.0, 1e-12);
    assert_num(eval_sheet(&data, "=VARA(D1:D3)"), 7.0, 1e-12);
    assert_num(eval_sheet(&data, "=STDEVA(D1:D3)"), 7.0f64.sqrt(), 1e-12);
    assert_num(eval_sheet(&data, "=GEOMEAN(4,16)"), 8.0, 1e-12);
    assert_num(eval_sheet(&data, "=HARMEAN(2,6)"), 3.0, 1e-12);
    assert_num(eval_sheet(&data, "=TRIMMEAN(C1:C4,0.5)"), 20.0, 1e-12);
    assert_num(eval_sheet(&data, "=DEVSQ(A1:A4)"), 5.0, 1e-12);
    assert_num(eval_sheet(&data, "=AVEDEV(A1:A4)"), 1.0, 1e-12);
    assert_num(eval_sheet(&data, "=PERMUT(5,2)"), 20.0, 1e-12);
    assert_num(
        eval_sheet(&data, "=ATAN2(0,1)"),
        std::f64::consts::FRAC_PI_2,
        1e-12,
    );
    assert_num(eval_sheet(&data, "=SUMXMY2(A1:A4,B1:B4)"), 54.0, 1e-12);
    assert_num(eval_sheet(&data, "=ERROR.TYPE(1/0)"), 2.0, 1e-12);
    assert_num(eval_sheet(&data, "=ERROR.TYPE(NA())"), 7.0, 1e-12);
    assert_eq!(eval_sheet(&data, "=ERROR.TYPE(42)"), Scalar::Error(E::Na));
    assert_eq!(eval_sheet(&data, "=ISFORMULA(E1)"), Scalar::Boolean(true));
    assert_eq!(eval_sheet(&data, "=ISFORMULA(A1)"), Scalar::Boolean(false));
}

#[test]
fn sparse_100k_row_recalc_completes_within_budget() {
    let sid = SheetId::from_u128(9).unwrap();
    let sheet = Sheet::new(
        sid,
        "Perf100k",
        AxisRunId::from_u128(10).unwrap(),
        AxisRunId::from_u128(11).unwrap(),
    )
    .unwrap();
    let wb = Workbook::new(sheet);
    let mut fb = FormulaBook::from_excel_model(&wb).unwrap();

    // Populate 100,000 numeric rows in column A and summary formulas at B1..B4.
    let mut edits = Vec::with_capacity(100_004);
    for r in 0..100_000u32 {
        edits.push((r, 0, Some(CellInput::Number((r % 100 + 1) as f64))));
    }
    edits.push((0, 1, Some(CellInput::Formula("=SUM(A1:A100000)".into()))));
    edits.push((
        1,
        1,
        Some(CellInput::Formula("=AVERAGE(A1:A100000)".into())),
    ));
    edits.push((
        2,
        1,
        Some(CellInput::Formula("=STDEV.P(A1:A100000)".into())),
    ));
    edits.push((
        3,
        1,
        Some(CellInput::Formula("=PMT(0.05/12,120,B1)".into())),
    ));
    fb.set_cells_atomic(sid, edits).unwrap();

    let start = Instant::now();
    fb.recalculate();
    let full_ms = start.elapsed().as_secs_f64() * 1000.0;

    // 1000 blocks of sum(1..=100) = 1000 * 5050 = 5,050,000
    assert_num(fb.cell(sid, 0, 1), 5_050_000.0, 1e-6);
    assert_num(fb.cell(sid, 1, 1), 50.5, 1e-6);

    // Single-cell incremental edit + recalc
    let inc_start = Instant::now();
    fb.set_cells_atomic(sid, vec![(50_000, 0, Some(CellInput::Number(101.0)))])
        .unwrap();
    fb.recalculate();
    let inc_ms = inc_start.elapsed().as_secs_f64() * 1000.0;
    assert_num(fb.cell(sid, 0, 1), 5_050_100.0, 1e-6);
    assert!(
        full_ms < 5_000.0 && inc_ms < 5_000.0,
        "100k recalc too slow: full={full_ms:.2}ms inc={inc_ms:.2}ms"
    );
}
