use std::{
    collections::BTreeSet,
    fs,
    io::{self, Cursor},
    path::{Path, PathBuf},
};
use wenlan_ooxml::{
    opc::{Limits, Package, Parts, verify_unchanged},
    replace::{self, Location},
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const M: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";
const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WORD: &str = "wordprocessingml.document";
const PPT: &str = "presentationml.presentation";
const XLS: &str = "spreadsheetml.sheet";

fn base(main: &str, fmt: &str, xml: Vec<u8>) -> Parts {
    let mut parts = Parts::new();
    parts
        .default_content_type("xml", "application/xml")
        .unwrap();
    parts
        .default_content_type("bin", "application/octet-stream")
        .unwrap();
    parts
        .content_type(
            main,
            &format!("application/vnd.openxmlformats-officedocument.{fmt}.main+xml"),
        )
        .unwrap();
    parts
        .rel("", "idMain", &format!("{REL}/officeDocument"), main)
        .unwrap();
    parts.put(main, xml).unwrap();
    parts
        .put(
            "customXml/item42.xml",
            b"<item>&#x65E7;&#x540D;&#x79F0;</item>".to_vec(),
        )
        .unwrap();
    parts
        .put("media/opaque.bin", vec![0, 255, 1, 13, 10])
        .unwrap();
    parts
        .rel(main, "opaque", "urn:opaque", "media/opaque.bin")
        .unwrap();
    parts
}
fn child(parts: &mut Parts, main: &str, id: &str, ty: &str, path: &str, xml: String) {
    parts.rel(main, id, &format!("{REL}/{ty}"), path).unwrap();
    parts.put(path, xml.into_bytes()).unwrap();
}
fn finish(parts: Parts) -> Vec<u8> {
    let mut b = Vec::new();
    parts.finish(&mut b).unwrap();
    b
}
fn open(bytes: &[u8]) -> Package<Cursor<&[u8]>> {
    Package::open(Cursor::new(bytes), Limits::default()).unwrap()
}
fn word(text: &str) -> Vec<u8> {
    format!("<w:document xmlns:w='{W}' xmlns:m='{M}'><w:body>{text}</w:body></w:document>")
        .into_bytes()
}
fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}
const WORD_RUNS: &str = "<w:p><w:r><w:t>旧</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>名称</w:t></w:r><w:r><w:fldChar w:fldCharType='begin'/></w:r><w:r><w:instrText>REF example</w:instrText></w:r><w:r><w:fldChar w:fldCharType='separate'/></w:r><w:r><w:t>旧名称</w:t></w:r><w:r><w:fldChar w:fldCharType='end'/></w:r></w:p>";
fn presentation(notes: bool) -> Vec<u8> {
    let main = "ppt/presentation.xml";
    let mut parts=base(main,PPT,format!("<p:presentation xmlns:p='{P}' xmlns:r='{REL}'><p:sldIdLst><p:sldId id='256' r:id='first'/></p:sldIdLst></p:presentation>").into_bytes());
    let slide = "ppt/slides/slide1.xml";
    let object = format!(
        "<p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:rPr b='1'/><a:t>旧</a:t></a:r><a:r><a:t>名称</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld>"
    );
    child(
        &mut parts,
        main,
        "first",
        "slide",
        slide,
        format!("<p:sld xmlns:p='{P}' xmlns:a='{A}'>{object}</p:sld>"),
    );
    if notes {
        child(
            &mut parts,
            slide,
            "notes",
            "notesSlide",
            "ppt/notes/note.xml",
            format!("<p:notes xmlns:p='{P}' xmlns:a='{A}'>{object}</p:notes>"),
        )
    }
    finish(parts)
}
fn workbook(rows: &str, shared: &str, end: &str) -> Parts {
    let main = "xl/workbook.xml";
    let mut parts=base(main,XLS,format!("<workbook xmlns='{S}' xmlns:r='{REL}'><sheets><sheet name='明细' sheetId='1' r:id='s'/></sheets></workbook>").into_bytes());
    child(
        &mut parts,
        main,
        "s",
        "worksheet",
        "xl/worksheets/sheet1.xml",
        format!("<worksheet xmlns='{S}'><sheetData>{rows}</sheetData>{end}</worksheet>"),
    );
    child(
        &mut parts,
        main,
        "sst",
        "sharedStrings",
        "xl/sharedStrings.xml",
        format!("<sst xmlns='{S}' uniqueCount='1'>{shared}</sst>"),
    );
    parts
}
const SST: &str = "<si><r><t>旧</t></r><r><rPr><b/></rPr><t>名称</t></r></si>";
const ROWS: &str = "<row r='1'><c r='A1' t='s'><v>0</v></c></row><row r='2'><c r='A2'><f>IF(A1=\"旧名称\",1,0)</f><v>1</v></c></row>";
fn checked(src: &[u8], needle: &str, new: &str, wanted: usize) -> (Vec<u8>, replace::Report) {
    let mut pkg = open(src);
    let hash = pkg.digest();
    let mut hits = Vec::new();
    let count = replace::preview(&mut pkg, hash, needle, |m| {
        hits.push(m);
        Ok(())
    })
    .unwrap();
    assert_eq!((count, hits.len()), (wanted as u64, wanted));
    assert!(hits.iter().all(|m| m.context.contains(needle)));
    let mut output = vec![];
    let result = replace::write_copy(&mut pkg, hash, needle, new, &mut output).unwrap();
    assert_eq!(result.matches, count);
    let mut after = open(&output);
    assert_eq!(
        pkg.names().collect::<BTreeSet<_>>(),
        after.names().collect::<BTreeSet<_>>()
    );
    verify_unchanged(&mut pkg, &mut after, &result.changed_parts).unwrap();
    (output, result)
}
fn xml(bytes: &[u8], part: &str) -> String {
    String::from_utf8(open(bytes).bytes(part).unwrap()).unwrap()
}

