//! Hybrid 0.0.5 only submits outline glyphs. Rasterize a color run at the actual device scale
//! and upload its tight ink rectangle to the same Vello scene.
use super::{Frame, replay};
use anyhow::Result;
use std::{borrow::Cow, sync::Arc};
use vello_common::{
    glyph::{Glyph, GlyphCaches, GlyphRenderer, GlyphRunBuilder, GlyphType, PreparedGlyph},
    kurbo::{Affine, Rect as PixelsRect, Shape},
    peniko::FontData,
    pixmap::Pixmap,
};
use wenlan_model::{drawing::*, id::AssetId};

impl Frame {
    pub(super) fn hybrid_frame(&self, w: u16, h: u16, scale: f64) -> Result<Cow<'_, Frame>> {
        if self.color_runs.is_empty() {
            return Ok(Cow::Borrowed(self));
        }
        let mut frame = self.clone();
        let mut assets = (*self.assets).clone();
        let mut list = (*self.list).clone();
        let original = std::mem::take(&mut list.items);
        let mut stack = Vec::new();
        let mut transform = Affine::scale(scale) * Affine::translate((-list.page.x, -list.page.y));
        let mut next_id = u128::MAX;
        for (i, item) in original.into_iter().enumerate() {
            match &item.command {
                DrawCommand::Save => stack.push(transform),
                DrawCommand::Restore => transform = stack.pop().expect("validated graphics stack"),
                DrawCommand::Transform(t) => {
                    transform *= Affine::new([t.a, t.b, t.c, t.d, t.e, t.f])
                }
                DrawCommand::Glyphs(run) if self.color_runs.contains(&i) => {
                    if transform.determinant() == 0.0 {
                        continue;
                    }
                    let font = FontData::new(assets.fonts[&run.font].clone(), run.face_index);
                    let Some((r, caches)) = scratch_bounds(run, &font, transform, w, h) else {
                        continue;
                    };
                    let (rw, rh) = (r.width() as u16, r.height() as u16);
                    let mut ctx = vello_cpu::RenderContext::new(rw, rh);
                    ctx.restore_glyph_caches(caches);
                    ctx.set_paint(replay::color(run.paint, &self.theme));
                    paint_run(
                        &mut ctx,
                        run,
                        &font,
                        Affine::translate((-r.x0, -r.y0)) * transform,
                        true,
                    );
                    ctx.flush();
                    let mut pixmap = Pixmap::new(rw, rh);
                    ctx.render_to_pixmap(&mut pixmap);
                    let Some((mut destination, pixels)) = crop(&pixmap) else {
                        continue;
                    };
                    destination.x += r.x0;
                    destination.y += r.y0;
                    let id = loop {
                        let id = AssetId::from_u128(next_id)?;
                        next_id -= 1;
                        if !assets.images.contains_key(&id) && !assets.fonts.contains_key(&id) {
                            break id;
                        }
                    };
                    assets.images.insert(id, Arc::new(pixels));
                    let [a, b, c, d, e, f] = transform.inverse().as_coeffs();
                    for command in [
                        DrawCommand::Save,
                        DrawCommand::Transform(Transform { a, b, c, d, e, f }),
                        DrawCommand::Image(PlacedImage {
                            asset: id,
                            destination,
                        }),
                        DrawCommand::Restore,
                    ] {
                        list.items.push(DrawItem {
                            command,
                            anchor: None,
                        });
                    }
                    continue;
                }
                _ => {}
            }
            list.items.push(item);
        }
        frame.assets = Arc::new(assets);
        frame.list = Arc::new(list);
        frame.color_runs = Default::default();
        Ok(Cow::Owned(frame))
    }
}
pub(super) fn paint_run<R: GlyphRenderer>(
    ctx: &mut R,
    run: &GlyphRun,
    font: &FontData,
    transform: Affine,
    color_run: bool,
) {
    let [a, b, c, d, e, f] = transform.as_coeffs();
    // In Vello 0.0.5, prepare_colr_glyph sizes its intermediate at the transform's
    // maximum axis scale, then applies that same transform to the intermediate.
    // Put the scalar in the font and positions once. The remaining affine still carries
    // translation, anisotropy, rotation, shear and reflection.
    let scale = if color_run {
        a.hypot(b).max(c.hypot(d))
    } else {
        1.0
    };
    if scale == 0.0 {
        return;
    }
    let normalized = Affine::new([a / scale, b / scale, c / scale, d / scale, e, f]);
    GlyphRunBuilder::new(font.clone(), normalized, ctx)
        .font_size((run.size_pt * scale) as f32)
        .hint(false)
        .fill_glyphs(run.glyphs.iter().map(|g| Glyph {
            id: g.glyph_id,
            x: (g.position.x * scale) as f32,
            y: (g.position.y * scale) as f32,
        }));
}

