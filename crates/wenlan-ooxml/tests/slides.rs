use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Cursor},
    path::PathBuf,
};
use wenlan_ooxml::{
    opc::{Limits, Package, verify_unchanged},
    pptx::*,
};

fn export(b: &DeckBuilder) -> io::Result<Vec<u8>> {
    let mut bytes = vec![];
    b.write(&mut bytes)?;
    Ok(bytes)
}
fn open(bytes: &[u8]) -> io::Result<Presentation<Cursor<&[u8]>>> {
    Presentation::open(Cursor::new(bytes), Limits::default())
}
fn part(bytes: &[u8], name: &str) -> io::Result<String> {
    String::from_utf8(Package::open(Cursor::new(bytes), Limits::default())?.bytes(name)?)
        .map_err(io::Error::other)
}
fn reread(p: &mut Presentation<impl io::Read + io::Seek>) -> io::Result<Vec<u8>> {
    let mut out = vec![];
    p.write_copy(p.digest(), &mut out)?;
    Ok(out)
}
fn compare(a: &[u8], b: &[u8], touched: &[&str]) -> io::Result<()> {
    let mut a = Package::open(Cursor::new(a), Limits::default())?;
    let mut b = Package::open(Cursor::new(b), Limits::default())?;
    verify_unchanged(
        &mut a,
        &mut b,
        &touched.iter().map(|s| s.to_string()).collect(),
    )
}
fn modify(src: &[u8], name: &str, from: &str, to: &str) -> io::Result<Vec<u8>> {
    let mut base = Package::open(Cursor::new(src), Limits::default())?;
    let old = String::from_utf8(base.bytes(name)?).map_err(io::Error::other)?;
    assert!(old.contains(from));
    let mut changes = wenlan_ooxml::opc::Parts::new();
    changes.put(name, old.replacen(from, to, 1).into_bytes())?;
    let mut out = Vec::new();
    base.rewrite(changes, &mut out)?;
    Ok(out)
}
fn save_evidence(name: &str, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = std::env::var_os("WENLAN_PPTX_EVIDENCE") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join(name), data)?
    }
    Ok(())
}
#[test]
fn baseline_1_outline_fences_lists_and_stable_ids() -> io::Result<()> {
    let d = DeckBuilder::from_outline(
        "评审",
        "# 评审\n开场\n## 议程\n  - **议题**\n~~~\n# 不是幻灯片\n~~~\n### 下一步\n收尾",
    );
    assert_eq!(
        d.slides
            .iter()
            .map(|s| s.objects[0].text())
            .collect::<Vec<_>>(),
        ["评审", "议程", "下一步"]
    );
    assert_eq!(
        d.slides
            .iter()
            .map(|s| s.objects[1].text())
            .collect::<Vec<_>>(),
        ["开场", "• 议题\n# 不是幻灯片", "收尾"]
    );
    assert_eq!(
        d.slides.iter().map(|s| s.id).collect::<BTreeSet<_>>().len(),
        3
    );
    let out = export(&d)?;
    let p = open(&out)?;
    assert_eq!(p.slides().len(), 3);
    assert_eq!(p.page_size(), (12192000, 6858000));
    Ok(())
}
#[test]
fn baseline_2_reorder_preserves_page_id_notes_and_timing() -> io::Result<()> {
    let mut d = DeckBuilder::default();
    assert_eq!(d.slides[0].layout, LayoutKind::Cover);
    d.slides = vec![
        SlideDraft::new(PageId(318), LayoutKind::Cover, "甲", "", ""),
        SlideDraft::new(PageId(556), LayoutKind::Body, "乙", "", ""),
    ];
    d.slides[0].notes = "开场".into();
    d.slides[0]
        .effects
        .push(Effect::click(ObjectId(2), EffectKind::Fade));
    assert!(!d.move_slide(0, -1));
    assert!(d.move_slide(0, 1));
    assert_eq!(d.slides[0].objects[0].text(), "乙");
    assert!(d.move_slide(0, 1));
    let src = export(&d)?;
    let mut p = open(&src)?;
    let timing = p.native_timing(PageId(318))?;
    let go = [PageId(556), PageId(318)];
    p.reorder(&go)?;
    assert!(p.reorder(&[PageId(318), PageId(318)]).is_err());
    let dst = reread(&mut p)?;
    compare(&src, &dst, &["ppt/presentation.xml"])?;
    let mut q = open(&dst)?;
    assert_eq!(q.slides().iter().map(|s| s.id).collect::<Vec<_>>(), go);
    assert_eq!(q.notes(go[1])?, "开场");
    assert_eq!(q.native_timing(go[1])?, timing);
    Ok(())
}
#[test]
fn baseline_3_proportional_text_box_has_bounded_size_and_exact_emus() -> io::Result<()> {
    let mut d = DeckBuilder::default();
    let g = Geometry::fractions(d.size, 0.2, 0.25, 0.4, 0.2)?;
    assert_eq!((g.x, g.y, g.cx, g.cy), (2438400, 1714500, 4876800, 1371600));
    let limit = Geometry::fractions(d.size, 2., -1., 0.4, 0.2)?;
    assert_eq!((limit.x, limit.y), (7315200, 0));
    let mut s = Shape::text_box(ObjectId(7), "WenLan text box", "独立说明", g);
    s.paragraphs[0].runs[0].style = TextStyle {
        size_hundredths: Some(2800),
        color: Some("0088cc".into()),
        ..Default::default()
    };
    d.slides[0].objects.push(s);
    let out = export(&d)?;
    let mut p = open(&out)?;
    let s = p.layer("ppt/slides/slide1.xml")?.objects.pop().unwrap();
    assert_eq!(s.geometry, Some(g));
    assert_eq!(s.text(), "独立说明");
    assert_eq!(
        s.paragraphs[0].runs[0].style.color.as_deref(),
        Some("0088CC")
    );
    assert_eq!(s.paragraphs[0].runs[0].style.size_hundredths, Some(2800));
    d.slides[0].objects.last_mut().unwrap().paragraphs[0].runs[0]
        .style
        .size_hundredths = Some(-1);
    assert!(export(&d).is_err());
    Ok(())
}
#[test]
fn baseline_4_two_column_theme_and_speaker_notes() -> io::Result<()> {
    let mut d = DeckBuilder::default();
    let mut first = SlideDraft::new(PageId(256), LayoutKind::Columns, "评审", "方案甲", "方案乙");
    first.notes = "补充讨论".into();
    first.background = Some("E9F1EE".into());
    d.slides = vec![
        first,
        SlideDraft::new(PageId(257), LayoutKind::Body, "问题", "", ""),
    ];
    let out = export(&d)?;
    let mut p = open(&out)?;
    let layer = p.layer("ppt/slides/slide1.xml")?;
    assert_eq!(layer.background.as_deref(), Some("E9F1EE"));
    assert_eq!(
        layer.objects.iter().map(Shape::text).collect::<Vec<_>>(),
        ["评审", "方案甲", "方案乙"]
    );
    assert_eq!(layer.objects[2].name, "WenLan columns side");
    assert_eq!(p.notes(PageId(256))?, "补充讨论");
    assert_eq!(p.layer("ppt/slides/slide2.xml")?.objects[0].text(), "问题");
    Ok(())
}
#[test]
fn notes_can_be_created_when_the_original_has_no_notes_master_or_slide() -> io::Result<()> {
    let d = DeckBuilder::from_outline("Demo", "Intro\n## Second\nBody");
    let mut src = export(&d)?;
    let no_master = "<p:notesMasterIdLst><p:notesMasterId r:id=\"rIdNotes\"/></p:notesMasterIdLst>";
    src = modify(&src, "ppt/presentation.xml", no_master, "")?;
    src = modify(
        &src,
        "ppt/_rels/presentation.xml.rels",
        "/relationships/notesMaster\"",
        "/relationships/customXml\"",
    )?;
    for name in [
        "ppt/slides/_rels/slide1.xml.rels",
        "ppt/slides/_rels/slide2.xml.rels",
    ] {
        src = modify(
            &src,
            name,
            "/relationships/notesSlide\"",
            "/relationships/customXml\"",
        )?;
    }
    let mut p = open(&src)?;
    assert_eq!(p.notes(PageId(256))?, "");
    p.set_notes(PageId(256), "第一行\nLine 2")?;
    p.set_notes(PageId(257), "Second slide")?;
    assert_eq!(p.notes(PageId(256))?, "第一行\nLine 2");
    p.set_notes(PageId(256), "Updated\n体例\nLine 3")?;
    let out = reread(&mut p)?;
    let mut q = open(&out)?;
    assert_eq!(q.notes(PageId(256))?, "Updated\n体例\nLine 3");
    assert_eq!(q.notes(PageId(257))?, "Second slide");
    let mut original = Package::open(Cursor::new(&src), Limits::default())?;
    let mut copy = Package::open(Cursor::new(&out), Limits::default())?;
    verify_unchanged(&mut original, &mut copy, &p.touched_parts())?;
    Ok(())
}
#[test]
fn baseline_5_native_shapes_fonts_and_z_order() -> io::Result<()> {
    let mut d = DeckBuilder::default();
    let mut g = Geometry::fractions(d.size, 0.2, 0.3, 0.4, 0.2)?;
    g.rotate_degrees(-30);
    assert_eq!(g.rotation, 19800000);
    let mut s = Shape::text_box(ObjectId(4), "shape", "审核", g);
    s.kind = ObjectKind::Shape("diamond".into());
    s.fill = Some("a2b3c4".into());
    s.stroke = Some("204966".into());
    let mut box_ = Shape::text_box(ObjectId(5), "text box", "下周交付", g);
    box_.paragraphs[0].align = Some("r".into());
    box_.paragraphs[0].runs[0].style = TextStyle {
        latin: Some("Georgia".into()),
        bold: Some(true),
        italic: Some(true),
        ..Default::default()
    };
    d.slides[0].objects.extend([s, box_]);
    let src = export(&d)?;
    let mut p = open(&src)?;
    let path = "ppt/slides/slide1.xml";
    let layer = p.layer(path)?;
    let diamond = &layer.objects[2];
    assert_eq!(diamond.kind, ObjectKind::Shape("diamond".into()));
    assert_eq!(diamond.fill.as_deref(), Some("A2B3C4"));
    assert_eq!(diamond.stroke.as_deref(), Some("204966"));
    assert_eq!(diamond.geometry.unwrap().rotation, 19800000);
    assert_eq!(diamond.text(), "审核");
    let text = &layer.objects[3];
    assert_eq!(text.text(), "下周交付");
    assert_eq!(text.paragraphs[0].align.as_deref(), Some("r"));
    let style = &text.paragraphs[0].runs[0].style;
    assert_eq!(
        (style.latin.as_deref(), style.bold, style.italic),
        (Some("Georgia"), Some(true), Some(true))
    );
    let mut g = g;
    g.x = -12345;
    g.y = 98765;
    p.set_geometry(path, ObjectId(5), g)?;
    let ids = [ObjectId(5), ObjectId(4), ObjectId(2), ObjectId(3)];
    p.reorder_objects(path, &ids)?;
    assert!(p.reorder_objects(path, &[ObjectId(4); 4]).is_err());
    let dst = reread(&mut p)?;
    compare(&src, &dst, &[path])?;
    let layer = open(&dst)?.layer(path)?;
    assert_eq!(layer.objects[0].id, ObjectId(5));
    assert_eq!(layer.objects[0].geometry, Some(g));
    Ok(())
}
#[test]
fn six_effect_families_paragraphs_cubic_transitions_and_unknown_native_timing() -> io::Result<()> {
    let mut d = DeckBuilder::default();
    let mut s = SlideDraft::new(PageId(300), LayoutKind::Body, "Motion", "一\n二\n三", "");
    s.transition = Some(Transition {
        kind: TransitionKind::Fade,
        after_ms: Some(3500),
        on_click: false,
    });
    let kinds = [
        EffectKind::Appear,
        EffectKind::Fade,
        EffectKind::Wipe,
        EffectKind::FlyIn,
        EffectKind::Spin { degrees: -180 },
        EffectKind::Motion(vec![
            MotionSegment::Line(0.25, 0.1),
            MotionSegment::Cubic([0.1, 0.3, 0.29, -0.1, 0.47, 0.06]),
        ]),
    ];
    for (i, kind) in kinds.into_iter().enumerate() {
        let mut e = Effect::click(ObjectId(3), kind);
        if i < 3 {
            e.paragraph = Some(i as u32)
        } else if i == 4 {
            e.trigger = Trigger::AfterPrevious
        } else if i == 5 {
            e.trigger = Trigger::WithPrevious
        };
        e.delay_ms = 20;
        e.duration_ms = 470;
        s.effects.push(e)
    }
    let effects = s.effects.clone();
    d.slides = vec![s];
    let src = export(&d)?;
    save_evidence("motion.pptx", &src)?;
    let packet = Package::open(Cursor::new(&src), Limits::default())?;
    let theme = |name| {
        packet
            .relationships(name)
            .iter()
            .find(|r| r.kind.ends_with("/theme"))
            .unwrap()
            .target
            .clone()
    };
    assert_ne!(
        theme("ppt/notesMasters/notesMaster1.xml"),
        theme("ppt/slideMasters/slideMaster1.xml")
    );
    let path = "ppt/slides/slide1.xml";
    let opaque = modify(
        &src,
        path,
        "presetID=\"10\"",
        "someNativeProperty=\"1\" presetID=\"10\"",
    )?;
    let mut unchanged = open(&opaque)?;
    assert!(unchanged.set_timeline(PageId(300), &[]).is_err());
    let original = unchanged.native_timing(PageId(300))?;
    unchanged.set_run(path, ObjectId(2), 0, 0, "New title")?;
    assert_eq!(unchanged.native_timing(PageId(300))?, original);
    let complex = modify(
        &src,
        path,
        "<p:fade/>",
        "<p:fade/><x:native xmlns:x=\"urn:extension\"/>",
    )?;
    let mut guarded = open(&complex)?;
    assert!(guarded.set_transition(PageId(300), None).is_err());
    assert_eq!(reread(&mut guarded)?, complex);
    let mut p = open(&src)?;
    assert_eq!(p.timeline(PageId(300))?, effects);
    assert_eq!(p.transition(PageId(300))?, d.slides[0].transition);
    let old = p.native_timing(PageId(300))?;
    p.set_run("ppt/slides/slide1.xml", ObjectId(2), 0, 0, "Revised")?;
    p.set_transition(
        PageId(300),
        Some(Transition {
            kind: TransitionKind::Cut,
            after_ms: Some(500),
            on_click: true,
        }),
    )?;
    assert_eq!(old, p.native_timing(PageId(300))?);
    let bad = Effect::click(ObjectId(99), EffectKind::Fade);
    assert!(p.set_timeline(PageId(300), &[bad]).is_err());
    p.set_timeline(PageId(300), &effects[..4])?;
    let dst = reread(&mut p)?;
    compare(&src, &dst, &["ppt/slides/slide1.xml"])?;
    assert_eq!(open(&dst)?.timeline(PageId(300))?, effects[..4]);
    Ok(())
}
#[test]
fn picture_and_inherited_master_properties_survive_bound_edit() -> io::Result<()> {
    let mut d = DeckBuilder::default();
    let g = Geometry {
        x: 111,
        y: 222,
        cx: 333,
        cy: 444,
        rotation: 0,
    };
    let mut m = Shape::text_box(ObjectId(23), "master body", "Template", g);
    m.placeholder = Some(("body".into(), 0));
    m.list_defaults.insert(
        0,
        TextStyle {
            latin: Some("Georgia".into()),
            size_hundredths: Some(2450),
            ..Default::default()
        },
    );
    d.master_objects = vec![
        m,
        Shape::text_box(ObjectId(24), "master footer", "共有文本", g),
    ];
    d.master_background = Some("ABD234".into());
    d.slides[0].objects[1].placeholder = Some(("body".into(), 0));
    d.slides[0].objects[1].geometry = None;
    // Complete 1×1 PNG.
    let png:Vec<u8>="89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000b49444154789c636000020000050001a5f645400000000049454e44ae426082".as_bytes().chunks_exact(2).map(|s|u8::from_str_radix(std::str::from_utf8(s).unwrap(),16).unwrap()).collect();
    d.slides[0].add_picture(ObjectId(12), "image", g, "image/png", png.clone())?;
    let src = export(&d)?;
    let mut p = open(&src)?;
    let resolved = p.resolved_layer(PageId(256))?;
    assert_eq!(resolved.background.as_deref(), Some("ABD234"));
    assert_eq!(resolved.objects[0].text(), "共有文本");
    let body = resolved
        .objects
        .iter()
        .find(|s| s.id == ObjectId(3))
        .unwrap();
    assert_eq!(body.geometry, Some(g));
    assert_eq!(body.paragraphs[0].runs[0].style.size_hundredths, Some(2450));
    let ObjectKind::Picture { relationship } = &resolved.objects.last().unwrap().kind else {
        panic!("missing native picture")
    };
    let mut actual = vec![];
    p.copy_picture("ppt/slides/slide1.xml", relationship, &mut actual)?;
    assert_eq!(actual, png);
    let hidden = modify(
        &src,
        "ppt/slides/slide1.xml",
        "<p:sld ",
        "<p:sld showMasterSp=\"0\" ",
    )?;
    assert!(
        !open(&hidden)?
            .resolved_layer(PageId(256))?
            .objects
            .iter()
            .any(|s| s.text() == "共有文本")
    );
    let lo = modify(
        &src,
        "ppt/slideLayouts/slideLayout1.xml",
        "</p:spTree>",
        "<p:sp><p:nvSpPr><p:cNvPr id=\"9\" name=\"Layout placeholder\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"body\" idx=\"0\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"88\" y=\"99\"/><a:ext cx=\"11\" cy=\"22\"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:lstStyle><a:lvl1pPr><a:defRPr b=\"1\"/></a:lvl1pPr></a:lstStyle><a:p/></p:txBody></p:sp></p:spTree>",
    )?;
    let obj = open(&lo)?
        .resolved_layer(PageId(256))?
        .objects
        .into_iter()
        .find(|s| s.id == ObjectId(3))
        .unwrap();
    assert_eq!(obj.geometry.unwrap().x, 88);
    assert_eq!(obj.paragraphs[0].runs[0].style.bold, Some(true));
    assert_eq!(obj.paragraphs[0].runs[0].style.size_hundredths, Some(2450));
    p.set_background("ppt/slideMasters/slideMaster1.xml", "F5F5F5")?;
    assert!(p.write_copy([0; 32], &mut Vec::new()).is_err());
    let dst = reread(&mut p)?;
    compare(&src, &dst, &["ppt/slideMasters/slideMaster1.xml"])?;
    assert_eq!(
        Package::open(Cursor::new(&dst), Limits::default())?.bytes("ppt/media/image1-1.png")?,
        png
    );
    let mut edit = open(&dst)?;
    let page = "ppt/slides/slide1.xml";
    edit.add_shape(page, &Shape::text_box(ObjectId(77), "Annotation", "New", g))?;
    assert!(
        edit.add_picture(
            page,
            ObjectId(77),
            "Collision",
            g,
            "image/png",
            Cursor::new(&png)
        )
        .is_err()
    );
    edit.add_picture(
        page,
        ObjectId(76),
        "Inserted picture",
        g,
        "image/png",
        Cursor::new(&png),
    )?;
    let touched = edit.touched_parts();
    let added = reread(&mut edit)?;
    let mut original = Package::open(Cursor::new(&dst), Limits::default())?;
    let mut copy = Package::open(Cursor::new(&added), Limits::default())?;
    verify_unchanged(&mut original, &mut copy, &touched)?;
    let mut e = open(&added)?;
    let objects = e.layer(page)?.objects;
    let ObjectKind::Picture { relationship } = &objects.last().unwrap().kind else {
        panic!("missing added image")
    };
    let mut img = vec![];
    e.copy_picture(page, relationship, &mut img)?;
    assert_eq!(img, png);
    Ok(())
}
#[test]
fn word_edit_retains_neighbor_styles_and_rejects_protected_presentations() -> io::Result<()> {
    use wenlan_model::id::FileId;
    let mut d = DeckBuilder::from_outline("Quarter", "rework Review tomorrow");
    let style = TextStyle {
        size_hundredths: Some(2800),
        latin: Some("Georgia".into()),
        color: Some("00AA77".into()),
        ..Default::default()
    };
    d.slides[0].objects[1].paragraphs[0].runs[0].style.italic = Some(true);
    let src = export(&d)?;
    let path = "ppt/slides/slide1.xml";
    let mut p = open(&src)?;
    p.edit_word(path, ObjectId(3), 0, 0, 7..13, "批准", &style)?;
    let dst = reread(&mut p)?;
    compare(&src, &dst, &[path])?;
    let slide = PageId(256);
    let file = FileId::from_u128(4747).unwrap();
    let mut p = open(&dst)?;
    assert_eq!(slide.in_file(file), p.slides()[0].id.in_file(file));
    assert_ne!(
        ObjectId(3).on_slide(slide.in_file(file)),
        ObjectId(3).on_slide(PageId(258).in_file(file))
    );
    let runs = &p.layer(path)?.objects[1].paragraphs[0].runs;
    assert_eq!(
        runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["rework ", "批准", " tomorrow"]
    );
    assert_eq!(runs[0].style, runs[2].style);
    assert_eq!(runs[1].style.italic, Some(true));
    assert_eq!(runs[1].style.size_hundredths, Some(2800));
    assert_eq!(runs[1].style.color.as_deref(), Some("00AA77"));
    let src = modify(
        &src,
        "ppt/presentation.xml",
        "</p:presentation>",
        "<p:modifyVerifier/></p:presentation>",
    )?;
    let mut p = open(&src)?;
    assert!(p.set_run(path, ObjectId(2), 0, 0, "forbidden").is_err());
    assert_eq!(reread(&mut p)?, src);
    Ok(())
}
#[test]
#[ignore = "needs the original 06 Office fixture in WENLAN_TEST_OFFICE_SAMPLES"]
fn real_06_seven_runs_master_edits_and_exact_timing() -> io::Result<()> {
    let dir = std::env::var_os("WENLAN_TEST_OFFICE_SAMPLES")
        .ok_or_else(|| io::Error::other("set WENLAN_TEST_OFFICE_SAMPLES"))?;
    let src = PathBuf::from(dir).join("06-字符混排与母版.pptx");
    let mut p = Presentation::open(File::open(&src)?, Limits::default())?;
    assert_eq!(p.page_size(), (12192000, 6858000));
    assert_eq!(p.slides().len(), 2);
    let info = p.slides()[0].clone();
    let layer = p.layer(&info.part)?;
    assert_eq!(layer.objects.len(), 3);
    assert_eq!(
        layer
            .objects
            .iter()
            .flat_map(|s| &s.paragraphs)
            .map(|p| p.runs.len())
            .sum::<usize>(),
        7
    );
    let before = &layer.objects[2].paragraphs[0].runs;
    assert_eq!(
        before.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["前缀", " ", "Review", " 后缀"]
    );
    assert_eq!(before[2].style.latin.as_deref(), Some("Georgia"));
    assert_eq!(before[2].style.color.as_deref(), Some("2255AA"));
    assert_eq!(before[2].style.size_hundredths, Some(3200));
    let master = p.layer(&info.master)?;
    assert_eq!(master.background.as_deref(), Some("F0E8D5"));
    assert_eq!(master.objects[0].text(), "季度复核 WPS");
    let xml = part(&fs::read(&src)?, &info.part)?;
    assert_eq!(xml.matches("<p:timing>").count(), 1);
    let original = p.native_timing(info.id)?.unwrap();
    assert_eq!(
        p.timeline(info.id)?
            .iter()
            .map(|e| e.paragraph)
            .collect::<Vec<_>>(),
        [Some(0), Some(1)]
    );
    p.set_run(&info.part, ObjectId(4), 0, 2, "Approved")?;
    p.set_run(&info.master, master.objects[0].id, 0, 0, "季度批准")?;
    p.set_background(&info.master, "F8FAFC")?;
    let dst = reread(&mut p)?;
    save_evidence("06-word-master-edited.pptx", &dst)?;
    let mut q = open(&dst)?;
    let mut a = Package::open(File::open(src)?, Limits::default())?;
    let mut b = Package::open(Cursor::new(&dst), Limits::default())?;
    let n = a.names().count();
    verify_unchanged(
        &mut a,
        &mut b,
        &BTreeSet::from([info.part.clone(), info.master.clone()]),
    )?;
    assert_eq!(
        q.native_timing(info.id)?.as_deref(),
        Some(original.as_str())
    );
    let after = q.layer(&info.part)?.objects[2].paragraphs[0].runs.clone();
    for i in 0..before.len() {
        assert_eq!(before[i].style, after[i].style);
        if i != 2 {
            assert_eq!(before[i], after[i])
        }
    }
    assert_eq!(after[2].text, "Approved");
    let ma = q.layer(&info.master)?;
    assert_eq!(ma.background.as_deref(), Some("F8FAFC"));
    assert_eq!(ma.objects[0].text(), "季度批准 WPS");
    assert!(
        q.resolved_layer(info.id)?
            .objects
            .iter()
            .any(|s| s.text() == "季度批准 WPS")
    );
    eprintln!(
        "06 checked 3 shapes / 7 runs / 1 timing with 2 paragraph builds; {} untouched decompressed parts",
        n - 2
    );
    Ok(())
}
