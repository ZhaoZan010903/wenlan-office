//! One mixed, independently read specimen for both PDF output paths.
use std::{
    collections::BTreeMap,
    fs::File,
    io,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64},
    },
};
use wenlan_doc::{
    display::place_items,
    markdown,
    output::{self, Bookmark, ExportOptions, ExportPath, Link, Page},
    pagination::*,
};
use wenlan_model::{
    Validate,
    drawing::{ColorToken, DrawCommand, Paint, Rect},
    id::{BlockId, DocumentId},
};
use wenlan_pdf::{Limits, PdfDocument};

fn id(n: u128) -> BlockId {
    BlockId::from_u128(n).unwrap()
}
fn check_poppler(path: &Path) -> io::Result<()> {
    for (tool, args) in [
        ("pdfinfo", vec!["-box"]),
        ("pdftotext", vec!["-enc", "UTF-8", "-layout"]),
    ] {
        let mut cmd = Command::new(tool);
        cmd.args(args).arg(path);
        if tool == "pdftotext" {
            cmd.arg("-");
        }
        match cmd.output() {
            Ok(output) => {
                assert!(
                    output.status.success(),
                    "{tool}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let s = String::from_utf8_lossy(&output.stdout);
                if tool == "pdfinfo" {
                    assert!(
                        s.lines()
                            .any(|l| l.starts_with("Pages:") && l.ends_with('2'))
                    )
                } else {
                    for token in ["中文正文", "中文脚注", "RETURN", "第二页"] {
                        assert!(s.contains(token), "{tool} missed {token}: {s}")
                    }
                }
                eprintln!(
                    "{tool} independently read {}",
                    path.file_name().unwrap().to_string_lossy()
                );
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => eprintln!("{tool} unavailable"),
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
#[test]
fn same_mixed_layout_regular_and_spooled_search_geometry_notes_math_code_diagram() -> io::Result<()>
{
    let did = DocumentId::from_u128(101).unwrap();
    let mut first = Paragraph::new(id(1), "中文正文");
    first.spans.push(Span::Note(id(8)));
    first.floats.push(FloatingBox {
        offset: BoxEmu {
            x: pt(210),
            y: pt(12),
            width: pt(160),
            height: pt(48),
        },
        horizontal: HorizontalOrigin::Column,
        vertical: VerticalOrigin::Paragraph,
        wrap: Wrap::Overlay,
        text: "浮动框位置".into(),
    });
    let mut tall = PageSpec {
        margins: [pt(72); 4],
        numbering: Numbering::EachPage,
        ..PageSpec::default()
    };
    tall.footer.default = Some(vec![
        "页 ".into(),
        Span::Field(Field::Page),
        "/".into(),
        Span::Field(Field::NumPages),
    ]);
    let mut wide = tall.clone();
    std::mem::swap(&mut wide.width, &mut wide.height);
    let formula = "<m:oMath xmlns:m='http://schemas.openxmlformats.org/officeDocument/2006/math'><m:f><m:num><m:r><m:t>分子</m:t></m:r></m:num><m:den><m:r><m:t>分母</m:t></m:r></m:den></m:f></m:oMath>";
    let doc = WordDocument {
        id: did,
        revision: 37,
        view: View::Final,
        notes: BTreeMap::from([(
            id(8),
            Note {
                number: 1,
                text: "中文脚注".into(),
                endnote: false,
            },
        )]),
        sections: vec![
            Section {
                start: SectionBreak::NextPage,
                page: tall,
                blocks: vec![
                    Block::Paragraph(first),
                    Block::Paragraph(Paragraph::new(id(2), "独立折行\n精确断点")),
                    Block::Math {
                        id: id(3),
                        omath: formula.into(),
                        size_half_points: 24,
                    },
                ],
            },
            Section {
                start: SectionBreak::NextPage,
                page: wide,
                blocks: vec![Block::Paragraph(Paragraph::new(id(4), "第二页"))],
            },
        ],
    };
    let mut pager = Paginator::default();
    let result = pager.paginate(Arc::new(doc))?;
    assert_eq!(result.pages.len(), 2);
    let float = result.pages[0]
        .placements
        .iter()
        .find(|p| p.role == Role::Float)
        .unwrap()
        .bounds;
    let mut pages = result
        .pages
        .iter()
        .map(|p| Page {
            display: p.display.clone(),
            links: vec![],
        })
        .collect::<Vec<_>>();
    pages[0].links.push(Link {
        bounds: Rect {
            x: 72.,
            y: 72.,
            width: 48.,
            height: 15.,
        },
        uri: "https://example.org/word".into(),
    });
    let mut md=markdown::Document::open("```rust\nlet RETURN = \"高亮\";\n```\n\n```mermaid\nflowchart LR\nA[输入] --> B[输出]\n```".into())?;
    let indices = md
        .blocks()
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p.kind, markdown::BlockKind::Fence { .. }))
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    assert_eq!(indices.len(), 2);
    let mut y = 155.;
    for (n, i) in indices.into_iter().enumerate() {
        let visual = md.layout_block(i, did, id(20 + n as u128), pager.shaper_mut(), 350., true)?;
        assert!(visual.diagnostics.is_empty(), "{:?}", visual.diagnostics);
        if n == 0 {
            assert!(visual.list.items.iter().any(|i|matches!(&i.command,DrawCommand::Glyphs(g) if g.paint!=Paint::Theme(ColorToken::Text))))
        } else {
            assert!(
                visual
                    .list
                    .items
                    .iter()
                    .any(|i| matches!(i.command, DrawCommand::Path(_)))
            )
        }
        place_items(&mut pages[0].display.items, &visual.list.items, 72., y, 1.);
        y += visual.list.page.height + 16.;
    }
    pages[0].display.validate().unwrap();
    let dir = tempfile::tempdir()?;
    let rev = AtomicU64::new(37);
    let cancel = AtomicBool::new(false);
    let mark = Bookmark {
        title: "目录".into(),
        page: 0,
        x: 72.,
        y: 72.,
    };
    let mut expected = None;
    for (filename, budget, mode) in [
        ("mixed-regular.pdf", usize::MAX, ExportPath::Regular),
        ("mixed-spool.pdf", 0, ExportPath::Spool),
    ] {
        let path = dir.path().join(filename);
        let mut options = ExportOptions::new(37);
        options.budget_bytes = budget;
        let report = output::export(
            &pages,
            pager.fonts(),
            std::slice::from_ref(&mark),
            &options,
            &rev,
            &cancel,
            &path,
        )?;
        assert_eq!(report.path, mode);
        assert_eq!(report.pages, 2);
        let reread = PdfDocument::open(File::open(&path)?, Limits::default(), &cancel)?;
        let mut signature = vec![];
        for (index, sheet) in reread.pages().iter().enumerate() {
            let geometry = sheet.geometry.media;
            assert_eq!(geometry.width > geometry.height, index == 1);
            let layer = reread.text_layer(index, &cancel)?;
            let glyphs = layer
                .glyphs
                .iter()
                .map(|g| (layer.text[g.bytes.clone()].to_string(), g.quad.bounds()))
                .collect::<Vec<_>>();
            if index == 0 {
                for token in [
                    "中文正文",
                    "独立折行",
                    "精确断点",
                    "中文脚注",
                    "浮动框位置",
                    "分子",
                    "分母",
                    "RETURN",
                    "高亮",
                    "1",
                    "2",
                    "3",
                ] {
                    assert!(
                        !layer.find(token, &cancel)?.is_empty(),
                        "{filename}: missing {token} in {:?}",
                        layer.text
                    );
                }
                let bounds = |s: &str| -> io::Result<Rect> {
                    Ok(layer.find(s, &cancel)?[0].quads[0].bounds())
                };
                let body = bounds("独立折行")?;
                let next = bounds("精确断点")?;
                assert!(next.y < body.y - 6.);
                assert!(bounds("中文脚注")?.y < 100. && bounds("浮动框位置")?.x > 270.);
                let left = float.x as f64 / EMU_PER_PT as f64;
                let top = float.y as f64 / EMU_PER_PT as f64;
                let pos = bounds("浮动框位置")?;
                assert!((pos.x - left).abs() < 2. && (geometry.height - pos.y - top).abs() < 20.);
            } else {
                assert!(layer.text.contains("第二页"));
                assert!(!layer.text.contains("中文脚注"))
            }
            signature.push((geometry, layer.text, glyphs));
        }
        check_poppler(&path)?;
        if let Some(dir) = std::env::var_os("WENLAN_DOC_PDF_EVIDENCE") {
            let dir = Path::new(&dir).canonicalize()?;
            let destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join(filename))?;
            io::copy(
                &mut File::open(&path)?,
                &mut io::BufWriter::new(destination),
            )?;
        }
        if let Some(other) = &expected {
            assert_eq!(
                &signature, other,
                "readback glyphs, line breaks and all coordinates must agree"
            )
        } else {
            expected = Some(signature)
        }
    }
    Ok(())
}
#[test]
fn superseded_revision_and_cancelled_job_never_publish() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("result.pdf");
    std::fs::write(&dest, b"previous")?;
    let sh = wenlan_doc::shaping::Shaper::new();
    for (revision, cancel) in [(3, true), (4, false)] {
        let err = output::export(
            &[],
            sh.fonts(),
            &[],
            &ExportOptions::new(3),
            &AtomicU64::new(revision),
            &AtomicBool::new(cancel),
            &dest,
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert_eq!(std::fs::read(&dest)?, b"previous");
        assert_eq!(dir.path().read_dir()?.count(), 1);
    }
    Ok(())
}
