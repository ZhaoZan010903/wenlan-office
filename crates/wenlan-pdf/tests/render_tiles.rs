use lopdf::{Document, Object, Stream, dictionary};
use std::{
    io::{self, Cursor},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wenlan_pdf::{
    Limits, PageGeometry, PdfDocument, Point, Quad, Rect,
    tiles::{PixelRect, Tile, TileRenderer},
};

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}
fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}
fn area(x: u32, y: u32, width: u32, height: u32) -> PixelRect {
    PixelRect {
        x,
        y,
        width,
        height,
    }
}
fn box_array(values: [i64; 4]) -> Object {
    Object::Array(values.map(Object::Integer).to_vec())
}

fn fixture(colors: &str) -> Vec<u8> {
    let mut pdf = Document::with_version("1.7");
    let root = pdf.new_object_id();
    let half=pdf.add_object(dictionary!{"Type"=>"ExtGState","ca"=>0.5_f32,"op"=>true,"OP"=>true,"OPM"=>1,"BM"=>"Normal"});
    let multiply = pdf.add_object(dictionary! {"Type"=>"ExtGState","ca"=>0.5_f32,"BM"=>"Multiply"});
    let stream = format!(
        "q {colors} rg 10 20 40 20 re f /Half gs 0 0 1 rg 30 20 30 20 re f Q\nq 1 0 0 rg 15 45 20 15 re f /Multiply gs 0 1 0 rg 20 48 10 8 re f Q"
    );
    let content = pdf.add_object(Stream::new(dictionary! {}, stream.into_bytes()));
    let mut kids = vec![];
    for _ in 0..3 {
        let page = pdf.add_object(
            dictionary! {"Type"=>"Page","Parent"=>root,"UserUnit"=>2,"Contents"=>content},
        );
        kids.push(page.into());
    }
    pdf.objects.insert(
        root,
        dictionary! {"Type"=>"Pages","Kids"=>kids,"Count"=>3,
        "MediaBox"=>box_array([0,-10,210,180]),"CropBox"=>box_array([10,20,100,80]),"Rotate"=>90,
        "Resources"=>dictionary!{"ExtGState"=>dictionary!{"Half"=>half,"Multiply"=>multiply}}}
        .into(),
    );
    let catalog = pdf.add_object(dictionary! {"Type"=>"Catalog","Pages"=>root});
    pdf.trailer.set("Root", catalog);
    let mut out = vec![];
    pdf.save_to(&mut out).unwrap();
    out
}

fn open(bytes: &[u8], limits: Limits) -> PdfDocument {
    PdfDocument::open(Cursor::new(bytes), limits, &AtomicBool::new(false)).unwrap()
}
fn sample(tile: &Tile, at: Point) -> [u8; 4] {
    let x = at.x.floor() as u32 - tile.rect.x;
    let y = at.y.floor() as u32 - tile.rect.y;
    let i = ((y * tile.rect.width + x) * 4) as usize;
    tile.rgba[i..i + 4].try_into().unwrap()
}
fn near(got: [u8; 4], want: [u8; 4]) {
    assert!(
        got.iter().zip(want).all(|(&x, y)| x.abs_diff(y) <= 3),
        "RGBA {got:?} expected {want:?}"
    );
}

