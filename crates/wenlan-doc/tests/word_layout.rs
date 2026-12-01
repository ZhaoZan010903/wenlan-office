use std::{collections::BTreeMap, fs::File, io, path::PathBuf, sync::Arc};
use wenlan_doc::pagination::*;
use wenlan_model::{
    Validate,
    drawing::{ColorToken, DrawCommand, Paint},
    id::{BlockId, DocumentId},
};

fn id(n: u128) -> BlockId {
    BlockId::from_u128(n).unwrap()
}
fn p(n: u128, s: &str) -> Paragraph {
    let mut p = Paragraph::new(id(n), s);
    p.leading = Leading::Exact(pt(14));
    p
}
fn block(n: u128, s: &str) -> Block {
    Block::Paragraph(p(n, s))
}
fn section(start: SectionBreak, blocks: Vec<Block>) -> Section {
    Section {
        start,
        page: PageSpec::default(),
        blocks,
    }
}
fn doc(sections: Vec<Section>) -> WordDocument {
    WordDocument {
        id: DocumentId::from_u128(99).unwrap(),
        revision: 1,
        sections,
        view: View::Final,
        notes: BTreeMap::new(),
    }
}
fn small() -> PageSpec {
    PageSpec {
        width: pt(250),
        height: pt(130),
        margins: [pt(20); 4],
        header_distance: pt(3),
        footer_distance: pt(15),
        ..PageSpec::default()
    }
}
fn texts(page: &LaidPage, role: Role) -> Vec<&str> {
    page.placements
        .iter()
        .filter(|p| p.role == role)
        .map(|p| p.text.as_str())
        .collect()
}

