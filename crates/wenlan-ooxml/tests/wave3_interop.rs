//! Wave 3 OOXML round-trip interoperability tests for Word, PowerPoint, and Excel.
use std::io::Cursor;
use wenlan_calc::{Rect, Scalar};
use wenlan_model::id::SheetId;
use wenlan_ooxml::{
    docx::{Decision, Document, Position, Reviewer, RunSpec},
    objects::{Anchor, Chart, ChartKind, ChartSeries},
    opc::{Limits, Package},
    pptx::{DeckBuilder, Geometry, Presentation, ThemePalette},
    xlsx::{Cell, Conditional, Spreadsheet, Validation, Worksheet},
};

#[test]
fn docx_comments_revisions_header_footer_table_ops_and_replace_roundtrip() -> std::io::Result<()> {
    let mut doc = Document::new();
    doc.replace_paragraph_runs(0, &[RunSpec::plain("第一段原始文本 Alpha")], None)?;
    doc.insert_paragraph(
        None,
        &[RunSpec::plain("第二段包含 alpha 关键词")],
        None,
        None,
    )?;
    doc.insert_table(
        None,
        &[
            vec!["项目".into(), "金额".into()],
            vec!["研发".into(), "100".into()],
        ],
        Some(&[3000, 3000]),
    )?;

    // Comments CRUD
    let c0 = doc.add_comment_on_paragraph(0, "张工", "2026-11-30T10:00:00Z", "请核实数据")?;
    let c1 = doc.add_comment_on_paragraph(1, "李工", "2026-11-30T10:05:00Z", "建议精简表述")?;
    assert_eq!(doc.comments().len(), 2);
    assert_eq!(doc.comments()[0].block_index, Some(0));
    assert!(doc.delete_comment(c0)?);
    assert_eq!(doc.comments().len(), 1);
    assert_eq!(doc.comments()[0].id, c1);

    // Tracking & per-revision resolution
    assert!(!doc.is_tracking());
    doc.set_tracking(true)?;
    assert!(doc.is_tracking());
    doc.track_replace(
        Position {
            paragraph: 0,
            character: 0,
        },
        Position {
            paragraph: 0,
            character: 3,
        },
        "修订首段",
        Reviewer {
            author: "审阅人",
            date: "2026-11-30T10:10:00Z",
        },
    )?;
    let revs = doc.list_revisions();
    assert!(
        revs.len() >= 2,
        "expected ins + del revisions, got {revs:?}"
    );
    let first_rev_id = revs[0].id;
    assert!(doc.resolve_revision_by_id(first_rev_id, Decision::Accept)?);
    assert!(doc.list_revisions().len() < revs.len());

    // Header & Footer
    doc.set_header_text("文澜办公 · 机密审阅稿")?;
    doc.set_footer_text("第 1 页 · 2026")?;
    assert_eq!(doc.header_text().as_deref(), Some("文澜办公 · 机密审阅稿"));
    assert_eq!(doc.footer_text().as_deref(), Some("第 1 页 · 2026"));

    // Table row/col mutations (block 2 is our table)
    let inserted_row = doc.insert_table_row(2, Some(1), Some(&["市场".into(), "250".into()]))?;
    assert_eq!(inserted_row, 2);
    let inserted_col = doc.insert_table_column(2, Some(1), Some("备注"))?;
    assert_eq!(inserted_col, 2);
    doc.update_table_cell_text(2, 2, 2, "已审批")?;
    doc.delete_table_row(2, 1)?;
    doc.delete_table_column(2, 1)?;

    // Body Find & Replace (case-insensitive)
    let replaced = doc.replace_text_in_body("alpha", "WenLan", false, true)?;
    assert_eq!(replaced, 2);

    // Save + Reopen round-trip
    let mut bytes = Vec::new();
    doc.write_new(&mut bytes)?;
    let mut pkg = Package::open(Cursor::new(bytes), Limits::default())?;
    let reopened = Document::read(&mut pkg)?;

    assert!(reopened.is_tracking());
    assert_eq!(reopened.comments().len(), 1);
    assert_eq!(reopened.comments()[0].text, "建议精简表述");
    assert_eq!(
        reopened.header_text().as_deref(),
        Some("文澜办公 · 机密审阅稿")
    );
    assert_eq!(reopened.footer_text().as_deref(), Some("第 1 页 · 2026"));
    let tbl = reopened
        .body()
        .children_named("w", "tbl")
        .next()
        .expect("reopened table");
    let parsed = reopened.parse_table(tbl)?;
    assert_eq!(parsed.rows.len(), 2);
    assert_eq!(parsed.rows[0].cells.len(), 2);
    assert_eq!(parsed.rows[0].cells[1].text, "备注");
    assert_eq!(parsed.rows[1].cells[0].text, "市场");
    assert_eq!(parsed.rows[1].cells[1].text, "已审批");
    Ok(())
}