#[test]
fn matrix_inverse_fit_and_nonrectilinear_quad_hit_test() -> io::Result<()> {
    let g = PageGeometry {
        media: rect(-10., -30., 80., 120.),
        crop: rect(20., -45., 70., 90.),
        rotation: 90,
        user_unit: 2.5,
    };
    let crop = g.effective_crop()?;
    assert_eq!(crop, rect(20., -30., 50., 75.));
    let quad = Quad {
        points: [p(22., 5.), p(26., 8.), p(23., 3.), p(27., 6.)],
    };
    assert!(quad.contains(p(24.5, 5.5)));
    assert!(!quad.contains(p(22., 8.)));
    for (rot, corner, width, height) in [
        (0, p(0., 0.), 187.5, 125.),
        (90, p(125., 0.), 125., 187.5),
        (180, p(187.5, 125.), 187.5, 125.),
        (270, p(0., 187.5), 125., 187.5),
    ] {
        let v = g.viewport(1., rot, p(-7., 13.))?;
        // Track physical lower-left of the crop as orientation changes.
        assert_eq!(v.to_view(p(20., -30.)), p(corner.x - 7., corner.y + 13.));
        assert_eq!((v.width, v.height), (width, height));
        assert_eq!(v.to_pdf_quad(v.to_view_quad(quad)), quad);
        assert_eq!(g.fit_page(width / 2., height, rot)?, 0.5);
        assert_eq!(g.fit_width(width * 3., rot)?, 3.);
    }
    assert!(g.viewport(1., 45, p(0., 0.)).is_err());
    assert!(g.viewport(f64::INFINITY, 0, p(0., 0.)).is_err());
    assert!(
        PageGeometry { user_unit: 0., ..g }
            .viewport(1., 0, p(0., 0.))
            .is_err()
    );
    assert!(
        PageGeometry {
            crop: rect(90., 90., 5., 5.),
            ..g
        }
        .effective_crop()
        .is_err()
    );
    Ok(())
}

#[test]
fn hayro_interprets_transparency_blends_and_aligns_subtiles_at_all_rotations() -> io::Result<()> {
    let bytes = fixture("1 0 0");
    let doc = open(&bytes, Limits::default());
    let mut renderer = TileRenderer::new();
    let token = AtomicBool::new(false);
    let geometry = doc.page(0)?.geometry;
    assert_eq!(geometry.crop, rect(10., 20., 90., 60.));
    assert_eq!(geometry.user_unit, 2.);
    assert_eq!(geometry.rotation, 90);
    for rotation in [0, 90, 180, 270] {
        let v = geometry.viewport(1., rotation, p(0., 0.))?;
        let full = renderer.render(&doc, 0, 1., rotation, area(0, 0, 512, 512), &token)?;
        assert_eq!(
            (full.rect.width, full.rect.height),
            (v.width as u32, v.height as u32)
        );
        for (point, rgba) in [
            (p(20., 30.), [255, 0, 0, 255]),
            (p(40., 30.), [127, 0, 128, 255]),
            (p(55., 30.), [127, 127, 255, 255]),
            (p(80., 70.), [255; 4]),
            (p(25., 52.), [127, 0, 0, 255]),
        ] {
            near(sample(&full, v.to_view(point)), rgba)
        }
        let sub = renderer.render(&doc, 0, 1., rotation, area(17, 13, 48, 37), &token)?;
        for y in 0..sub.rect.height {
            let source = (((y + 13) * full.rect.width + 17) * 4) as usize;
            let bytes = (48 * 4) as usize;
            let dest = y as usize * bytes;
            assert_eq!(
                &sub.rgba[dest..dest + bytes],
                &full.rgba[source..source + bytes]
            );
        }
        if rotation == 0
            && let Some(dir) = std::env::var_os("WENLAN_PDF_EVIDENCE")
        {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join("transparent-crop.pdf"), &bytes)?;
            let mut png =
                hayro::vello_cpu::Pixmap::new(full.rect.width as u16, full.rect.height as u16);
            png.data_as_u8_slice_mut().copy_from_slice(&full.rgba);
            std::fs::write(
                dir.join("hayro-transparent-crop.png"),
                png.into_png().map_err(io::Error::other)?,
            )?;
        }
    }
    Ok(())
}

