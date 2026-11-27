use std::{collections::BTreeSet, io::Cursor};
use wenlan_calc::{
    Rect, Scalar,
    style::{CellStyle, NumberFormat},
};
use wenlan_model::id::{FileId, SheetId};
use wenlan_ooxml::{
    opc::{Limits, Package, Parts, verify_unchanged},
    xlsx::*,
};
const WORKBOOK: &str = "xl/workbook.xml";
const SHEET: &str = "xl/worksheets/sheet1.xml";
fn fixture() -> Vec<u8> {
    let mut s = Worksheet::new(SheetId::from_u128(71).unwrap(), "数据", SHEET);
    s.set("A1", Cell::new(Scalar::Number(3.))).unwrap();
    s.set("B1", Cell::formula("=A1*2", Scalar::Number(6.)))
        .unwrap();
    let b = Spreadsheet::new(s);
    let mut out = vec![];
    b.write(&mut out).unwrap();
    out
}
fn open(bytes: Vec<u8>) -> Package<Cursor<Vec<u8>>> {
    Package::open(Cursor::new(bytes), Limits::default()).unwrap()
}
fn xml(pkg: &mut Package<Cursor<Vec<u8>>>, part: &str) -> String {
    String::from_utf8(pkg.bytes(part).unwrap()).unwrap()
}
fn with_extension() -> Vec<u8> {
    let mut pkg = open(fixture());
    let s = xml(&mut pkg, SHEET)
        .replace("<worksheet ", "<worksheet xmlns:ext='urn:vendor:one' ")
        .replace("<c r=\"B1\"", "<c ext:role='keep&#x20;unchanged' r=\"B1\"")
        .replace(
            "</f><v>6</v></c>",
            "</f><v>6</v><ext:aux ext:k='x'><!--retain--></ext:aux></c>",
        )
        .replace("</worksheet>", "<ext:future opaque='true' /></worksheet>");
    let mut p = Parts::new();
    p.put(SHEET, s.into_bytes()).unwrap();
    p.put("custom/payload.bin", vec![17, 0, 9, 255]).unwrap();
    p.content_type("custom/payload.bin", "application/octet-stream")
        .unwrap();
    p.rel(
        WORKBOOK,
        "rIdVendor",
        "urn:vendor:payload",
        "custom/payload.bin",
    )
    .unwrap();
    let mut out = vec![];
    pkg.rewrite(p, &mut out).unwrap();
    out
}
#[test]
fn durable_edits_retain_unknown_attributes_namespaces_element_spelling_and_bytes() {
    let original = with_extension();
    let mut src = open(original.clone());
    let mut b = Spreadsheet::read(&mut src).unwrap();
    let mut same = vec![];
    b.save(&mut src, &mut same).unwrap();
    assert_eq!(same, original);
    b.sheets[0]
        .set(
            "B1",
            Cell {
                value: Scalar::Number(12.),
                formula: Some("=A1*4".into()),
                style: 1,
            },
        )
        .unwrap();
    b.styles.push(Xf::new(CellStyle {
        bold: Some(true),
        number: Some(NumberFormat::Currency),
        ..Default::default()
    }));
    b.sheets[0].validations.push(Validation {
        ranges: vec![Rect::new(2, 2, 8, 2).unwrap()],
        kind: "list".into(),
        operator: None,
        allow_blank: true,
        formula1: Some("\"一,二\"".into()),
        formula2: None,
    });
    let mut out = vec![];
    b.save(&mut src, &mut out).unwrap();
    let mut after = open(out);
    let body = xml(&mut after, SHEET);
    assert!(body.contains("ext:role='keep&#x20;unchanged'"));
    assert!(body.contains("<ext:aux ext:k='x'><!--retain--></ext:aux>"));
    assert!(body.contains("<ext:future opaque='true' />"));
    assert!(body.contains("xmlns:ext='urn:vendor:one'"));
    let wb = xml(&mut after, WORKBOOK);
    assert!(wb.contains("forceFullCalc=\"1\""));
    verify_unchanged(
        &mut src,
        &mut after,
        &BTreeSet::from([SHEET.into(), WORKBOOK.into(), "xl/styles.xml".into()]),
    )
    .unwrap();
    let opened = Spreadsheet::read(&mut after).unwrap();
    assert_eq!(
        opened.sheets[0].cell("B1").unwrap(),
        b.sheets[0].cell("B1").unwrap()
    );
    assert_eq!(opened.sheets[0].validations, b.sheets[0].validations);
    let mut destination = vec![];
    let mut wrong = open(fixture());
    assert!(b.save(&mut wrong, &mut destination).is_err());
    assert!(destination.is_empty());
}
#[test]
fn read_only_boundaries_reject_rebuild_and_ambiguous_in_place_edit() {
    let mut src = open(fixture());
    let s =
        xml(&mut src, SHEET).replace("</sheetData>", "</sheetData><sheetProtection sheet=\"1\"/>");
    let mut p = Parts::new();
    p.put(SHEET, s.into_bytes()).unwrap();
    let mut bytes = vec![];
    src.rewrite(p, &mut bytes).unwrap();
    let mut src = open(bytes);
    let mut b = Spreadsheet::read(&mut src).unwrap();
    b.sheets[0]
        .set("A1", Cell::new(Scalar::Number(4.)))
        .unwrap();
    let mut out = vec![];
    assert!(b.save(&mut src, &mut out).is_err());
    assert!(out.is_empty());
    let mut p = Parts::new();
    p.put("_xmlsignatures/sig1.xml", b"<Signature/>".to_vec())
        .unwrap();
    p.content_type(
        "_xmlsignatures/sig1.xml",
        "application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml",
    )
    .unwrap();
    let mut bytes = vec![];
    src.rewrite(p, &mut bytes).unwrap();
    let mut signed = open(bytes);
    let b = Spreadsheet::read(&mut signed).unwrap();
    assert!(b.export_new(&mut out).is_err());
    assert!(b.write(&mut out).is_err());
    assert!(out.is_empty());
}
#[test]
fn shared_formula_and_error_cache_in_non_ascii_worksheets_and_bound_axis_identity() {
    let mut a = Worksheet::new(SheetId::from_u128(81).unwrap(), "数据", SHEET);
    a.set("A1", Cell::new(Scalar::Number(3.))).unwrap();
    a.set("A2", Cell::new(Scalar::Number(7.))).unwrap();
    let mut b = Spreadsheet::new(a);
    let mut t = Worksheet::new(
        SheetId::from_u128(82).unwrap(),
        "归集",
        "xl/worksheets/sheet2.xml",
    );
    t.set("B1", Cell::formula("=数据!A1+1", Scalar::Number(4.)))
        .unwrap();
    t.set("B2", Cell::formula("=数据!A2+1", Scalar::Number(8.)))
        .unwrap();
    b.sheets.push(t);
    let mut bytes = vec![];
    b.write(&mut bytes).unwrap();
    let mut src = open(bytes);
    let xml2 = xml(&mut src, "xl/worksheets/sheet2.xml")
        .replace(
            "<f>数据!A1+1</f>",
            "<f t=\"shared\" si=\"8\" ref=\"B1:B2\">数据!A1+1</f>",
        )
        .replace("<f>数据!A2+1</f>", "<f t=\"shared\" si=\"8\"/>");
    let markup = xml(&mut src, WORKBOOK);
    let mut wb = markup;
    for sheet in &b.sheets {
        wb = wb.replace(&format!(" wl:id=\"{}\"", sheet.id), "")
    }
    let mut p = Parts::new();
    p.put("xl/worksheets/sheet2.xml", xml2.into_bytes())
        .unwrap();
    p.put(WORKBOOK, wb.into_bytes()).unwrap();
    let mut bytes = vec![];
    src.rewrite(p, &mut bytes).unwrap();
    let mut src = open(bytes);
    let key = FileId::from_u128(99).unwrap();
    let mut b = Spreadsheet::read_bound(&mut src, key).unwrap();
    assert!(
        b.sheets[1]
            .cell("B2")
            .unwrap()
            .unwrap()
            .formula
            .as_ref()
            .unwrap()
            .contains("A2")
    );
    let original_model = b.model().unwrap();
    b.sheets.swap(0, 1);
    let reordered = b.model().unwrap();
    assert_eq!(
        original_model.sheets[0].rows.runs,
        reordered.sheets[1].rows.runs
    );
    assert_ne!(
        original_model.sheets[1].rows.runs,
        original_model.sheets[0].rows.runs
    );
    let other = Spreadsheet::read_bound(&mut src, FileId::from_u128(100).unwrap()).unwrap();
    assert_ne!(other.sheets[0].id, b.sheets[1].id);
    let file = xml(&mut src, SHEET).replace("<v>3</v>", "<v>5</v>");
    let mut p = Parts::new();
    p.put(SHEET, file.into_bytes()).unwrap();
    let mut changed = vec![];
    src.rewrite(p, &mut changed).unwrap();
    let reread = Spreadsheet::read_bound(&mut open(changed), key).unwrap();
    assert_eq!(reread.sheets[0].id, b.sheets[1].id);
}

