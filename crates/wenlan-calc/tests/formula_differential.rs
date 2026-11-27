use std::time::{Duration, Instant};
use wenlan_calc::{FormulaBook, GridRead, Scalar};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{CellInput as I, Sheet, Workbook},
};
fn make() -> (FormulaBook, SheetId, SheetId) {
    let sheet = |n, name| {
        Sheet::new(
            SheetId::from_u128(n).unwrap(),
            name,
            AxisRunId::from_u128(n + 10).unwrap(),
            AxisRunId::from_u128(n + 20).unwrap(),
        )
        .unwrap()
    };
    let a = sheet(1, "原始");
    let b = sheet(2, "汇总");
    let (s, t) = (a.id, b.id);
    (
        FormulaBook::from_model(&Workbook {
            sheets: vec![a, b],
            active: s,
        })
        .unwrap(),
        s,
        t,
    )
}
fn draw(seed: &mut u64, range: u32) -> u32 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((*seed >> 32) as u32) % range
}
#[derive(Debug)]
struct Term {
    input: u32,
    first: u32,
    last: u32,
    parent: Option<u32>,
    cut: f64,
}
#[test]
fn deterministic_random_incremental_dag_matches_independent_full_evaluation() {
    let (mut book, s, report) = make();
    let mut seed = 0x55a1_7712_6ef9;
    let n = 96u32;
    let mut data = (0..n)
        .map(|_| Some(f64::from(draw(&mut seed, 100)) - 40.))
        .collect::<Vec<_>>();
    let mut terms = vec![];
    book.set_cells_atomic(
        s,
        data.iter()
            .enumerate()
            .map(|(r, x)| (r as u32, 0, x.map(I::Number)))
            .collect(),
    )
    .unwrap();
    let mut formulas = vec![];
    for row in 0..n {
        let first = draw(&mut seed, n);
        let last = first + draw(&mut seed, (n - first).min(7));
        let parent = if row == 0 || draw(&mut seed, 4) == 0 {
            None
        } else {
            Some(draw(&mut seed, row))
        };
        let term = Term {
            input: draw(&mut seed, n),
            first,
            last,
            parent,
            cut: f64::from(draw(&mut seed, 25)),
        };
        let predecessor = term
            .parent
            .map(|r| format!("A{}", r + 1))
            .unwrap_or("0".into());
        let expr = format!(
            "=IF(原始!A{}>{},SUM(原始!A{}:A{})+{},原始!A{}-{})",
            term.input + 1,
            term.cut,
            first + 1,
            last + 1,
            predecessor,
            term.input + 1,
            predecessor
        );
        formulas.push((row, 0, Some(I::Formula(expr))));
        terms.push(term);
    }
    book.set_cells_atomic(report, formulas).unwrap();
    for pass in 0..300 {
        if pass > 0 {
            let row = draw(&mut seed, n) as usize;
            data[row] = if draw(&mut seed, 5) == 0 {
                None
            } else {
                Some(f64::from(draw(&mut seed, 150)) - 60.)
            };
            book.set_cell(s, row as u32, 0, data[row].map(I::Number))
                .unwrap();
        }
        book.recalculate();
        let mut expected: Vec<f64> = vec![];
        for (row, term) in terms.iter().enumerate() {
            let v = data[term.input as usize].unwrap_or_default();
            let parent = term
                .parent
                .map(|r| expected[r as usize])
                .unwrap_or_default();
            let result = if v > term.cut {
                data[term.first as usize..=term.last as usize]
                    .iter()
                    .flatten()
                    .sum::<f64>()
                    + parent
            } else {
                v - parent
            };
            expected.push(result);
            assert_eq!(
                book.cell(report, row as u32, 0),
                Scalar::Number(result),
                "pass {pass} row {row} term {term:?}"
            );
        }
    }
}
#[test]
fn baseline_rollup_and_local_recalculation_with_22001_sparse_inputs() {
    let (mut book, s, _) = make();
    let mut data: Vec<_> = (0..20_000)
        .map(|r| (r, 0, Some(I::Number(f64::from(r + 1)))))
        .collect();
    data.extend((0..2000).map(|r| (r, 1, Some(I::Formula(format!("=A{}*2", r + 1))))));
    data.push((0, 2, Some(I::Formula("=SUM(B:B)".into()))));
    let t = Instant::now();
    book.set_cells_atomic(s, data).unwrap();
    let setup = t.elapsed();
    let t = Instant::now();
    assert_eq!(book.recalculate().evaluated, 2001);
    let full = t.elapsed();
    assert_eq!(book.cell(s, 0, 2), Scalar::Number(4_002_000.));
    let mut latency: Vec<Duration> = vec![];
    let row = 718;
    let (r1, c1) = book.ids_at(s, row, 1).unwrap();
    let (r2, c2) = book.ids_at(s, 0, 2).unwrap();
    for iter in 0..35 {
        let value = f64::from(row + 1 + iter + 1);
        let t = Instant::now();
        book.set_cell(s, row, 0, Some(I::Number(value))).unwrap();
        let stats = book.recalculate();
        let duration = t.elapsed();
        assert_eq!(stats.evaluated, 2);
        assert!(stats.evaluated_cells.contains(&(s, r1, c1)));
        assert!(stats.evaluated_cells.contains(&(s, r2, c2)));
        assert_eq!(
            book.cell(s, 0, 2),
            Scalar::Number(4_002_000. + 2. * f64::from(iter + 1))
        );
        if iter >= 5 {
            latency.push(duration);
        }
    }
    let t = Instant::now();
    book.set_cell(s, 19_999, 0, Some(I::Number(-30.))).unwrap();
    assert_eq!(book.recalculate().evaluated, 0);
    let untouched = t.elapsed();
    latency.sort();
    println!(
        "formula benchmark | inputs 20,000 + 2,001 formulas | setup {setup:?} | cold {full:?} | single edit+2 active evals, n=30 P50 {:?} P95 {:?} max {:?} | unrelated edit+0 evals {untouched:?}",
        latency[14], latency[28], latency[29]
    );
}
#[test]
fn deep_reverse_chain_uses_bounded_native_stack() {
    let (mut book, s, _) = make();
    let n = 4096;
    let mut values = (0..n)
        .map(|r| (r, 0, Some(I::Formula(format!("=A{}+1", r + 2)))))
        .collect::<Vec<_>>();
    values.push((n, 0, Some(I::Number(2.))));
    book.set_cells_atomic(s, values).unwrap();
    assert_eq!(book.recalculate().evaluated, n as usize);
    assert_eq!(book.cell(s, 0, 0), Scalar::Number(f64::from(n) + 2.));
}
#[test]
fn twenty_thousand_occupied_with_two_thousand_active_dependents() {
    let (mut book, s, _) = make();
    let mut data: Vec<_> = (0..18_000)
        .map(|row| (row, 0, Some(I::Number(f64::from(row + 1)))))
        .collect();
    data.extend((0..2000).map(|row| (row, 1, Some(I::Formula(format!("=$A$1+A{}", row + 2))))));
    let t = Instant::now();
    book.set_cells_atomic(s, data).unwrap();
    let setup = t.elapsed();
    assert_eq!(
        book.input_positions(s, wenlan_calc::Rect::new(0, 0, 18_000, 1).unwrap())
            .len(),
        20_000
    );
    let t = Instant::now();
    assert_eq!(book.recalculate().evaluated, 2_000);
    let cold = t.elapsed();
    let mut latency = vec![];
    for iteration in 0..35 {
        let drive = f64::from(iteration + 2);
        let t = Instant::now();
        book.set_cell(s, 0, 0, Some(I::Number(drive))).unwrap();
        let stats = book.recalculate();
        let elapsed = t.elapsed();
        assert_eq!(stats.evaluated, 2000);
        if iteration >= 5 {
            latency.push(elapsed);
        }
        for row in 0..2000 {
            assert_eq!(
                book.cell(s, row, 1),
                Scalar::Number(drive + f64::from(row + 2))
            );
        }
    }
    let t = Instant::now();
    book.set_cell(s, 17_999, 0, Some(I::Number(-1.))).unwrap();
    assert_eq!(book.recalculate().evaluated, 0);
    let unrelated = t.elapsed();
    latency.sort();
    println!(
        "formula shared driver | exactly 20,000 occupied = 18,000 literals + 2,000 formulas | setup {setup:?} cold {cold:?} | edit + 2,000 evaluations n=30 P50 {:?} P95 {:?} max {:?} | unrelated edit + 0 evaluations {unrelated:?}",
        latency[14], latency[28], latency[29]
    );
}
