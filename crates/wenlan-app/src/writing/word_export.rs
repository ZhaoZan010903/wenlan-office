//! Convert the document model into OOXML. Only previously authorized, decoded
//! image bytes can enter a Word export.
use super::*;
use wenlan_doc::output::{ExportBlock, ExportRun, parse_markdown_blocks};
use wenlan_ooxml::docx::{self, Document, Element as E, RunSpec};

fn paragraph(
    doc: &mut Document,
    runs: Vec<ExportRun>,
    level: Option<u8>,
    quote: bool,
) -> io::Result<E> {
    let mut p = docx::build_paragraph(&[], None, level);
    if quote {
        p.push(E::word("pPr").with(E::word("ind").with_attr("w:left", "360")));
    }
    for r in runs {
        let element = RunSpec {
            text: r.text,
            bold: r.bold || level.is_some(),
            italic: r.italic || quote,
            strike: r.strike,
            underline: r.link.is_some(),
            family: r.code.then(|| "Consolas".into()),
            size_half_points: level
                .map(|n| [40, 32, 28, 24, 22, 20][usize::from(n.clamp(1, 6) - 1)]),
            ..Default::default()
        }
        .to_element();
        if let Some(url) = r.link.filter(|s| !s.trim().is_empty()) {
            let rid = doc.add_hyperlink(&url)?;
            p.push(E::word("hyperlink").with_attr("r:id", rid).with(element));
        } else {
            p.push(element);
        }
    }
    Ok(p)
}

pub(super) fn document(
    source: &str,
    refs: &BTreeMap<String, (AssetId, f64, f64)>,
    images: &BTreeMap<AssetId, Arc<Vec<u8>>>,
    cancel: &AtomicBool,
    progress: &AtomicU64,
) -> io::Result<Document> {
    let mut doc = Document::new();
    let blocks = parse_markdown_blocks(source);
    let count = blocks.len();
    if count > 0 {
        doc.delete_block(0)?;
    }
    for (i, block) in blocks.into_iter().enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err(invalid("已取消导出"));
        }
        let p = match block {
            ExportBlock::Heading { level, runs } => paragraph(&mut doc, runs, Some(level), false)?,
            ExportBlock::Paragraph { runs, quote } => paragraph(&mut doc, runs, None, quote)?,
            ExportBlock::Table { rows } => docx::build_table(&rows, None, None),
            ExportBlock::Rule => E::word("p").with(
                E::word("pPr").with(
                    E::word("pBdr").with(
                        E::word("bottom")
                            .with_attr("w:val", "single")
                            .with_attr("w:sz", "6"),
                    ),
                ),
            ),
            ExportBlock::CodeBlock { language, code } => {
                let mut p = E::word("p");
                if !language.is_empty() {
                    p.push(
                        RunSpec {
                            text: language,
                            bold: true,
                            ..Default::default()
                        }
                        .to_element(),
                    );
                    p.push(E::word("r").with(E::word("br")));
                }
                for (n, line) in code.lines().enumerate() {
                    if n > 0 {
                        p.push(E::word("r").with(E::word("br")));
                    }
                    p.push(
                        RunSpec {
                            text: line.into(),
                            family: Some("Consolas".into()),
                            ..Default::default()
                        }
                        .to_element(),
                    );
                }
                p
            }
            ExportBlock::Image { src, alt } => {
                if let Some((id, w, h)) = refs.get(&src)
                    && let Some(bytes) = images.get(id)
                {
                    let (ext, mime) = if bytes.starts_with(b"\x89PNG") {
                        ("png", "image/png")
                    } else {
                        ("jpg", "image/jpeg")
                    };
                    let scale = (430. / w.max(1.)).min(1.);
                    doc.insert_inline_picture(
                        None,
                        &format!("word/media/image{i}.{ext}"),
                        mime,
                        (**bytes).clone(),
                        (w * scale * 12700.).round() as i64,
                        (h * scale * 12700.).round() as i64,
                    )?;
                    continue;
                }
                docx::paragraph(if alt.is_empty() { &src } else { &alt })
            }
        };
        doc.insert_block(p)?;
        progress.store(((i + 1) * 100 / count) as u64, Ordering::Relaxed);
    }
    Ok(doc)
}
