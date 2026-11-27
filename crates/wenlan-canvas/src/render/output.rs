use super::{geometry, invalid};
use kurbo::{Affine, Cap, Join};
use std::io::{self, Write};
use vello_cpu::{Pixmap, RenderContext, color::AlphaColor, peniko::Fill};
use wenlan_model::{
    Validate,
    drawing::{DisplayList, DrawCommand, FillRule, Paint, Path, Theme},
};

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 32 && !matches!(c, '\n' | '\t' | '\r')
                || matches!(c, '\u{fffe}' | '\u{ffff}') =>
            {
                out.push('\u{fffd}')
            }
            _ => out.push(ch),
        }
    }
    out
}
fn syntax(path: &Path) -> io::Result<String> {
    let d = geometry(path).to_svg();
    for segment in svgtypes::PathParser::from(d.as_str()) {
        segment.map_err(invalid)?;
    }
    Ok(d)
}
fn attr(w: &mut impl Write, key: &str, paint: Option<Paint>, theme: &Theme) -> io::Result<()> {
    if let Some(paint) = paint {
        let c = paint.resolve(theme);
        write!(w, " {key}=\"#{:02x}{:02x}{:02x}\"", c.r, c.g, c.b)?;
        if c.a != 255 {
            write!(w, " {key}-opacity=\"{}\"", f64::from(c.a) / 255.)?;
        }
        Ok(())
    } else {
        write!(w, " {key}=\"none\"")
    }
}
fn unwired() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "canvas export requires resolved text outlines and vector assets",
    )
}

/// Vector labels are frozen font outlines, including when no CJK system font is installed.
pub fn write_svg(
    list: &DisplayList,
    theme: &Theme,
    title: &str,
    mut output: impl Write,
) -> io::Result<()> {
    list.validate().map_err(invalid)?;
    let r = list.page;
    writeln!(
        output,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\" overflow=\"hidden\" role=\"img\"><title>{}</title>",
        r.width,
        r.height,
        r.x,
        r.y,
        r.width,
        r.height,
        esc(title)
    )?;
    let mut open = 0usize;
    let mut stack = Vec::new();
    for (i, item) in list.items.iter().enumerate() {
        match &item.command {
            DrawCommand::Save => stack.push(open),
            DrawCommand::Restore => {
                let keep = stack
                    .pop()
                    .ok_or_else(|| invalid("unbalanced SVG graphics state"))?;
                for _ in keep..open {
                    writeln!(output, "</g>")?;
                }
                open = keep;
            }
            DrawCommand::Transform(t) => {
                writeln!(
                    output,
                    "<g transform=\"matrix({} {} {} {} {} {})\">",
                    t.a, t.b, t.c, t.d, t.e, t.f
                )?;
                open += 1;
            }
            DrawCommand::Clip(p) => {
                let rule = if p.rule == FillRule::EvenOdd {
                    "evenodd"
                } else {
                    "nonzero"
                };
                writeln!(
                    output,
                    "<defs><clipPath id=\"c{i}\" clipPathUnits=\"userSpaceOnUse\"><path clip-rule=\"{rule}\" d=\"{}\"/></clipPath></defs><g clip-path=\"url(#c{i})\">",
                    syntax(p)?
                )?;
                open += 1;
            }
            DrawCommand::Path(p) => {
                write!(output, "<path d=\"{}\"", syntax(&p.path)?)?;
                attr(&mut output, "fill", p.fill, theme)?;
                if p.path.rule == FillRule::EvenOdd {
                    write!(output, " fill-rule=\"evenodd\"")?;
                }
                if let Some(line) = &p.stroke {
                    attr(&mut output, "stroke", Some(line.paint), theme)?;
                    write!(
                        output,
                        " stroke-width=\"{}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"",
                        line.width
                    )?;
                }
                writeln!(output, "/>")?;
            }
            DrawCommand::Glyphs(_) | DrawCommand::Image(_) => return Err(unwired()),
        }
    }
    for _ in 0..open {
        writeln!(output, "</g>")?;
    }
    writeln!(output, "</svg>")
}

fn rule(fill: FillRule) -> Fill {
    match fill {
        FillRule::NonZero => Fill::NonZero,
        FillRule::EvenOdd => Fill::EvenOdd,
    }
}
/// Rasterize the same scene coordinates at 1x or 2x. Only the requested viewport is allocated.
pub fn write_png(
    list: &DisplayList,
    theme: &Theme,
    scale: u8,
    output: impl Write,
) -> io::Result<()> {
    list.validate().map_err(invalid)?;
    if !matches!(scale, 1 | 2) {
        return Err(invalid("PNG export scale must be 1 or 2"));
    }
    let r = list.page;
    let s = f64::from(scale);
    let (w, h) = ((r.width * s).ceil(), (r.height * s).ceil());
    if w > 16384. || h > 16384. || w * h > 16_777_216. || w < 1. || h < 1. {
        return Err(invalid("canvas PNG viewport exceeds its pixel budget"));
    }
    let (w, h) = (w as u16, h as u16);
    let mut matrix = Affine::scale(s) * Affine::translate((-r.x, -r.y));
    let mut ctx = RenderContext::new(w, h);
    ctx.set_transform(matrix);
    let mut stack = Vec::new();
    let mut clips = 0;
    let color = |paint: Paint| {
        let c = paint.resolve(theme);
        AlphaColor::from_rgba8(c.r, c.g, c.b, c.a)
    };
    for item in &list.items {
        match &item.command {
            DrawCommand::Save => stack.push((matrix, clips)),
            DrawCommand::Restore => {
                let (prev, n) = stack
                    .pop()
                    .ok_or_else(|| invalid("unbalanced PNG graphics state"))?;
                for _ in n..clips {
                    ctx.pop_clip_path();
                }
                matrix = prev;
                clips = n;
                ctx.set_transform(matrix);
            }
            DrawCommand::Transform(t) => {
                matrix *= Affine::new([t.a, t.b, t.c, t.d, t.e, t.f]);
                ctx.set_transform(matrix);
            }
            DrawCommand::Clip(p) => {
                ctx.set_fill_rule(rule(p.rule));
                ctx.push_clip_path(&geometry(p));
                clips += 1;
            }
            DrawCommand::Path(p) => {
                let path = geometry(&p.path);
                if let Some(paint) = p.fill {
                    ctx.set_fill_rule(rule(p.path.rule));
                    ctx.set_paint(color(paint));
                    ctx.fill_path(&path);
                }
                if let Some(line) = &p.stroke {
                    ctx.set_stroke(
                        kurbo::Stroke::new(line.width)
                            .with_caps(Cap::Round)
                            .with_join(Join::Round),
                    );
                    ctx.set_paint(color(line.paint));
                    ctx.stroke_path(&path);
                }
            }
            DrawCommand::Glyphs(_) | DrawCommand::Image(_) => return Err(unwired()),
        }
    }
    for _ in 0..clips {
        ctx.pop_clip_path();
    }
    ctx.flush();
    let mut pixmap = Pixmap::new(w, h);
    ctx.render_to_pixmap(&mut pixmap);
    let mut encoder = png::Encoder::new(output, u32::from(w), u32::from(h));
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    let mut stream = writer.stream_writer().map_err(io::Error::other)?;
    let mut row = Vec::with_capacity(usize::from(w) * 4);
    for pixels in pixmap.take_unpremultiplied().chunks_exact(usize::from(w)) {
        row.clear();
        for c in pixels {
            row.extend_from_slice(&[c.r, c.g, c.b, c.a]);
        }
        stream.write_all(&row)?;
    }
    stream.finish().map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)
}