#[test]
fn original_desktop_three_archives_first_run_style_field_formula_and_untouched_parts() {
    for (src, changed) in [
        (
            finish(base("word/document.xml", WORD, word(WORD_RUNS))),
            "word/document.xml",
        ),
        (presentation(false), "ppt/slides/slide1.xml"),
        (finish(workbook(ROWS, SST, "")), "xl/sharedStrings.xml"),
    ] {
        let (out, r) = checked(&src, "旧名称", "新 & 名称", 1);
        assert_eq!(r.changed_parts, BTreeSet::from([changed.into()]));
        let x = xml(&out, changed);
        assert!(x.contains("新 &amp; 名称"));
        if changed.starts_with("word") {
            assert!(x.contains("<w:t>旧名称</w:t>"));
            assert!(x.contains("<w:rPr><w:b/></w:rPr><w:t></w:t>"));
            assert!(x.contains("REF example"));
        } else if changed.starts_with("ppt") {
            assert!(x.contains("<a:rPr b='1'/><a:t>新 &amp; 名称</a:t>"))
        } else {
            assert!(x.contains("<rPr><b/></rPr><t></t>"));
            assert!(xml(&out, "xl/worksheets/sheet1.xml").contains("IF(A1=\"旧名称\",1,0)"));
        }
    }
}
#[test]
fn all_word_stories_cross_paragraph_fields_math_deletions_and_hyperlink_boundaries() {
    let main = "custom/body.xml";
    let body = format!(
        "{}{}{}{}{}{}",
        p("一旧名称二旧名称三"),
        "<w:p><w:r><w:t>旧</w:t><w:tab/><w:t>名称</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>旧</w:t></w:r><w:hyperlink><w:r><w:t>名称</w:t></w:r></w:hyperlink></w:p>",
        "<w:p><w:ins><w:r><w:fldChar w:fldCharType='begin'/></w:r></w:ins></w:p>",
        p("旧名称"),
        "<w:p><w:r><w:fldChar w:fldCharType='end'/></w:r><m:oMath><m:r><m:t>旧名称</m:t></m:r></m:oMath><w:fldSimple w:instr='REF a'><w:r><w:t>旧名称</w:t></w:r></w:fldSimple><w:del><w:r><w:delText>旧名称</w:delText></w:r></w:del></w:p>"
    );
    let mut parts = base(main, WORD, word(&body));
    for (role, tag) in [
        ("header", "hdr"),
        ("footer", "ftr"),
        ("footnotes", "footnotes"),
        ("endnotes", "endnotes"),
    ] {
        child(
            &mut parts,
            main,
            role,
            role,
            &format!("stories/{tag}.xml"),
            format!("<w:{tag} xmlns:w='{W}'>{}</w:{tag}>", p("旧名称")),
        );
    }
    let src = finish(parts);
    let (out, report) = checked(&src, "旧名称", "新名称", 6);
    assert_eq!(report.changed_parts.len(), 5);
    let x = xml(&out, main);
    assert_eq!(x.matches("新名称").count(), 2);
    assert!(x.contains("<m:t>旧名称</m:t>"));
    assert!(x.contains("w:instr='REF a'><w:r><w:t>旧名称"));
    assert!(x.contains("<w:delText>旧名称"));
}
#[test]
fn paragraph_offsets_all_hits_utf16_bom_and_speaker_notes() {
    let mut original = String::from_utf8(word(&p("🚲&amp;旧名称旧名称尾"))).unwrap();
    original = original
        .replace("w:", "别:")
        .replace("xmlns:w=", "xmlns:别=");
    for little in [true, false] {
        let mut wide = if little {
            vec![255, 254]
        } else {
            vec![254, 255]
        };
        for c in original.encode_utf16() {
            wide.extend(if little {
                c.to_le_bytes()
            } else {
                c.to_be_bytes()
            })
        }
        let src = finish(base("word/document.xml", WORD, wide));
        let mut pkg = open(&src);
        let digest = pkg.digest();
        let mut spans = vec![];
        replace::preview(&mut pkg, digest, "旧名称", |hit| {
            assert_eq!(
                hit.location,
                Location::Paragraph {
                    number: 1,
                    segment: 0
                }
            );
            spans.push(hit.utf8);
            Ok(())
        })
        .unwrap();
        assert_eq!(spans, vec![5..14, 14..23]);
        let (out, _) = checked(&src, "旧名称", "💡 <&>", 2);
        let raw = open(&out).bytes("word/document.xml").unwrap();
        assert_eq!(&raw[..2], if little { &[255, 254] } else { &[254, 255] });
        let units = raw[2..]
            .chunks_exact(2)
            .map(|b| {
                if little {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            original.replace("旧名称", "💡 &lt;&amp;&gt;")
        );
    }
    let (out, r) = checked(&presentation(true), "旧名称", " 加空格 ", 2);
    assert_eq!(r.changed_parts.len(), 2);
    assert!(xml(&out, "ppt/notes/note.xml").contains("xml:space=\"preserve\"> 加空格 "));
}
#[test]
fn mixed_shared_string_consumers_keep_protected_uses_and_inline_run_styles() {
    let rows = "<row r='1'><c r='A1' t='s'><v>0</v></c><c r='B1' t='s' cm='1'><v>0</v></c><c r='C1' t='inlineStr'><is><r><t>原旧</t></r><r><rPr><i/></rPr><t>名称末</t></r></is></c></row><row r='2'><c r='A2'><f t='array' ref='A2:B2'>1</f><v>1</v></c><c r='B2' t='s'><v>0</v></c></row><row r='3'><c r='A3' t='s'><v>0</v></c><c r='B3' t='s'><v>0</v></c></row><row r='4'><c r='A4' t='s'><v>0</v></c></row>";
    let mut parts = workbook(
        rows,
        SST,
        "<mergeCells><mergeCell ref='A3:B3'/></mergeCells>",
    );
    child(
        &mut parts,
        "xl/worksheets/sheet1.xml",
        "pivot",
        "pivotTable",
        "xl/pivots/one.xml",
        format!("<pivotTableDefinition xmlns='{S}'><location ref='A4:D9'/></pivotTableDefinition>"),
    );
    child(
        &mut parts,
        "xl/workbook.xml",
        "protected",
        "worksheet",
        "xl/worksheets/locked.xml",
        format!(
            "<worksheet xmlns='{S}'><sheetData>{ROWS}</sheetData><sheetProtection sheet='1'/></worksheet>"
        ),
    );
    let src = finish(parts);
    let mut pkg = open(&src);
    let digest = pkg.digest();
    let mut positions = vec![];
    replace::preview(&mut pkg, digest, "旧名称", |hit| {
        positions.push(hit.location);
        Ok(())
    })
    .unwrap();
    assert_eq!(
        positions,
        ["A1", "C1", "A3"].map(|c| Location::Cell(c.into()))
    );
    let (out, report) = checked(&src, "旧名称", "新", 3);
    assert_eq!(report.changed_parts.len(), 2);
    let s = xml(&out, "xl/sharedStrings.xml");
    assert!(s.contains("uniqueCount='2'"));
    assert!(s.contains(SST));
    assert!(s.contains("<r><t>新</t></r><r><rPr><b/></rPr><t></t></r>"));
    let s = xml(&out, "xl/worksheets/sheet1.xml");
    for cell in ["A1", "A3"] {
        assert!(s.contains(&format!("r='{cell}' t='s'><v>1</v>")))
    }
    for cell in ["B2", "B3", "A4"] {
        assert!(s.contains(&format!("r='{cell}' t='s'><v>0</v>")))
    }
    assert!(s.contains("<t>原新</t></r><r><rPr><i/></rPr><t>末</t>"));
    assert!(s.contains("cm='1'><v>0</v>"));
}

#[test]
fn bound_original_exclusive_save_signature_guards_and_cancelled_preview() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("原.docx");
    let dst = dir.path().join("副本.docx");
    let bytes = finish(base("word/document.xml", WORD, word(WORD_RUNS)));
    fs::write(&src, &bytes).unwrap();
    let mut pkg = open(&bytes);
    let digest = pkg.digest();
    assert!(
        replace::preview(&mut pkg, digest, "旧名称", |_| Err(io::Error::other(
            "cancelled"
        )))
        .is_err()
    );
    let mut out = Vec::new();
    assert!(replace::write_copy(&mut pkg, [9; 32], "旧名称", "新", &mut out).is_err());
    for (needle, new) in [
        ("", "新"),
        ("旧名称", "旧名称"),
        ("旧名称", "\0"),
        ("missing", "新"),
    ] {
        assert!(replace::write_copy(&mut pkg, digest, needle, new, &mut out).is_err());
    }
    assert!(out.is_empty());
    replace::save_copy(&src, digest, "旧名称", "新", &dst, Limits::default()).unwrap();
    let saved = fs::read(&dst).unwrap();
    assert!(
        replace::save_copy(&src, digest, "旧名称", "another", &dst, Limits::default()).is_err()
    );
    assert_eq!(saved, fs::read(&dst).unwrap());
    assert!(
        replace::save_copy(&src, digest, "旧名称", "another", &src, Limits::default()).is_err()
    );
    assert_eq!(bytes, fs::read(&src).unwrap());
    fs::write(
        &src,
        finish(base("word/document.xml", WORD, word(&p("外部修改")))),
    )
    .unwrap();
    let pending = dir.path().join("未生成.docx");
    assert!(replace::save_copy(&src, digest, "旧名称", "新", &pending, Limits::default()).is_err());
    assert!(!pending.exists());
    let mut parts = base("word/document.xml", WORD, word(WORD_RUNS));
    parts.put("sig.xml", b"<signature/>".to_vec()).unwrap();
    parts
        .rel(
            "",
            "sig",
            "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin",
            "sig.xml",
        )
        .unwrap();
    let bytes = finish(parts);
    let mut pkg = open(&bytes);
    let hash = pkg.digest();
    assert!(pkg.is_signed());
    assert!(replace::write_copy(&mut pkg, hash, "旧名称", "新", &mut out).is_err());
    assert!(out.is_empty());
}

#[test]
fn protection_and_invalid_field_or_expansion_fail_without_output() {
    let mut doc = base("word/document.xml", WORD, word(WORD_RUNS));
    child(
        &mut doc,
        "word/document.xml",
        "settings",
        "settings",
        "word/protect.xml",
        format!(
            "<w:settings xmlns:w='{W}'><w:documentProtection w:enforcement='true' w:edit='readOnly'/></w:settings>"
        ),
    );
    for bytes in [
        finish(doc),
        finish(base(
            "word/document.xml",
            WORD,
            word("<w:p><w:r><w:t>旧</w:t><w:fldChar w:fldCharType='begin'/></w:r></w:p>"),
        )),
        finish(workbook(ROWS, SST, "")),
    ] {
        let mut pkg = open(&bytes);
        let hash = pkg.digest();
        let mut out = vec![];
        assert!(replace::write_copy(&mut pkg, hash, "旧", &"长".repeat(32768), &mut out).is_err());
        assert!(out.is_empty())
    }
}

#[test]
#[ignore = "requires office10 external Word, Excel and presentation samples"]
fn physical_source_bound_word_excel_and_powerpoint_copies() {
    let root = std::env::var_os("WENLAN_TEST_OFFICE_SAMPLES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.toolchains/office10-samples")
        });
    for (name, term, new) in [
        (
            "01-文字排版与原生公式.docx",
            "Original body",
            "WenLan layout proof",
        ),
        ("05-远端单元格与分页.xlsx", "砚页回存", "文澜版式副本"),
        ("06-字符混排与母版.pptx", "Review", "WenLan review"),
    ] {
        let source = root.join(name);
        let mut original =
            Package::open(fs::File::open(&source).unwrap(), Limits::default()).unwrap();
        let digest = original.digest();
        let mut seen = vec![];
        let n = replace::preview(&mut original, digest, term, |m| {
            seen.push(m);
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 1, "{name}");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        let r = replace::save_copy(&source, digest, term, new, &path, Limits::default()).unwrap();
        let mut copy = Package::open(fs::File::open(&path).unwrap(), Limits::default()).unwrap();
        verify_unchanged(&mut original, &mut copy, &r.changed_parts).unwrap();
        let hash = copy.digest();
        assert_eq!(
            replace::preview(&mut copy, hash, new, |_| Ok(())).unwrap(),
            1
        );
        if let Some(dir) = std::env::var_os("WENLAN_REPLACE_EVIDENCE") {
            fs::create_dir_all(&dir).unwrap();
            fs::copy(path, Path::new(&dir).join(name)).unwrap();
        }
        eprintln!("{name}: {seen:?}, changed={:?}", r.changed_parts);
    }
}