#[test]
fn deleting_known_sheet_removes_the_relationship_and_override_preserving_unrelated_parts() {
    let mut b = Spreadsheet::new(Worksheet::new(
        SheetId::from_u128(1).unwrap(),
        "删除",
        SHEET,
    ));
    let mut other = Worksheet::new(
        SheetId::from_u128(2).unwrap(),
        "保留",
        "xl/worksheets/sheet2.xml",
    );
    other.set("C7", Cell::new(Scalar::Number(9.))).unwrap();
    b.sheets.push(other);
    let mut bytes = vec![];
    b.write(&mut bytes).unwrap();
    let mut src = open(bytes);
    let mut b = Spreadsheet::read(&mut src).unwrap();
    b.sheets.remove(0);
    let mut bytes = vec![];
    b.save(&mut src, &mut bytes).unwrap();
    let mut after = open(bytes);
    assert!(!after.names().any(|n| n == SHEET));
    assert!(
        !after
            .relationships(WORKBOOK)
            .iter()
            .any(|r| r.target == SHEET)
    );
    assert!(!xml(&mut after, "[Content_Types].xml").contains(SHEET));
    assert_eq!(
        Spreadsheet::read(&mut after).unwrap().sheets[0].name,
        "保留"
    );
    let mut p = Parts::new();
    let mut raw = xml(&mut src, SHEET);
    raw = raw.replace(
        "</worksheet>",
        "<extLst><ext uri=\"urn:extra\"/></extLst></worksheet>",
    );
    p.put(SHEET, raw.into_bytes()).unwrap();
    let mut bytes = vec![];
    src.rewrite(p, &mut bytes).unwrap();
    let mut unknown = open(bytes);
    let mut b = Spreadsheet::read(&mut unknown).unwrap();
    b.sheets.remove(0);
    let mut none = vec![];
    assert!(b.save(&mut unknown, &mut none).is_err());
    assert!(none.is_empty());
}

