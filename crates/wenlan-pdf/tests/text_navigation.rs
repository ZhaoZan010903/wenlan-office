use lopdf::{Document, Object, ObjectId, Stream, dictionary, text_string};
use std::{io::Cursor, sync::atomic::AtomicBool};
use wenlan_pdf::{
    Limits, PdfDocument, Point, navigation::DestinationView, text_layer::PageTextKind,
};

const CJK_CMAP: &str = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /WenLanText def /CMapType 2 def 1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <41> <4E2D> <42> <6587> endbfchar endcmap CMapName currentdict /CMap defineresource pop end end";

struct Fixture {
    doc: Document,
    pages: Vec<ObjectId>,
    catalog: ObjectId,
}
impl Fixture {
    fn new(streams: &[&str]) -> Self {
        let mut doc = Document::with_version("1.7");
        let root = doc.new_object_id();
        let latin=doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
        let cm = doc.add_object(Stream::new(dictionary! {}, CJK_CMAP.as_bytes().to_vec()));
        // Two embedded native glyph programs make visible 中 and 文 without an
        // installed CJK font. Their opaque encoding requires the PDF's own CMap.
        let zhong = doc.add_object(Stream::new(
            dictionary! {},
            b"1000 0 d0 60 w 140 260 720 450 re S 500 45 m 500 910 l S".to_vec(),
        ));
        let wen = doc.add_object(Stream::new(dictionary! {}, b"1000 0 d0 60 w 440 910 m 550 780 l S 90 700 m 910 700 l S 740 700 m 650 310 350 120 100 65 c S 265 655 m 400 350 630 165 900 70 c S".to_vec()));
        let cjk = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type3", "ToUnicode" => cm,
            "FontBBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()],
            "FontMatrix" => vec![0.001.into(), 0.into(), 0.into(), 0.001.into(), 0.into(), 0.into()],
            "Encoding" => dictionary! {"Type"=>"Encoding","Differences"=>vec![65.into(),"GlyphOne".into(),"GlyphTwo".into()]},
            "CharProcs" => dictionary! {"GlyphOne"=>zhong,"GlyphTwo"=>wen},
            "FirstChar" => 65, "LastChar" => 66, "Widths" => vec![1000.into(),1000.into()],
            "Resources" => dictionary! {}
        });
        let glyph = doc.add_object(Stream::new(
            dictionary! {},
            b"500 0 d0 0 0 500 700 re f".to_vec(),
        ));
        let missing=doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type3",
            "FontBBox"=>vec![0.into(),0.into(),500.into(),700.into()],
            "FontMatrix"=>vec![0.001.into(),0.into(),0.into(),0.001.into(),0.into(),0.into()],
            "Encoding"=>dictionary!{"Type"=>"Encoding","Differences"=>vec![65.into(),Object::Name(b"WenLanUnknownSymbol".to_vec())]},
            "CharProcs"=>dictionary!{"WenLanUnknownSymbol"=>glyph},"FirstChar"=>65,"LastChar"=>65,"Widths"=>vec![500.into()],"Resources"=>dictionary!{}});
        let image=doc.add_object(Stream::new(dictionary!{"Type"=>"XObject","Subtype"=>"Image","Width"=>1,"Height"=>1,"ColorSpace"=>"DeviceRGB","BitsPerComponent"=>8},vec![156,100,50]));
        let mut pages = Vec::new();
        for s in streams {
            let contents = doc.add_object(Stream::new(dictionary! {}, s.as_bytes().to_vec()));
            pages.push(doc.add_object(dictionary!{"Type"=>"Page","Parent"=>root,"Contents"=>contents,
                "MediaBox"=>vec![0.into(),0.into(),440.into(),630.into()],
                "CropBox"=>vec![20.into(),40.into(),400.into(),610.into()],"UserUnit"=>2,"Rotate"=>90,
                "Resources"=>dictionary!{"Font"=>dictionary!{"F"=>latin,"C"=>cjk,"Bad"=>missing},"XObject"=>dictionary!{"Im"=>image}}}));
        }
        doc.objects.insert(root,Object::Dictionary(dictionary!{"Type"=>"Pages","Count"=>pages.len() as i64,"Kids"=>pages.iter().copied().map(Object::from).collect::<Vec<_>>() }));
        let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
        doc.trailer.set("Root", catalog);
        Self {
            doc,
            pages,
            catalog,
        }
    }
    fn bytes(mut self) -> Vec<u8> {
        let mut b = vec![];
        self.doc.save_to(&mut b).unwrap();
        b
    }
    fn open(self) -> PdfDocument {
        PdfDocument::open(
            Cursor::new(self.bytes()),
            Limits::default(),
            &AtomicBool::new(false),
        )
        .unwrap()
    }
    fn root(&mut self) -> &mut lopdf::Dictionary {
        self.doc
            .get_object_mut(self.catalog)
            .unwrap()
            .as_dict_mut()
            .unwrap()
    }
}
fn center(q: &wenlan_pdf::Quad) -> Point {
    Point {
        x: q.points.iter().map(|p| p.x).sum::<f64>() / 4.,
        y: q.points.iter().map(|p| p.y).sum::<f64>() / 4.,
    }
}

