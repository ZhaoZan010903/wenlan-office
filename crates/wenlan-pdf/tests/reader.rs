use flate2::{Compression, write::ZlibEncoder};
use lopdf::{Document, Object, Stream, dictionary};
use std::{
    fs,
    io::{self, Cursor, Seek, SeekFrom, Write},
    sync::atomic::AtomicBool,
};
use wenlan_model::{
    files::{FormatDetails, PdfInfo},
    id::FileId,
};
use wenlan_pdf::{Limits, PdfDocument};

fn build(
    program: Vec<u8>,
    extra: impl FnOnce(&mut Document, lopdf::ObjectId, lopdf::ObjectId),
) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let root = doc.new_object_id();
    let content = doc.add_object(Stream::new(dictionary! {}, program));
    let page = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>root,"Contents"=>content});
    doc.objects.insert(root,dictionary!{"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1,"MediaBox"=>vec![0.into(),0.into(),400.into(),500.into()]}.into());
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    doc.trailer.set("Root", catalog);
    extra(&mut doc, root, page);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    bytes
}
fn read(bytes: &[u8], limits: Limits) -> io::Result<PdfDocument> {
    PdfDocument::open(Cursor::new(bytes), limits, &AtomicBool::new(false))
}
fn error(bytes: &[u8], limits: Limits) -> io::Error {
    read(bytes, limits)
        .err()
        .expect("expected a PDF diagnostic")
}

#[test]
fn readers_pdf_binding_uses_metadata_and_exclusive_copies_keep_original_revision() -> io::Result<()>
{
    let token = AtomicBool::new(false);
    let a = FileId::from_u128(1).unwrap();
    let b = FileId::from_u128(2).unwrap();
    let temp = tempfile::tempdir()?;
    let original = temp.path().join("原件.pdf");
    let copy = temp.path().join("副本.pdf");
    let bytes = build(vec![], |_, _, _| {});
    fs::write(&original, &bytes)?;
    let pdf = PdfDocument::open_bound(fs::File::open(&original)?, a, Limits::default(), &token)?;
    let meta = pdf.metadata(original.to_string_lossy(), Some(7))?;
    assert_eq!(meta.id, a);
    assert_eq!(
        meta.details,
        FormatDetails::Pdf(PdfInfo {
            pages: Some(1),
            encrypted: false
        })
    );
    assert_eq!(meta.observed.unwrap().sha256, pdf.revision());
    assert!(pdf.copy_original(&copy, a, &token).is_err());
    assert_eq!(
        pdf.copy_original(&original, b, &token).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(pdf.copy_original(&copy, b, &token)?, b);
    let second = PdfDocument::open_bound(fs::File::open(&copy)?, b, Limits::default(), &token)?;
    assert_eq!(second.revision(), pdf.revision());
    assert_ne!(second.pages()[0].id, pdf.pages()[0].id);
    assert_eq!(
        pdf.copy_original(&copy, b, &token).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&original)?, bytes);
    let changed = build(b"0 0 m".to_vec(), |_, _, _| {});
    fs::write(&original, &changed)?;
    let live = PdfDocument::open_bound(fs::File::open(&original)?, a, Limits::default(), &token)?;
    let mut output = Vec::new();
    assert!(
        pdf.edit_pages()
            .stage_writeback(live.revision(), &mut output, &token)
            .is_err()
    );
    assert!(output.is_empty());
    assert_eq!(fs::read(&original)?, changed);
    assert_eq!(fs::read(&copy)?, bytes);
    Ok(())
}

#[test]
fn header_encryption_corruption_object_count_page_extent_and_depth_are_diagnostic() {
    let normal = build(vec![], |_, _, _| {});
    assert_eq!(
        error(&normal[..60], Limits::default()).kind(),
        io::ErrorKind::InvalidData
    );
    assert!(
        error(b"not a PDF", Limits::default())
            .to_string()
            .contains("header")
    );
    let encrypted = build(vec![], |d, _, _| {
        d.trailer.set("Encrypt", lopdf::Dictionary::new())
    });
    assert_eq!(
        error(&encrypted, Limits::default()).kind(),
        io::ErrorKind::Unsupported
    );
    for limits in [
        Limits {
            max_input_bytes: 64,
            ..Limits::default()
        },
        Limits {
            max_objects: 1,
            ..Limits::default()
        },
        Limits {
            max_pages: 0,
            ..Limits::default()
        },
        Limits {
            max_page_points: 300.,
            ..Limits::default()
        },
    ] {
        assert!(error(&normal, limits).to_string().contains("budget"));
    }
    let cycle = build(vec![], |d, r, _| {
        d.get_dictionary_mut(r).unwrap().set("Kids", vec![r.into()])
    });
    assert!(
        error(&cycle, Limits::default())
            .to_string()
            .contains("cyclic")
    );
    let deep = build(vec![], |d, _, _| {
        let mut value = Object::Integer(4);
        for _ in 0..85 {
            value = Object::Array(vec![value]);
        }
        d.add_object(value);
    });
    assert!(
        error(&deep, Limits::default())
            .to_string()
            .contains("nesting")
    );
}

#[test]
fn cumulative_decode_budget_glyph_scratch_inline_and_signature_admission() -> io::Result<()> {
    let token = AtomicBool::new(false);
    let signed = build(
        b"% /Encrypt\n(/ByteRange /Encrypt) Tj".to_vec(),
        |d, _, _| {
            d.add_object(
                dictionary! {"Fields"=>vec![Object::Dictionary(dictionary!{"FT"=>"Sig"})]},
            );
        },
    );
    assert!(read(&signed, Limits::default())?.is_signed());
    let benign = build(b"(/ByteRange /Encrypt /Sig) Tj".to_vec(), |_, _, _| {});
    assert!(!read(&benign, Limits::default())?.is_signed());
    let sample = build(vec![], |d, _, _| {
        for _ in 0..2 {
            let mut zip = ZlibEncoder::new(Vec::new(), Compression::fast());
            zip.write_all(&[0; 1800]).unwrap();
            d.add_object(Stream::new(
                dictionary! {"Filter"=>"FlateDecode"},
                zip.finish().unwrap(),
            ));
        }
    });
    let limits = Limits {
        max_decoded_bytes: 3000,
        ..Limits::default()
    };
    assert!(error(&sample, limits).to_string().contains("budget"));
    let program = format!("BT ({}) Tj ET", "a".repeat(200));
    assert!(
        error(
            &build(program.into_bytes(), |_, _, _| {}),
            Limits {
                max_decoded_bytes: 2048,
                ..Limits::default()
            }
        )
        .to_string()
        .contains("scratch")
    );
    let inline = build(
        b"q BI /W 1 /H 1 /CS /RGB /BPC 8 ID \x00\x11\x22 EI Q".to_vec(),
        |_, _, _| {},
    );
    read(&inline, Limits::default())?;
    let bad_inline = build(
        b"BI /W 6000 /H 6000 /CS /RGB /BPC 8 ID  EI".to_vec(),
        |_, _, _| {},
    );
    assert!(
        error(&bad_inline, Limits::default())
            .to_string()
            .contains("budget")
    );
    assert!(
        PdfDocument::open(
            Cursor::new(sample),
            Limits::default(),
            &AtomicBool::new(true)
        )
        .err()
        .is_some_and(|e| e.kind() == io::ErrorKind::Interrupted)
    );
    let mut source = Cursor::new(inline);
    source.seek(SeekFrom::End(-5))?;
    PdfDocument::open(source, Limits::default(), &token)?;
    Ok(())
}