#[test]
fn pptx_table_add_edit_and_five_theme_palettes_roundtrip() -> std::io::Result<()> {
    assert_eq!(ThemePalette::presets().len(), 5);
    let deck = DeckBuilder::default();
    let mut buf = Vec::new();
    deck.write(&mut buf)?;
    let mut pres = Presentation::open(Cursor::new(buf), Limits::default())?;
    let first = pres.slides()[0].id;
    let part = pres.slide(first)?.part.clone();

    // Add table & edit cell
    let tbl_id = pres.add_table(
        &part,
        Geometry {
            x: 600_000,
            y: 1_800_000,
            cx: 7_500_000,
            cy: 2_400_000,
            rotation: 0,
        },
        &[
            vec!["季度".into(), "营收".into(), "增长".into()],
            vec!["Q1".into(), "1200万".into(), "+18%".into()],
        ],
    )?;
    pres.set_table_cell_text(&part, tbl_id, 1, 1, "1350万")?;

    // Apply Terracotta Pitch theme palette -> writes theme1.xml
    let palette = &ThemePalette::presets()[2];
    pres.apply_theme_palette(first, palette)?;

    let digest = pres.digest();
    let mut saved = Vec::new();
    pres.write_copy(digest, &mut saved)?;

    let mut reopened = Presentation::open(Cursor::new(saved), Limits::default())?;
    let r_first = reopened.slides()[0].id;
    let colors = reopened.theme_colors(r_first)?;
    assert_eq!(
        colors.get("accent1").map(String::as_str),
        Some(palette.accent1)
    );
    assert_eq!(colors.get("bg1").map(String::as_str), Some(palette.lt1));

    let tables = reopened.slide_tables(r_first)?;
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].rows[0][0].text, "季度");
    assert_eq!(
        tables[0].rows[0][0].runs[0].style.color.as_ref(),
        colors.get("bg1")
    );
    assert_eq!(
        tables[0].rows[1][0].runs[0].style.color.as_ref(),
        colors.get("tx1")
    );
    assert_eq!(tables[0].rows[1][1].text, "1350万");
    Ok(())
}

#[test]
fn xlsx_delete_sheet_and_chart_summaries_roundtrip() -> std::io::Result<()> {
    let id1 = SheetId::from_u128(101).unwrap();
    let id2 = SheetId::from_u128(102).unwrap();
    let mut s1 = Worksheet::new(id1, "营收", "xl/worksheets/sheet1.xml");
    s1.set("A1", Cell::new(Scalar::Text("Q1".into())))?;
    s1.set("A2", Cell::new(Scalar::Text("Q2".into())))?;
    s1.set("B1", Cell::new(Scalar::Number(120.0)))?;
    s1.set("B2", Cell::new(Scalar::Number(185.0)))?;
    s1.conditions.push(Conditional {
        ranges: vec![Rect {
            top: 0,
            left: 1,
            bottom: 1,
            right: 1,
        }],
        kind: "cellIs".into(),
        operator: Some("greaterThan".into()),
        priority: 1,
        dxf: None,
        formulas: vec!["150".into()],
        stop_if_true: false,
    });
    s1.validations.push(Validation {
        ranges: vec![Rect {
            top: 0,
            left: 0,
            bottom: 1,
            right: 0,
        }],
        kind: "list".into(),
        operator: None,
        allow_blank: true,
        formula1: Some("\"Q1,Q2,Q3,Q4\"".into()),
        formula2: None,
    });
    let s2 = Worksheet::new(id2, "临时表", "xl/worksheets/sheet2.xml");

    let mut book = Spreadsheet::new(s1);
    book.sheets.push(s2);
    book.active = 1;
    book.objects.charts.push(Chart {
        sheet: id1,
        kind: ChartKind::Column,
        title: "季度营收".into(),
        anchor: Anchor::default(),
        series: vec![ChartSeries {
            title: "收入".into(),
            title_ref: None,
            category_ref: "'营收'!$A$1:$A$2".into(),
            value_ref: "'营收'!$B$1:$B$2".into(),
            color: Some([0x1E, 0x40, 0xAF]),
            categories: Default::default(),
            values: Default::default(),
            point_count: 2,
        }],
    });

    let summaries = book.chart_summaries(0);
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].title, "季度营收");
    assert_eq!(summaries[0].series[0].labels, vec!["Q1", "Q2"]);
    assert_eq!(summaries[0].series[0].values, vec![120.0, 185.0]);
    assert_eq!(book.conditional_rules(0).len(), 1);
    assert_eq!(book.validation_rules(0).len(), 1);

    // Delete second sheet, verify active clamps cleanly and last sheet is protected
    let removed = book.delete_sheet(1)?;
    assert_eq!(removed.name, "临时表");
    assert_eq!(book.sheets.len(), 1);
    assert_eq!(book.active, 0);
    assert!(book.delete_sheet(0).is_err());

    let mut out = Vec::new();
    book.write(&mut out)?;
    let mut pkg = Package::open(Cursor::new(out), Limits::default())?;
    let reopened = Spreadsheet::read(&mut pkg)?;
    assert_eq!(reopened.sheets.len(), 1);
    assert_eq!(reopened.chart_summaries(0).len(), 1);
    assert_eq!(
        reopened.chart_summaries(0)[0].series[0].values,
        vec![120.0, 185.0]
    );
    Ok(())
}
