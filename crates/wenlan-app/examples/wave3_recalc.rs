//! Release benchmark using the same four formulas and single-cell update as the kernel regression.
use anyhow::{Result, ensure};
use std::time::Instant;
use wenlan_calc::{
    GridRead,
    formula::{FormulaBook, Scalar},
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{CellInput, Sheet, Workbook},
};

fn main() -> Result<()> {
    let sid = SheetId::from_u128(1)?;
    let mut full = Vec::new();
    let mut incremental = Vec::new();
    for _ in 0..5 {
        let sheet = Sheet::new(
            sid,
            "Perf100k",
            AxisRunId::from_u128(2)?,
            AxisRunId::from_u128(3)?,
        )?;
        let mut book = FormulaBook::from_excel_model(&Workbook::new(sheet))?;
        let mut edits: Vec<_> = (0..100_000u32)
            .map(|r| (r, 0, Some(CellInput::Number((r % 100 + 1) as f64))))
            .collect();
        for (row, f) in [
            "=SUM(A1:A100000)",
            "=AVERAGE(A1:A100000)",
            "=STDEV.P(A1:A100000)",
            "=PMT(0.05/12,120,B1)",
        ]
        .into_iter()
        .enumerate()
        {
            edits.push((row as u32, 1, Some(CellInput::Formula(f.into()))));
        }
        book.set_cells_atomic(sid, edits)?;
        let start = Instant::now();
        book.recalculate();
        full.push(start.elapsed().as_secs_f64() * 1000.);
        ensure!(book.cell(sid, 0, 1) == Scalar::Number(5_050_000.));
        let start = Instant::now();
        book.set_cells_atomic(sid, vec![(50_000, 0, Some(CellInput::Number(101.)))])?;
        book.recalculate();
        incremental.push(start.elapsed().as_secs_f64() * 1000.);
        ensure!(book.cell(sid, 0, 1) == Scalar::Number(5_050_100.));
    }
    println!(
        "{}",
        serde_json::json!({"rows":100000,"formulas":4,"full_ms":full,"incremental_ms":incremental})
    );
    Ok(())
}