fn assert_geometry(spec: PageSpec, blocks: Vec<Block>, anchor: BlockId) -> io::Result<()> {
    let doc = doc(vec![Section {
        start: SectionBreak::NextPage,
        page: spec.clone(),
        blocks,
    }]);
    let page = Paginator::default()
        .paginate(Arc::new(doc))?
        .pages
        .remove(0);
    page.display.validate().unwrap();
    let ppt = |n: i64| n as f64 / EMU_PER_PT as f64;
    assert!(
        (page.display.page.width - 595.28).abs() < 1.
            && (page.display.page.height - 841.89).abs() < 1.
    );
    for margin in spec.margins {
        assert!((ppt(margin) - 72.).abs() < 1.)
    }
    let first = page
        .placements
        .iter()
        .find(|p| p.role == Role::Body)
        .unwrap()
        .bounds;
    let body = page
        .placements
        .iter()
        .find(|p| p.role == Role::Body && p.block == Some(anchor))
        .unwrap()
        .bounds;
    let b = page
        .placements
        .iter()
        .find(|p| p.role == Role::Float && p.block == Some(anchor))
        .unwrap()
        .bounds;
    assert!((ppt(first.x) - 72.).abs() < 1. && (ppt(first.y) - 72.).abs() < 1.);
    for (actual, expected) in [
        (b.x - body.x, 210),
        (b.y - body.y, 12),
        (b.width, 160),
        (b.height, 48),
    ] {
        assert!((ppt(actual) - expected as f64).abs() < 1.)
    }
    Ok(())
}
#[test]
fn synthetic_a4_anchor_has_precise_page_and_reference_offsets() -> io::Result<()> {
    let mut para = p(7, "浮动框所在段落 / Floating anchor");
    para.floats.push(FloatingBox {
        offset: BoxEmu {
            x: pt(210),
            y: pt(12),
            width: pt(160),
            height: pt(48),
        },
        horizontal: HorizontalOrigin::Column,
        vertical: VerticalOrigin::Paragraph,
        wrap: Wrap::Overlay,
        text: "浮动框".into(),
    });
    assert_geometry(
        PageSpec {
            margins: [pt(72); 4],
            ..Default::default()
        },
        vec![Block::Paragraph(para)],
        id(7),
    )
}
#[test]
#[ignore = "requires physical office10 Word sample"]
fn physical_a4_72pt_anchor_offsets_and_extents() -> io::Result<()> {
    use wenlan_ooxml::{
        docx::Document,
        opc::{Limits, Package},
    };
    let sample = std::env::var_os("WENLAN_TEST_OFFICE_SAMPLES")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.toolchains/office10-samples")
        });
    let mut pkg = Package::open(
        File::open(sample.join("01-文字排版与原生公式.docx"))?,
        Limits::default(),
    )?;
    let src = Document::read(&mut pkg)?;
    let sec = src.sections()?.remove(0);
    let fo = src.floating_objects()?.remove(0);
    assert_eq!(fo.horizontal_relative_to.as_deref(), Some("column"));
    assert_eq!(fo.vertical_relative_to.as_deref(), Some("paragraph"));
    let mut blocks = vec![];
    let mut anchor = None;
    for (i, item) in src.body().children_named("w", "p").enumerate() {
        let text = item
            .children_named("w", "r")
            .flat_map(|r| r.children_named("w", "t"))
            .map(|t| t.text())
            .collect::<String>();
        let mut p = p(i as u128 + 1, &text);
        if !item.descendants("wp", "anchor").is_empty() {
            anchor = Some(p.id);
            let caption = item.descendants("w", "txbxContent")[0]
                .descendants("w", "t")
                .iter()
                .map(|t| t.text())
                .collect::<String>();
            p.floats.push(FloatingBox {
                offset: BoxEmu {
                    x: fo.x.unwrap().0,
                    y: fo.y.unwrap().0,
                    width: fo.width.0,
                    height: fo.height.0,
                },
                horizontal: HorizontalOrigin::Column,
                vertical: VerticalOrigin::Paragraph,
                wrap: Wrap::Overlay,
                text: caption,
            });
        }
        blocks.push(Block::Paragraph(p));
        for eq in item.descendants("m", "oMath") {
            blocks.push(Block::Math {
                id: id(100 + blocks.len() as u128),
                omath: eq.xml(),
                size_half_points: 24,
            })
        }
    }
    assert_eq!(blocks.len(), 5);
    assert_geometry(
        PageSpec {
            width: twip(sec.width.unwrap().0),
            height: twip(sec.height.unwrap().0),
            margins: sec.margins.map(|v| twip(v.unwrap().0)),
            ..Default::default()
        },
        blocks,
        anchor.unwrap(),
    )
}
#[test]
fn continuous_odd_even_landscape_columns_header_inheritance_and_line_numbers() -> io::Result<()> {
    let mut a = section(SectionBreak::NextPage, vec![block(1, "First line")]);
    a.page = small();
    a.page.title_page = true;
    a.page.even_bands = true;
    a.page.header.first = Some(vec!["title".into()]);
    a.page.header.default = Some(vec!["running".into()]);
    a.page.header.even = Some(vec!["EVEN".into()]);
    a.page.footer.default = Some(vec![Span::Field(Field::Page)]);
    a.page.numbering = Numbering::Continuous;
    let mut b = section(
        SectionBreak::Continuous,
        vec![block(2, "Second"), Block::ColumnBreak, block(3, "Third")],
    );
    b.page = a.page.clone();
    b.page.columns = Columns::Custom(vec![(pt(75), pt(7)), (pt(120), 0)]);
    let mut c = section(
        SectionBreak::OddPage,
        vec![
            block(4, "Landscape odd"),
            Block::PageBreak,
            block(5, "Landscape even"),
        ],
    );
    c.page = small();
    c.page.width = pt(300);
    c.page.height = pt(120);
    c.page.numbering = Numbering::EachPage;
    c.page.even_bands = true;
    c.page.footer.even = Some(vec![]);
    c.page.border = Some((Paint::Theme(ColorToken::StrongBorder), twip(10)));
    c.page.background = Paint::Theme(ColorToken::Selected);
    let d = section(SectionBreak::EvenPage, vec![block(6, "start even")]);
    let result = Paginator::default().paginate(Arc::new(doc(vec![a, b, c, d])))?;
    assert_eq!(result.pages.len(), 6);
    let first = &result.pages[0];
    assert_eq!(texts(first, Role::LineNumber), ["1", "2", "3"]);
    assert_eq!(texts(first, Role::Header), ["title"]);
    let third = first.placements.iter().find(|x| x.text == "Third").unwrap();
    assert_eq!(third.bounds.x, pt(20 + 75 + 7));
    assert!(result.pages[1].placements.is_empty());
    assert!(result.pages[4].placements.is_empty());
    assert_eq!(result.pages[2].display.page.width, 300.);
    assert_eq!(texts(&result.pages[2], Role::Header), ["running"]);
    assert_eq!(texts(&result.pages[3], Role::Header), ["EVEN"]);
    assert!(texts(&result.pages[3], Role::Footer).is_empty());
    assert_eq!(texts(&result.pages[2], Role::Footer), ["3"]);
    assert_eq!(texts(&result.pages[3], Role::LineNumber), ["1"]);
    Ok(())
}
#[test]
fn keep_chain_widows_float_wrap_and_markup_view() -> io::Result<()> {
    let mut header = p(2, "Keep heading");
    header.keep_next = true;
    let mut body = p(3, "A\nB\nC");
    body.keep_lines = true;
    let mut marks = p(4, "");
    marks.spans = vec![
        "before ".into(),
        Span::Deleted("legacy ".into()),
        Span::Inserted("after".into()),
    ];
    let mut sec = section(
        SectionBreak::NextPage,
        vec![
            block(1, "a\nb\nc\nd"),
            Block::Paragraph(header),
            Block::Paragraph(body),
            Block::PageBreak,
            Block::Paragraph(marks),
        ],
    );
    sec.page = small();
    sec.page.numbering = Numbering::EachSection;
    let mut input = doc(vec![sec]);
    let mut pager = Paginator::default();
    let final_view = pager.paginate(Arc::new(input.clone()))?;
    assert_eq!(texts(&final_view.pages[1], Role::Body)[0], "Keep heading");
    assert_eq!(
        texts(final_view.pages.last().unwrap(), Role::Body),
        ["before after"]
    );
    input.view = View::Markup;
    let markup = pager.paginate(Arc::new(input))?;
    let last = markup.pages.last().unwrap();
    assert_eq!(texts(last, Role::Body), ["before legacy after"]);
    assert!(
        last.display
            .items
            .iter()
            .filter(|i| matches!(i.command, DrawCommand::Path(_)))
            .count()
            > 1
    );

    let mut wrap = p(10, &"一二三四五六七八九十".repeat(8));
    wrap.floats = vec![FloatingBox {
        offset: BoxEmu {
            x: 0,
            y: 0,
            width: pt(75),
            height: pt(26),
        },
        horizontal: HorizontalOrigin::Column,
        vertical: VerticalOrigin::Paragraph,
        wrap: Wrap::Square { clearance: pt(2) },
        text: String::new(),
    }];
    let mut s = section(SectionBreak::NextPage, vec![Block::Paragraph(wrap)]);
    s.page = small();
    s.page.numbering = Numbering::EachSection;
    let out = pager.paginate(Arc::new(doc(vec![s])))?;
    let ls: Vec<_> = out.pages[0]
        .placements
        .iter()
        .filter(|l| l.role == Role::Body)
        .collect();
    assert!(ls.len() >= 3);
    assert_eq!(ls[0].bounds.x, pt(20 + 75 + 2));
    assert_eq!(ls[2].bounds.x, pt(20));
    assert_eq!(texts(&out.pages[0], Role::LineNumber).len(), ls.len());
    Ok(())
}
#[test]
fn widow_control_does_not_leave_one_final_line_and_repeat_headers() -> io::Result<()> {
    let mut t = section(
        SectionBreak::NextPage,
        vec![block(1, "1\n2\n3"), block(2, "A\nB\nC\nD")],
    );
    t.page = small();
    let mut pager = Paginator::default();
    let out = pager.paginate(Arc::new(doc(vec![t])))?;
    assert_eq!(texts(&out.pages[1], Role::Body).len(), 2);
    let rows = std::iter::once(vec!["名称".to_owned(), "数值".to_owned()])
        .chain((0..22).map(|i| vec![format!("第{i}行"), format!("{i}")]))
        .collect();
    let mut s = section(
        SectionBreak::NextPage,
        vec![Block::Table(Table {
            id: id(4),
            rows,
            header_rows: 1,
        })],
    );
    s.page = small();
    let out = pager.paginate(Arc::new(doc(vec![s])))?;
    assert!(out.pages.len() > 2);
    let printed: Vec<_> = out
        .pages
        .iter()
        .flat_map(|p| texts(p, Role::TableCell))
        .collect();
    assert_eq!(printed.len(), 46);
    assert_eq!(printed.last(), Some(&"21"));
    for page in &out.pages[1..] {
        assert_eq!(texts(page, Role::RepeatedHeader), ["名称", "数值"])
    }
    Ok(())
}
#[test]
fn footnote_at_bottom_continues_across_pages_and_endnote_follows_body() -> io::Result<()> {
    let mut body = p(1, "正文");
    body.spans.push(Span::Note(id(20)));
    body.spans.push(Span::Note(id(21)));
    let mut s = section(
        SectionBreak::NextPage,
        vec![Block::Paragraph(body), block(2, "末段")],
    );
    s.page = small();
    let mut input = doc(vec![s]);
    input.notes.insert(
        id(20),
        Note {
            number: 1,
            text: (0..12)
                .map(|i| format!("中文脚注{i}"))
                .collect::<Vec<_>>()
                .join("\n"),
            endnote: false,
        },
    );
    input.notes.insert(
        id(21),
        Note {
            number: 2,
            text: "尾注".into(),
            endnote: true,
        },
    );
    let out = Paginator::default().paginate(Arc::new(input))?;
    assert!(out.pages.len() > 1);
    let mut notes = vec![];
    for page in &out.pages {
        let foot = page
            .placements
            .iter()
            .filter(|p| p.role == Role::Footnote)
            .collect::<Vec<_>>();
        assert!(!foot.is_empty());
        assert_eq!(
            foot.last().unwrap().bounds.y + foot.last().unwrap().bounds.height,
            pt(110)
        );
        for p in page
            .placements
            .iter()
            .filter(|p| matches!(p.role, Role::Body | Role::Endnote))
        {
            assert!(p.bounds.y + p.bounds.height <= foot[0].bounds.y)
        }
        notes.extend(foot.iter().map(|p| p.text.as_str()));
    }
    assert!(notes.concat().contains("中文脚注11"));
    assert_eq!(
        out.pages
            .iter()
            .flat_map(|p| texts(p, Role::Endnote))
            .collect::<Vec<_>>(),
        ["[2] 尾注"]
    );
    Ok(())
}
#[test]
fn fields_ref_toc_converge_reuse_exact_suffix_and_iteration_limit_is_atomic() -> io::Result<()> {
    let mut front = p(1, "");
    front.spans = vec![
        Span::Field(Field::Toc),
        Span::Text(" | ".into()),
        Span::Field(Field::Ref("dest".into())),
    ];
    let mut heading = p(3, "界面规范");
    heading.heading = Some(1);
    heading.bookmark = Some("dest".into());
    let mut s = section(
        SectionBreak::NextPage,
        vec![
            Block::Paragraph(front),
            Block::PageBreak,
            block(2, "one"),
            Block::PageBreak,
            Block::Paragraph(heading),
            Block::PageBreak,
            block(4, "tail"),
        ],
    );
    s.page.footer.default = Some(vec![
        Span::Field(Field::Page),
        "/".into(),
        Span::Field(Field::NumPages),
    ]);
    let mut input = doc(vec![s]);
    let mut pager = Paginator::default();
    pager.max_passes = 1;
    assert!(pager.paginate(Arc::new(input.clone())).is_err());
    pager.max_passes = 8;
    let out = pager.paginate(Arc::new(input.clone()))?;
    assert!(out.stats.passes >= 2);
    assert_eq!(texts(&out.pages[0], Role::Body), ["界面规范  3 | 界面规范"]);
    assert_eq!(texts(&out.pages[3], Role::Footer), ["4/4"]);
    input.sections[0].blocks[2] = block(2, "two");
    input.revision += 1;
    let changed = pager.paginate(Arc::new(input.clone()))?;
    assert_eq!(changed.stats.pages_composed, 1);
    assert_eq!(changed.stats.first_composed, Some(2));
    assert!(
        Arc::ptr_eq(&out.pages[0], &changed.pages[0])
            && Arc::ptr_eq(&out.pages[3], &changed.pages[3])
    );
    if let Block::Paragraph(p) = &mut input.sections[0].blocks[4] {
        p.spans = vec!["新标题".into()]
    }
    let changed = pager.paginate(Arc::new(input))?;
    assert_eq!(texts(&changed.pages[0], Role::Body), ["新标题  3 | 新标题"]);
    Ok(())
}
#[test]
fn rejects_exhausted_margins_invalid_columns_and_duplicate_anchors() {
    let mut source = doc(vec![section(SectionBreak::NextPage, vec![block(1, "a")])]);
    source.sections[0].page.width = 1;
    let mut pager = Paginator::default();
    assert!(pager.paginate(Arc::new(source.clone())).is_err());
    source.sections[0].page = small();
    source.sections[0].page.columns = Columns::Equal { count: 0, gap: 1 };
    assert!(pager.paginate(Arc::new(source.clone())).is_err());
    source.sections[0].page = small();
    source.sections[0].blocks.push(block(1, "b"));
    assert!(pager.paginate(Arc::new(source)).is_err());
}

