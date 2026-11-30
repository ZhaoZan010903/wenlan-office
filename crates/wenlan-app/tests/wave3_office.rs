use anyhow::{Result, ensure};
use std::io::Cursor;
use wenlan_app::office::{
    Message, Preview, SheetCmd, SheetEvent, SlideCmd, SlideEvent, workbook::Book,
};
use wenlan_calc::{
    Rect, Scalar,
    pivot::{Pivot, Summary},
};
use wenlan_model::{files::FileFormat, id::SheetId};
use wenlan_ooxml::{
    objects::{Chart, ChartKind, PivotTable},
    opc::Package,
    pptx::{DeckBuilder, LayoutKind, PageId, Presentation, SlideDraft, ThemePalette},
    xlsx::{Cell, Spreadsheet, Worksheet},
};

#[test]
fn deleting_a_sheet_preserves_pivot_sources_chart_values_history_and_saved_objects() -> Result<()> {
    let sid = SheetId::from_u128(91)?;
    let mut source = Worksheet::new(sid, "营收", "xl/worksheets/sheet1.xml");
    for (addr, value) in [
        ("A1", Scalar::Text("季度".into())),
        ("B1", Scalar::Text("收入".into())),
        ("A2", Scalar::Text("一季".into())),
        ("A3", Scalar::Text("二季".into())),
        ("B2", Scalar::Number(12.)),
    ] {
        source.set(addr, Cell::new(value))?;
    }
    source.set("B3", Cell::formula("=B2*2", Scalar::Number(24.)))?;
    let area = Rect::new(0, 0, 2, 1)?;
    let chart = Chart::from_range(&source, area, ChartKind::Column, &[[24, 100, 70]])?;
    let dest = Worksheet::new(SheetId::from_u128(92)?, "汇总", "xl/worksheets/sheet2.xml");
    let mut table = PivotTable::new(
        dest.id,
        "Report",
        0,
        0,
        Pivot::new(sid, area, vec![0], 1, Summary::Sum),
    )?;
    let mut model = Spreadsheet::new(source);
    model.sheets.push(dest);
    table.refresh(&mut model.sheets)?;
    model.objects.pivots.push(table);
    model.objects.charts.push(chart);
    let mut raw = vec![];
    model.write(&mut raw)?;
    let mut editor = Book::read(&raw, false)?;
    let values = |b: &Book| b.chart_summaries()[0].series[0].values.clone();
    assert_eq!(values(&editor), [12., 24.]);
    assert!(editor.event(SheetEvent::Cmd(SheetCmd::Delete)).is_err());
    assert_eq!(editor.sheet_count(), 2);
    editor.event(SheetEvent::Select((1, 1), false))?;
    editor.write("19")?;
    assert_eq!(values(&editor), [19., 38.]);
    editor.event(SheetEvent::Tab(1))?;
    editor.event(SheetEvent::Cmd(SheetCmd::Delete))?;
    assert_eq!(editor.sheet_count(), 1);
    assert!(editor.event(SheetEvent::Cmd(SheetCmd::Delete)).is_err());
    assert!(editor.undo(false));
    assert_eq!(editor.active, 1);
    editor.event(SheetEvent::Tab(0))?;
    assert!(editor.event(SheetEvent::Cmd(SheetCmd::Delete)).is_err());
    assert!(editor.undo(true));
    assert_eq!(editor.sheet_count(), 1);
    let saved = editor.bytes(&raw)?;
    let reopened = Spreadsheet::read(&mut Package::open(Cursor::new(saved), Default::default())?)?;
    assert_eq!(reopened.sheets.len(), 1);
    assert!(reopened.objects.pivots.is_empty());
    assert_eq!(reopened.chart_summaries(0)[0].series[0].values, [19., 38.]);
    Ok(())
}
fn send(p: &mut Preview, m: Message) -> Result<()> {
    if let Some(job) = p.update(m)? {
        p.update(job.run())?;
    }
    Ok(())
}
#[test]
fn slide_design_and_cell_edits_reopen_from_the_saved_presentation() -> Result<()> {
    let mut builder = DeckBuilder::default();
    builder.slides = vec![SlideDraft::new(
        PageId(256),
        LayoutKind::Cover,
        "工作安排",
        "本页已有正文。",
        "",
    )];
    let mut raw = vec![];
    builder.write(&mut raw)?;
    let mut p = Preview::desktop(FileFormat::Pptx, Cursor::new(&raw))?;
    let cmd = |c| Message::Slide(SlideEvent::Cmd(c));
    p.select_ribbon(1);
    send(&mut p, cmd(SlideCmd::Table))?;
    let table_id = {
        let mut ppt = Presentation::open(Cursor::new(p.bytes()?), Default::default())?;
        let page = ppt.slides()[0].id;
        let table = ppt.slide_tables(page)?.remove(0);
        let g = table.geometry.unwrap();
        for shape in ppt
            .resolved_layer(page)?
            .objects
            .iter()
            .filter(|s| s.id != table.object_id)
        {
            if let Some(b) = shape.geometry {
                assert!(
                    g.x + g.cx <= b.x
                        || b.x + b.cx <= g.x
                        || g.y + g.cy <= b.y
                        || b.y + b.cy <= g.y,
                    "overlaps {}",
                    shape.name
                );
            }
        }
        table.object_id
    };
    send(&mut p, Message::Slide(SlideEvent::EditCell(table_id, 1, 2)))?;
    send(&mut p, Message::Clipboard("验收通过".into()))?;
    send(&mut p, Message::Slide(SlideEvent::Select(None)))?;
    p.select_ribbon(2);
    for palette in ThemePalette::presets() {
        send(&mut p, cmd(SlideCmd::Palette(palette)))?;
        let mut ppt = Presentation::open(Cursor::new(p.bytes()?), Default::default())?;
        let page = ppt.slides()[0].id;
        let table = ppt.slide_tables(page)?.remove(0);
        assert_eq!(table.rows[1][2].text, "验收通过");
        assert_eq!(table.rows[0][0].fill.as_deref(), Some(palette.accent1));
        for cell in table.rows.iter().flatten().filter(|c| !c.runs.is_empty()) {
            let color = |hex: &str| -> Result<wenlan_model::drawing::Rgba> {
                let [_, r, g, b] = u32::from_str_radix(hex, 16)?.to_be_bytes();
                Ok(wenlan_model::drawing::Rgba::rgb(r, g, b))
            };
            let fill = color(cell.fill.as_deref().unwrap())?;
            for run in &cell.runs {
                assert!(
                    fill.contrast_ratio(color(run.style.color.as_deref().unwrap())?)
                        .unwrap()
                        >= 4.5,
                    "low table contrast in {}",
                    palette.name
                );
            }
        }
        ensure!(ppt.theme_colors(page)?["accent2"] == palette.accent2);
    }
    send(&mut p, Message::Undo(false))?;
    let mut ppt = Presentation::open(Cursor::new(p.bytes()?), Default::default())?;
    assert_eq!(
        ppt.theme_colors(ppt.slides()[0].id)?["accent1"],
        ThemePalette::presets()[3].accent1
    );
    Ok(())
}
