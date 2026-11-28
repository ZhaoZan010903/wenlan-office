use super::Assets;
use crate::editor::{Box2, TextScene};
use anyhow::{Result, ensure};
use wenlan_model::drawing::*;

const PT_PER_DIP: f64 = 72.0 / 96.0;
fn pt(v: f32) -> f64 {
    f64::from(v) * PT_PER_DIP
}
fn item(command: DrawCommand) -> DrawItem {
    DrawItem {
        command,
        anchor: None,
    }
}
fn solid_rect(b: Box2, color: ColorToken) -> DrawItem {
    let x = pt(b.x);
    let y = pt(b.y);
    let r = x + pt(b.width);
    let bottom = y + pt(b.height);
    let path = Path {
        elements: vec![
            PathElement::Move(Point { x, y }),
            PathElement::Line(Point { x: r, y }),
            PathElement::Line(Point { x: r, y: bottom }),
            PathElement::Line(Point { x, y: bottom }),
            PathElement::Close,
        ],
        rule: FillRule::NonZero,
    };
    item(DrawCommand::Path(PaintedPath {
        path,
        fill: Some(Paint::Theme(color)),
        stroke: None,
    }))
}

/// Project positioned editor geometry to typographic points. Preserve each run's byte clusters.
pub fn editor_list(scene: &TextScene) -> Result<(DisplayList, Assets)> {
    let mut items = Vec::new();
    let mut assets = Assets::default();
    for b in &scene.selection {
        items.push(solid_rect(*b, ColorToken::Selected));
    }
    for run in &scene.runs {
        let Some(bounds) = run
            .glyphs
            .iter()
            .map(|g| g.cluster.clone())
            .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))
        else {
            continue;
        };
        assets
            .fonts
            .entry(run.font_id)
            .or_insert_with(|| vello_common::peniko::Blob::new(run.font.clone()));
        let start = bounds.start;
        let end = bounds.end;
        let text = scene
            .text
            .get(start..end)
            .ok_or_else(|| anyhow::anyhow!("invalid editor run text range"))?
            .to_owned();
        let mut glyphs = Vec::with_capacity(run.glyphs.len());
        for g in &run.glyphs {
            ensure!(
                g.cluster.start >= start && g.cluster.end <= end && g.cluster.start < g.cluster.end,
                "invalid editor glyph cluster"
            );
            glyphs.push(PositionedGlyph {
                glyph_id: g.id,
                position: Point {
                    x: pt(g.x),
                    y: pt(g.y),
                },
                advance: Point {
                    x: pt(g.advance),
                    y: 0.0,
                },
                cluster_start: u32::try_from(g.cluster.start - start)?,
                cluster_end: u32::try_from(g.cluster.end - start)?,
            });
        }
        items.push(item(DrawCommand::Glyphs(GlyphRun {
            font: run.font_id,
            face_index: run.face_index,
            size_pt: pt(run.font_size),
            text,
            glyphs,
            paint: Paint::Theme(ColorToken::Text),
        })));
    }
    for b in &scene.preedit {
        items.push(solid_rect(
            Box2 {
                x: b.x,
                y: b.y + b.height - 1.0,
                width: b.width,
                height: 1.0,
            },
            ColorToken::Interaction,
        ));
    }
    if scene.caret.width > 0.0 && scene.caret.height > 0.0 {
        items.push(solid_rect(scene.caret, ColorToken::Focus));
    }
    Ok((
        DisplayList {
            page: Rect {
                x: 0.0,
                y: 0.0,
                width: pt(scene.width.max(1.0)),
                height: pt(scene.height.max(1.0)),
            },
            items,
        },
        assets,
    ))
}