#[test]
fn document_grid_tabs_and_endnotes_at_section_boundary() -> io::Result<()> {
    let mut p = p(1, "x\tY");
    p.tab_stops = vec![pt(48), pt(100)];
    p.line_grid = Some(pt(5));
    p.spans.push(Span::Note(id(30)));
    let mut a = section(SectionBreak::NextPage, vec![Block::Paragraph(p)]);
    a.page = small();
    a.page.endnotes_at_section_end = true;
    let mut b = section(SectionBreak::NextPage, vec![block(2, "new section")]);
    b.page = small();
    let mut d = doc(vec![a, b]);
    d.notes.insert(
        id(30),
        Note {
            number: 1,
            text: "节末尾注".into(),
            endnote: true,
        },
    );
    let laid = Paginator::default().paginate(Arc::new(d))?;
    assert_eq!(laid.pages.len(), 2);
    assert_eq!(texts(&laid.pages[0], Role::Endnote), ["[1] 节末尾注"]);
    assert!(texts(&laid.pages[1], Role::Endnote).is_empty());
    let pos = &laid.pages[0]
        .placements
        .iter()
        .find(|p| p.role == Role::Body)
        .unwrap();
    assert_eq!(pos.bounds.height, pt(15));
    let glyph_x = laid.pages[0]
        .display
        .items
        .iter()
        .find_map(|item| match &item.command {
            DrawCommand::Glyphs(r) => r
                .glyphs
                .iter()
                .find(|g| &r.text[g.cluster_start as usize..g.cluster_end as usize] == "Y")
                .map(|g| g.position.x),
            _ => None,
        })
        .unwrap();
    assert!(
        (glyph_x - 68.).abs() < 1.,
        "explicit 48pt stop plus the 20pt page margin: {glyph_x}"
    );
    Ok(())
}

