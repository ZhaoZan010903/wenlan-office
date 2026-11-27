//! Scanned page samples encode the same 16 x 8 bi-level stripe with three
//! independent encoders (Pillow JPEG, libtiff Group 3 and Group 4).
use lopdf::{Document, Object, Stream, dictionary};
use std::{
    io::{self, Cursor},
    sync::atomic::AtomicBool,
};
use wenlan_pdf::{
    Limits, PdfDocument,
    text_layer::PageTextKind,
    tiles::{PixelRect, TileRenderer},
};

const JPEG: &str = "ffd8ffe000104a46494600010100000100010000ffdb0043000302020302020303030304030304050805050404050a070706080c0a0c0c0b0a0b0b0d0e12100d0e110e0b0b1016101113141515150c0f171816141812141514ffc0000b080008001001011100ffc400150001010000000000000000000000000000090affc40014100100000000000000000000000000000000ffda0008010100003f002a9550ffd9";
const A85_JPEG:&[u8]=br##"s4IA0!"_al8O`[\!<<*#!!*'"s4[N@!!<9(!s/N+!s8W.!s8Z0#R(A7"9f,;#6kGB$4I=N$4@4N%MB<^%M90Y$P4'b&JGin'bq,f(Dmo%(_RMt'`YrK$O?_<!"]/3&HMjL!#5J7!<<*"zz!!!!*$NJ$E'G(9Fzzz!!!$!g&MBZ!<<*a!%O71s4I~>"##;
const FAX3: &str = "00198a00331400662800cc500198a00331400662800cc5";
const FAX4: &str = "3317fff0010010";

fn hex(s: &str) -> Vec<u8> {
    s.as_bytes()
        .chunks_exact(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}
fn image(filters: &[&str], params: Option<Object>, data: Vec<u8>, fax: bool) -> Stream {
    let mut d = dictionary! {"Type"=>"XObject","Subtype"=>"Image","Width"=>16,"Height"=>8,"ColorSpace"=>"DeviceGray","BitsPerComponent"=>if fax{1}else{8}};
    if filters.len() == 1 {
        d.set("Filter", Object::from(filters[0]));
    } else {
        d.set(
            "Filter",
            Object::Array(filters.iter().map(|&s| Object::from(s)).collect()),
        );
    }
    if let Some(p) = params {
        d.set("DecodeParms", p);
    }
    Stream::new(d, data)
}
fn pdf(images: Vec<Stream>) -> Vec<u8> {
    let mut doc = Document::with_version("1.7");
    let root = doc.new_object_id();
    let mut kids = vec![];
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"q 16 0 0 8 0 0 cm /Scan Do Q".to_vec(),
    ));
    for s in images {
        let im = doc.add_object(s);
        kids.push(Object::from(doc.add_object(dictionary!{"Type"=>"Page","Parent"=>root,"Resources"=>dictionary!{"XObject"=>dictionary!{"Scan"=>im}},"Contents"=>content})));
    }
    doc.objects.insert(root,dictionary!{"Type"=>"Pages","Count"=>kids.len() as i64,"Kids"=>kids,"MediaBox"=>Object::Array(vec![0.into(),0.into(),16.into(),8.into()])}.into());
    let catalog = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    doc.trailer.set("Root", catalog);
    let mut out = vec![];
    doc.save_to(&mut out).unwrap();
    out
}
fn fax_params(k: i64) -> Object {
    // The source TIFF is MinIsBlack. Its photometric convention reverses the
    // CCITT black/white spans used by PDF's default DeviceGray Decode array.
    dictionary! {"Columns"=>16,"Rows"=>8,"K"=>k,"EndOfLine"=>k==0,"BlackIs1"=>true}.into()
}

#[test]
fn jpeg_and_ccitt_scans_have_real_raster_stripes_and_no_text() -> io::Result<()> {
    let mut ascii_hex = JPEG.as_bytes().to_vec();
    ascii_hex.push(b'>');
    let mut fax_hex = FAX4.as_bytes().to_vec();
    fax_hex.push(b'>');
    let bytes = pdf(vec![
        image(&["DCTDecode"], None, hex(JPEG), false),
        image(
            &["ASCII85Decode", "DCTDecode"],
            Some(Object::Array(vec![Object::Null, Object::Null])),
            A85_JPEG.to_vec(),
            false,
        ),
        image(&["ASCIIHexDecode", "DCTDecode"], None, ascii_hex, false),
        image(&["CCITTFaxDecode"], Some(fax_params(0)), hex(FAX3), true),
        image(&["CCITTFaxDecode"], Some(fax_params(-1)), hex(FAX4), true),
        image(
            &["ASCIIHexDecode", "CCITTFaxDecode"],
            Some(Object::Array(vec![Object::Null, fax_params(-1)])),
            fax_hex,
            true,
        ),
    ]);
    let cancel = AtomicBool::new(false);
    let doc = PdfDocument::open(Cursor::new(bytes), Limits::default(), &cancel)?;
    let mut renderer = TileRenderer::new();
    for (i, _) in doc.pages().iter().enumerate() {
        let text = doc.text_layer(i, &cancel)?;
        assert_eq!(text.kind, PageTextKind::ScannedImage, "page {i}");
        assert!(text.text.is_empty() && text.glyphs.is_empty());
        let tile = renderer.render(
            &doc,
            i,
            1.,
            0,
            PixelRect {
                x: 0,
                y: 0,
                width: 16,
                height: 8,
            },
            &cancel,
        )?;
        for y in 1..7 {
            for (x, gray) in [(2, 0u8), (13, 255u8)] {
                let pixel = &tile.rgba[(y * 16 + x) * 4..(y * 16 + x) * 4 + 4];
                assert!(
                    pixel[..3].iter().all(|&c| c.abs_diff(gray) <= 3) && pixel[3] == 255,
                    "page {i} sample ({x},{y}) expected {gray}, got {pixel:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn incompatible_image_headers_rows_or_unbounded_codecs_are_diagnostic() {
    let open = |s| {
        PdfDocument::open(
            Cursor::new(pdf(vec![s])),
            Limits::default(),
            &AtomicBool::new(false),
        )
        .err()
        .expect("expected rejection")
    };
    let mut mismatch = image(
        &["ASCII85Decode", "DCTDecode"],
        None,
        A85_JPEG.to_vec(),
        false,
    );
    mismatch.dict.set("Width", 15);
    assert_eq!(open(mismatch).kind(), io::ErrorKind::InvalidData);
    let mut truncated = hex(FAX4);
    truncated.truncate(2);
    assert_eq!(
        open(image(
            &["CCITTFaxDecode"],
            Some(fax_params(-1)),
            truncated,
            true
        ))
        .kind(),
        io::ErrorKind::InvalidData
    );
    for (codec, diagnostic) in [("JPXDecode", "JPEG 2000"), ("JBIG2Decode", "JBIG2")] {
        let err = open(image(&[codec], None, vec![0], false));
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
        assert!(err.to_string().contains(diagnostic));
    }
}
