use std::io::{self, Cursor};
use wenlan_ooxml::{
    opc::Limits,
    pptx::{
        DeckBuilder, Geometry, ObjectKind, Presentation, Shape, SlideChartKind, SlideGraphicKind,
        SlidePaint, ThemePalette, WPS_SHAPE_PRESETS,
    },
};

fn build_wave6_chart_and_shape_deck() -> io::Result<Vec<u8>> {
    let mut seed = Vec::new();
    DeckBuilder::default().write(&mut seed)?;
    let mut pres = Presentation::open(Cursor::new(seed), Limits::default())?;

    // Slide 1: Column chart + curated WPS preset shapes with semantic theme+tint fills
    let s1 = pres.slides()[0].clone();
    let title_geom = Geometry::fractions(pres.page_size(), 0.06, 0.07, 0.88, 0.16)?;
    pres.set_geometry(&s1.part, wenlan_ooxml::pptx::ObjectId(2), title_geom)?;
    pres.set_shape_text(
        &s1.part,
        wenlan_ooxml::pptx::ObjectId(2),
        "文澜 Wave 6 · 矢量图表与主题联动",
    )?;
    pres.set_shape_text(&s1.part, wenlan_ooxml::pptx::ObjectId(3), "")?;
    pres.set_slide_background_paint(&s1.part, SlidePaint::from_theme_slot(2, -50))?;

    let chart1 = pres.add_chart(
        s1.id,
        SlideChartKind::Column,
        "2026 季度营收与预算对比",
        &["Q1", "Q2", "Q3", "Q4"],
        &[
            ("实际营收", &[120.0, 168.0, 215.0, 290.0]),
            ("年度目标", &[110.0, 155.0, 200.0, 260.0]),
        ],
    )?;

    let chevron = WPS_SHAPE_PRESETS
        .iter()
        .find(|p| p.prst == "chevron")
        .expect("chevron preset");
    let badge_id = pres.next_object_id(&s1.part)?;
    let mut badge = Shape::text_box(
        badge_id,
        chevron.label,
        "增长 +34%",
        Geometry::fractions(pres.page_size(), 0.03, 0.36, 0.14, 0.15)?,
    );
    badge.kind = ObjectKind::Shape(chevron.prst.into());
    pres.add_shape(&s1.part, &badge)?;
    pres.set_shape_paint(
        &s1.part,
        badge_id,
        Some(SlidePaint::from_theme_slot(4, 600)),
        Some(SlidePaint::from_theme_slot(4, -250)),
    )?;
    pres.set_object_z_order(&s1.part, badge_id, true)?;

    // Slide 2: Pie chart + Line chart under Emerald Finance theme
    let s2_id = pres.add_blank_slide("渠道占比与增长趋势", "")?;
    let s2 = pres.slide(s2_id)?.clone();
    let pie_id = pres.add_chart(
        s2.id,
        SlideChartKind::Pie,
        "业务线收入占比",
        &["桌面办公", "企业政企", "教育科研", "生态插件"],
        &[("占比", &[42.0, 28.0, 19.0, 11.0])],
    )?;
    let s3_id = pres.add_blank_slide("季度利润率折线走势", "")?;
    let line_id = pres.add_chart(
        s3_id,
        SlideChartKind::Line,
        "毛利率变化趋势 (%)",
        &["Q1", "Q2", "Q3", "Q4"],
        &[
            ("毛利率", &[61.5, 64.2, 67.8, 71.4]),
            ("净利率", &[24.0, 26.5, 29.1, 32.8]),
        ],
    )?;

    pres.apply_theme_palette(s1.id, &ThemePalette::presets()[1])?;

    let digest = pres.digest();
    let mut out = Vec::new();
    pres.write_copy(digest, &mut out)?;

    // Sanity check before returning bytes
    let mut check = Presentation::open(Cursor::new(&out), Limits::default())?;
    assert_eq!(check.slides().len(), 3);
    assert!(
        check
            .resolved_visual_slide(s1.id)?
            .graphics
            .iter()
            .any(|g| g.id == chart1 && matches!(&g.kind, SlideGraphicKind::Chart(c) if c.kind == SlideChartKind::Column))
    );
    assert!(
        check
            .resolved_visual_slide(s2.id)?
            .graphics
            .iter()
            .any(|g| g.id == pie_id
                && matches!(&g.kind, SlideGraphicKind::Chart(c) if c.kind == SlideChartKind::Pie))
    );
    assert!(
        check
            .resolved_visual_slide(s3_id)?
            .graphics
            .iter()
            .any(|g| g.id == line_id
                && matches!(&g.kind, SlideGraphicKind::Chart(c) if c.kind == SlideChartKind::Line))
    );
    Ok(out)
}

#[test]
fn wave6_ppt_charts_and_wps_shapes_roundtrip_cleanly() -> io::Result<()> {
    let bytes = build_wave6_chart_and_shape_deck()?;
    if let Ok(path) = std::env::var("WENLAN_WRITE_WAVE6_PPTX") {
        std::fs::write(path, &bytes)?;
    }
    let mut pres = Presentation::open(Cursor::new(bytes), Limits::default())?;
    assert_eq!(pres.slides().len(), 3);
    for info in pres.slides().to_vec() {
        let visual = pres.resolved_visual_slide(info.id)?;
        assert!(
            visual
                .graphics
                .iter()
                .any(|g| matches!(g.kind, SlideGraphicKind::Chart(_))),
            "every generated Wave 6 interop slide should contain a valid embedded chart"
        );
    }
    Ok(())
}