#[test]
fn rejected_footnote_moves_anchor_and_ref_together() -> io::Result<()> {
    let mut second = p(2, "late");
    second.widow_control = false;
    second.spans.push(Span::Note(id(10)));
    second.floats.push(FloatingBox {
        offset: BoxEmu {
            x: pt(40),
            y: 0,
            width: pt(25),
            height: pt(12),
        },
        horizontal: HorizontalOrigin::Column,
        vertical: VerticalOrigin::Paragraph,
        wrap: Wrap::Overlay,
        text: "".into(),
    });
    let mut s = section(
        SectionBreak::NextPage,
        vec![block(1, "a\nb\nc\nd\ne"), Block::Paragraph(second)],
    );
    s.page = small();
    let mut d = doc(vec![s]);
    d.notes.insert(
        id(10),
        Note {
            number: 4,
            text: "新页的脚注".into(),
            endnote: false,
        },
    );
    let out = Paginator::default().paginate(Arc::new(d))?;
    assert_eq!(out.pages.len(), 2);
    assert!(texts(&out.pages[0], Role::Float).is_empty());
    assert_eq!(texts(&out.pages[1], Role::Float).len(), 1);
    assert!(texts(&out.pages[1], Role::Body)[0].contains("late"));
    assert_eq!(texts(&out.pages[1], Role::Footnote), ["[4] 新页的脚注"]);
    Ok(())
}

