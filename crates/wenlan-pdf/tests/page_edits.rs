use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Cursor},
    path::Path,
    sync::atomic::AtomicBool,
};
use wenlan_model::drawing::Rgba;
use wenlan_pdf::{
    Limits, PdfDocument, Point, Quad,
    annotations::Annotation,
    pages::{SignaturePolicy, parse_page_range},
};

const RUN: AtomicBool = AtomicBool::new(false);
fn input(sizes: &[(i32, i32, i32)], with_navigation: bool) -> Document {
    let mut d = Document::with_version("1.7");
    let pages = d.new_object_id();
    let branch = d.new_object_id();
    let font=d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let resources = d.add_object(dictionary! {"Font"=>dictionary!{"F1"=>font}});
    let mut leaves = vec![];
    for (i, &(w, h, rot)) in sizes.iter().enumerate() {
        let stream = d.add_object(Stream::new(
            Dictionary::new(),
            format!("BT /F1 16 Tf 30 90 Td (Page {}) Tj ET\n", i + 1).into_bytes(),
        ));
        let id=d.add_object(dictionary!{"Type"=>"Page","Parent"=>branch,"MediaBox"=>vec![0.into(),0.into(),w.into(),h.into()],"Rotate"=>rot,"Contents"=>stream});
        leaves.push(id);
    }
    d.set_object(branch,dictionary!{"Type"=>"Pages","Parent"=>pages,"Count"=>sizes.len() as i64,"Kids"=>leaves.iter().copied().map(Object::Reference).collect::<Vec<_>>(),"Resources"=>resources,"MediaBox"=>vec![0.into(),0.into(),800.into(),900.into()]});
    d.set_object(pages,dictionary!{"Type"=>"Pages","Count"=>sizes.len() as i64,"Kids"=>vec![Object::Reference(branch)]});
    let mut catalog = dictionary! {"Type"=>"Catalog","Pages"=>pages};
    if with_navigation {
        let out = d.new_object_id();
        let a = d.new_object_id();
        let b = d.new_object_id();
        let child = d.new_object_id();
        d.set_object(
            out,
            dictionary! {"Type"=>"Outlines","First"=>a,"Last"=>b,"Count"=>3},
        );
        let dest = |i: usize| {
            vec![
                Object::Reference(leaves[i]),
                "XYZ".into(),
                30.into(),
                90.into(),
                Object::Null,
            ]
        };
        d.set_object(a,dictionary!{"Title"=>Object::string_literal("first"),"Parent"=>out,"Next"=>b,"Dest"=>dest(0)});
        d.set_object(b,dictionary!{"Title"=>Object::string_literal("second"),"Parent"=>out,"Prev"=>a,"First"=>child,"Last"=>child,"Count"=>1,"A"=>dictionary!{"S"=>"GoTo","D"=>Object::string_literal("second")}});
        d.set_object(child,dictionary!{"Title"=>Object::string_literal("last"),"Parent"=>b,"Dest"=>dest(leaves.len()-1)});
        catalog.set("Outlines", out);
        catalog.set("Names",dictionary!{"Dests"=>dictionary!{"Names"=>vec![Object::string_literal("second"),Object::Array(dest(1))]}});
        catalog.set("PageLabels",dictionary!{"Nums"=>vec![Object::Integer(0),dictionary!{"S"=>"D","St"=>4,"P"=>Object::string_literal("p-")}.into()]});
        let link=d.add_object(dictionary!{"Type"=>"Annot","Subtype"=>"Link","Rect"=>vec![0.into(),0.into(),30.into(),40.into()],"P"=>leaves[0],"Dest"=>dest(1)});
        d.get_dictionary_mut(leaves[0])
            .unwrap()
            .set("Annots", vec![Object::Reference(link)]);
    }
    let catalog = d.add_object(catalog);
    d.trailer.set("Root", catalog);
    d
}
fn bytes(mut d: Document) -> Vec<u8> {
    let mut b = vec![];
    d.save_to(&mut b).unwrap();
    b
}
fn open(b: &[u8]) -> io::Result<PdfDocument> {
    PdfDocument::open(Cursor::new(b), Limits::default(), &RUN)
}
fn widths(d: &PdfDocument) -> Vec<f64> {
    d.pages().iter().map(|p| p.geometry.media.width).collect()
}
fn inspect_annotations(
    b: &[u8],
    index: usize,
) -> (Document, lopdf::ObjectId, Vec<lopdf::ObjectId>) {
    let d = Document::load_mem(b).unwrap();
    let p = d.get_pages()[&(index as u32 + 1)];
    let a = d
        .get_dictionary(p)
        .unwrap()
        .get_deref(b"Annots", &d)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_reference().unwrap())
        .collect();
    (d, p, a)
}
fn evidence(name: &str, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = std::env::var_os("WENLAN_PDF_EVIDENCE") {
        fs::create_dir_all(&dir)?;
        fs::write(Path::new(&dir).join(name), bytes)?;
    }
    Ok(())
}