#[derive(Default)]
struct InkBounds {
    extent: Option<PixelsRect>,
    caches: GlyphCaches,
}
impl InkBounds {
    fn include(&mut self, g: PreparedGlyph<'_>) {
        let local = match g.glyph_type {
            GlyphType::Colr(color) => color.area,
            GlyphType::Bitmap(bitmap) => bitmap.area,
            GlyphType::Outline(outline) => outline.path.bounding_box(),
        };
        let device = g.transform.transform_rect_bbox(local);
        if device.area() > 0.0 {
            self.extent = Some(self.extent.map_or(device, |prev| prev.union(device)));
        }
    }
}
impl GlyphRenderer for InkBounds {
    fn fill_glyph(&mut self, g: PreparedGlyph<'_>) {
        self.include(g);
    }
    fn stroke_glyph(&mut self, g: PreparedGlyph<'_>) {
        self.include(g);
    }
    fn take_glyph_caches(&mut self) -> GlyphCaches {
        std::mem::take(&mut self.caches)
    }
    fn restore_glyph_caches(&mut self, c: GlyphCaches) {
        self.caches = c;
    }
}

// Use Vello's own font preparation (skrifa COLR boxes, strike bearings and positioned outlines).
// The two-pixel guard accommodates antialiasing/filter support. Offscreen runs allocate nothing.
fn scratch_bounds(
    run: &GlyphRun,
    font: &FontData,
    transform: Affine,
    w: u16,
    h: u16,
) -> Option<(PixelsRect, GlyphCaches)> {
    let mut ink = InkBounds::default();
    paint_run(&mut ink, run, font, transform, true);
    let r = ink
        .extent?
        .inflate(2.0, 2.0)
        .expand()
        .intersect(PixelsRect::new(0.0, 0.0, w.into(), h.into()));
    (r.area() > 0.0).then_some((r, ink.caches))
}
fn crop(image: &Pixmap) -> Option<(Rect, Pixmap)> {
    let w = usize::from(image.width());
    if w == 0 {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, usize::from(image.height()), 0, 0);
    for (y, row) in image.data().chunks_exact(w).enumerate() {
        if let Some(x) = row.iter().position(|p| p.a != 0) {
            x0 = x0.min(x);
            x1 = x1.max(row.iter().rposition(|p| p.a != 0).unwrap_or(x) + 1);
            y0 = y0.min(y);
            y1 = y + 1;
        }
    }
    if x0 >= x1 {
        return None;
    }
    let mut data = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        data.extend_from_slice(&image.data()[y * w + x0..y * w + x1]);
    }
    let width = (x1 - x0) as u16;
    let height = (y1 - y0) as u16;
    Some((
        Rect {
            x: x0 as f64,
            y: y0 as f64,
            width: width.into(),
            height: height.into(),
        },
        Pixmap::from_parts(data, width, height),
    ))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn adjacent_color_emoji_double_ink_once_and_stay_in_their_parley_advances() -> Result<()> {
        let scene = crate::editor::Editor::new("中👩‍💻🌿文").scene(
            &mut crate::editor::TextEngine::new(),
            400.,
            20.,
        );
        let origin = [12., 10.];
        let mut baseline = Vec::<Rect>::new();
        for zoom in [1.0f32, 2.0] {
            let mut ink = Vec::new();
            for sequence in ["👩‍💻", "🌿"] {
                let start = scene.text.find(sequence).unwrap();
                let target = start..start + sequence.len();
                let in_sequence = |g: &crate::editor::Glyph| {
                    g.cluster.start < target.end && g.cluster.end > target.start
                };
                let mut part = scene.clone();
                for run in &mut part.runs {
                    run.glyphs.retain(in_sequence);
                }
                let frame = Frame::viewport(
                    &part,
                    Theme::corporate_clean_light(),
                    origin,
                    zoom,
                    400.,
                    160.,
                )?;
                let mut list = (*frame.list).clone();
                list.items
                    .retain(|item| !matches!(&item.command, DrawCommand::Path(_)));
                let isolated = Frame::new(
                    Arc::new(list),
                    frame.assets.clone(),
                    Theme::corporate_clean_light(),
                )?;
                let pix = isolated.cpu_pixmap(400, 160, 96. / 72.)?;
                let (bounds, _) = crop(&pix).expect("visible emoji ink");
                let glyphs: Vec<_> = part.runs.iter().flat_map(|r| r.glyphs.iter()).collect();
                let start = glyphs.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
                let end = glyphs
                    .iter()
                    .map(|g| g.x + g.advance)
                    .fold(f32::NEG_INFINITY, f32::max);
                let (left, right) = (
                    f64::from(origin[0] + zoom * start),
                    f64::from(origin[0] + zoom * end),
                );
                eprintln!(
                    "{sequence} {zoom}x: ink {bounds:?}, advance {left}..{right}, line height {}",
                    zoom * scene.height
                );
                ink.push((bounds, left, right));
            }
            for (index, (r, left, right)) in ink.iter().enumerate() {
                assert!(
                    r.x >= left - 2.0 && r.x + r.width <= right + 2.0,
                    "ink outside the glyph's shaped advance: {r:?} vs {left}..{right}"
                );
                assert!(
                    r.y >= f64::from(origin[1]) - 1.0
                        && r.y + r.height <= f64::from(origin[1] + zoom * scene.height) + 1.0,
                    "ink escapes its line"
                );
                if zoom > 1.0 {
                    assert!((r.width - 2.0 * baseline[index].width).abs() <= 3.0);
                    assert!((r.height - 2.0 * baseline[index].height).abs() <= 3.0);
                }
            }
            assert!(
                ink[0].0.x + ink[0].0.width <= ink[1].0.x + 1.0,
                "adjacent emoji overlap"
            );
            baseline = ink.into_iter().map(|i| i.0).collect();
        }
        Ok(())
    }

    #[test]
    fn emoji_scratch_matches_transformed_ink_and_is_independent_of_window_area() -> Result<()> {
        let scene = crate::editor::Editor::new("😀").scene(
            &mut crate::editor::TextEngine::new(),
            320.,
            32.,
        );
        let (list, assets) = crate::render::editor_list(&scene)?;
        let frame = Frame::new(
            Arc::new(list),
            Arc::new(assets),
            Theme::corporate_clean_light(),
        )?;
        let i = *frame.color_runs.first().expect("Windows color emoji font");
        let DrawCommand::Glyphs(run) = &frame.list.items[i].command else {
            unreachable!()
        };
        let font = FontData::new(frame.assets.fonts[&run.font].clone(), run.face_index);
        for transform in [
            Affine::translate((48., 16.)),
            Affine::translate((48., 16.)) * Affine::rotate(0.24) * Affine::scale(1.5),
        ] {
            let small = scratch_bounds(run, &font, transform, 320, 180).unwrap().0;
            let full = scratch_bounds(run, &font, transform, 3840, 2160).unwrap().0;
            assert_eq!(small, full);
            eprintln!(
                "color run scratch {}x{} at window 320x180 and 3840x2160",
                full.width(),
                full.height()
            );
            assert!(
                full.width() > 10.0
                    && full.width() < 128.0
                    && full.height() > 10.0
                    && full.height() < 128.0
            );
        }
        assert!(
            scratch_bounds(run, &font, Affine::translate((5000., 5000.)), 3840, 2160).is_none()
        );
        Ok(())
    }
}