#[test]
fn oscillating_cross_references_fail_without_publishing_a_partial_revision() -> io::Result<()> {
    let mut a = p(1, "甲");
    a.bookmark = Some("A".into());
    let mut b = p(2, "乙");
    b.bookmark = Some("B".into());
    let mut source = doc(vec![section(
        SectionBreak::NextPage,
        vec![Block::Paragraph(a), Block::Paragraph(b)],
    )]);
    let mut paginator = Paginator::default();
    let accepted = paginator.paginate(Arc::new(source.clone()))?;
    for (block, target) in source.sections[0].blocks.iter_mut().zip(["B", "A"]) {
        if let Block::Paragraph(p) = block {
            p.spans = vec![Span::Field(Field::Ref(target.into()))]
        }
    }
    let err = paginator.paginate(Arc::new(source)).err().unwrap();
    assert!(err.to_string().contains("oscillates"));
    assert_eq!(texts(&accepted.pages[0], Role::Body), ["甲", "乙"]);
    Ok(())
}
#[test]
fn hidden_revision_and_expanded_field_keep_editable_source_offsets() -> io::Result<()> {
    let mut p = p(1, "");
    p.spans = vec![
        Span::Deleted("旧内容".into()),
        Span::Text("新".into()),
        Span::Field(Field::Page),
    ];
    let d = doc(vec![section(
        SectionBreak::NextPage,
        vec![Block::Paragraph(p)],
    )]);
    let mut paginator = Paginator::default();
    let output = paginator.paginate(Arc::new(d))?;
    let line = output.pages[0]
        .placements
        .iter()
        .find(|v| v.role == Role::Body)
        .unwrap();
    assert_eq!(line.text, "新1");
    assert_eq!(line.source, 9..15);
    Ok(())
}