#[test]
fn pdf_edits_1_reorder_remove_rotate_and_comment_leave_original_unchanged() -> io::Result<()> {
    let original = bytes(input(
        &[(400, 500, 0), (600, 700, 90), (800, 900, 0)],
        false,
    ));
    let src = open(&original)?;
    let mut edits = src.edit_pages();
    edits.reorder(&[1, 0, 2])?;
    edits.remove(&[2])?;
    edits.rotate(&[0], 90)?;
    edits.add_note(0, Point { x: 64., y: 128. }, "此处复核")?;
    let mut b = vec![];
    edits.stage_writeback(src.revision(), &mut b, &RUN)?;
    let result = open(&b)?;
    assert_eq!(widths(&result), [600., 400.]);
    assert_eq!(result.pages()[0].geometry.rotation, 180);
    let annotations = result.annotations(0)?;
    assert!(
        matches!(&annotations[..],[Annotation::Note{contents,rect}] if contents=="此处复核" && rect.x==64. && rect.y==128.)
    );
    let (d, page, annots) = inspect_annotations(&b, 0);
    let a = d.get_dictionary(annots[0]).unwrap();
    assert_eq!(a.get(b"P").unwrap().as_reference().unwrap(), page);
    assert_eq!(a.get(b"Subtype").unwrap().as_name().unwrap(), b"Text");
    assert!(
        a.get(b"Contents")
            .unwrap()
            .as_str()
            .unwrap()
            .starts_with(&[0xfe, 0xff])
    );
    assert!(
        a.get_deref(b"AP", &d)
            .unwrap()
            .as_dict()
            .unwrap()
            .get_deref(b"N", &d)
            .unwrap()
            .as_stream()
            .is_ok()
    );
    assert_eq!(src.pages().len(), 3);
    assert_eq!(src.pages()[1].geometry.rotation, 90);
    assert!(src.annotations(1)?.is_empty());
    for selection in [&[][..], &[0, 0], &[9]] {
        assert!(edits.extract(selection).is_err());
    }
    assert!(edits.remove(&[0, 1]).is_err());
    assert!(edits.rotate(&[0], 45).is_err());
    evidence("reordered.pdf", &b)
}

