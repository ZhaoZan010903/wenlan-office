use std::{
    collections::{BTreeMap, BTreeSet},
    io::Cursor,
};
use wenlan_calc::{
    FormulaError, GridRead, Rect, Scalar,
    print::{Paper, Scale},
    style::{Border, CellStyle, Horizontal, NumberFormat, Side, Underline, Vertical},
};
use wenlan_model::id::SheetId;
use wenlan_ooxml::{
    opc::{Limits, Package},
    xlsx::*,
};
fn page(n: u128, name: &str) -> Worksheet {
    Worksheet::new(
        SheetId::from_u128(n).unwrap(),
        name,
        format!("xl/worksheets/sheet{n}.xml"),
    )
}
fn roundtrip(b: &Spreadsheet) -> Spreadsheet {
    let mut data = vec![];
    b.write(&mut data).unwrap();
    assert_eq!(&data[..2], b"PK");
    Spreadsheet::read(&mut Package::open(Cursor::new(data), Limits::default()).unwrap()).unwrap()
}
fn area(t: u32, l: u32, b: u32, r: u32) -> Rect {
    Rect::new(t, l, b, r).unwrap()
}
#[test]
fn merges_styles_hidden_dimensions_notes_and_page_layout() {
    let mut s = page(1, "工作表1");
    s.merges.push(area(2, 1, 4, 3));
    s.pane = Some(FrozenPane {
        rows: 1,
        columns: 0,
        top_left: Some("A2".into()),
    });
    s.columns.push(ColumnLayout {
        first: 1,
        last: 1,
        width: Some(24.5),
        hidden: false,
        style: None,
    });
    s.columns.push(ColumnLayout {
        first: 3,
        last: 6,
        width: None,
        hidden: true,
        style: None,
    });
    s.rows.insert(
        2,
        RowLayout {
            height: Some(44.),
            ..Default::default()
        },
    );
    s.rows.insert(
        12,
        RowLayout {
            hidden: true,
            ..Default::default()
        },
    );
    s.set(
        "B3",
        Cell {
            value: Scalar::Text("标题".into()),
            formula: None,
            style: 1,
        },
    )
    .unwrap();
    s.set(
        "H8",
        Cell {
            value: Scalar::Blank,
            formula: None,
            style: 2,
        },
    )
    .unwrap();
    s.notes.insert(
        (7, 7),
        Note {
            author: "张&陈".into(),
            text: "保留 <笔记> ".into(),
        },
    );
    s.print.paper = Paper::A4;
    s.print.landscape = true;
    s.print.scale = Scale::Fit {
        wide: Some(1),
        tall: None,
    };
    s.print.row_breaks = vec![43, 85];
    s.print.column_breaks = vec![3];
    s.print.areas = vec![area(0, 0, 131, 3)];
    s.print.repeat_columns = Some((0, 1));
    s.print.repeat_rows = Some((0, 0));
    s.first_page = Some(3);
    let mut b = Spreadsheet::new(s);
    let style = CellStyle {
        bold: Some(true),
        italic: Some(true),
        size: Some(18.),
        font: Some("宋体".into()),
        color: Some([0x22, 0x44, 0x66]),
        fill: Some([0xdd, 0xff, 0xff]),
        horizontal: Some(Horizontal::Center),
        ..Default::default()
    };
    b.styles.push(Xf::new(style.clone()));
    b.styles.push(Xf::new(CellStyle {
        fill: Some([17, 34, 51]),
        number: Some(NumberFormat::Percent),
        ..Default::default()
    }));
    let reopened = roundtrip(&b);
    let s = &reopened.sheets[0];
    assert_eq!(
        reopened.styles[s.cell("B3").unwrap().unwrap().style].style,
        style
    );
    assert_eq!(
        reopened.styles[s.cell("H8").unwrap().unwrap().style]
            .style
            .number,
        Some(NumberFormat::Percent)
    );
    assert_eq!(s.merges, vec![area(2, 1, 4, 3)]);
    assert_eq!(s.columns[0].width, Some(24.5));
    assert_eq!(s.rows[&2].height, Some(44.));
    assert!(s.rows[&12].hidden && s.columns[1].hidden);
    assert_eq!(s.pane.as_ref().unwrap().rows, 1);
    assert_eq!(s.notes[&(7, 7)].text, "保留 <笔记> ");
    assert_eq!(s.notes[&(7, 7)].author, "张&陈");
    assert_eq!(s.print.areas, vec![area(0, 0, 131, 3)]);
    assert_eq!(s.print.repeat_columns, Some((0, 1)));
    assert_eq!(s.print.repeat_rows, Some((0, 0)));
    assert_eq!(s.first_page, Some(3));
    assert_eq!(s.print.column_breaks, vec![3]);
    assert_eq!(s.print.row_breaks, vec![43, 85]);
    assert_eq!(s.print.paper, Paper::A4);
    assert!(s.print.landscape);
    assert!(matches!(
        s.print.scale,
        Scale::Fit {
            wide: Some(1),
            tall: None
        }
    ));
    let editor = reopened.editor().unwrap();
    assert!(editor.dimensions(s.id).unwrap().freeze_header);
    assert!(
        !editor
            .book()
            .rows(s.id)
            .unwrap()
            .to_model()
            .segments
            .iter()
            .all(|v| !v.hidden)
    );
}
#[test]
fn visible_row_borders_format_codes_and_native_sheet_rules() {
    let mut s = page(1, "甲'表");
    s.set(
        "A1",
        Cell {
            value: Scalar::Number(12345.678),
            formula: None,
            style: 1,
        },
    )
    .unwrap();
    s.set(
        "B3",
        Cell {
            value: Scalar::Number(0.00341),
            formula: None,
            style: 2,
        },
    )
    .unwrap();
    s.filter = Some(Filter {
        area: area(0, 0, 2, 2),
        values: BTreeMap::from([(0, vec!["三月".into()])]),
        blanks: BTreeSet::new(),
    });
    s.validations.push(Validation {
        ranges: vec![area(1, 3, 1_048_575, 3), area(0, 5, 9, 5)],
        kind: "list".into(),
        operator: None,
        allow_blank: true,
        formula1: Some("\"计划,完成\"".into()),
        formula2: None,
    });
    s.conditions.push(Conditional {
        ranges: vec![area(1, 1, 2, 2)],
        kind: "cellIs".into(),
        operator: Some("greaterThan".into()),
        priority: 1,
        dxf: Some(0),
        formulas: vec!["60".into()],
        stop_if_true: false,
    });
    let mut b = Spreadsheet::new(s);
    b.styles.push(Xf::new(CellStyle {
        borders: Some(BTreeMap::from([
            (Side::Left, Border::Thin),
            (Side::Top, Border::Thin),
        ])),
        underline: Some(Underline::Double),
        strike: Some(true),
        vertical: Some(Vertical::Top),
        number: Some(NumberFormat::GroupedDecimal),
        ..Default::default()
    }));
    b.styles.push(Xf::new(CellStyle {
        borders: Some(BTreeMap::from([(Side::Bottom, Border::Thin)])),
        number: Some(NumberFormat::Scientific),
        ..Default::default()
    }));
    b.differential_styles.push(CellStyle {
        fill: Some([255, 221, 85]),
        ..Default::default()
    });
    let reopened = roundtrip(&b);
    let s = &reopened.sheets[0];
    assert_eq!(reopened.styles, b.styles);
    assert_eq!(reopened.differential_styles, b.differential_styles);
    assert_eq!(s.validations, b.sheets[0].validations);
    assert_eq!(s.filter, b.sheets[0].filter);
    assert_eq!(s.conditions, b.sheets[0].conditions);
    assert!(s.cell("B2").unwrap().is_none());
    assert_eq!(
        reopened.styles[1].style.number.unwrap().format(12345.678),
        "12,345.68"
    );
    assert_eq!(
        reopened.styles[2].style.number.unwrap().format(0.00341),
        "3.41E-03"
    );
    reopened.editor().unwrap();
}
#[test]
fn typed_sparse_cells_caches_and_rebinding_during_append() {
    let mut s = page(17, "工作表1");
    for (addr, v, style) in [
        ("A1", Scalar::Text("001".into()), 0),
        ("B1", Scalar::Number(3.), 1),
        ("B2", Scalar::Number(14.), 2),
        ("XFD1048576", Scalar::Boolean(false), 0),
        ("C1", Scalar::Error(FormulaError::Na), 0),
    ] {
        s.set(
            addr,
            Cell {
                style,
                ..Cell::new(v)
            },
        )
        .unwrap()
    }
    let mut b = Spreadsheet::new(s);
    for format in [NumberFormat::Currency, NumberFormat::Number] {
        b.styles.push(Xf::new(CellStyle {
            number: Some(format),
            ..Default::default()
        }))
    }
    let mut report = page(18, "汇总");
    report
        .set(
            "A1",
            Cell::formula("=SUM(工作表1!B1:B2)", Scalar::Number(17.)),
        )
        .unwrap();
    b.sheets.push(report);
    let reopened = roundtrip(&b);
    assert_eq!(reopened.sheets[0].id, b.sheets[0].id);
    assert_eq!(reopened.sheets[0].cells, b.sheets[0].cells);
    assert_eq!(reopened.sheets[1].cells, b.sheets[1].cells);
    let mut joined = Spreadsheet::new(page(17, "工作表1"));
    joined.append_sheets(reopened).unwrap();
    assert_eq!(joined.sheets[1].name, "工作表1 (2)");
    assert_ne!(joined.sheets[1].id, joined.sheets[0].id);
    let calc = joined.formula_book().unwrap();
    assert_eq!(calc.cell(joined.sheets[2].id, 0, 0), Scalar::Number(17.));
    assert_eq!(
        joined.sheets[1].cell("A1").unwrap().unwrap().value,
        Scalar::Text("001".into())
    );
    assert!(Package::open(Cursor::new(b"not-a-workbook".to_vec()), Limits::default()).is_err());
}
#[test]
#[ignore = "external office10 Excel workbook; run explicitly with WENLAN_XLSX_SAMPLE or adjacent fixture"]
fn physical_40002_cell_print_sample_when_installed() {
    use std::{fs::File, path::PathBuf};
    let path = std::env::var_os("WENLAN_XLSX_SAMPLE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../.toolchains/office10-samples/05-远端单元格与分页.xlsx")
        });
    assert!(
        path.is_file(),
        "expected external XLSX at {}",
        path.display()
    );
    let timer = std::time::Instant::now();
    let mut pkg = Package::open(File::open(&path).unwrap(), Limits::default()).unwrap();
    let mut source = Spreadsheet::read(&mut pkg).unwrap();
    let opened = timer.elapsed();
    let s = &source.sheets[0];
    assert_eq!(s.cells.len(), 40_002);
    let formulas = s
        .cells
        .values()
        .filter_map(|c| c.formula.as_deref())
        .collect::<Vec<_>>();
    assert_eq!(formulas, ["=A2+B2"]);
    assert!(matches!(&s.cell("BTT100000").unwrap().unwrap().value,Scalar::Text(t)if !t.is_empty()));
    assert_eq!(s.print.repeat_rows, Some((0, 0)));
    assert_eq!(s.print.areas, vec![area(0, 0, 131, 3)]);
    assert!(s.print.landscape);
    assert_eq!(s.print.paper, Paper::A4);
    let mut out = vec![];
    let export = std::time::Instant::now();
    source.export_new(&mut out).unwrap();
    let written = export.elapsed();
    let readback = std::time::Instant::now();
    let second =
        Spreadsheet::read(&mut Package::open(Cursor::new(out), Limits::default()).unwrap())
            .unwrap();
    assert_eq!(second.sheets[0].cells, s.cells);
    assert_eq!(second.sheets[0].print.areas, s.print.areas);
    assert_eq!(second.sheets[0].print.repeat_rows, s.print.repeat_rows);
    assert!(second.sheets[0].print.landscape);
    let reopened = readback.elapsed();
    eprintln!("05 timings (test profile) open={opened:?} export={written:?} reopen={reopened:?}");
    eprintln!(
        "office10 {} occupied; formulas={formulas:?}; BTT100000={:?}",
        s.cells.len(),
        s.cell("BTT100000").unwrap()
    );
    let t = std::time::Instant::now();
    source.sheets[0]
        .set(
            "BTT100000",
            Cell {
                style: 2,
                ..Cell::new(Scalar::Text("边界改写".into()))
            },
        )
        .unwrap();
    let mut edited = vec![];
    source.save(&mut pkg, &mut edited).unwrap();
    let mut edited = Package::open(Cursor::new(edited), Limits::default()).unwrap();
    let read = Spreadsheet::read(&mut edited).unwrap();
    assert_eq!(
        read.sheets[0].cell("BTT100000").unwrap(),
        source.sheets[0].cell("BTT100000").unwrap()
    );
    wenlan_ooxml::opc::verify_unchanged(
        &mut pkg,
        &mut edited,
        &BTreeSet::from(["xl/workbook.xml".into(), "xl/worksheets/sheet1.xml".into()]),
    )
    .unwrap();
    eprintln!(
        "05 source-preserving edit, reopen and byte verification {:?}",
        t.elapsed()
    );
}
