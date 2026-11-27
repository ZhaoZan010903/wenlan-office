use super::*;
impl Shaper {
    /// Tab stops are measured from the paragraph start, in DIPs. Text between stops
    /// retains its own BiDi layout. Hit testing uses those same translated layouts.
    pub fn shape_with_tabs(
        &mut self,
        text: &str,
        style: &TextStyle,
        width: Option<f64>,
        stops: &[f64],
        interval: f64,
    ) -> io::Result<ShapedParagraph> {
        if !text.contains('\t') {
            return self.shape(text, style, width);
        }
        if !interval.is_finite()
            || interval <= 0.
            || stops.iter().any(|s| !s.is_finite() || *s < 0.)
            || stops.windows(2).any(|s| s[0] >= s[1])
            || width.is_some_and(|w| !w.is_finite() || w <= 0.)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid tab stops or extent",
            ));
        }
        let new_line = |start| ShapedLine {
            range: start..start,
            height: 0.,
            width: 0.,
            baseline: 0.,
            runs: vec![],
        };
        let mut lines = vec![];
        let mut current = new_line(0);
        let mut fragments = vec![];
        let mut missing = vec![];
        let mut start = 0;
        let mut y = 0.;
        let mut x = 0_f64;
        for (i, sep) in text
            .char_indices()
            .filter(|(_, c)| matches!(c, '\n' | '\t'))
            .map(|(i, c)| (i, Some(c)))
            .chain(std::iter::once((text.len(), None)))
        {
            loop {
                if x > 0. && width.is_some_and(|w| x >= w) {
                    y += current.height;
                    lines.push(current);
                    current = new_line(start);
                    x = 0.;
                }
                let remainder = &text[start..i];
                let mut shaped = self.shape(remainder, style, width.map(|w| (w - x).max(0.01)))?;
                if shaped.lines.len() > 1 {
                    let end = shaped.lines[0].range.end;
                    if end == 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "tab layout made no progress",
                        ));
                    }
                    shaped = self.shape(&remainder[..end], style, None)?;
                }
                let mut line = shaped.lines.remove(0);
                let len = line.range.len();
                let mut fragment = shaped.fragments.remove(0);
                fragment.bytes = start..start + len;
                fragment.rect.x = x;
                fragment.rect.y = y;
                fragments.push(fragment);
                for mut m in shaped.missing {
                    m.range.start += start;
                    m.range.end += start;
                    missing.push(m);
                }
                for r in &mut line.runs {
                    for g in &mut r.glyphs {
                        g.position.x += x;
                    }
                }
                current.runs.extend(line.runs);
                current.baseline = current.baseline.max(line.baseline);
                current.height = current.height.max(line.height);
                x += line.width;
                current.width = x;
                start += len;
                current.range.end = start;
                if start == i {
                    break;
                }
                y += current.height;
                lines.push(current);
                current = new_line(start);
                x = 0.;
            }
            match sep {
                Some('\t') => {
                    x = stops
                        .iter()
                        .copied()
                        .find(|s| *s > x)
                        .unwrap_or_else(|| (x / interval).floor().mul_add(interval, interval));
                    start += 1;
                    current.width = x;
                    current.range.end = start;
                }
                Some('\n') => {
                    start += 1;
                    current.range.end = start;
                    y += current.height;
                    lines.push(current);
                    current = new_line(start);
                    x = 0.;
                }
                _ => {}
            }
        }
        lines.push(current);
        let mut units = 0;
        let offsets = text
            .char_indices()
            .map(|(b, c)| {
                let pair = (b, units);
                units += c.len_utf16();
                pair
            })
            .collect::<Vec<_>>();
        let mut offsets = offsets;
        offsets.push((text.len(), units));
        Ok(ShapedParagraph {
            lines,
            missing,
            fragments,
            offsets,
        })
    }
}
