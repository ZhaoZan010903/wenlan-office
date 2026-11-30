use super::*;
use wenlan_ooxml::pptx::{Geometry, SlideTable};

/// Column edges are shared by painting and pointer hit testing, including merged cells.
pub(super) struct TableLayout<'a> {
    table: &'a SlideTable,
    bounds: Geometry,
    edges: Vec<i64>,
}
impl<'a> TableLayout<'a> {
    pub fn new(table: &'a SlideTable) -> Option<Self> {
        let bounds = table.geometry?;
        if table.rows.is_empty() {
            return None;
        }
        let n = table
            .col_widths
            .len()
            .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
        if n == 0 {
            return None;
        }
        let sum: f64 = table.col_widths.iter().map(|&v| v.max(0) as f64).sum();
        let mut edges = vec![0];
        let mut acc = 0.;
        for c in 0..n {
            acc += table.col_widths.get(c).copied().unwrap_or(0).max(0) as f64;
            let f = if sum > 0. {
                acc / sum
            } else {
                (c + 1) as f64 / n as f64
            };
            edges.push((bounds.cx as f64 * f).round() as i64);
        }
        Some(Self {
            table,
            bounds,
            edges,
        })
    }
    pub fn cell(&self, row: usize, col: usize) -> Option<Geometry> {
        let cell = self.table.rows.get(row)?.get(col)?;
        if cell.h_merge || cell.v_merge {
            return None;
        }
        let g = self.bounds;
        let n = self.table.rows.len();
        let y = |r: usize| (r.min(n) as f64 / n as f64 * g.cy as f64).round() as i64;
        let left = self.edges[col];
        let right = self.edges[col
            .saturating_add(cell.col_span.max(1))
            .min(self.edges.len() - 1)];
        Some(Geometry {
            x: g.x + left,
            y: g.y + y(row),
            cx: right - left,
            cy: y(row.saturating_add(cell.row_span.max(1))) - y(row),
            ..Default::default()
        })
    }
}
/// Pick companion ink for an authored, opaque table fill using WCAG sRGB luminance.
pub(super) fn readable_ink(fill: Paint) -> Paint {
    if let Paint::Authored(bg) = fill {
        let black = Rgba::rgb(0, 0, 0);
        let white = Rgba::rgb(255, 255, 255);
        if let Some((dark, light)) = bg.contrast_ratio(black).zip(bg.contrast_ratio(white)) {
            return Paint::Authored(if light > dark { white } else { black });
        }
    }
    Paint::Theme(T::Text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unspecified_run_ink_meets_aa_on_dark_light_and_middle_tones() {
        for v in 0..=255 {
            for bg in [Rgba::rgb(v, v, v), Rgba::rgb(20, v, 70)] {
                let Paint::Authored(ink) = readable_ink(Paint::Authored(bg)) else {
                    panic!("expected an authored ink")
                };
                assert!(bg.contrast_ratio(ink).unwrap() >= 4.5);
            }
        }
    }
}