#[test]
fn oversized_table_row_reflows_cell_bytes_across_unequal_columns() -> io::Result<()> {
    let source = "甲乙丙丁戊己庚辛壬癸".repeat(18);
    let mut s = section(
        SectionBreak::NextPage,
        vec![Block::Table(Table {
            id: id(22),
            header_rows: 1,
            rows: vec![vec!["表头".into()], vec![source.clone()]],
        })],
    );
    s.page = small();
    s.page.columns = Columns::Custom(vec![(pt(60), pt(5)), (pt(144), 0)]);
    let out = Paginator::default().paginate(Arc::new(doc(vec![s])))?;
    let body = out
        .pages
        .iter()
        .flat_map(|p| p.placements.iter())
        .filter(|p| p.role == Role::TableCell && p.text != "表头")
        .collect::<Vec<_>>();
    assert!(body.iter().any(|p| p.bounds.x == pt(87)));
    let mut consumed = 0;
    for line in body {
        let relative = (line.source.start - 7)..(line.source.end - 7);
        assert_eq!(relative.start, consumed);
        assert_eq!(line.text, source[relative.clone()]);
        consumed = relative.end;
    }
    assert_eq!(consumed, source.len());
    Ok(())
}

#[test]
fn changed_deferred_floating_shape_invalidates_following_page() -> io::Result<()> {
    let mut anchor = p(2, "anchor");
    anchor.floats.push(FloatingBox {
        offset: BoxEmu {
            x: 0,
            y: pt(2),
            width: pt(35),
            height: pt(55),
        },
        horizontal: HorizontalOrigin::Column,
        vertical: VerticalOrigin::Paragraph,
        wrap: Wrap::Square { clearance: 0 },
        text: "原注".into(),
    });
    let mut s = section(
        SectionBreak::NextPage,
        vec![
            block(1, "a\nb\nc\nd"),
            Block::Paragraph(anchor),
            Block::PageBreak,
            block(3, "next"),
        ],
    );
    s.page = small();
    let mut d = doc(vec![s]);
    let mut pager = Paginator::default();
    let first = pager.paginate(Arc::new(d.clone()))?;
    assert_eq!(first.pages.len(), 2);
    assert!(texts(&first.pages[0], Role::Float).is_empty());
    assert!(texts(&first.pages[1], Role::Float).contains(&"原注"));
    if let Block::Paragraph(p) = &mut d.sections[0].blocks[1] {
        p.floats[0].text = "新注".into()
    }
    let newer = pager.paginate(Arc::new(d))?;
    assert_eq!(newer.stats.pages_composed, 2);
    assert!(texts(&newer.pages[1], Role::Float).contains(&"新注"));
    Ok(())
}

