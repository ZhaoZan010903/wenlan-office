use super::*;

struct Row {
    y: f64,
    w: f64,
    h: f64,
    next: f64,
}
// Lifelines and activation bars are behind labels. Knock out the narrow caption
// area so a participant line cannot cut through Chinese glyphs or fragment titles.
fn caption(
    painter: &mut Painter,
    bounds: Rect,
    label: &str,
    text: &dyn TextService,
) -> io::Result<()> {
    if !label.is_empty() {
        painter.rect(bounds, Some(paper()), None, 0.);
        painter.text_center(bounds, label, 13., ink(), text)?;
    }
    Ok(())
}
impl Sequence {
    pub fn display_list(&self, text: &dyn TextService) -> io::Result<DisplayList> {
        let n = self.participants.len();
        if n == 0 || n + self.events.len() > MAX_ITEMS {
            return Err(invalid("invalid sequence size"));
        }
        let mut widths = Vec::new();
        let mut heights = Vec::new();
        let mut left = Vec::new();
        let mut right = Vec::new();
        for a in &self.participants {
            let l = text.layout(&a.label, 14., Some(220.))?;
            let w = (l.width + 28.).max(62.);
            let h = l.height + if a.actor { 58. } else { 20. };
            widths.push(w);
            heights.push(h);
            left.push(w / 2.);
            right.push(w / 2.);
        }
        let height = heights.iter().copied().fold(0., f64::max);
        let title = text.layout(&self.title, 16., Some(600.))?;
        let top = if self.title.is_empty() {
            20.
        } else {
            title.height + 36.
        };
        let mut constraints = vec![Vec::<(usize, f64)>::new(); n];
        let mut rows = Vec::new();
        let mut y = top + height + 14.;
        let mut stack = Vec::new();
        let mut frames = Vec::new();
        let mut active = vec![Vec::<f64>::new(); n];
        let mut bars = Vec::new();
        let mut max_depth = 0;
        for e in &self.events {
            let label = match e {
                SequenceEvent::Note { label, .. }
                | SequenceEvent::Message { label, .. }
                | SequenceEvent::Begin { label, .. }
                | SequenceEvent::Else(label) => label.as_str(),
                _ => "",
            };
            let l = text.layout(label, 13., Some(360.))?;
            let w = l.width + 20.;
            let h = l.height + 14.;
            let delta = match *e {
                SequenceEvent::Message { from, to, .. } => {
                    if from >= n || to >= n {
                        return Err(invalid("unknown message participant"));
                    }
                    if from == to {
                        right[to] = right[to].max(w + 36.);
                        h + 42.
                    } else {
                        constraints[from.max(to)].push((from.min(to), w + 26.));
                        h + 18.
                    }
                }
                SequenceEvent::Note { from, to, side, .. } => {
                    if from >= n || to >= n {
                        return Err(invalid("unknown note participant"));
                    }
                    match side {
                        NoteSide::Left => left[from] = left[from].max(w + 20.),
                        NoteSide::Right => right[from] = right[from].max(w + 20.),
                        NoteSide::Over => {
                            left[from.min(to)] = left[from.min(to)].max(w / 2.);
                            right[to.max(from)] = right[to.max(from)].max(w / 2.);
                        }
                    }
                    h + 12.
                }
                SequenceEvent::Activation { actor, open } => {
                    let levels = active
                        .get_mut(actor)
                        .ok_or_else(|| invalid("unknown activation participant"))?;
                    if open {
                        if levels.len() >= MAX_DEPTH {
                            return Err(invalid("activation depth limit"));
                        }
                        levels.push(y);
                    } else {
                        let start = levels
                            .pop()
                            .ok_or_else(|| invalid("unmatched deactivation"))?;
                        bars.push((actor, levels.len(), start, y));
                    }
                    4.
                }
                SequenceEvent::Begin { kind, .. } => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(invalid("fragment depth limit"));
                    }
                    stack.push((kind, rows.len()));
                    max_depth = max_depth.max(stack.len());
                    h + 8.
                }
                SequenceEvent::Else(_) => {
                    if !matches!(stack.last(), Some((Fragment::Alt, _))) {
                        return Err(invalid("else outside an alt fragment"));
                    }
                    h + 8.
                }
                SequenceEvent::End => {
                    let (_, begin) = stack
                        .pop()
                        .ok_or_else(|| invalid("unmatched fragment end"))?;
                    frames.push((begin, y + 5., stack.len()));
                    14.
                }
            };
            rows.push(Row {
                y,
                w,
                h,
                next: y + delta,
            });
            y += delta;
        }
        if !stack.is_empty() {
            return Err(invalid("missing fragment end"));
        }
        let bottom = y + 12.;
        for (actor, starts) in active.iter().enumerate() {
            for (i, &start) in starts.iter().enumerate() {
                bars.push((actor, i, start, bottom));
            }
        }
        // Reserve room for nested fragment borders outside the outermost lanes.
        let pad = 24. + 12. * max_depth as f64;
        let mut x = vec![0.; n];
        x[0] = left[0] + pad;
        for i in 1..n {
            x[i] = x[i - 1] + right[i - 1] + left[i] + 45.;
            for &(j, gap) in &constraints[i] {
                x[i] = x[i].max(x[j] + gap);
            }
        }
        let span = (x[n - 1] + right[n - 1] + pad)
            .max(title.width + pad * 2.)
            .max(rows.iter().map(|r| r.w + 2. * pad + 56.).fold(0., f64::max));
        let mut painter = Painter::new();
        let header = Paint::Theme(ColorToken::Selected);
        let outline = Paint::Theme(ColorToken::StrongBorder);
        for &(start, end, depth) in &frames {
            let d = 8. + depth as f64 * 10.;
            painter.rect(
                r(d, rows[start].y, span - 2. * d, end - rows[start].y),
                None,
                Some(outline),
                1.5,
            );
        }
        if !self.title.is_empty() {
            painter.text_center(r(0., 4., span, top - 10.), &self.title, 16., ink(), text)?;
        }
        for (i, actor) in self.participants.iter().enumerate() {
            line(
                &mut painter,
                &[p(x[i], top + height), p(x[i], bottom)],
                1.,
                true,
            );
            for start in [top, bottom] {
                let box_ = r(x[i] - widths[i] / 2., start, widths[i], height);
                if actor.actor {
                    let px = x[i];
                    let py = start + 4.;
                    let face: Vec<_> = (0..=16)
                        .map(|k| {
                            let a = k as f64 * std::f64::consts::TAU / 16.;
                            p(px + 6. * a.cos(), py + 6. + 6. * a.sin())
                        })
                        .collect();
                    painter.polyline(&face, ink(), 1.6);
                    painter.polyline(&[p(px, py + 12.), p(px, py + 27.)], ink(), 1.6);
                    painter.polyline(&[p(px - 10., py + 16.), p(px + 10., py + 16.)], ink(), 1.6);
                    painter.polyline(
                        &[p(px - 8., py + 36.), p(px, py + 26.), p(px + 8., py + 36.)],
                        ink(),
                        1.6,
                    );
                    painter.text_center(
                        r(box_.x, py + 37., box_.width, height - 41.),
                        &actor.label,
                        14.,
                        ink(),
                        text,
                    )?;
                } else {
                    painter.rect(box_, Some(header), Some(ink()), 1.4);
                    painter.text_center(box_, &actor.label, 14., ink(), text)?;
                }
            }
        }
        bars.sort_by_key(|(a, d, _, _)| (*a, *d));
        for (actor, depth, begin, end) in bars {
            painter.rect(
                r(
                    x[actor] - 5. + 5. * depth as f64,
                    begin,
                    10.,
                    (end - begin).max(2.),
                ),
                Some(Paint::Theme(ColorToken::Card)),
                Some(ink()),
                1.,
            );
        }
        let mut nesting = 0usize;
        for (e, row) in self.events.iter().zip(rows) {
            match e {
                SequenceEvent::Message {
                    from,
                    to,
                    label,
                    dashed,
                    head: kind,
                } => {
                    let (a, b) = (x[*from], x[*to]);
                    let self_message = from == to;
                    let cy = row.next - 9.;
                    let (center, pts) = if self_message {
                        let offset = 32.;
                        (
                            a + row.w / 2. + 12.,
                            vec![
                                p(a, cy - 19.),
                                p(a + offset, cy - 19.),
                                p(a + offset, cy),
                                p(a, cy),
                            ],
                        )
                    } else {
                        ((a + b) / 2., vec![p(a, cy), p(b, cy)])
                    };
                    line(&mut painter, &pts, 1.6, *dashed);
                    head(
                        &mut painter,
                        pts[pts.len() - 2],
                        pts[pts.len() - 1],
                        *kind,
                        1.6,
                    );
                    caption(
                        &mut painter,
                        r(center - row.w / 2., row.y, row.w, row.h),
                        label,
                        text,
                    )?;
                }
                SequenceEvent::Note {
                    from,
                    to,
                    side,
                    label,
                } => {
                    let cx = match side {
                        NoteSide::Left => x[*from] - row.w / 2. - 12.,
                        NoteSide::Right => x[*from] + row.w / 2. + 12.,
                        NoteSide::Over => (x[*from] + x[*to]) / 2.,
                    };
                    let rect = r(cx - row.w / 2., row.y, row.w, row.h);
                    painter.rect(
                        rect,
                        Some(Paint::Theme(ColorToken::Hover)),
                        Some(outline),
                        1.2,
                    );
                    painter.text_center(rect, label, 13., ink(), text)?;
                }
                SequenceEvent::Begin { kind, label } => {
                    let x = 12. + nesting as f64 * 10.;
                    nesting += 1;
                    let name = match kind {
                        Fragment::Loop => "loop",
                        Fragment::Alt => "alt",
                        Fragment::Opt => "opt",
                    };
                    let rect = r(x, row.y + 1., 45., row.h);
                    painter.rect(rect, Some(header), Some(outline), 1.);
                    painter.text_center(rect, name, 13., ink(), text)?;
                    caption(
                        &mut painter,
                        r(x + 47., row.y + 1., row.w, row.h),
                        label,
                        text,
                    )?;
                }
                SequenceEvent::Else(label) => {
                    let x = 10. + nesting.saturating_sub(1) as f64 * 10.;
                    line(&mut painter, &[p(x, row.y), p(span - x, row.y)], 1., true);
                    caption(
                        &mut painter,
                        r(x + 3., row.y + 1., 36., row.h),
                        "else",
                        text,
                    )?;
                    caption(
                        &mut painter,
                        r(x + 40., row.y + 1., row.w, row.h),
                        label,
                        text,
                    )?;
                }
                SequenceEvent::End => nesting -= 1,
                SequenceEvent::Activation { .. } => {}
            }
        }
        painter.finish(Viewport::Content { margin: 12. }, paper())
    }
}