#[test]
fn pdf_edits_2_ranges_extract_and_merge_keep_prior_edits_and_page_references() -> io::Result<()> {
    assert_eq!(parse_page_range("4、1,2–3", 5)?, [3, 0, 1, 2]);
    for input in ["", "1,", "0", "1.5", "4-2", "6", "3,2-3", "1,NaN"] {
        assert!(parse_page_range(input, 5).is_err(), "{input}");
    }
    let src = open(&bytes(input(
        &[
            (120, 700, 0),
            (240, 700, 0),
            (360, 700, 0),
            (480, 700, 0),
            (600, 700, 0),
        ],
        false,
    )))?;
    let other = open(&bytes(input(&[(150, 300, 0), (250, 300, 0)], false)))?;
    let scratch = tempfile::tempdir()?;
    let mut edits = src.edit_pages();
    edits.rotate(&[3], 90)?;
    edits.add_note(3, Point { x: 70., y: 60. }, "第四页")?;
    let selected = edits.extract(&parse_page_range("4,1-2", 5)?)?;
    let part = scratch.path().join("subset.pdf");
    selected.save_copy(&part, SignaturePolicy::Preserve, &RUN)?;
    let b = fs::read(&part)?;
    let sub = open(&b)?;
    assert_eq!(widths(&sub), [480., 120., 240.]);
    assert_eq!(sub.pages()[0].geometry.rotation, 90);
    assert!(
        matches!(&sub.annotations(0)?[..],[Annotation::Note{contents,..}] if contents=="第四页")
    );
    let (d, p, annots) = inspect_annotations(&b, 0);
    assert_eq!(
        d.get_dictionary(annots[0])
            .unwrap()
            .get(b"P")
            .unwrap()
            .as_reference()
            .unwrap(),
        p
    );
    assert!(
        selected
            .save_copy(&part, SignaturePolicy::Preserve, &RUN)
            .is_err()
    );
    assert!(
        selected
            .stage_writeback(src.revision(), vec![], &RUN)
            .is_err()
    );
    evidence("extracted.pdf", &b)?;
    edits.append(&other)?;
    let path = scratch.path().join("merged.pdf");
    edits.save_copy(&path, SignaturePolicy::Preserve, &RUN)?;
    let b = fs::read(path)?;
    let merged = open(&b)?;
    assert_eq!(widths(&merged), [120., 240., 360., 480., 600., 150., 250.]);
    assert_eq!(merged.pages()[3].geometry.rotation, 90);
    assert!(
        matches!(&merged.annotations(3)?[..],[Annotation::Note{contents,..}] if contents=="第四页")
    );
    assert_eq!(src.pages().len(), 5);
    assert_eq!(other.pages().len(), 2);
    assert!(edits.stage_writeback(src.revision(), vec![], &RUN).is_err());
    evidence("merged.pdf", &b)
}
#[test]
fn raw_rotated_crop_highlight_has_correct_quad_order_visible_appearance_and_chinese_note()
-> io::Result<()> {
    let mut d = input(&[(400, 500, 0), (600, 700, 0)], false);
    let page = d.get_pages()[&1];
    d.get_dictionary_mut(page).unwrap().set(
        "CropBox",
        vec![20.into(), 40.into(), 380.into(), 460.into()],
    );
    d.get_dictionary_mut(page).unwrap().set("UserUnit", 1.25);
    let src = open(&bytes(d))?;
    let mut edits = src.edit_pages();
    edits.rotate(&[0], 90)?;
    let points = [
        Point { x: 26., y: 106. },
        Point { x: 104., y: 106. },
        Point { x: 26., y: 85. },
        Point { x: 104., y: 85. },
    ];
    let color = Rgba {
        r: 255,
        g: 225,
        b: 0,
        a: 140,
    };
    edits.add_highlight(0, &[Quad { points }], color)?;
    edits.add_note(0, Point { x: 144., y: 175. }, "此处复核 · 审阅𠮷")?;
    let mut b = vec![];
    edits.stage_writeback(src.revision(), &mut b, &RUN)?;
    let out = open(&b)?;
    assert_eq!(out.pages()[0].geometry.rotation, 90);
    assert_eq!(out.pages()[0].geometry.crop.x, 20.);
    assert_eq!(out.pages()[0].geometry.user_unit, 1.25);
    assert!(
        matches!(&out.annotations(0)?[..],[Annotation::Highlight{quads,color:c},Annotation::Note{contents,..}] if quads==&[Quad{points}] && c==&color && contents=="此处复核 · 审阅𠮷")
    );
    let (d, p, ids) = inspect_annotations(&b, 0);
    assert_eq!(ids.len(), 2);
    for id in ids {
        let a = d.get_dictionary(id).unwrap();
        assert_eq!(a.get(b"P").unwrap().as_reference().unwrap(), p);
        let ap = a
            .get_deref(b"AP", &d)
            .unwrap()
            .as_dict()
            .unwrap()
            .get_deref(b"N", &d)
            .unwrap()
            .as_stream()
            .unwrap();
        assert!(ap.content.len() > 20);
        assert!(ap.dict.has(b"BBox"));
    }
    evidence("rotation-highlight-note.pdf", &b)
}