#[test]
fn real_glyph_callbacks_chinese_latin_reading_order_original_pdf_quads_and_selection() {
    let doc = Fixture::new(&[
        "BT /F 20 Tf 1 0 0 1 70 200 Tm (Last) Tj 1 0 0 1 70 350 Tm (Hello ) Tj /C 20 Tf (AB) Tj ET",
        "BT /C 20 Tf 1 0 0 1 70 100 Tm (AB) Tj ET",
    ])
    .open();
    let token = AtomicBool::new(false);
    let layer = doc.text_layer(0, &token).unwrap();
    assert_eq!(layer.kind, PageTextKind::Text);
    assert_eq!(layer.text, "Hello 中文\nLast");
    assert_eq!(layer.glyphs.len(), 12);
    let first = &layer.glyphs[0];
    assert!(first.quad.points[0].x >= 70. && first.quad.points[0].x < 75.);
    assert!(first.quad.points[0].y > 360. && first.quad.points[0].y < 371.);
    let hits = doc.search_text("中文", &token).unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].quads.len(), 2);
    assert_ne!(hits[0].page, hits[1].page);
    let a = center(&hits[0].quads[0]);
    let b = center(&hits[0].quads[1]);
    assert_eq!(layer.hit_test(a), Some(6));
    let selection = layer.select_between(b, a).unwrap().unwrap();
    assert_eq!(&layer.text[selection.bytes], "中文");
    assert!(layer.select_bytes(7..8).is_err());
    let geo = doc.pages()[0].geometry;
    for r in [0, 90, 180, 270] {
        let matrix = geo.viewport(1.25, r, Point { x: 120., y: -23. }).unwrap();
        let again = matrix.to_pdf(matrix.to_view(b));
        assert!((again.x - b.x).abs() < 1e-8 && (again.y - b.y).abs() < 1e-8);
        assert_eq!(layer.hit_test(again), Some(9));
    }
}

#[test]
fn image_only_missing_map_invisible_ocr_and_blank_remain_distinct() {
    let doc = Fixture::new(&[
        "q 300 0 0 400 20 50 cm /Im Do Q",
        "BT /Bad 16 Tf 1 0 0 1 50 100 Tm (A) Tj ET",
        "q 300 0 0 400 20 50 cm /Im Do Q BT 3 Tr /F 12 Tf 1 0 0 1 50 100 Tm (OCR) Tj ET",
        "",
        "20 30 100 20 re f",
    ])
    .open();
    let t = AtomicBool::new(false);
    let layers = (0..5)
        .map(|i| doc.text_layer(i, &t).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        layers.iter().map(|l| l.kind).collect::<Vec<_>>(),
        [
            PageTextKind::ScannedImage,
            PageTextKind::MissingUnicodeMapping,
            PageTextKind::Text,
            PageTextKind::Blank,
            PageTextKind::GraphicsOnly
        ]
    );
    assert!(layers[0].text.is_empty());
    assert_eq!(layers[1].text, "�");
    assert!(!layers[1].glyphs[0].mapped);
    assert_eq!(layers[2].text, "OCR");
}

