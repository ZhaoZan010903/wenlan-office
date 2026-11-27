use std::io;
use wenlan_doc::{display, math::Formula, shaping::*};
use wenlan_model::{Validate, drawing::*};
fn ink() -> Paint {
    Paint::Theme(ColorToken::Text)
}
#[test]
fn bidirectional_clusters_fonts_and_utf16_cursor() -> io::Result<()> {
    let mut sh = Shaper::new();
    let text = "中文 office e\u{301} 😀 אבג!";
    let para = sh.shape(text, &TextStyle::default(), None)?;
    let byte = text.find('😀').unwrap();
    let u16_offset = text[..byte].encode_utf16().count();
    assert_eq!(para.utf16_to_utf8(u16_offset + 1, false), byte);
    assert_eq!(para.utf16_to_utf8(u16_offset + 1, true), byte + 4);
    for i in [0, text.find('o').unwrap(), byte] {
        let r = para.caret(i, false);
        let hit = para.hit(r.x + 0.05, r.y + r.height / 2.);
        assert_eq!((hit.utf8, hit.utf16), (i, text[..i].encode_utf16().count()));
    }
    let mut rtl = false;
    for run in &para.lines[0].runs {
        run.validate().unwrap();
        let f = sh.fonts().get(run.font, run.face_index).unwrap();
        assert!(f.bytes().len() > 100);
        rtl |= run
            .glyphs
            .windows(2)
            .any(|g| g[1].cluster_start < g[0].cluster_start);
    }
    assert!(rtl);
    let repeated = sh.shape(text, &TextStyle::default(), None)?;
    assert_eq!(repeated.lines[0].runs, para.lines[0].runs);
    // U+10FFFF is a noncharacter that cannot have a regular text fallback.
    assert!(
        !sh.shape("\u{10ffff}", &TextStyle::default(), None)?
            .missing
            .is_empty()
    );
    Ok(())
}
#[test]
fn cjk_kinsoku_and_tab_coordinates_remain_hittable_after_wrap() -> io::Result<()> {
    let mut sh = Shaper::new();
    let s = TextStyle::default();
    let text = "中文（排版），测试。《文澜》保持行首行尾规则。";
    let width = sh.shape("六个汉字宽度", &s, None)?.lines[0].width;
    for line in sh.shape(text, &s, Some(width))?.lines {
        let t = &text[line.range];
        assert!(!t.starts_with(['，', '。', '）', '》']), "{t}");
        assert!(!t.ends_with(['（', '《']), "{t}");
    }
    let t = "a\t中\tc";
    let p = sh.shape_with_tabs(t, &s, Some(300.), &[48., 90.], 36.)?;
    for (b, x) in [(2, 48.), (6, 90.)] {
        let caret = p.caret(b, false);
        assert!((caret.x - x).abs() < 0.1, "{caret:?}");
        assert_eq!(p.hit(x + 0.1, 3.).utf8, b);
    }
    let p = sh.shape_with_tabs("hello\t世界中文文字长句", &s, Some(62.), &[60.], 48.)?;
    assert!(p.lines.len() > 1);
    assert!(sh.shape_with_tabs(t, &s, None, &[90., 40.], 20.).is_err());
    Ok(())
}
#[test]
fn native_math_and_latex_share_fraction_geometry_and_glyphs() -> io::Result<()> {
    let mut s = Shaper::new();
    let xml = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:f><m:num><m:r><m:t>a</m:t></m:r></m:num><m:den><m:r><m:t>b</m:t></m:r></m:den></m:f></m:oMath>"#;
    let f = Formula::omath(xml)?;
    assert_eq!(f.source, xml);
    let a = f.layout(&mut s, 14., ink())?;
    let b = Formula::latex(r"\frac{a}{b}")?.layout(&mut s, 14., ink())?;
    assert_eq!(
        (a.width, a.height, a.baseline),
        (b.width, b.height, b.baseline)
    );
    assert_eq!(a.items, b.items);
    #[cfg(windows)]
    if std::path::Path::new("C:/Windows/Fonts/cambria.ttc").exists() {
        assert!(a.opentype_metrics);
    }
    let p = DisplayList {
        page: Rect {
            x: 0.,
            y: 0.,
            width: 128.,
            height: 128.,
        },
        items: display::math_items(&b, 12., 10.),
    };
    p.validate().unwrap();
    assert!(
        p.items
            .iter()
            .any(|i| matches!(i.command, DrawCommand::Path(_)))
    );
    Ok(())
}
#[test]
fn math_nested_radicals_limits_scripts_stretchable_delimiters_matrices_and_diagnostics()
-> io::Result<()> {
    let mut s = Shaper::new();
    for src in [
        r"\sqrt[3]{x_i^2}",
        r"\sum_{i=1}^{n}i",
        r"\left(\frac{1}{x}\right)",
        r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
        r"\begin{cases}a&x>0\\b&x<0\end{cases}",
    ] {
        let f = Formula::latex(src)?;
        assert_eq!(f.source, src);
        let b = f.layout(&mut s, 13., ink())?;
        assert!(b.height > 13. && b.width > 4.);
        assert!(b.baseline > 0. && b.baseline <= b.height);
    }
    for src in [
        r"\sqrt{",
        r"\begin{matrix}1&",
        r"a^^",
        r"\unlisted{3}",
        r"\left(x",
    ] {
        assert!(Formula::latex(src).is_err(), "{src}");
    }
    for bad in [
        "<m:oMath>",
        "<math/>",
        "<!DOCTYPE math><oMath/>",
        "<oMath><f/></oMath>",
    ] {
        assert!(Formula::omath(bad).is_err());
    }
    Ok(())
}
