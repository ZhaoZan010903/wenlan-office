use super::{invalid, point};
use std::io;
use wenlan_model::drawing::{FillRule, Path, PathElement, Rect};

/// Outlines are relative to the top left of the line in scene units.
/// A shaper can supply quadratic/cubic outlines after fallback and bidi layout.
#[derive(Clone, Debug)]
pub struct TextLine {
    pub text: String,
    pub width: f64,
    pub outline: Path,
}
#[derive(Clone, Debug)]
pub struct TextLayout {
    pub width: f64,
    pub height: f64,
    pub line_height: f64,
    pub lines: Vec<TextLine>,
}
pub trait TextService {
    fn layout(&self, text: &str, size: f64, max_width: Option<f64>) -> io::Result<TextLayout>;
}

/// Font-independent startup and exports use a pinned GNU Unifont bitmap.
/// Unsupported characters retain their source scalar and draw U+FFFD.
#[derive(Default)]
pub struct DefaultText;
fn glyph(c: char) -> io::Result<&'static unifont::Glyph> {
    unifont::get_glyph(c)
        .or_else(|| unifont::get_glyph('\u{fffd}'))
        .ok_or_else(|| invalid("default replacement glyph unavailable"))
}
fn empty_line() -> TextLine {
    TextLine {
        text: String::new(),
        width: 0.,
        outline: Path {
            elements: vec![],
            rule: FillRule::NonZero,
        },
    }
}
impl TextService for DefaultText {
    fn layout(&self, text: &str, size: f64, max_width: Option<f64>) -> io::Result<TextLayout> {
        if !size.is_finite()
            || size <= 0.
            || size > 4096.
            || max_width.is_some_and(|w| !w.is_finite() || w <= 0.)
            || text.len() > 16_384
        {
            return Err(invalid("invalid canvas label dimensions or text budget"));
        }
        let pixel = size / 16.;
        let line_height = size * 1.25;
        let mut lines = vec![];
        let mut line = empty_line();
        let mut count = 0usize;
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\r' || c == '\n' {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::replace(&mut line, empty_line()));
                continue;
            }
            let bitmap = glyph(if c == '\t' { ' ' } else { c })?;
            let advance = bitmap.get_width() as f64 * pixel * if c == '\t' { 4. } else { 1. };
            if !line.text.is_empty() && max_width.is_some_and(|limit| line.width + advance > limit)
            {
                lines.push(std::mem::replace(&mut line, empty_line()));
            }
            for y in 0..16 {
                let mut x = 0;
                while x < bitmap.get_width() {
                    if !bitmap.get_pixel(x, y) {
                        x += 1;
                        continue;
                    }
                    let left = x;
                    while x < bitmap.get_width() && bitmap.get_pixel(x, y) {
                        x += 1;
                    }
                    count += 5;
                    if count > 2_000_000 {
                        return Err(invalid("canvas label outline budget exceeded"));
                    }
                    // Adjacent pixels share a winding-filled contour. Append
                    // directly to the line so each scan run needs no allocation.
                    let x0 = line.width + left as f64 * pixel;
                    let x1 = line.width + x as f64 * pixel;
                    let y0 = (line_height - size) * 0.5 + y as f64 * pixel;
                    line.outline.elements.extend([
                        PathElement::Move(point(x0, y0)),
                        PathElement::Line(point(x1, y0)),
                        PathElement::Line(point(x1, y0 + pixel)),
                        PathElement::Line(point(x0, y0 + pixel)),
                        PathElement::Close,
                    ]);
                }
            }
            line.width += advance;
            line.text.push(c);
        }
        lines.push(line);
        Ok(TextLayout {
            width: lines.iter().map(|l| l.width).fold(0.0, f64::max),
            height: lines.len() as f64 * line_height,
            line_height,
            lines,
        })
    }
}

pub(super) fn fit(
    service: &dyn TextService,
    text: &str,
    size: f64,
    bounds: Rect,
) -> io::Result<TextLayout> {
    let mut layout = service.layout(text, size, Some(bounds.width))?;
    if !layout.line_height.is_finite() || layout.line_height <= 0. || layout.lines.len() > 16_385 {
        return Err(invalid("invalid label service line metrics"));
    }
    let max = ((bounds.height / layout.line_height).floor() as usize).max(1);
    if layout.lines.len() > max {
        layout.lines.truncate(max);
        let last = layout
            .lines
            .last_mut()
            .ok_or_else(|| invalid("empty visible label"))?;
        // Binary search character boundaries; the injected service also measures
        // the ellipsis, so proportional fonts and ligatures keep their advances.
        let mut offsets: Vec<usize> = last.text.char_indices().map(|(i, _)| i).collect();
        offsets.push(last.text.len());
        let mut lo = 0;
        let mut hi = offsets.len();
        let mut best = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let candidate = format!("{}…", &last.text[..offsets[mid]]);
            let replacement = service
                .layout(&candidate, size, None)?
                .lines
                .into_iter()
                .next()
                .ok_or_else(|| invalid("missing ellipsis glyphs"))?;
            if replacement.width <= bounds.width || mid == 0 {
                best = Some(replacement);
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        *last = best.ok_or_else(|| invalid("invalid ellipsis metrics"))?;
    }
    layout.height = layout.lines.len() as f64 * layout.line_height;
    layout.width = layout.lines.iter().map(|l| l.width).fold(0.0, f64::max);
    Ok(layout)
}
