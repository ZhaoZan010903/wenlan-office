use super::*;
use std::fs::File;
use wenlan_calc::Scalar;
use wenlan_model::id::SheetId;
use wenlan_ooxml::{
    docx::{self, Element},
    pptx::{DeckBuilder, LayoutKind, PageId, SlideDraft},
    xlsx::{Cell, Spreadsheet, Worksheet},
};
use wenlan_pdf::PdfDocument;

fn export(preview: &Preview) -> io::Result<Vec<String>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("pages.pdf");
    let cancel = AtomicBool::new(false);
    preview.export_pdf(&path, &cancel)?;
    let pdf = PdfDocument::open(File::open(&path)?, Default::default(), &cancel)?;
    assert_eq!(pdf.pages().len(), preview.page_count());
    (0..pdf.pages().len())
        .map(|p| pdf.text_layer(p, &cancel).map(|t| t.text))
        .collect()
}
fn show_page(preview: &mut Preview, page: usize) -> io::Result<()> {
    if let Some(job) = preview.update(Message::Page(page))? {
        preview.update(job.run())?;
    }
    Ok(())
}
#[test]
fn word_page_break_table_and_image_survive_screen_and_searchable_pdf() -> io::Result<()> {
    let mut source = docx::Document::new();
    source.insert_block(docx::paragraph("FirstWord"))?;
    let numerator = Element::new("m:r").with(Element::new("m:t").with_text("x"));
    let denominator = Element::new("m:r").with(Element::new("m:t").with_text("7"));
    source.insert_block(
        Element::word("p").with(
            Element::new("m:oMath").with(
                Element::new("m:f")
                    .with(Element::new("m:num").with(numerator))
                    .with(Element::new("m:den").with(denominator)),
            ),
        ),
    )?;
    source.insert_block(
        Element::word("p")
            .with(Element::word("r").with(Element::word("br").with_attr("w:type", "page"))),
    )?;
    source.insert_block(
        Element::word("tbl").with(
            Element::word("tr").with(Element::word("tc").with(docx::paragraph("SecondCell"))),
        ),
    )?;
    let mut image = Cursor::new(Vec::new());
    ::image::RgbaImage::from_pixel(2, 2, ::image::Rgba([200, 30, 10, 255]))
        .write_to(&mut image, ::image::ImageFormat::Png)
        .map_err(invalid)?;
    let rel = source.add_image("word/media/embedded.png", "image/png", image.into_inner())?;
    source.insert_block(Element::word("p").with(docx::image_run(
        &rel,
        1,
        docx::Emu(320000),
        docx::Emu(210000),
        "embedded",
    )?))?;
    let mut bytes = Vec::new();
    source.write_new(&mut bytes)?;
    let mut result = Preview::open(FileFormat::Docx, Cursor::new(bytes))?;
    assert_eq!(result.page_count(), 2);
    show_page(&mut result, 1)?;
    assert_eq!(result.current_page(), 1);
    assert!(
        result.doc.pages[1]
            .display
            .items
            .iter()
            .any(|item| matches!(item.command, DrawCommand::Image(_)))
    );
    let texts = export(&result)?;
    assert!(
        texts[0].contains("FirstWord") && texts[0].contains('7') && texts[1].contains("SecondCell"),
        "{texts:?}"
    );
    Ok(())
}
#[test]
fn excel_cells_cached_formula_and_active_sheet_survive_open_and_export() -> io::Result<()> {
    let mut one = Worksheet::new(
        SheetId::from_u128(2).unwrap(),
        "收入",
        "xl/worksheets/sheet1.xml",
    );
    one.set("B2", Cell::new(Scalar::Text("IncomeCell".into())))?;
    let mut two = Worksheet::new(
        SheetId::from_u128(3).unwrap(),
        "合计",
        "xl/worksheets/sheet2.xml",
    );
    two.set("C3", Cell::formula("=1+2", Scalar::Number(3.)))?;
    let mut source = Spreadsheet::new(one);
    source.sheets.push(two);
    source.active = 1;
    let mut bytes = Vec::new();
    source.write(&mut bytes)?;
    let mut package = wenlan_ooxml::opc::Package::open(Cursor::new(&bytes), Default::default())?;
    let mut edits = wenlan_ooxml::opc::Parts::new();
    let types = String::from_utf8(package.bytes("[Content_Types].xml")?).map_err(invalid)?;
    edits.put(
        "[Content_Types].xml",
        types
            .replace(
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
            )
            .into_bytes(),
    )?;
    let mut macro_enabled = Vec::new();
    package.rewrite(edits, &mut macro_enabled)?;
    for (format, input) in [
        (FileFormat::Xlsx, &bytes),
        (FileFormat::Xlsm, &macro_enabled),
    ] {
        let mut result = Preview::open(format, Cursor::new(input))?;
        assert_eq!(result.page_count(), 2);
        assert_eq!(result.current_page(), 1);
        assert!(result.doc.labels[1].starts_with("合计"));
        let values: Vec<_> = result.doc.pages[1]
            .display
            .items
            .iter()
            .filter_map(|item| match (&item.anchor, &item.command) {
                (Some(wenlan_model::drawing::SourceAnchor::Cell(_)), DrawCommand::Glyphs(run)) => {
                    Some(run.text.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(values.contains(&"3"), "{values:?}");
        show_page(&mut result, 0)?;
        assert!(export(&result)?[0].contains("IncomeCell"));
    }
    Ok(())
}
#[test]
fn slide_navigation_and_pdf_retain_distinct_text_and_dimensions() -> io::Result<()> {
    let deck = DeckBuilder {
        slides: vec![
            SlideDraft::new(PageId(256), LayoutKind::Cover, "CoverText", "", ""),
            SlideDraft::new(PageId(257), LayoutKind::Body, "SecondSlide", "BodyText", ""),
        ],
        ..Default::default()
    };
    let mut bytes = Vec::new();
    deck.write(&mut bytes)?;
    let mut result = Preview::open(FileFormat::Pptx, Cursor::new(bytes))?;
    assert_eq!(result.page_count(), 2);
    let wheel = || Message::Wheel(iced::mouse::ScrollDelta::Lines { x: 0., y: -1. });
    let old = result.update(wheel())?.expect("first page turn").run();
    result.update(Message::Page(0))?;
    let latest = result.update(wheel())?.expect("latest page turn");
    result.update(old)?;
    assert_eq!(
        result.current_page(),
        0,
        "painting runs after update returns"
    );
    result.update(latest.run())?;
    assert_eq!(result.status(), "幻灯片 2 / 2");
    let pixels = |y| Message::Wheel(iced::mouse::ScrollDelta::Pixels { x: 0., y });
    assert!(result.update(pixels(28.))?.is_none());
    assert!(result.update(pixels(20.))?.is_none());
    let previous = result
        .update(pixels(20.))?
        .expect("accumulated trackpad page turn");
    result.update(previous.run())?;
    assert_eq!(result.status(), "幻灯片 1 / 2");
    let p = result.doc.pages[1].display.page;
    assert!(p.width > p.height);
    let t = export(&result)?;
    assert!(
        t[0].contains("CoverText") && t[1].contains("BodyText"),
        "{t:?}"
    );
    Ok(())
}
#[test]
fn blank_word_and_worksheet_have_real_paper_or_grid() -> io::Result<()> {
    let mut word = Vec::new();
    docx::Document::new().write_new(&mut word)?;
    let document = Preview::open(FileFormat::Docx, Cursor::new(word))?;
    assert_eq!(document.page_count(), 1);
    assert!(matches!(document.handle, image::Handle::Rgba { .. }));
    let mut book = Vec::new();
    Spreadsheet::new(Worksheet::new(
        SheetId::from_u128(1).unwrap(),
        "Sheet1",
        "xl/worksheets/sheet1.xml",
    ))
    .write(&mut book)?;
    let grid = Preview::open(FileFormat::Xlsx, Cursor::new(book))?;
    assert_eq!(grid.page_count(), 1);
    assert!(
        grid.doc.pages[0]
            .display
            .items
            .iter()
            .filter(|i| matches!(i.command, DrawCommand::Path(_)))
            .count()
            >= 100
    );
    Ok(())
}
