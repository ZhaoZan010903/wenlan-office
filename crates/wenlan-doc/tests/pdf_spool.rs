use lopdf::{Document, Object, decode_text_string};
use std::{
    error::Error,
    fs,
    sync::atomic::{AtomicBool, AtomicU64},
};
use wenlan_doc::{
    output::{Bookmark, ExportOptions, ExportPath, Link, Page, export},
    shaping::FontBook,
};
use wenlan_model::drawing::{DisplayList, Rect};

fn pages() -> Vec<Page> {
    (0..4)
        .map(|i| Page {
            display: DisplayList {
                page: Rect {
                    x: 0.,
                    y: 0.,
                    width: 256.,
                    height: 400. + i as f64,
                },
                items: vec![],
            },
            links: vec![Link {
                bounds: Rect {
                    x: 2.,
                    y: 3.,
                    width: 30.,
                    height: 10.,
                },
                uri: format!("https://example.org/doc/{i}"),
            }],
        })
        .collect()
}
#[test]
fn spool_relocates_links_and_unicode_outline_after_page_range_selection()
-> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let pages = pages();
    let bookmarks = (0..4)
        .map(|i| Bookmark {
            title: format!("目录 第{i}页"),
            page: i,
            x: 12.,
            y: 33.,
        })
        .collect::<Vec<_>>();
    for (budget, path) in [(0, ExportPath::Spool), (usize::MAX, ExportPath::Regular)] {
        let mut o = ExportOptions::new(11);
        o.budget_bytes = budget;
        o.selection = Some(1..4);
        let out = tmp.path().join(format!("{path:?}.pdf"));
        let report = export(
            &pages,
            &FontBook::default(),
            &bookmarks,
            &o,
            &AtomicU64::new(11),
            &AtomicBool::new(false),
            &out,
        )?;
        assert_eq!(report.path, path);
        assert_eq!(report.pages, 3);
        let doc = Document::load(out)?;
        let ids = doc.page_iter().collect::<Vec<_>>();
        assert_eq!(ids.len(), 3);
        for (i, &id) in ids.iter().enumerate() {
            let annots = doc.get_page_annotations(id)?;
            assert_eq!(annots.len(), 1);
            let a = doc.dereference(annots[0].get(b"A")?)?.1.as_dict()?;
            assert_eq!(
                a.get(b"URI")?.as_str()?,
                format!("https://example.org/doc/{}", i + 1).as_bytes()
            );
        }
        let cat = doc.catalog()?;
        let outlines = doc.dereference(cat.get(b"Outlines")?)?.1.as_dict()?;
        let mut item = outlines.get(b"First")?.as_reference()?;
        for (i, &id) in ids.iter().enumerate() {
            let mark = doc.get_dictionary(item)?;
            assert_eq!(
                decode_text_string(mark.get(b"Title")?)?,
                format!("目录 第{}页", i + 1)
            );
            let dest = if let Ok(d) = mark.get(b"Dest") {
                d
            } else {
                doc.dereference(mark.get(b"A")?)?.1.as_dict()?.get(b"D")?
            };
            let arr = doc.dereference(dest)?.1.as_array()?;
            assert_eq!(arr[0], Object::Reference(id));
            assert_eq!(arr[2].as_float()?, 12.);
            assert_eq!(arr[3].as_float()?, (401 + i) as f32 - 33.);
            if i + 1 < ids.len() {
                item = mark.get(b"Next")?.as_reference()?;
            }
        }
    }
    Ok(())
}
#[test]
fn spool_aborts_on_page_budget_revision_or_cancellation_without_publishing()
-> Result<(), Box<dyn Error>> {
    let tmp = tempfile::tempdir()?;
    let out = tmp.path().join("existing.pdf");
    fs::write(&out, b"previous revision")?;
    let mut o = ExportOptions::new(7);
    o.budget_bytes = 0;
    o.max_page_bytes = 10;
    for (rev, cancel) in [(7, false), (8, false), (7, true)] {
        let err = export(
            &pages(),
            &FontBook::default(),
            &[],
            &o,
            &AtomicU64::new(rev),
            &AtomicBool::new(cancel),
            &out,
        )
        .unwrap_err();
        if rev != 7 || cancel {
            assert_eq!(err.kind(), std::io::ErrorKind::Interrupted)
        } else {
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidData)
        }
        assert_eq!(fs::read(&out)?, b"previous revision");
        assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    }
    Ok(())
}

#[test]
fn tiny_compressed_image_header_cannot_bypass_the_per_page_decode_budget()
-> Result<(), Box<dyn Error>> {
    use wenlan_model::{
        drawing::{DrawCommand, DrawItem, PlacedImage},
        id::AssetId,
    };
    let tmp = tempfile::tempdir()?;
    let out = tmp.path().join("oversized.pdf");
    let mut p = pages();
    let asset = AssetId::from_u128(7)?;
    let dest = Rect {
        x: 0.,
        y: 0.,
        width: 12.,
        height: 12.,
    };
    p[0].display.items.push(DrawItem {
        anchor: None,
        command: DrawCommand::Image(PlacedImage {
            asset,
            destination: dest,
        }),
    });
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&100_000u32.to_be_bytes());
    png.extend_from_slice(&100_000u32.to_be_bytes());
    png.extend([8, 6, 0, 0, 0]);
    for budget in [0, usize::MAX] {
        let mut o = ExportOptions::new(1);
        o.budget_bytes = budget;
        o.images.insert(asset, std::sync::Arc::new(png.clone()));
        let error = export(
            &p,
            &FontBook::default(),
            &[],
            &o,
            &AtomicU64::new(1),
            &AtomicBool::new(false),
            &out,
        )
        .unwrap_err();
        assert!(error.to_string().contains("working-set budget"));
        assert!(!out.exists());
    }
    Ok(())
}
