use super::*;
use wenlan_calc::Scalar;

fn workbook() -> io::Result<Book> {
    let sheet = Worksheet::new(
        SheetId::from_u128(1).map_err(invalid)?,
        "工作表1",
        "xl/worksheets/sheet1.xml",
    );
    let mut bytes = vec![];
    Spreadsheet::new(sheet).write(&mut bytes)?;
    Book::read(&bytes, false)
}
#[test]
fn csv_import_export_preserves_utf8_quoted_fields_and_literal_formulas() -> io::Result<()> {
    let original = "城市,\"双引号\"\"与逗号,\",编号\r\n北京,\"跨\r\n两行\",0012\r\n,=1+2,";
    let mut b = workbook()?;
    for bom in [false, true] {
        let mut input = vec![];
        if bom {
            input.extend_from_slice(&[0xef, 0xbb, 0xbf]);
        }
        input.extend_from_slice(original.as_bytes());
        b.import_csv(&input[..])?;
        assert_eq!(b.active, 1);
        assert_eq!(b.sheet().cells[&(2, 1)].formula, None);
        let mut exported = vec![];
        b.export_csv(bom, &mut exported)?;
        assert_eq!(exported.starts_with(&[0xef, 0xbb, 0xbf]), bom);
        let parsed = |bytes: Vec<u8>| {
            csv::Document::read(
                Cursor::new(bytes),
                None,
                csv::Delimiter::Comma,
                Default::default(),
            )
        };
        assert_eq!(parsed(exported)?.records, parsed(input)?.records);
        assert!(b.undo(false));
        assert_eq!(b.sheet_count(), 1);
    }
    assert!(b.import_csv(&b"\"unterminated"[..]).is_err());
    assert_eq!(b.sheet_count(), 1);
    Ok(())
}
#[test]
fn imported_color_scale_interpolates_and_tracks_edits_and_undo() -> io::Result<()> {
    let mut sheet = Worksheet::new(
        SheetId::from_u128(1).map_err(invalid)?,
        "成绩",
        "xl/worksheets/sheet1.xml",
    );
    for (a, v) in [("A1", 0.), ("A2", 25.), ("A3", 100.)] {
        sheet.set(a, Cell::new(Scalar::Number(v)))?;
    }
    let key = sheet.part.clone();
    let mut bytes = vec![];
    Spreadsheet::new(sheet).write(&mut bytes)?;
    let mut pkg = Package::open(Cursor::new(bytes), Default::default())?;
    let xml = String::from_utf8(pkg.bytes(&key)?).map_err(invalid)?;
    let gradient = r#"<conditionalFormatting sqref="A1:A3"><cfRule type="colorScale" priority="1"><colorScale><cfvo type="min"/><cfvo type="percent" val="50"/><cfvo type="max"/><color rgb="FF000000"/><color rgb="FF808080"/><color rgb="FFFFFFFF"/></colorScale></cfRule></conditionalFormatting>"#;
    let mut parts = wenlan_ooxml::opc::Parts::new();
    parts.put(
        &key,
        xml.replace("</worksheet>", &format!("{gradient}</worksheet>"))
            .into_bytes(),
    )?;
    let mut input = vec![];
    pkg.rewrite(parts, &mut input)?;
    let mut b = Book::read(&input, false)?;
    let fill = |b: &Book| {
        b.effective_colors((1, 0), &b.sheet().conditions.iter().collect::<Vec<_>>())
            .fill
    };
    assert_eq!(fill(&b), Some([64; 3]));
    b.select((2, 0), false, true);
    b.write("50")?;
    assert_eq!(fill(&b), Some([128; 3]));
    assert_eq!(fill(&Book::read(&b.bytes(&input)?, false)?), Some([128; 3]));
    assert!(b.undo(false));
    assert_eq!(fill(&b), Some([64; 3]));
    Ok(())
}
#[test]
fn copied_formula_can_be_pasted_as_its_value_and_export_retains_cached_udf() -> io::Result<()> {
    let mut b = workbook()?;
    b.paste("3\t=A1*2")?;
    b.select((0, 1), false, true);
    assert_eq!(b.tsv()?, "=A1*2");
    let value = b.selection_tsv(true)?;
    b.select((1, 0), false, true);
    b.paste_values(&value)?;
    let cell = &b.sheet().cells[&(1, 0)];
    assert_eq!(
        (cell.formula.as_ref(), &cell.value),
        (None, &Scalar::Number(6.))
    );
    b.change_layout(None, |d, i| {
        d.book.sheets[i].set("A1", Cell::formula("=PRIVATE_UDF()", Scalar::Number(42.)))
    })?;
    let mut out = vec![];
    b.export_csv(false, &mut out)?;
    assert!(out.starts_with(b"42,"));
    Ok(())
}
#[test]
fn differential_style_priority_and_validation_follow_cell_value() -> io::Result<()> {
    let mut b = workbook()?;
    b.write("20")?;
    let range = Area {
        top: 0,
        left: 0,
        bottom: 2,
        right: 0,
    };
    let rule = |dxf, priority, stop| Conditional {
        ranges: vec![range],
        kind: "cellIs".into(),
        operator: Some("greaterThan".into()),
        priority,
        dxf: Some(dxf),
        formulas: vec!["5".into()],
        stop_if_true: stop,
    };
    Arc::make_mut(&mut b.data).book.differential_styles = vec![
        CellStyle {
            fill: Some([1, 2, 3]),
            ..Default::default()
        },
        CellStyle {
            color: Some([6, 7, 8]),
            ..Default::default()
        },
    ];
    b.change_layout(None, |d, i| {
        d.book.sheets[i].conditions = vec![rule(0, 1, false), rule(1, 2, true)];
        d.book.sheets[i].validations.push(Validation {
            ranges: vec![range],
            kind: "list".into(),
            operator: None,
            allow_blank: true,
            formula1: Some("\"甲,乙\"".into()),
            formula2: None,
        });
        Ok(())
    })?;
    assert_eq!(b.validation_choices(), ["甲", "乙"]);
    b.select((1, 1), false, true);
    b.write("7")?;
    assert_eq!(
        b.condition_operand("$B1", (0, 0), (1, 0)),
        Some(Scalar::Number(7.))
    );
    assert_eq!(
        b.condition_operand("B$1", (0, 0), (1, 0)),
        Some(Scalar::Blank)
    );
    b.select((0, 0), false, true);
    let style = b.effective_colors((0, 0), &b.sheet().conditions.iter().collect::<Vec<_>>());
    assert_eq!(
        (style.fill, style.color),
        (Some([1, 2, 3]), Some([6, 7, 8]))
    );
    b.write("1")?;
    assert_eq!(
        b.effective_colors((0, 0), &b.sheet().conditions.iter().collect::<Vec<_>>())
            .fill,
        None
    );
    Ok(())
}
#[test]
fn grid_axis_edit_moves_styles_and_rebinds_references_with_undo() -> io::Result<()> {
    let mut b = workbook()?;
    b.paste("3\t=A1*2")?;
    b.edit_axis(false, true)?;
    assert_eq!(b.sheet().cells[&(1, 1)].formula.as_deref(), Some("=A2*2"));
    b.edit_axis(true, true)?;
    assert_eq!(b.sheet().cells[&(1, 2)].formula.as_deref(), Some("=B2*2"));
    b.edit_axis(true, false)?;
    assert_eq!(b.sheet().cells[&(1, 1)].value, Scalar::Number(6.));
    assert!(b.undo(false));
    assert!(b.sheet().cells.contains_key(&(1, 2)));
    Ok(())
}
