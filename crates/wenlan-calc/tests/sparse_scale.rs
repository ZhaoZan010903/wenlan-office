use std::time::Instant;
use wenlan_calc::{
    FormulaBook, GridRead, Rect, Scalar,
    chart::{Chart, ChartCache, Kind},
    pivot::{Pivot, Summary},
};
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::*,
};

#[test]
fn sparse_full_sheet_formula_million_row_pivot_and_chart() {
    let run = |n| AxisRunId::from_u128(n).unwrap();
    let id = SheetId::from_u128(1).unwrap();
    let other = SheetId::from_u128(4).unwrap();
    let mut s = Sheet::new(id, "明细", run(2), run(3)).unwrap();
    for (r, c, input) in [
        (0, 0, CellInput::Text("地区".into())),
        (0, 1, CellInput::Text("金额".into())),
        (1, 0, CellInput::Text("东".into())),
        (1, 1, CellInput::Number(10.)),
        (MAX_ROWS - 1, 0, CellInput::Text("西".into())),
        (MAX_ROWS - 1, 1, CellInput::Number(20.)),
        (MAX_ROWS - 1, MAX_COLUMNS - 1, CellInput::Number(7.)),
    ] {
        s.set(Address::new(r, c).unwrap(), Some(input)).unwrap();
    }
    let mut summary = Sheet::new(other, "汇总", run(5), run(6)).unwrap();
    summary
        .set(
            Address::new(0, 0).unwrap(),
            Some(CellInput::Formula("=SUM('明细'!A1:XFD1048576)".into())),
        )
        .unwrap();
    let source = Rect::new(0, 0, MAX_ROWS - 1, 1).unwrap();
    let pivot = Pivot::from_sheet(&s, source, vec![0], 1, Summary::Sum).unwrap();
    let chart = Chart::new(&s, source, Kind::Line).unwrap();
    let model = Workbook {
        active: id,
        sheets: vec![s, summary],
    };
    let mut samples = Vec::new();
    for _ in 0..30 {
        let timer = Instant::now();
        let mut book = FormulaBook::from_model(&model).unwrap();
        assert_eq!(book.rows(id).unwrap().segment_count(), 1);
        assert_eq!(book.columns(id).unwrap().segment_count(), 1);
        assert_eq!(book.recalculate().evaluated, 1);
        assert_eq!(book.cell(other, 0, 0), Scalar::Number(37.));
        let report = pivot.refresh(&book).unwrap();
        assert_eq!(report.grand_total, Scalar::Number(30.));
        let mut cache = ChartCache::default();
        cache
            .refresh(
                &chart,
                &model.sheets[0],
                &book,
                book.revision(),
                None,
                false,
            )
            .unwrap();
        assert_eq!(cache.category_count, MAX_ROWS - 1);
        assert_eq!(cache.labels.len(), 2);
        assert_eq!(cache.series[0].values.len(), 2);
        samples.push(timer.elapsed().as_micros());
    }
    samples.sort_unstable();
    eprintln!(
        "8 occupied; 17179869184 formula positions; 2097152 pivot source positions; 2 chart samples: n=30 median={}us p95={}us max={}us",
        samples[14], samples[28], samples[29]
    );
}
