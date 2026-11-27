use lopdf::{Document, Object, Stream, dictionary};
use std::{
    io::{self, Cursor},
    sync::atomic::AtomicBool,
    time::Instant,
};
use wenlan_pdf::{Limits, PdfDocument, tiles::TileRenderer};

/// Fixed work for the Step 5A viewport/working-set sample. Time is recorded,
/// while the correctness checks do not depend on the host's clock speed.
#[test]
fn first_viewport_and_complete_search() {
    let mut d = Document::with_version("1.7");
    let pages = d.new_object_id();
    let font=d.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type1","BaseFont"=>"Helvetica","Encoding"=>"WinAnsiEncoding"});
    let mut kids = vec![];
    let mut text = String::new();
    for page in 0..24 {
        text.clear();
        text.push_str("BT /F 10 Tf 0 g 14 TL 1 0 0 1 30 650 Tm\n");
        for line in 1..=36 {
            text.push_str(&format!("(WenLan sample page {page} line {line}.) Tj T*\n"));
        }
        text.push_str("ET");
        let stream = d.add_object(Stream::new(dictionary! {}, text.as_bytes().to_vec()));
        kids.push(Object::Reference(d.add_object(
            dictionary! {"Type"=>"Page","Parent"=>pages,"Contents"=>stream},
        )));
    }
    d.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>24,
        "MediaBox"=>vec![0.into(),0.into(),500.into(),700.into()],
        "Resources"=>dictionary!{"Font"=>dictionary!{"F"=>font}}}
        .into(),
    );
    let catalog = d.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    d.trailer.set("Root", catalog);
    let mut source = vec![];
    d.save_to(&mut source).unwrap();
    drop(d);
    let size = source.len();
    let token = AtomicBool::new(false);
    let start = Instant::now();
    let doc = PdfDocument::open(Cursor::new(source), Limits::default(), &token).unwrap();
    let open = start.elapsed();
    let mut renderer = TileRenderer::new();
    let page = renderer.thumbnail(&doc, 0, 500, 700, 0, &token).unwrap();
    assert_eq!(page.rect.width, 500);
    assert!(page.rgba.chunks_exact(4).filter(|p| p[0] < 128).count() > 100);
    let first = start.elapsed();
    let mut count = 0;
    doc.visit_text_hits("WenLan", &token, |_| -> io::Result<()> {
        count += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(count, 24 * 36);
    println!(
        "pages=24 bytes={size} hits={count} retained_pixel_bytes={} open_ms={} first_page_ms={} first_page_and_search_ms={}",
        renderer.cached_bytes(),
        open.as_millis(),
        first.as_millis(),
        start.elapsed().as_millis()
    );
}
