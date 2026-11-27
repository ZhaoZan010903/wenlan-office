use std::{hint::black_box, io, time::Instant};
use wenlan_doc::{
    markdown::{BlockKind, Document, Mode},
    shaping::Shaper,
};
use wenlan_model::id::{BlockId, DocumentId};

fn fixture() -> String {
    let mut rows = Vec::with_capacity(10000);
    for k in 0..50 {
        rows.push("```rust".to_owned());
        for j in 0..8 {
            rows.push(format!("let value_{j} = {j} + 42; // 中文 code"))
        }
        rows.push("```".into());
        for i in 0..190 {
            if i % 4 == 0 {
                rows.push(String::new())
            } else {
                rows.push(format!(
                    "中英文段落 {k}-{i} **强调** and a [link](doc.md). "
                ))
            }
        }
    }
    let mut extra = 1_048_576 - rows.iter().map(String::len).sum::<usize>() - (rows.len() - 1);
    let count = rows.iter().filter(|s| s.starts_with("中英文")).count();
    let each = extra / count;
    for s in &mut rows {
        if s.starts_with("中英文") {
            s.push_str(&"a".repeat(each));
            extra -= each
        }
    }
    for s in &mut rows {
        if extra == 0 {
            break;
        }
        if s.starts_with("中英文") {
            s.push('b');
            extra -= 1
        }
    }
    rows.join("\n")
}
fn main() -> io::Result<()> {
    let source = fixture();
    assert_eq!(source.len(), 1_048_576);
    let clock = Instant::now();
    let mut doc = Document::open(source)?;
    doc.view.mode = Mode::Preview;
    let id = DocumentId::from_u128(1).map_err(io::Error::other)?;
    let mut shaper = Shaper::new();
    let mut visible = 0usize;
    let mut bottom = 0.;
    while bottom < 720. && visible < doc.blocks().len() {
        let block = BlockId::from_u128(visible as u128 + 1).map_err(io::Error::other)?;
        let laid = doc.layout_block(visible, id, block, &mut shaper, 510., false)?;
        bottom += laid.list.page.height;
        black_box(laid);
        visible += 1;
    }
    let first_ms = clock.elapsed().as_secs_f64() * 1e3;
    let codes: Vec<_> = doc
        .blocks()
        .iter()
        .enumerate()
        .filter_map(|(i, b)| matches!(b.kind, BlockKind::Fence { .. }).then_some(i))
        .collect();
    assert_eq!(codes.len(), 50);
    assert_eq!(doc.line_count(), 10000);
    for i in &codes {
        black_box(doc.highlight(*i)?);
    }
    let i = codes[25];
    let bid = BlockId::from_u128(i as u128 + 1).map_err(io::Error::other)?;
    let start = doc.blocks()[i].body.start + "let value_".len();
    let mut times = Vec::new();
    let mut reparsed = 0usize;
    for n in 0..31 {
        let begin = Instant::now();
        if n % 2 == 0 {
            doc.replace(start..start, "x")?
        } else {
            doc.replace(start..start + 1, "")?
        }
        let laid = doc.layout_block(i, id, bid, &mut shaper, 510., false)?;
        assert!(!laid.list.items.is_empty());
        black_box(laid);
        let elapsed = begin.elapsed().as_secs_f64() * 1e3;
        assert_eq!(doc.last_work.blocks, vec![i]);
        assert_eq!(doc.last_work.highlighted_lines, 1);
        reparsed += doc.last_work.highlighted_lines;
        if n != 0 {
            times.push(elapsed);
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[28];
    println!(
        "markdown bytes={} lines={} fences={} first_visible_blocks={} first_ms={first_ms:.3} edit_n=30 p50_ms={:.3} p95_ms={p95:.3} max_ms={:.3} highlighted_lines={reparsed} unaffected_reparsed=0",
        doc.source().len() - 1,
        doc.line_count(),
        codes.len(),
        visible,
        times[14],
        times[29]
    );
    if first_ms > 1000. || p95 > 16. {
        return Err(io::Error::other("Markdown acceptance timing exceeded"));
    }
    Ok(())
}