#[test]
fn named_outlines_labels_resources_survive_deletions_and_colliding_donor_names() -> io::Result<()> {
    let a = open(&bytes(input(
        &[(100, 300, 0), (200, 300, 0), (300, 300, 0)],
        true,
    )))?;
    let b = open(&bytes(input(&[(350, 400, 0), (450, 400, 0)], true)))?;
    let dir = tempfile::tempdir()?;
    let mut e = a.edit_pages();
    e.remove(&[1])?;
    e.reorder(&[1, 0])?;
    e.append(&b)?;
    let path = dir.path().join("ordered.pdf");
    e.save_copy(&path, SignaturePolicy::Preserve, &RUN)?;
    let bytes = fs::read(path)?;
    let out = open(&bytes)?;
    let nav = out.navigation(&RUN)?;
    assert_eq!(nav.page_labels, ["p-6", "p-4", "p-4", "p-5"]);
    assert_eq!(nav.outlines.len(), 4);
    assert_eq!(
        nav.outlines[0].destination.as_ref().unwrap().page,
        out.pages()[1].id
    );
    assert!(nav.outlines[1].destination.is_none());
    assert_eq!(
        nav.outlines[1].children[0]
            .destination
            .as_ref()
            .unwrap()
            .page,
        out.pages()[0].id
    );
    assert_eq!(nav.named["second"].page, out.pages()[3].id);
    let (d, _, annots) = inspect_annotations(&bytes, 1);
    let link = d.get_dictionary(annots[0]).unwrap();
    assert!(!link.has(b"Dest"));
    for id in d.get_pages().values() {
        assert!(d.get_dictionary(*id).unwrap().has(b"Resources"));
    }
    let mut colliding = a.edit_pages();
    colliding.append(&b)?;
    let path = dir.path().join("colliding.pdf");
    colliding.save_copy(&path, SignaturePolicy::Preserve, &RUN)?;
    let merged = open(&fs::read(path)?)?;
    let nav = merged.navigation(&RUN)?;
    assert_eq!(nav.named.len(), 2);
    assert_eq!(
        nav.named.values().map(|d| d.page).collect::<BTreeSet<_>>(),
        BTreeSet::from([merged.pages()[1].id, merged.pages()[4].id])
    );
    assert_eq!(
        nav.outlines[3].destination.as_ref().unwrap().page,
        merged.pages()[4].id
    );
    Ok(())
}