#[test]
fn edit_utf16_sheet_and_workbook_preserves_endian_bom_extension_and_recalc() {
    fn wide(text: &str, little: bool, bom: bool) -> Vec<u8> {
        let mut out = Vec::new();
        if bom {
            out.extend_from_slice(if little { &[0xff, 0xfe] } else { &[0xfe, 0xff] });
        }
        for u in text.encode_utf16() {
            out.extend(if little {
                u.to_le_bytes()
            } else {
                u.to_be_bytes()
            });
        }
        out
    }
    for (little, bom) in [(true, true), (false, true), (true, false), (false, false)] {
        let mut source = open(with_extension());
        let mut parts = Parts::new();
        for (part, little, bom) in [(SHEET, little, bom), (WORKBOOK, !little, bom)] {
            let xml = xml(&mut source, part).replace("encoding=\"UTF-8\"", "encoding=\"UTF-16\"");
            parts.put(part, wide(&xml, little, bom)).unwrap();
        }
        let mut data = Vec::new();
        source.rewrite(parts, &mut data).unwrap();
        let mut source = open(data);
        let mut book = Spreadsheet::read(&mut source).unwrap();
        book.sheets[0]
            .set("B1", Cell::formula("=A1*7", Scalar::Number(21.)))
            .unwrap();
        let mut output = Vec::new();
        book.save(&mut source, &mut output).unwrap();
        let mut reopened = open(output);
        for (part, little, expected) in [
            (SHEET, little, "ext:role='keep&#x20;unchanged'"),
            (WORKBOOK, !little, "forceFullCalc=\"1\""),
        ] {
            let bytes = reopened.bytes(part).unwrap();
            let start = wide("<?xml", little, bom);
            assert!(bytes.starts_with(&start));
            let marker = wide(expected, little, false);
            assert!(bytes.windows(marker.len()).any(|v| v == marker));
            let declaration = wide("encoding=\"UTF-16\"", little, false);
            assert!(bytes.windows(declaration.len()).any(|v| v == declaration));
        }
        verify_unchanged(
            &mut source,
            &mut reopened,
            &BTreeSet::from([WORKBOOK.into(), SHEET.into()]),
        )
        .unwrap();
        let reopened = Spreadsheet::read(&mut reopened).unwrap();
        assert_eq!(
            reopened.sheets[0].cell("B1").unwrap(),
            book.sheets[0].cell("B1").unwrap()
        );
    }
}