#[test]
fn viewport_grid_adjacent_thumbnails_lru_revision_and_budget() -> io::Result<()> {
    let mut limits = Limits::default();
    limits.max_cache_bytes = 2 * 16 * 16 * 4;
    limits.max_tile_pixels = 16 * 16;
    let r = open(&fixture("1 0 0"), limits.clone());
    let b = open(&fixture("0 1 0"), limits);
    let token = AtomicBool::new(false);
    let mut renderer = TileRenderer::new();
    let first = renderer.render(&r, 0, 1., 0, area(0, 0, 16, 16), &token)?;
    let second = renderer.render(&r, 0, 1., 0, area(16, 0, 16, 16), &token)?;
    let again = renderer.render(&r, 0, 1., 0, area(0, 0, 16, 16), &token)?;
    assert!(Arc::ptr_eq(&first.rgba, &again.rgba));
    renderer.render(&r, 0, 1., 0, area(32, 0, 16, 16), &token)?;
    let reread = renderer.render(&r, 0, 1., 0, area(16, 0, 16, 16), &token)?;
    assert!(!Arc::ptr_eq(&second.rgba, &reread.rgba));
    assert_eq!(
        (renderer.cached_bytes(), renderer.cached_tiles()),
        (2048, 2)
    );
    let changed = renderer.render(&b, 0, 1., 0, area(0, 0, 16, 16), &token)?;
    assert!(!Arc::ptr_eq(&first.rgba, &changed.rgba));
    assert_ne!(first.rgba, changed.rgba);
    let mut seen = Vec::new();
    renderer.visible(&r, 0, 1., 0, area(7, 9, 12, 12), 16, &token, |tile| {
        seen.push((tile.rect.x, tile.rect.y));
        Ok(())
    })?;
    assert_eq!(seen, [(0, 0), (16, 0), (0, 16), (16, 16)]);
    let neighbors = renderer.adjacent_thumbnails(&r, 1, 12, 12, 0, &token)?;
    assert_eq!(
        neighbors.iter().map(|e| e.0).collect::<Vec<_>>(),
        [r.page(0)?.id, r.page(2)?.id]
    );
    assert_eq!(neighbors[0].1.rect, area(0, 0, 8, 12));
    assert_eq!(
        renderer
            .adjacent_thumbnails(&r, 0, 12, 12, 0, &token)?
            .len(),
        1
    );
    assert!(
        renderer
            .render(&r, 0, 1., 0, area(0, 0, 17, 16), &token)
            .is_err()
    );
    assert!(
        renderer
            .render(&r, 0, 1e18, 0, area(0, 0, 1, 1), &token)
            .is_err()
    );
    assert!(
        renderer
            .render(&r, 0, 1., 0, area(u32::MAX, 0, 1, 1), &token)
            .is_err()
    );
    token.store(true, Ordering::Release);
    let error = renderer.thumbnail(&r, 0, 8, 8, 0, &token).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    token.store(false, Ordering::Release);
    let mut visits = 0;
    let error = renderer
        .visible(&r, 0, 1., 0, area(0, 0, 32, 32), 16, &token, |_| {
            visits += 1;
            token.store(true, Ordering::Release);
            Ok(())
        })
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    assert_eq!(visits, 1);
    Ok(())
}

fn drawing_fixture(
    resources: impl FnOnce(&mut Document) -> lopdf::Dictionary,
    code: &str,
) -> Vec<u8> {
    let mut pdf = Document::load_mem(&fixture("1 0 0")).unwrap();
    let resources = resources(&mut pdf);
    let id = pdf.get_pages()[&1];
    let contents = pdf.add_object(Stream::new(dictionary! {}, code.as_bytes().to_vec()));
    let pg = pdf.get_object_mut(id).unwrap().as_dict_mut().unwrap();
    pg.set("Resources", resources);
    pg.set("Contents", contents);
    let mut out = vec![];
    pdf.save_to(&mut out).unwrap();
    out
}

fn form(doc: &mut Document, commands: &str, group: bool) -> lopdf::ObjectId {
    let mut d = dictionary! {"Type"=>"XObject","Subtype"=>"Form","BBox"=>box_array([10,20,100,80])};
    if group {
        d.set("Group", dictionary! {"S"=>"Transparency","CS"=>"DeviceRGB"});
    }
    doc.add_object(Stream::new(d, commands.as_bytes().to_vec()))
}

