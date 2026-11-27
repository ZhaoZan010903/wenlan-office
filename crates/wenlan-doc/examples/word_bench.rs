//! Reproducible Word layout timings. Source construction is outside the timed
//! interval. Use a fresh paginator (including system font discovery) for cold runs.
use std::{collections::BTreeMap, io, sync::Arc, time::Instant};
use wenlan_doc::pagination::*;
use wenlan_model::id::{BlockId, DocumentId};

fn sample(n: usize) -> Arc<WordDocument> {
    let mut blocks = vec![];
    let mut key = 1;
    let mut add = |text: String| {
        let mut p = Paragraph::new(BlockId::from_u128(key).unwrap(), text);
        key += 1;
        p.after = pt(3);
        p
    };
    for page in 0..n {
        if page > 0 {
            blocks.push(Block::PageBreak)
        }
        let mut h = add(format!("第 {} 章　技术报告", page + 1));
        h.heading = Some(1);
        h.keep_next = true;
        blocks.push(Block::Paragraph(h));
        for line in 0..13 {
            blocks.push(Block::Paragraph(add(format!("第 {} 项，第 {} 页。以固定的纸型、行宽和真实字体排版。The paragraph wraps across lines. {}",line+1,page+1,"地方法规与文档测量。".repeat(6)))))
        }
    }
    let mut page = PageSpec::default();
    page.numbering = Numbering::Continuous;
    page.footer.default = Some(vec![
        Span::Field(Field::Page),
        "/".into(),
        Span::Field(Field::NumPages),
    ]);
    Arc::new(WordDocument {
        id: DocumentId::from_u128(42).unwrap(),
        revision: 1,
        sections: vec![Section {
            start: SectionBreak::NextPage,
            page,
            blocks,
        }],
        notes: BTreeMap::new(),
        view: View::Final,
    })
}
fn main() -> io::Result<()> {
    let short = sample(30);
    let long = sample(200);
    let mut first = vec![];
    for _ in 0..5 {
        let t = Instant::now();
        let page = Paginator::default().preview(&short)?;
        first.push(t.elapsed().as_secs_f64() * 1000.);
        assert_eq!(page.page.number, 1);
        assert!(page.page.placements.len() > 20)
    }
    first.sort_by(f64::total_cmp);
    let t = Instant::now();
    let mut paginator = Paginator::default();
    let settled = paginator.paginate(long.clone())?;
    let ms = t.elapsed().as_secs_f64() * 1000.;
    assert_eq!(settled.pages.len(), 200);
    assert!(
        settled.pages[199]
            .placements
            .iter()
            .any(|p| p.role == Role::Footer && p.text == "200/200")
    );
    let mut revised = (*long).clone();
    revised.revision += 1;
    if let Some(Block::Paragraph(p)) = revised.sections[0].blocks.last_mut() {
        p.spans.push(" 尾页修订".into())
    }
    let t = Instant::now();
    let inc = paginator.paginate(Arc::new(revised))?;
    let changed = t.elapsed().as_secs_f64() * 1000.;
    assert_eq!(inc.pages.len(), 200);
    assert_eq!(inc.stats.pages_composed, 1);
    assert!(Arc::ptr_eq(&inc.pages[198], &settled.pages[198]));
    println!(
        "Word 30-page source, first physical page cold ms: median={:.3}, max={:.3} (5 runs)",
        first[2], first[4]
    );
    println!(
        "Word 200-page full convergence ms={ms:.3}, passes={}, composed={}, footer=200/200",
        settled.stats.passes, settled.stats.pages_composed
    );
    println!(
        "Word 200-page last-page edit convergence ms={changed:.3}, reused={}, composed={}",
        inc.stats.pages_reused, inc.stats.pages_composed
    );
    Ok(())
}