#[test]
fn signed_inputs_only_publish_acknowledged_copies_and_failure_leaves_no_output() -> io::Result<()> {
    let mut d = input(&[(140, 240, 0)], false);
    let sig=d.add_object(dictionary!{"Type"=>"Sig","ByteRange"=>vec![0.into(),4.into(),64.into(),4.into()],"Contents"=>Object::string_literal("certificate")});
    let kind = d.add_object(Object::Name(b"Sig".to_vec()));
    let field = d.add_object(dictionary! {"FT"=>kind,"V"=>sig});
    d.catalog_mut().unwrap().set(
        "AcroForm",
        dictionary! {"Fields"=>vec![Object::Reference(field)],"SigFlags"=>3},
    );
    d.catalog_mut()
        .unwrap()
        .set("Perms", dictionary! {"DocMDP"=>sig});
    let src = open(&bytes(d))?;
    assert!(src.is_signed());
    let mut e = src.edit_pages();
    e.rotate(&[0], 90)?;
    let dir = tempfile::tempdir()?;
    let dst = dir.path().join("explicit.pdf");
    let mut stage = vec![];
    assert!(e.stage_writeback(src.revision(), &mut stage, &RUN).is_err());
    assert!(stage.is_empty());
    assert!(e.save_copy(&dst, SignaturePolicy::Preserve, &RUN).is_err());
    assert!(!dst.exists());
    assert!(
        e.save_copy(
            &dst,
            SignaturePolicy::InvalidateInNewCopy,
            &AtomicBool::new(true)
        )
        .is_err()
    );
    assert!(!dst.exists());
    let receipt = e.save_copy(&dst, SignaturePolicy::InvalidateInNewCopy, &RUN)?;
    assert!(receipt.invalidated_signatures);
    let recovered = open(&fs::read(&dst)?)?;
    assert!(!recovered.is_signed());
    assert_eq!(recovered.pages()[0].geometry.rotation, 90);
    assert!(
        recovered
            .edit_pages()
            .stage_writeback([0; 32], &mut stage, &RUN)
            .is_err()
    );
    assert!(stage.is_empty());
    Ok(())
}

#[test]
fn storage_receipts_bind_stable_ids_across_writeback_and_map_donor_origins() -> io::Result<()> {
    let a = open(&bytes(input(
        &[(140, 200, 0), (180, 300, 0), (90, 120, 0)],
        false,
    )))?;
    let b = open(&bytes(input(&[(220, 360, 0)], false)))?;
    let mut edits = a.edit_pages();
    edits.reorder(&[2, 0, 1])?;
    edits.remove(&[1])?;
    edits.rotate(&[0], 90)?;
    let mut staged = vec![];
    let receipt = edits.stage_writeback(a.revision(), &mut staged, &RUN)?;
    assert!(!receipt.invalidated_signatures);
    assert!(receipt.bind(&a).is_err());
    let reopened =
        PdfDocument::open_bound(Cursor::new(&staged), a.file_id(), Limits::default(), &RUN)?;
    let bindings = receipt.bind(&reopened)?;
    assert_eq!(
        [
            bindings[0].origin.source_index,
            bindings[1].origin.source_index
        ],
        [2, 1]
    );
    for (output_index, binding) in bindings.iter().enumerate() {
        assert_eq!(binding.origin.output_index, output_index);
        assert_eq!(binding.origin.source_revision, a.revision());
        assert_eq!(binding.origin.source_file, a.file_id());
        assert_eq!(binding.output_file, a.file_id());
        assert_eq!(
            binding.output_page,
            a.pages()[binding.origin.source_index].id
        );
        assert_eq!(binding.output_page, binding.origin.source_page);
    }
    edits.append(&b)?;
    let extract = edits.extract(&[2, 0])?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("selected.pdf");
    let receipt = extract.save_copy(&path, SignaturePolicy::Preserve, &RUN)?;
    let new_file = open(&fs::read(path)?)?;
    let bindings = receipt.bind(&new_file)?;
    assert_eq!(bindings[0].origin.source_page, b.pages()[0].id);
    assert_eq!(bindings[0].origin.source_file, b.file_id());
    assert_eq!(bindings[0].origin.source_revision, b.revision());
    assert_eq!(bindings[1].origin.source_page, a.pages()[2].id);
    assert_eq!(bindings[1].output_file, new_file.file_id());
    assert_eq!(bindings[1].output_page, new_file.pages()[1].id);
    Ok(())
}

