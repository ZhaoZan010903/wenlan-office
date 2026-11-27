use lopdf::{Document, Object, Stream, dictionary};
use std::{
    fs::File,
    io::{self, Cursor},
    sync::atomic::AtomicBool,
};
use wenlan_model::drawing::Rgba;
use wenlan_pdf::{
    Limits, PdfDocument, Point, Quad, annotations::Annotation, pages::SignaturePolicy,
    tiles::TileRenderer,
};

fn sample_document() -> io::Result<Vec<u8>> {
    let mut pdf = Document::with_version("1.7");
    let root = pdf.new_object_id();
    let latin = pdf.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let cmap = pdf.add_object(Stream::new(dictionary!{}, b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def /CMapName /Chinese def /CMapType 2 def 1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfchar <41> <4E2D> endbfchar endcmap CMapName currentdict /CMap defineresource pop end end".to_vec()));
    let glyph = pdf.add_object(Stream::new(
        dictionary! {},
        b"1000 0 d0 60 w 160 260 680 460 re S 500 40 m 500 910 l S".to_vec(),
    ));
    let cjk = pdf.add_object(dictionary! {
        "Type"=>"Font","Subtype"=>"Type3","ToUnicode"=>cmap,"FirstChar"=>65,"LastChar"=>65,
        "Widths"=>vec![1000.into()], "FontBBox"=>vec![0.into(),0.into(),1000.into(),1000.into()],
        "FontMatrix"=>vec![0.001.into(),0.into(),0.into(),0.001.into(),0.into(),0.into()],
        "Encoding"=>dictionary!{"Type"=>"Encoding","Differences"=>vec![65.into(),"Chinese".into()]},
        "CharProcs"=>dictionary!{"Chinese"=>glyph},"Resources"=>dictionary!{}
    });
    // Fixed positions provide a reference independent of the text-layer and viewport code.
    let contents = pdf.add_object(Stream::new(
        dictionary! {},
        b"BT /C 20 Tf 1 0 0 1 53 88 Tm (A) Tj /L 20 Tf (PLAN) Tj 1 0 0 1 53 148 Tm (Kept) Tj ET"
            .to_vec(),
    ));
    let page = pdf.add_object(dictionary!{"Type"=>"Page","Parent"=>root,"MediaBox"=>vec![0.into(),0.into(),250.into(),210.into()],
        "CropBox"=>vec![20.into(),40.into(),220.into(),185.into()],"Rotate"=>90,"UserUnit"=>1.5,"Contents"=>contents,
        "Resources"=>dictionary!{"Font"=>dictionary!{"C"=>cjk,"L"=>latin}}});
    pdf.set_object(
        root,
        dictionary! {"Type"=>"Pages","Count"=>1,"Kids"=>vec![Object::Reference(page)]},
    );
    let catalog = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    pdf.trailer.set("Root", catalog);
    let mut bytes = vec![];
    pdf.save_to(&mut bytes)?;
    Ok(bytes)
}
fn center(q: Quad) -> Point {
    Point {
        x: q.points.iter().map(|v| v.x).sum::<f64>() / 4.,
        y: q.points.iter().map(|v| v.y).sum::<f64>() / 4.,
    }
}

#[test]
fn searched_mixed_script_selection_survives_annotating_and_colors_only_its_rotated_glyphs()
-> io::Result<()> {
    let token = AtomicBool::new(false);
    let doc = PdfDocument::open(Cursor::new(sample_document()?), Limits::default(), &token)?;
    let mut renderer = TileRenderer::new();
    let before = renderer.thumbnail(&doc, 0, 290, 400, 0, &token)?;
    let hits = doc.search_text("中PLAN", &token)?;
    assert_eq!(hits.len(), 1);
    let layer = doc.text_layer(0, &token)?;
    let hit = &hits[0];
    assert_eq!(hit.quads.len(), 5);
    let a = center(hit.quads[0]);
    let b = center(hit.quads[4]);
    let selected = layer.select_between(b, a)?.unwrap();
    assert_eq!(hit.bytes, selected.bytes);
    assert_eq!(hit.quads, selected.quads);
    let color = Rgba {
        r: 255,
        g: 230,
        b: 0,
        a: 220,
    };
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("selected.pdf");
    let mut edit = doc.edit_pages();
    edit.add_highlight(0, &selected.quads, color)?;
    let receipt = edit.save_copy(&path, SignaturePolicy::Preserve, &token)?;
    let annotated = PdfDocument::open(File::open(path)?, Limits::default(), &token)?;
    assert_eq!(receipt.bind(&annotated)?[0].origin.source_page, hit.page);
    let new_hit = annotated.search_text("中PLAN", &token)?.remove(0);
    assert_eq!(new_hit.bytes, hit.bytes);
    assert_eq!(new_hit.quads, hit.quads);
    let after_layer = annotated.text_layer(0, &token)?;
    assert_eq!(after_layer.select_between(a, b)?.unwrap().bytes, hit.bytes);
    let annotations = annotated.annotations(0)?;
    let [
        Annotation::Highlight {
            quads,
            color: actual,
        },
    ] = annotations.as_slice()
    else {
        panic!("expected one highlight");
    };
    assert_eq!(*actual, color);
    assert_eq!(quads.len(), hit.quads.len());
    for (written, expected) in quads.iter().zip(&hit.quads) {
        for (p, q) in written.points.iter().zip(expected.points) {
            assert!((p.x - q.x).abs() < 1e-4 && (p.y - q.y).abs() < 1e-4);
        }
    }
    let after = renderer.thumbnail(&annotated, 0, 290, 400, 0, &token)?;
    assert_eq!((before.rect.width, before.rect.height), (290, 400));
    assert_eq!(before.rect, after.rect);
    let mut target_ink = 0;
    let mut preserved_ink = 0;
    let mut control_ink = 0;
    let mut yellow = 0;
    for (i, (old, new)) in before
        .rgba
        .chunks_exact(4)
        .zip(after.rgba.chunks_exact(4))
        .enumerate()
    {
        let x = i % 290;
        let y = i / 290;
        // The fixture crop is 200 x 145 raw units, rotated clockwise. At 2 px/raw
        // unit, orig. (53,88) is pixel (96,66); the untouched line starts at (216,66).
        let in_target = (65..148).contains(&x) && (60..230).contains(&y);
        let old_black = old.iter().take(3).all(|c| *c < 100);
        if in_target && old_black {
            target_ink += 1;
            if new.iter().take(3).all(|c| *c < 120) {
                preserved_ink += 1;
            }
        }
        if (199..255).contains(&x) && (62..165).contains(&y) && old_black {
            control_ink += 1;
        }
        if !in_target {
            assert_eq!(old, new, "unexpected changed pixel at {x}/{y}");
        }
        if new[0] > 200 && new[1] > 170 && new[2] < 140 && old[2] > 220 {
            assert!(in_target, "highlight outside selected text");
            yellow += 1;
        }
    }
    assert!(
        target_ink > 60 && control_ink > 60,
        "independent text masks {target_ink}/{control_ink}"
    );
    assert!(
        preserved_ink * 100 >= target_ink * 95,
        "original glyph ink lost after highlighting"
    );
    assert!(yellow > 400, "observed {yellow} new yellow pixels");
    Ok(())
}
