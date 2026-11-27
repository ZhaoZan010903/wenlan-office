use std::{error::Error, io::Cursor};
use wenlan_calc::{
    FormulaBook, GridRead, Rect as SheetRect,
    print::{PrintSetup, Scale},
};
use wenlan_doc::{
    display::{
        sources::{PrintBand, PrintWindow, RankedCell, TextWindow, sheet_print_page},
        txt_viewport,
    },
    shaping::{Shaper, TextStyle},
    text::TextDocument,
};
use wenlan_model::{
    Validate,
    drawing::{CellAnchor, DrawCommand, Point, Rect, SourceAnchor},
    id::{AxisRunId, BlockId, DocumentId, SheetId},
    sheet::{Address, CellInput, Sheet, Workbook},
};
#[test]
fn calc_selected_page_repeats_title_row_and_column_with_scaled_stable_anchors()
-> Result<(), Box<dyn Error>> {
    let id = SheetId::from_u128(1)?;
    let document = DocumentId::from_u128(2)?;
    let mut sheet = Sheet::new(
        id,
        "打印",
        AxisRunId::from_u128(3)?,
        AxisRunId::from_u128(4)?,
    )?;
    for (r, c, text) in [
        (0, 0, "title"),
        (0, 2, "header"),
        (2, 0, "row"),
        (2, 2, "body"),
        (1, 1, "excluded"),
    ] {
        sheet.set(Address::new(r, c)?, Some(CellInput::Text(text.into())))?;
    }
    let grid = FormulaBook::from_model(&Workbook::new(sheet))?;
    let r = grid.rows(id).unwrap();
    let c = grid.columns(id).unwrap();
    let used = SheetRect::new(0, 0, 3, 3)?;
    let setup = PrintSetup {
        areas: vec![used],
        repeat_rows: Some((0, 0)),
        repeat_columns: Some((0, 0)),
        row_breaks: vec![2],
        column_breaks: vec![2],
        scale: Scale::Percent(80),
        ..Default::default()
    };
    let plan = setup.paginate(r, c, used)?;
    assert_eq!(plan.page_count, 4);
    let p = plan.page(3).unwrap();
    let band = |b: wenlan_calc::print::Band| PrintBand {
        first: b.first,
        last: b.last,
        repeated: b.repeated,
    };
    let w = PrintWindow {
        rows: band(p.rows),
        columns: band(p.columns),
        scale: p.scale,
        origin_pt: Point { x: 36., y: 44. },
    };
    let page = Rect {
        x: 0.,
        y: 0.,
        width: plan.paper_mm.0 * 72. / 25.4,
        height: plan.paper_mm.1 * 72. / 25.4,
    };
    let mut visits = 0;
    let mut sh = Shaper::new();
    let display = sheet_print_page(
        &mut sh,
        page,
        w,
        |i| r.pixel_at(i),
        |i| c.pixel_at(i),
        |rows, cols| {
            let area =
                SheetRect::new(*rows.start(), *cols.start(), *rows.end(), *cols.end()).unwrap();
            visits += 1;
            let mut found = Vec::new();
            grid.visit(id, area, &mut |row, column, value| {
                let (rid, cid) = grid.ids_at(id, row, column).unwrap();
                found.push(RankedCell {
                    row,
                    column,
                    anchor: CellAnchor {
                        document,
                        sheet: id,
                        row: rid,
                        col: cid,
                    },
                    value: value.to_string(),
                    style: TextStyle::default(),
                    fill: None,
                });
            });
            Ok(found)
        },
    )?;
    assert_eq!(visits, 4);
    display.validate()?;
    let mut coords = vec![];
    let mut labels = String::new();
    for item in display.items {
        if let Some(SourceAnchor::Cell(a)) = &item.anchor
            && let DrawCommand::Path(path) = &item.command
        {
            let position = grid.address_of(id, a.row, a.col).unwrap();
            let wenlan_model::drawing::PathElement::Move(pt) = path.path.elements[0] else {
                panic!("expected cell rect")
            };
            coords.push((position, pt.x, pt.y));
        }
        if let DrawCommand::Glyphs(run) = item.command {
            labels.push_str(&run.text);
        }
    }
    assert!(
        labels.contains("title")
            && labels.contains("header")
            && labels.contains("row")
            && labels.contains("body")
            && !labels.contains("excluded")
    );
    assert_eq!(coords.len(), 4);
    assert_eq!(coords[0], ((0, 0), 36., 44.));
    assert_eq!(coords[3].0, (2, 2));
    assert!((coords[3].1 - (36. + c.pixel_at(1).unwrap() as f64 * 0.75 * p.scale)).abs() < 0.01);
    assert!((coords[3].2 - (44. + r.pixel_at(1).unwrap() as f64 * 0.75 * p.scale)).abs() < 0.01);
    Ok(())
}
#[test]
fn txt_visible_utf16_slice_extends_surrogate_boundary_and_anchors_logical_bytes()
-> Result<(), Box<dyn Error>> {
    let raw = "忽略\r\nA😀Z\r尾";
    let doc = TextDocument::open(&mut Cursor::new(raw.as_bytes()), None)?;
    let page = Rect {
        x: 10.,
        y: 8.,
        width: 240.,
        height: 70.,
    };
    let list = txt_viewport(
        &mut Shaper::new(),
        DocumentId::from_u128(1)?,
        BlockId::from_u128(2)?,
        &doc,
        TextWindow {
            lines: 1..2,
            columns: 2..3,
        },
        &TextStyle::default(),
        page,
    )?;
    list.validate()?;
    let mut text = String::new();
    for item in list.items {
        if let DrawCommand::Glyphs(run) = item.command {
            text.push_str(&run.text);
            let Some(SourceAnchor::Text(a)) = item.anchor else {
                panic!("missing glyph source anchor")
            };
            assert_eq!(a.start, "忽略\nA".len() as u64);
            assert_eq!(a.end, a.start + 4);
        }
    }
    assert_eq!(text, "😀");
    Ok(())
}
