use std::io;
use wenlan_doc::{
    math::{Expr, Formula},
    shaping::Shaper,
};
use wenlan_model::drawing::{ColorToken, DrawCommand, Paint};

/// The portable parser fixtures cover either OpenType Coverage format. This
/// additional installed-face test exercises glyph selection and the searchable
/// text clusters delivered to both renderer and PDF writer.
#[cfg(windows)]
#[test]
fn cambria_math_stretches_brackets_and_radical_with_same_face_and_unicode() -> io::Result<()> {
    let path =
        std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into()))
            .join("Fonts/cambria.ttc");
    if !path.is_file() {
        return Ok(());
    }
    let mut sh = Shaper::with_system_fonts(false);
    sh.register_font(std::fs::read(path)?)?;
    let ink = Paint::Theme(ColorToken::Text);
    let size = 12.;
    let inner = Expr::Fraction(
        Box::new(Expr::Text("a".into())),
        Box::new(Expr::Text("b".into())),
    );
    let wrapped = Expr::Delimited("(".into(), Box::new(inner.clone()), ")".into());
    let radical = Expr::Root(Box::new(inner), None);
    let draw = |sh: &mut Shaper, e: Expr| {
        Formula {
            source: String::new(),
            expression: e,
        }
        .layout(sh, size, ink)
    };
    for (token, expr) in [("(", wrapped.clone()), (")", wrapped), ("√", radical)] {
        let base = draw(&mut sh, Expr::Text(token.into()))?;
        let tall = draw(&mut sh, expr)?;
        let run = |items: Vec<wenlan_model::drawing::DrawItem>| {
            items
                .into_iter()
                .find_map(|i| match i.command {
                    DrawCommand::Glyphs(r) if r.text == token => Some(r),
                    _ => None,
                })
                .unwrap()
        };
        let original = run(base.items);
        let variant = run(tall.items);
        assert_eq!(
            (variant.font, variant.face_index, variant.size_pt),
            (original.font, original.face_index, original.size_pt)
        );
        assert_ne!(
            variant.glyphs[0].glyph_id, original.glyphs[0].glyph_id,
            "{token} should use a MATH variant"
        );
        assert_eq!(
            (
                variant.glyphs[0].cluster_start,
                variant.glyphs[0].cluster_end
            ),
            (0, token.len() as u32)
        );
        assert!(variant.glyphs[0].advance.x > 0.);
    }
    Ok(())
}
#[test]
fn unsupported_multi_character_delimiter_and_oversize_content_have_a_scaling_fallback()
-> io::Result<()> {
    let body = Expr::Matrix((0..20).map(|_| vec![Expr::Text("x".into())]).collect());
    let formula = Formula {
        source: "large matrix".into(),
        expression: Expr::Delimited("ab".into(), Box::new(body), ")".into()),
    };
    let mut sh = Shaper::new();
    let b = formula.layout(&mut sh, 10., Paint::Theme(ColorToken::Text))?;
    assert!(b.height > 120.);
    for text in ["ab", ")"] {
        assert!(b.items.iter().any(|item|matches!(&item.command,DrawCommand::Glyphs(run) if run.text==text && run.size_pt>100.)));
    }
    Ok(())
}