#[test]
fn external_links_and_uninterpreted_annotations_survive_and_forms_fail_closed() -> io::Result<()> {
    let mut d = input(&[(120, 240, 0), (180, 360, 0)], false);
    let p = d.get_pages()[&1];
    let uri = Object::string_literal("https://example.org/reference");
    let action = d.add_object(dictionary! {"S"=>"URI", "URI"=>uri.clone()});
    let rectangle = Object::Array(vec![10.into(), 10.into(), 30.into(), 40.into()]);
    let link = d.add_object(
        dictionary! {"Type"=>"Annot", "Subtype"=>"Link", "Rect"=>rectangle.clone(), "A"=>action},
    );
    let stamp = d.add_object(
        dictionary! {"Type"=>"Annot", "Subtype"=>"Stamp", "Rect"=>rectangle, "Name"=>"Approved"},
    );
    d.get_dictionary_mut(p).unwrap().set(
        "Annots",
        vec![Object::Reference(link), Object::Reference(stamp)],
    );
    let doc = open(&bytes(d.clone()))?;
    let mut ed = doc.edit_pages();
    ed.reorder(&[1, 0])?;
    let mut staging = vec![];
    ed.stage_writeback(doc.revision(), &mut staging, &RUN)?;
    let (read, page, items) = inspect_annotations(&staging, 1);
    let link = read.get_dictionary(items[0]).unwrap();
    assert_eq!(link.get(b"P").unwrap().as_reference().unwrap(), page);
    assert_eq!(
        link.get_deref(b"A", &read)
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"URI")
            .unwrap(),
        &uri
    );
    assert_eq!(
        read.get_dictionary(items[1])
            .unwrap()
            .get(b"Name")
            .unwrap()
            .as_name()
            .unwrap(),
        b"Approved"
    );
    let field = d.add_object(dictionary! {"FT"=>"Tx", "T"=>Object::string_literal("Review")});
    d.catalog_mut().unwrap().set(
        "AcroForm",
        dictionary! {"Fields"=>vec![Object::Reference(field)]},
    );
    let doc = open(&bytes(d))?;
    let mut ed = doc.edit_pages();
    ed.reorder(&[1, 0])?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("unsupported.pdf");
    assert!(
        ed.save_copy(&path, SignaturePolicy::Preserve, &RUN)
            .unwrap_err()
            .to_string()
            .contains("form")
    );
    assert!(!path.exists());
    Ok(())
}

#[test]
fn edit_plan_bounds_aggregate_sources_and_pending_appearances() -> io::Result<()> {
    let data = bytes(input(&[(210, 300, 0), (230, 300, 0)], false));
    let limits = Limits {
        max_input_bytes: data.len() + 16,
        max_decoded_bytes: 4096,
        ..Limits::default()
    };
    let doc = PdfDocument::open(Cursor::new(&data), limits, &RUN)?;
    let mut ed = doc.edit_pages();
    assert!(ed.append(&doc).is_err());
    assert_eq!(ed.len(), 2);
    let contents = "a".repeat(500);
    let p = Point { x: 40., y: 20. };
    ed.add_note(1, p, &contents)?;
    assert!(ed.add_note(0, p, &contents).is_err());
    ed.remove(&[1])?;
    ed.add_note(0, p, &contents)?;
    // A single indirect string may be referenced by many small annotation dictionaries.
    let mut raw = input(&[(210, 300, 0)], false);
    let page = raw.get_pages()[&1];
    let content = raw.add_object(Object::string_literal(contents));
    let entries: Vec<_> = (0..10)
        .map(|_| {
            Object::Reference(raw.add_object(dictionary!{
        "Type"=>"Annot", "Subtype"=>"Text", "Rect"=>vec![10.into(),10.into(),30.into(),40.into()],
        "Contents"=>content, "P"=>page
    }))
        })
        .collect();
    raw.get_dictionary_mut(page).unwrap().set("Annots", entries);
    let doc = PdfDocument::open(
        Cursor::new(bytes(raw)),
        Limits {
            max_decoded_bytes: 4096,
            ..Limits::default()
        },
        &RUN,
    )?;
    assert!(
        doc.annotations(0)
            .unwrap_err()
            .to_string()
            .contains("budget")
    );
    Ok(())
}