#[test]
fn actualtext_ligatures_keep_all_quads_and_fillstroke_search_is_not_duplicated() {
    let d=Fixture::new(&["BT /F 20 Tf 1 0 0 1 70 240 Tm 2 Tr /Span << /ActualText <FEFF4E2D6587> >> BDC (ab) Tj EMC (x) Tj ET"]).open();
    let t = AtomicBool::new(false);
    let l = d.text_layer(0, &t).unwrap();
    assert_eq!(l.text, "中文x");
    assert_eq!(l.find("中", &t).unwrap()[0].quads.len(), 2);
    assert_eq!(l.find("x", &t).unwrap().len(), 1);
}

#[test]
fn partial_cmap_preserves_unknown_glyph_codes_and_rotated_glyph_quads() {
    let mut f = Fixture::new(&["BT /Bad 20 Tf 0 1 -1 0 80 100 Tm (A) Tj ET"]);
    // The stream is a valid CMap, but has no mapping for this font's character 0x41.
    let bad = f
        .doc
        .get_dictionary(f.pages[0])
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Font")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Bad")
        .unwrap()
        .as_reference()
        .unwrap();
    let partial = CJK_CMAP.replace("<41> <4E2D>", "<43> <4E2D>");
    let map = f
        .doc
        .add_object(Stream::new(dictionary! {}, partial.into_bytes()));
    f.doc.get_dictionary_mut(bad).unwrap().set("ToUnicode", map);
    let doc = f.open();
    let t = AtomicBool::new(false);
    let l = doc.text_layer(0, &t).unwrap();
    assert_eq!(l.kind, PageTextKind::MissingUnicodeMapping);
    assert_eq!(l.text, "�");
    assert_eq!(l.glyphs[0].char_code, 0x41);
    let [tl, tr, bl, br] = l.glyphs[0].quad.points;
    assert!(tr.y > tl.y && br.x > tr.x && bl.x > tl.x);
    assert!((tl.y - bl.y).abs() < 1e-8 && (tr.y - br.y).abs() < 1e-8);
    assert_eq!(l.hit_test(center(&l.glyphs[0].quad)), Some(0));
    assert!(l.find("A", &t).unwrap().is_empty());
}

