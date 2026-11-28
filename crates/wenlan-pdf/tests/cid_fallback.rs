use lopdf::{Document, Object, Stream, dictionary};
use std::{
    collections::HashSet,
    io::{self, Cursor},
    sync::atomic::AtomicBool,
};
use wenlan_pdf::{
    PdfDocument,
    tiles::{PixelRect, TileRenderer},
};

// The legacy ReportLab STSong-Light preset emits a Unicode CMap, CIDSystemInfo
// and a descriptor, without a font program or a ToUnicode stream.
fn unembedded_chinese() -> io::Result<Vec<u8>> {
    let mut doc = Document::with_version("1.4");
    let pages = doc.new_object_id();
    let desc=doc.add_object(dictionary!{"Type"=>"FontDescriptor","FontName"=>"STSong-Light","Flags"=>6,"FontBBox"=>vec![0.into(),(-200).into(),1000.into(),1000.into()],"Ascent"=>850,"Descent"=>-150,"CapHeight"=>800,"StemV"=>90,"ItalicAngle"=>0});
    let cid=doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"CIDFontType0","BaseFont"=>"STSong-Light","CIDSystemInfo"=>dictionary!{"Registry"=>Object::string_literal("Adobe"),"Ordering"=>Object::string_literal("GB1"),"Supplement"=>0},"DW"=>1000,"FontDescriptor"=>desc});
    let font=doc.add_object(dictionary!{"Type"=>"Font","Subtype"=>"Type0","BaseFont"=>"STSong-Light","Encoding"=>"UniGB-UCS2-H","DescendantFonts"=>vec![cid.into()]});
    let program =
        b"q 1 0 0 rg 0 0 10 10 re f Q BT /F0 24 Tf 16 40 Td <96058BFB9A8C65368BF4660E> Tj ET";
    let contents = doc.add_object(Stream::new(dictionary! {}, program.to_vec()));
    let page=doc.add_object(dictionary!{"Type"=>"Page","Parent"=>pages,"MediaBox"=>vec![0.into(),0.into(),180.into(),80.into()],"Resources"=>dictionary!{"Font"=>dictionary!{"F0"=>font}},"Contents"=>contents});
    doc.objects.insert(
        pages,
        dictionary! {"Type"=>"Pages","Kids"=>vec![page.into()],"Count"=>1}.into(),
    );
    let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
    doc.trailer.set("Root", root);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes)?;
    Ok(bytes)
}
#[test]
fn unembedded_cid_text_has_distinct_visible_glyphs_or_reports_missing_local_font() -> io::Result<()>
{
    let cancel = AtomicBool::new(false);
    let doc = PdfDocument::open(
        Cursor::new(unembedded_chinese()?),
        Default::default(),
        &cancel,
    )?;
    let text = doc.text_layer(0, &cancel)?;
    assert_eq!(text.text, "阅读验收说明");
    let mut renderer = TileRenderer::new();
    let tile = renderer.render(
        &doc,
        0,
        1.,
        0,
        PixelRect {
            x: 0,
            y: 0,
            width: 180,
            height: 80,
        },
        &cancel,
    )?;
    let index = (75 * 180 + 5) * 4;
    assert_eq!(&tile.rgba[index..index + 3], &[255, 0, 0]);
    if tile.missing_cid_font {
        // Minimal installations can lack CJK fonts. Their page remains usable and the
        // caller can display the specific diagnostic while keeping text selectable.
        let mut fonts = fontique::Collection::default();
        for name in [
            "SimSun",
            "Microsoft YaHei",
            "Noto Sans CJK SC",
            "PingFang SC",
        ] {
            assert!(
                fonts.family_id(name).is_none(),
                "available Chinese font was not used: {name}"
            );
        }
        return Ok(());
    }
    let mut masks = HashSet::new();
    for cell in 0..6 {
        let mut pixels = Vec::new();
        for y in 9..51 {
            for x in 16 + cell * 24..16 + (cell + 1) * 24 {
                pixels.push(tile.rgba[(y * 180 + x) * 4] < 220);
            }
        }
        assert!(
            pixels.iter().filter(|ink| **ink).count() > 12,
            "glyph {cell} has no visible outline"
        );
        masks.insert(pixels);
    }
    assert_eq!(masks.len(), 6, "repeated .notdef glyphs");
    Ok(())
}
