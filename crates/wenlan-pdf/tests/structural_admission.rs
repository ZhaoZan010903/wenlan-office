use lopdf::{Document, Object, SaveOptions, dictionary};
use std::{
    io::{self, Cursor, Write},
    sync::atomic::AtomicBool,
};
use wenlan_pdf::{Limits, PdfDocument};

fn modern(extra: impl FnOnce(&mut Document)) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let pages = doc.new_object_id();
    let page = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages});
    doc.objects.insert(pages,dictionary!{"Type"=>"Pages","Count"=>1,"Kids"=>vec![page.into()],"MediaBox"=>vec![0.into(),0.into(),200.into(),300.into()]}.into());
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    doc.trailer.set("Root", catalog);
    extra(&mut doc);
    let mut bytes = vec![];
    doc.save_with_options(
        &mut bytes,
        SaveOptions::builder()
            .use_object_streams(true)
            .use_xref_streams(true)
            .build(),
    )
    .unwrap();
    bytes
}
fn open(bytes: Vec<u8>, limits: Limits) -> io::Result<PdfDocument> {
    PdfDocument::open(Cursor::new(bytes), limits, &AtomicBool::new(false))
}

#[test]
fn modern_xref_and_object_stream_admit_ordinary_size_and_encrypt_metadata_names() {
    let bytes = modern(|doc| {
        let meta = doc.add_object(
            dictionary! {"Size"=>4_000_000,"Topic"=>"Encrypt","Encrypt"=>Object::Boolean(false)},
        );
        doc.trailer.set("Info", meta);
    });
    assert!(bytes.windows(6).any(|s| s == b"ObjStm"));
    assert!(bytes.windows(4).any(|s| s == b"XRef"));
    let doc = open(
        bytes,
        Limits {
            max_objects: 32,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.pages().len(), 1);
    assert!(!doc.is_signed());
}

#[test]
fn nested_entries_in_compressed_objects_are_counted_before_materialization() {
    let bytes = modern(|doc| {
        let meta = doc.add_object(dictionary! {"Samples"=>vec![Object::Integer(7);1100]});
        doc.trailer.set("Info", meta);
    });
    assert_eq!(
        open(bytes.clone(), Limits::default())
            .unwrap()
            .pages()
            .len(),
        1
    );
    let failure = open(
        bytes,
        Limits {
            max_objects: 16,
            ..Default::default()
        },
    )
    .err()
    .unwrap();
    assert!(failure.to_string().contains("structural allocation budget"));
}

#[test]
fn integer_page_boxes_keep_narrow_width_or_report_render_precision() {
    let with_origin = |origin: i64| {
        modern(|doc| {
            let root = doc
                .catalog()
                .unwrap()
                .get(b"Pages")
                .unwrap()
                .as_reference()
                .unwrap();
            doc.get_dictionary_mut(root).unwrap().set(
                "MediaBox",
                vec![
                    Object::Integer(origin),
                    0.into(),
                    (origin + 1).into(),
                    80.into(),
                ],
            );
        })
    };
    let pdf = open(with_origin(8_388_609), Limits::default()).unwrap();
    assert_eq!(pdf.pages()[0].geometry.media.x, 8_388_609.);
    assert_eq!(pdf.pages()[0].geometry.media.width, 1.);
    let error = open(with_origin(16_777_217), Limits::default())
        .err()
        .unwrap();
    assert_eq!(error.kind(), io::ErrorKind::Unsupported);
    assert!(error.to_string().contains("precision"));
}

#[test]
fn numeric_indirect_length_after_stream_and_internal_marker_text_are_preserved() {
    let content = b"BT /F 12 Tf 25 140 Td (endstream endobj) Tj ET";
    let objects = vec![
        b"<</Type/Catalog/Pages 2 0 R>>".to_vec(),
        b"<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 300]>>".to_vec(),
        b"<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Font<</F 6 0 R>>>>>>".to_vec(),
        [
            b"<</Length 5 0 R>>\nstream\n".as_slice(),
            content,
            b"\nendstream",
        ]
        .concat(),
        content.len().to_string().into_bytes(),
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_vec(),
    ];
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = vec![];
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        writeln!(&mut bytes, "{} 0 obj", i + 1).unwrap();
        bytes.extend(obj);
        bytes.extend_from_slice(b"\nendobj\n");
    }
    let xref = bytes.len();
    write!(&mut bytes, "xref\n0 7\n0000000000 65535 f \n").unwrap();
    for offset in offsets {
        writeln!(&mut bytes, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        &mut bytes,
        "trailer\n<</Size 7/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n"
    )
    .unwrap();
    let doc = open(bytes.clone(), Limits::default()).unwrap();
    assert_eq!(
        doc.text_layer(0, &AtomicBool::new(false)).unwrap().text,
        "endstream endobj"
    );
    let current = b"BT /F 12 Tf 25 140 Td (new revision with its own length) Tj ET";
    let next_stream = bytes.len();
    bytes.extend(b"4 0 obj\n<</Length 5 0 R>>\nstream\n");
    bytes.extend(current);
    bytes.extend(b"\nendstream\nendobj\n");
    let next_length = bytes.len();
    writeln!(&mut bytes, "5 0 obj\n{}\nendobj", current.len()).unwrap();
    let next_xref = bytes.len();
    write!(&mut bytes,"xref\n4 2\n{next_stream:010} 00000 n \n{next_length:010} 00000 n \ntrailer\n<</Size 7/Root 1 0 R/Prev {xref}>>\nstartxref\n{next_xref}\n%%EOF\n").unwrap();
    assert_eq!(
        open(bytes, Limits::default())
            .unwrap()
            .text_layer(0, &AtomicBool::new(false))
            .unwrap()
            .text,
        "new revision with its own length"
    );
}