#[test]
fn navigation_named_tree_legacy_targets_nested_bookmarks_and_page_labels() {
    let mut f = Fixture::new(&[""; 5]);
    let pages = f.pages.clone();
    let xyz = Object::Array(vec![
        pages[1].into(),
        "XYZ".into(),
        Object::Null,
        230.into(),
        1.25.into(),
    ]);
    let leaf = f.doc.add_object(
        dictionary! {"Names"=>vec![text_string("章节"),Object::Dictionary(dictionary!{"D"=>xyz})]},
    );
    let tree = f.doc.add_object(dictionary! {"Kids"=>vec![leaf.into()]});
    f.root().set("Names", dictionary! {"Dests"=>tree});
    f.root().set(
        "Dests",
        dictionary! {"home"=>vec![pages[0].into(),"Fit".into()]},
    );
    let top = f.doc.new_object_id();
    let parent = f.doc.new_object_id();
    let child = f.doc.new_object_id();
    let external=f.doc.add_object(dictionary!{"Title"=>text_string("外部网页"),"Parent"=>top,"A"=>dictionary!{"S"=>"URI","URI"=>Object::string_literal("https://example.org/")}});
    f.doc.objects.insert(parent,dictionary!{"Title"=>text_string("标题"),"Parent"=>top,"Dest"=>"home","First"=>child,"Last"=>child,"Next"=>external}.into());
    f.doc.objects.insert(child,dictionary!{"Title"=>text_string("分支"),"Parent"=>parent,"A"=>dictionary!{"S"=>"GoTo","D"=>text_string("章节")}}.into());
    f.doc.objects.insert(
        top,
        dictionary! {"Type"=>"Outlines","First"=>parent,"Last"=>external}.into(),
    );
    f.root().set("Outlines", top);
    let label=f.doc.add_object(dictionary!{"Nums"=>vec![0.into(),dictionary!{"S"=>"r"}.into(),2.into(),dictionary!{"S"=>"A","St"=>26,"P"=>text_string("附")}.into()]});
    f.root()
        .set("PageLabels", dictionary! {"Kids"=>vec![label.into()]});
    let doc = f.open();
    let n = doc.navigation(&AtomicBool::new(false)).unwrap();
    assert_eq!(n.page_labels, ["i", "ii", "附Z", "附AA", "附BB"]);
    assert_eq!(n.named["home"].page, doc.pages()[0].id);
    assert_eq!(n.outlines.len(), 2);
    assert_eq!(n.outlines[0].title, "标题");
    assert_eq!(n.outlines[0].children[0].title, "分支");
    assert_eq!(
        n.outlines[0].children[0].destination,
        Some(n.named["章节"].clone())
    );
    assert!(n.outlines[1].destination.is_none());
    assert_eq!(
        n.named["章节"].view,
        DestinationView::Xyz {
            left: None,
            top: Some(230.),
            zoom: Some(1.25)
        }
    );
}

#[test]
fn bounded_collected_search_can_stream_all_occurrences() {
    let token = AtomicBool::new(false);
    let source = format!("BT /F 8 Tf 40 100 Td {} ET", "(xxxxxxxxxx) Tj ".repeat(10));
    let doc = PdfDocument::open(
        Cursor::new(Fixture::new(&[&source]).bytes()),
        Limits {
            max_decoded_bytes: 16_384,
            ..Default::default()
        },
        &token,
    )
    .unwrap();
    let layer = doc.text_layer(0, &token).unwrap();
    assert!(layer.find("x", &token).is_err());
    assert!(doc.search_text("x", &token).is_err());
    let mut offsets = Vec::new();
    doc.visit_text_hits("x", &token, |hit| {
        offsets.push(hit.bytes.start);
        Ok(())
    })
    .unwrap();
    assert_eq!(offsets, (0..100).collect::<Vec<_>>());
}

#[test]
fn cancelled_budgeted_text_and_cyclic_or_oversized_navigation_fail_cleanly() {
    let t = AtomicBool::new(false);
    let bytes = Fixture::new(&["BT /F 12 Tf 20 100 Td (abcdef) Tj ET"]).bytes();
    let doc = PdfDocument::open(
        Cursor::new(bytes),
        Limits {
            max_glyphs: 2,
            ..Default::default()
        },
        &t,
    )
    .unwrap();
    assert!(doc.text_layer(0, &t).is_err());
    let stop = AtomicBool::new(true);
    assert_eq!(
        doc.navigation(&stop).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    assert_eq!(
        doc.text_layer(0, &stop).unwrap_err().kind(),
        std::io::ErrorKind::Interrupted
    );
    let mut c = Fixture::new(&[""]);
    let root = c.doc.new_object_id();
    c.doc
        .objects
        .insert(root, dictionary! {"Kids"=>vec![root.into()]}.into());
    c.root().set("PageLabels", root);
    let outcome = PdfDocument::open(Cursor::new(c.bytes()), Default::default(), &t)
        .and_then(|d| d.navigation(&t));
    assert!(outcome.is_err());
    let mut c = Fixture::new(&[""]);
    c.root().set(
        "PageLabels",
        dictionary! {"Nums"=>vec![0.into(),dictionary!{"S"=>"r","St"=>i64::MAX}.into()]},
    );
    let outcome = PdfDocument::open(Cursor::new(c.bytes()), Default::default(), &t)
        .and_then(|d| d.navigation(&t));
    assert!(outcome.is_err());
}