#[test]
fn field_preview_does_not_read_another_documents_bookmarks() -> io::Result<()> {
    let mut target = p(1, "private text");
    target.bookmark = Some("chapter".into());
    let mut pager = Paginator::default();
    pager.paginate(Arc::new(doc(vec![section(
        SectionBreak::NextPage,
        vec![Block::Paragraph(target)],
    )])))?;
    let mut reference = p(2, "");
    reference.spans = vec![Span::Field(Field::Ref("chapter".into()))];
    let mut other = doc(vec![section(
        SectionBreak::NextPage,
        vec![Block::Paragraph(reference)],
    )]);
    other.id = DocumentId::from_u128(700).unwrap();
    assert_eq!(texts(&pager.preview(&other)?.page, Role::Body), ["[?]"]);
    Ok(())
}

#[test]
fn chinese_punctuation_wraps_at_legal_boundaries_across_styled_runs() -> io::Result<()> {
    let content = "审议通过（年度财务报表），提交董事会。";
    let mut paragraph = Paragraph::new(id(42), "");
    paragraph.spans = vec![
        Span::Text("审议通过（".into()),
        Span::Styled {
            text: "年度财务报表".into(),
            style: RunStyle {
                bold: true,
                ..Default::default()
            },
        },
        Span::Text("），提交董事会。".into()),
    ];
    for width in [84, 90, 96, 105, 110] {
        let mut page = small();
        page.width = pt(width);
        let layout = Paginator::default().paginate(Arc::new(doc(vec![Section {
            start: SectionBreak::NextPage,
            page,
            blocks: vec![Block::Paragraph(paragraph.clone())],
        }])))?;
        let lines: Vec<_> = layout
            .pages
            .iter()
            .flat_map(|p| texts(p, Role::Body))
            .collect();
        assert!(lines.len() > 1);
        assert_eq!(lines.concat(), content);
        for line in lines {
            assert!(
                !line.starts_with(['，', '。', '）']),
                "line starts with punctuation: {line}"
            );
            assert!(
                !line.ends_with('（'),
                "line ends with opening punctuation: {line}"
            );
        }
    }
    Ok(())
}

#[test]
fn decimal_tab_aligns_the_separator_using_shaped_glyph_advances() -> io::Result<()> {
    let mut paragraph = p(71, "税额\t123.45");
    paragraph.tab_stops = vec![pt(100)];
    paragraph
        .tab_alignment
        .insert(pt(100), TabAlignment::Decimal);
    let layout = Paginator::default().paginate(Arc::new(doc(vec![Section {
        start: SectionBreak::NextPage,
        page: small(),
        blocks: vec![Block::Paragraph(paragraph)],
    }])))?;
    let x = layout.pages[0]
        .display
        .items
        .iter()
        .find_map(|i| {
            if let DrawCommand::Glyphs(r) = &i.command {
                r.glyphs
                    .iter()
                    .find(|g| &r.text[g.cluster_start as usize..g.cluster_end as usize] == ".")
                    .map(|g| g.position.x)
            } else {
                None
            }
        })
        .unwrap();
    assert!((x - 120.).abs() < 1.2, "decimal separator at {x} pt");
    Ok(())
}