#[test]
fn repeated_forms_and_transparency_respect_operation_and_scratch_budgets() -> io::Result<()> {
    let token = AtomicBool::new(false);
    let resources = |doc: &mut Document| {
        let id = form(doc, "0 0 1 rg 10 20 20 20 re f", true);
        dictionary! {"XObject"=>dictionary!{"Box"=>id}}
    };
    let bytes = drawing_fixture(resources, "/Box Do /Box Do");
    let mut renderer = TileRenderer::new();
    let doc = open(&bytes, Limits::default());
    near(
        sample(
            &renderer.render(&doc, 0, 1., 0, area(0, 0, 16, 16), &token)?,
            p(8., 8.),
        ),
        [0, 0, 255, 255],
    );
    let low = open(
        &bytes,
        Limits {
            max_decoded_bytes: 5000,
            ..Limits::default()
        },
    );
    let err = renderer
        .render(&low, 0, 1., 0, area(0, 0, 15, 15), &token)
        .unwrap_err();
    assert!(err.to_string().contains("transparency"), "{err}");
    let bytes = drawing_fixture(resources, &"/Box Do ".repeat(24));
    let low = open(
        &bytes,
        Limits {
            max_decoded_bytes: 8192,
            ..Limits::default()
        },
    );
    assert!(
        low.text_layer(0, &token)
            .unwrap_err()
            .to_string()
            .contains("operations")
    );
    Ok(())
}

#[test]
fn standard_tiling_renders_and_excessive_zoom_is_diagnosed_before_texture_allocation()
-> io::Result<()> {
    let bytes = drawing_fixture(
        |doc| {
            let t = doc.add_object(Stream::new(
                dictionary! {"Type"=>"Pattern","PatternType"=>1,"PaintType"=>1,"TilingType"=>1,
                "BBox"=>box_array([0,0,6,6]),"XStep"=>6,"YStep"=>6,"Resources"=>dictionary!{}},
                b"1 0 0 rg 0 0 3 6 re f".to_vec(),
            ));
            dictionary! {"Pattern"=>dictionary!{"Stripes"=>t}}
        },
        "/Pattern cs /Stripes scn 10 20 90 60 re f",
    );
    let doc = open(&bytes, Limits::default());
    let token = AtomicBool::new(false);
    let mut renderer = TileRenderer::new();
    let tile = renderer.render(&doc, 0, 1., 0, area(0, 0, 16, 16), &token)?;
    assert!(tile.rgba.chunks_exact(4).any(|p| p == [255, 0, 0, 255]));
    assert!(tile.rgba.chunks_exact(4).any(|p| p == [255; 4]));
    let too_large = renderer
        .render(&doc, 0, 1000., 0, area(0, 0, 16, 16), &token)
        .unwrap_err();
    assert!(too_large.to_string().contains("tiling"), "{too_large}");
    Ok(())
}

#[test]
fn soft_mask_appearance_is_visible_and_its_surface_respects_the_same_budget() -> io::Result<()> {
    let bytes = drawing_fixture(
        |doc| {
            let mask = form(doc, "0.5 g 10 20 90 60 re f", true);
            let state = doc.add_object(
                dictionary! {"Type"=>"ExtGState","SMask"=>dictionary!{"S"=>"Luminosity","G"=>mask}},
            );
            dictionary! {"ExtGState"=>dictionary!{"Half"=>state}}
        },
        "q /Half gs 1 0 0 rg 10 20 90 60 re f Q",
    );
    let doc = open(&bytes, Limits::default());
    let token = AtomicBool::new(false);
    let mut renderer = TileRenderer::new();
    let tile = renderer.render(&doc, 0, 1., 0, area(0, 0, 16, 16), &token)?;
    near(sample(&tile, p(8., 8.)), [255, 127, 127, 255]);
    let low = open(
        &bytes,
        Limits {
            max_decoded_bytes: 5000,
            ..Limits::default()
        },
    );
    let err = renderer
        .render(&low, 0, 1., 0, area(0, 0, 15, 15), &token)
        .unwrap_err();
    assert!(err.to_string().contains("soft mask"), "{err}");
    Ok(())
}
