use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read, Write},
};
use wenlan_ooxml::{
    opc::{Limits, Package},
    preserve::{self, CellEdit, Constant},
    vba::{Project, SourceState, decompress},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CONTENT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
fn literal(data: &[u8]) -> Vec<u8> {
    let mut out = vec![1];
    for chunk in data.chunks(3000) {
        let mut c = Vec::new();
        for g in chunk.chunks(8) {
            c.push(0);
            c.extend(g);
        }
        out.extend((0xb000 + (c.len() - 1) as u16).to_le_bytes());
        out.extend(c);
    }
    out
}
fn rec(v: &mut Vec<u8>, id: u16, data: &[u8]) {
    v.extend(id.to_le_bytes());
    v.extend((data.len() as u32).to_le_bytes());
    v.extend(data);
}
fn project_manifest(password: &str) -> String {
    format!(
        "Module=Budget\r\nClass=Other\r\nName=\"WenLanTest\"\r\nCMG=\"0705D8E3D8EDDBF1DBF1DBF1DBF1\"\r\nDPB=\"{password}\"\r\nGC=\"1517CAF1D6F9D7F9D706\"\r\n"
    )
}
const OPEN: &str = "0E0CD1ECDFF4E7F5E7F5E7";
fn project(cp: u16, locked: bool) -> Vec<u8> {
    let mut b = Vec::new();
    for (id, num) in [(1, 1u32), (2, 0x409), (0x14, 0x409)] {
        rec(&mut b, id, &num.to_le_bytes())
    }
    rec(&mut b, 3, &cp.to_le_bytes());
    rec(&mut b, 0x0f, &2u16.to_le_bytes());
    rec(&mut b, 0x13, &0u16.to_le_bytes());
    for (name, kind) in [("Budget", 0x21), ("Other", 0x22)] {
        rec(&mut b, 0x19, name.as_bytes());
        rec(&mut b, 0x1a, name.as_bytes());
        rec(
            &mut b,
            0x32,
            &name
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        rec(&mut b, 0x31, &4u32.to_le_bytes());
        rec(&mut b, kind, &[]);
        rec(&mut b, 0x2b, &[]);
    }
    rec(&mut b, 0x10, &[]);
    let mut f = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    f.create_storage("/VBA").unwrap();
    f.create_stream("/PROJECT")
        .unwrap()
        .write_all(project_manifest(if locked { "0000" } else { OPEN }).as_bytes())
        .unwrap();
    f.create_stream("/VBA/dir")
        .unwrap()
        .write_all(&literal(&b))
        .unwrap();
    let text = if cp == 936 {
        b"' \xd6\xd0\xce\xc4".as_slice()
    } else {
        "' 中文".as_bytes()
    };
    for (name, content) in [("Budget", text), ("Other", b"Option Explicit".as_slice())] {
        let mut z = f.create_stream(format!("/VBA/{name}")).unwrap();
        z.write_all(&[0xde, 0xad, 0xbe, 0xef]).unwrap();
        z.write_all(&literal(content)).unwrap();
    }
    f.into_inner().into_inner()
}
#[test]
fn vba_all_modules_codepages_offsets_and_opaque_protection() {
    for cp in [936, 65001] {
        let p = Project::read(Cursor::new(project(cp, false))).unwrap();
        assert_eq!(p.codepage, Some(cp));
        assert_eq!(p.state, SourceState::Available);
        assert_eq!(p.modules.len(), 2);
        assert_eq!(p.source("Budget").unwrap(), "' 中文");
        assert_eq!(p.source("Other").unwrap(), "Option Explicit");
    }
    let locked = Project::read(Cursor::new(project(936, true))).unwrap();
    assert_eq!(locked.state, SourceState::Protected);
    assert_eq!(locked.modules[0].name, "Budget");
    assert!(locked.source("Budget").is_err());
    assert!(decompress(&[1, 2, 0xb0, 1, 0, 0], 4096).is_err());
    assert!(decompress(&literal(b"abcdef"), 5).is_err());
    assert_eq!(
        decompress(&[1, 3, 0xb0, 2, b'A', 0, 0], 4).unwrap(),
        b"AAAA"
    );
}
#[test]
fn malformed_open_project_fails_closed_and_closed_manifest_stays_readable() {
    let mut f = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    f.create_stream("/PROJECT")
        .unwrap()
        .write_all(b"Module=Budget\r\nName=\"BudgetProject\"\r\n")
        .unwrap();
    let closed = Project::read(f.into_inner()).unwrap();
    assert_eq!(closed.state, SourceState::Protected);
    assert_eq!(closed.name.as_deref(), Some("BudgetProject"));
    assert_eq!(closed.modules[0].name, "Budget");
    assert!(closed.source("Budget").is_err());
    let mut f = cfb::CompoundFile::open(Cursor::new(project(65001, false))).unwrap();
    let mut s = f.open_stream("/VBA/dir").unwrap();
    s.set_len(0).unwrap();
    s.write_all(&[1, 2, 0xb0, 1, 0, 0]).unwrap();
    drop(s);
    let bad = Project::read(f.into_inner()).unwrap();
    assert_eq!(bad.state, SourceState::Unsupported);
    assert!(bad.source("Budget").is_err());
    let mut raw = vec![1, 0xff, 0x3f];
    raw.extend([0x85; 4096]);
    assert_eq!(decompress(&raw, 4096).unwrap(), [0x85; 4096]);
    assert!(decompress(&raw, 4095).is_err());
    let tail = literal(b"end");
    let mut two = raw.clone();
    two.extend_from_slice(&tail[1..]);
    let unpacked = decompress(&two, 4099).unwrap();
    assert_eq!(&unpacked[4096..], b"end");
    assert!(decompress(&two, 4098).is_err());
    let mut shortened = literal(b"short non-final VBA chunk");
    shortened.extend_from_slice(&tail[1..]);
    assert!(decompress(&shortened, 4096).is_err());
    assert!(decompress(&[1, 0, 0xb0, 0], 1).is_err());
}
fn export(parts: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        w.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
        )
        .unwrap();
        w.write_all(data).unwrap()
    }
    w.finish().unwrap().into_inner()
}
fn unpack(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut map = BTreeMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        if f.is_dir() {
            continue;
        }
        let mut b = vec![];
        f.read_to_end(&mut b).unwrap();
        map.insert(f.name().to_owned(), b);
    }
    map
}
fn entry(map: &mut BTreeMap<String, Vec<u8>>, p: &str, s: String) {
    map.insert(p.to_owned(), s.into_bytes());
}
fn fixture() -> BTreeMap<String, Vec<u8>> {
    let mut p = BTreeMap::new();
    entry(
        &mut p,
        "[Content_Types].xml",
        format!(
            "<Types xmlns='{CONTENT}'><Default Extension='rels' ContentType='application/vnd.openxmlformats-package.relationships+xml'/><Default Extension='xml' ContentType='application/xml'/><Default Extension='bin' ContentType='application/vnd.ms-office.vbaProject'/><Override PartName='/xl/workbook.xml' ContentType='application/vnd.ms-excel.sheet.macroEnabled.main+xml'/><Override PartName='/xl/worksheets/w.xml' ContentType='application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml'/></Types>"
        ),
    );
    entry(
        &mut p,
        "_rels/.rels",
        format!(
            "<Relationships xmlns='{PKG}'><Relationship Id='r0' Type='{R}/officeDocument' Target='xl/workbook.xml'/></Relationships>"
        ),
    );
    entry(
        &mut p,
        "xl/workbook.xml",
        format!(
            "<s:workbook xmlns:s='{MAIN}' xmlns:i='{R}'><s:sheets><s:sheet name='明细' sheetId='1' i:id='r1'/></s:sheets><s:calcPr calcId='6' calcMode='auto'/></s:workbook>"
        ),
    );
    entry(
        &mut p,
        "xl/_rels/workbook.xml.rels",
        format!(
            "<Relationships xmlns='{PKG}'><Relationship Id='r1' Type='{R}/worksheet' Target='worksheets/w.xml'/><Relationship Id='v' Type='http://schemas.microsoft.com/office/2006/relationships/vbaProject' Target='vbaProject.bin'/></Relationships>"
        ),
    );
    entry(
        &mut p,
        "xl/worksheets/w.xml",
        format!(
            "<s:worksheet xmlns:s='{MAIN}' xmlns:z='urn:foreign'><s:dimension ref='B2:E4' z:extra='keep'/><s:sheetData><s:row r='2'><s:c r='B2' s='1' z:extra='A&amp;B'><s:v>20</s:v></s:c><s:c r='D2'><s:f>B2*2</s:f><s:v>40</s:v></s:c></s:row><s:row r='4'><s:c r='E4' cm='1'><s:v>24</s:v></s:c></s:row></s:sheetData><z:resource z:unknown='yes'/></s:worksheet>"
        ),
    );
    entry(
        &mut p,
        "xl/pivotTables/p.xml",
        format!(
            "<pivotTableDefinition xmlns='{MAIN}'><location ref='B7:E10'/></pivotTableDefinition>"
        ),
    );
    entry(
        &mut p,
        "xl/worksheets/_rels/w.xml.rels",
        format!(
            "<Relationships xmlns='{PKG}'><Relationship Id='pv' Type='{R}/pivotTable' Target='../pivotTables/p.xml'/></Relationships>"
        ),
    );
    p.insert("xl/vbaProject.bin".into(), project(936, false));
    p.insert("vendor/blob.bin".into(), vec![7, 0, 42, 196, 253]);
    p
}
fn edit(a: &str, value: Constant) -> CellEdit {
    CellEdit {
        sheet: "明细".into(),
        address: a.into(),
        value,
    }
}
fn patch(data: &[u8], edits: &[CellEdit]) -> io::Result<Vec<u8>> {
    let mut p = Package::open(Cursor::new(data), Limits::default())?;
    let digest = p.digest();
    let mut out = vec![];
    preserve::patch_constants(&mut p, digest, edits, &mut out)?;
    Ok(out)
}
#[test]
fn utf16_original_parts_keep_endianness_bom_and_untouched_lexical_bytes() {
    for (little, bom) in [(true, true), (false, true), (true, false), (false, false)] {
        let encode = |s: &str| {
            let mut bytes = Vec::new();
            for unit in bom.then_some(0xfeff).into_iter().chain(s.encode_utf16()) {
                bytes.extend(if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            bytes
        };
        let charset = if little { "UTF-16LE" } else { "UTF-16BE" };
        let header = format!(
            "<?xml version='1.0' encoding='{charset}'?>\r\n<!--{}🍃 &amp; -->\r\n",
            "甲".repeat(4100)
        );
        let mut parts = fixture();
        let mut expected = parts.clone();
        for path in [
            "xl/workbook.xml",
            "xl/worksheets/w.xml",
            "xl/pivotTables/p.xml",
        ] {
            let original = format!("{header}{}", std::str::from_utf8(&parts[path]).unwrap());
            let changed = original
                .replace("calcMode='auto'/>", "calcMode='auto' fullCalcOnLoad=\"1\" forceFullCalc=\"1\" calcCompleted=\"0\"/>")
                .replace("<s:v>20</s:v>", "<s:v>42</s:v>")
                .replace("<s:v>40</s:v>", "");
            parts.insert(path.into(), encode(&original));
            expected.insert(path.into(), encode(&changed));
        }
        let source = export(&parts);
        let err = patch(&source, &[edit("D8", Constant::Number(42.))]).unwrap_err();
        assert!(err.to_string().contains("pivot"), "{err}");
        let output = unpack(&patch(&source, &[edit("B2", Constant::Number(42.))]).unwrap());
        assert_eq!(
            output.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>()
        );
        for (name, bytes) in expected {
            assert!(
                output[&name] == bytes,
                "byte mismatch for {charset}, BOM={bom}, {name}"
            );
        }
    }
}
#[test]
fn constants_preserve_parts_styles_formulas_and_vba_sha() {
    let map = fixture();
    let orig = export(&map);
    let mut p = Package::open(Cursor::new(&orig), Limits::default()).unwrap();
    let project = preserve::vba_project(&mut p).unwrap().unwrap();
    assert_eq!(project.source("Budget").unwrap(), "' 中文");
    assert_eq!(patch(&orig, &[]).unwrap(), orig);
    let after = unpack(
        &patch(
            &orig,
            &[
                edit("B2", Constant::Number(42.)),
                edit("C2", Constant::Text("含<&>和空格 ".into())),
                edit("Z100", Constant::Text("新行".into())),
                edit("A1", Constant::Bool(true)),
            ],
        )
        .unwrap(),
    );
    assert_eq!(
        after.keys().collect::<Vec<_>>(),
        map.keys().collect::<Vec<_>>()
    );
    for (n, old) in &map {
        if n != "xl/workbook.xml" && n != "xl/worksheets/w.xml" {
            assert_eq!(&after[n], old, "{n}")
        }
    }
    assert_eq!(
        Sha256::digest(&after["xl/vbaProject.bin"]),
        Sha256::digest(&map["xl/vbaProject.bin"])
    );
    let sheet = std::str::from_utf8(&after["xl/worksheets/w.xml"]).unwrap();
    for text in [
        "s='1' z:extra='A&amp;B'><s:v>42</s:v>",
        "<s:f>B2*2</s:f>",
        "含&lt;&amp;&gt;和空格 ",
        "r=\"Z100\"",
        "ref='A1:Z100' z:extra='keep'",
        "<z:resource z:unknown='yes'/>",
    ] {
        assert!(sheet.contains(text), "{text} in {sheet}");
    }
    assert!(
        std::str::from_utf8(&after["xl/workbook.xml"])
            .unwrap()
            .contains("fullCalcOnLoad=\"1\"")
    );
    assert!(
        !sheet.contains("<s:v>40</s:v>"),
        "changed sheet still publishes the old dependent formula result"
    );
    for a in ["D2", "E4", "D8", "XFE1"] {
        assert!(patch(&orig, &[edit(a, Constant::Blank)]).is_err(), "{a}")
    }
    let mut dst = vec![];
    assert!(
        preserve::patch_constants(&mut p, [123; 32], &[edit("B2", Constant::Blank)], &mut dst)
            .is_err()
    );
    assert!(dst.is_empty());
}
#[test]
fn signed_protected_array_and_missing_original_refuse_edits() {
    let edits = [edit("C2", Constant::Number(0.))];
    assert!(patch(&[80, 75, 3, 4], &edits).is_err());
    assert!(patch(b"not a workbook", &edits).is_err());
    let original = fixture();
    for (find, replacement) in [
        (
            "<s:sheetData>",
            "<s:sheetProtection sheet='1'/><s:sheetData>",
        ),
        ("<s:f>B2*2</s:f>", "<s:f t='array' ref='C2:D4'>B2*2</s:f>"),
    ] {
        let mut p = original.clone();
        let xml = String::from_utf8(p["xl/worksheets/w.xml"].clone())
            .unwrap()
            .replace(find, replacement);
        entry(&mut p, "xl/worksheets/w.xml", xml);
        assert!(patch(&export(&p), &edits).is_err());
    }
    let mut signed = original.clone();
    entry(&mut signed, "_xmlsignatures/origin.xml", "<origin/>".into());
    let blob = export(&signed);
    let pkg = Package::open(Cursor::new(&blob), Limits::default()).unwrap();
    assert!(pkg.is_signed());
    assert!(patch(&blob, &edits).is_err());
}
#[test]
fn table_formulas_header_totals_merged_interiors_and_signature_relationship_are_guarded() {
    let mut p = fixture();
    let ws = "xl/worksheets/w.xml";
    let sheet = std::str::from_utf8(&p[ws]).unwrap().replace(
        "</s:sheetData>",
        "</s:sheetData><s:mergeCells><s:mergeCell ref='J1:K3'/></s:mergeCells>",
    );
    entry(&mut p, ws, sheet);
    let rel = "xl/worksheets/_rels/w.xml.rels";
    let rels = std::str::from_utf8(&p[rel]).unwrap().replace(
        "</Relationships>",
        &format!(
            "<Relationship Id='tb' Type='{R}/table' Target='../tables/t.xml'/></Relationships>"
        ),
    );
    entry(&mut p, rel, rels);
    entry(
        &mut p,
        "xl/tables/t.xml",
        format!(
            "<table xmlns='{MAIN}' ref='M20:N40' totalsRowCount='1'><tableColumns count='2'><tableColumn id='1'/><tableColumn id='2'><calculatedColumnFormula>1</calculatedColumnFormula></tableColumn></tableColumns></table>"
        ),
    );
    let b = export(&p);
    for a in ["K2", "M20", "M40", "N25"] {
        assert!(patch(&b, &[edit(a, Constant::Blank)]).is_err(), "{a}")
    }
    for a in ["J1", "M25"] {
        assert!(patch(&b, &[edit(a, Constant::Number(3.))]).is_ok(), "{a}")
    }
    let rel = "_rels/.rels";
    let rels=std::str::from_utf8(&p[rel]).unwrap().replace("</Relationships>",&format!("<Relationship Id='sig' Type='{PKG}/digital-signature/origin' Target='sign/origin.xml'/></Relationships>"));
    entry(&mut p, rel, rels);
    entry(&mut p, "sign/origin.xml", "<origin/>".into());
    let signed = export(&p);
    let pkg = Package::open(Cursor::new(&signed), Limits::default()).unwrap();
    assert!(pkg.is_signed());
    assert!(patch(&signed, &[edit("M25", Constant::Bool(false))]).is_err());
}
#[test]
fn sparse_new_cells_keep_order_and_explicit_types_in_empty_rows() {
    let mut p = fixture();
    let src = format!(
        "<worksheet xmlns='{MAIN}'><dimension ref='A1'/><sheetData><row r='2' spans='1:1'/><row r='5' spans='1:1'><c r='A5' t='s'><v>0</v></c></row></sheetData></worksheet>"
    );
    entry(&mut p, "xl/worksheets/w.xml", src);
    let b = export(&p);
    let out = unpack(
        &patch(
            &b,
            &[
                edit("XFD1048576", Constant::Text("终".into())),
                edit("C2", Constant::Text("001".into())),
                edit("B5", Constant::Bool(false)),
                edit("A5", Constant::Blank),
            ],
        )
        .unwrap(),
    );
    let xml = std::str::from_utf8(&out["xl/worksheets/w.xml"]).unwrap();
    assert!(xml.contains("C2\" t=\"inlineStr\""));
    assert!(xml.contains("preserve\">001</t>"));
    assert!(xml.contains("<c r='A5'></c><c r=\"B5\" t=\"b\"><v>0</v></c>"));
    assert!(xml.contains("ref='A1:XFD1048576'"));
    assert!(!xml.contains("spans="));
    assert_eq!(xml.matches("<row ").count(), 3);
}
#[test]
#[ignore = "requires the external XlsxWriter macro01.xlsm fixture in WENLAN_TEST_MACRO01"]
fn real_macro01_unmodified_project_matches_reference() {
    let file = std::fs::read(
        std::env::var_os("WENLAN_TEST_MACRO01").expect("path to original macro01.xlsm"),
    )
    .unwrap();
    let mut p = Package::open(Cursor::new(&file), Limits::default()).unwrap();
    let v = preserve::vba_project(&mut p).unwrap().unwrap();
    assert_eq!(v.state, SourceState::Available);
    assert_eq!(v.modules.len(), 3);
    for module in &v.modules {
        assert!(
            v.source(&module.name)
                .unwrap()
                .contains("Attribute VB_Name")
        );
    }
    let data = p.bytes("xl/vbaProject.bin").unwrap();
    assert_eq!(data.len(), 13312);
    assert_eq!(
        format!("{:x}", Sha256::digest(&data)),
        "c2dc50d080e28605c6281c834bebb7cc62366d805f12afdb92bcbc3f35a7db27"
    );
    let digest = p.digest();
    let mut out = vec![];
    preserve::patch_constants(
        &mut p,
        digest,
        &[
            ("A1", Constant::Number(321.)),
            ("B3", Constant::Text("文澜原包互验".into())),
            ("C4", Constant::Number(17.)),
        ]
        .into_iter()
        .map(|(address, value)| CellEdit {
            sheet: "Sheet1".into(),
            address: address.into(),
            value,
        })
        .collect::<Vec<_>>(),
        &mut out,
    )
    .unwrap();
    let before = unpack(&file);
    let after = unpack(&out);
    assert_eq!(before.len(), after.len());
    for (k, v) in before {
        if !matches!(k.as_str(), "xl/workbook.xml" | "xl/worksheets/sheet1.xml") {
            assert_eq!(after[&k], v, "{k}")
        }
    }
    if let Some(path) = std::env::var_os("WENLAN_TEST_MACRO01_OUTPUT") {
        let mut file = std::fs::File::create_new(path)
            .expect("choose a new path for the interoperability output");
        file.write_all(&out).unwrap();
    }
    eprintln!(
        "macro01.xlsm VBA {} bytes; source state {:?}, {} modules",
        data.len(),
        v.state,
        v.modules.len()
    );
}
