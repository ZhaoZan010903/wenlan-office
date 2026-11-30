use super::{PdfMessage as M, PdfView, document::Mark};
use crate::ui::{UiTheme, motion};
use iced::{
    Color, Event, Point, Rectangle, Renderer, Size, Theme, mouse,
    widget::{
        Action,
        canvas::{Frame, Geometry, Path, Program},
    },
};
use wenlan_model::drawing::ColorToken as T;
use wenlan_pdf::{Point as P, Quad, geometry::Viewport};
pub(super) struct Paper<'a> {
    pub pdf: &'a PdfView,
    pub ui: &'a UiTheme,
}
#[derive(Default)]
pub(super) struct State {
    held: bool,
}
impl Program<M> for Paper<'_> {
    type State = State;
    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<M>> {
        let position = cursor.position_in(bounds);
        let at = |p: Point| (f64::from(p.x), f64::from(p.y));
        let message = match event {
            Event::Window(iced::window::Event::RedrawRequested(_))
                if bounds.width >= 32.
                    && bounds.height >= 32.
                    && [f64::from(bounds.width), f64::from(bounds.height)]
                        != self.pdf.layout.viewport =>
            {
                return Some(Action::publish(M::Size(
                    bounds.width.into(),
                    bounds.height.into(),
                )));
            }
            Event::Window(iced::window::Event::RedrawRequested(_))
                if self.pdf.motion_enabled
                    && (self
                        .pdf
                        .arrival
                        .is_some_and(|at| at.elapsed().as_millis() < 880)
                        || self.pdf.scene.tiles.iter().any(|t| {
                            t.appeared.is_some_and(|at| at.elapsed() < motion::DURATION)
                        })) =>
            {
                return Some(Action::request_redraw_at(
                    std::time::Instant::now() + std::time::Duration::from_millis(16),
                ));
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                let (x, y) = at(position?);
                M::ContextPage(self.pdf.layout.at(x, y)?)
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let (x, y) = at(position?);
                state.held = true;
                M::Down(x, y)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.held => {
                let (x, y) = at(position?);
                M::Drag(x, y)
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.held => {
                state.held = false;
                let p = position.or_else(|| {
                    cursor.position().map(|p| {
                        Point::new(
                            (p.x - bounds.x).clamp(0., bounds.width),
                            (p.y - bounds.y).clamp(0., bounds.height),
                        )
                    })
                })?;
                let (x, y) = at(p);
                M::Up(x, y)
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if position.is_some() => {
                let (x, y) = match delta {
                    mouse::ScrollDelta::Lines { x, y } => (-x * 42., -y * 42.),
                    mouse::ScrollDelta::Pixels { x, y } => (-*x, -*y),
                };
                M::Scroll(x.into(), y.into())
            }
            Event::Window(iced::window::Event::Unfocused) => {
                state.held = false;
                return None;
            }
            _ => return None,
        };
        Some(Action::publish(message).and_capture())
    }
    fn draw(
        &self,
        _: &State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let pdf = self.pdf;
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.ui.color(T::Canvas));
        for page in pdf.layout.visible() {
            let Some(p) = pdf.layout.pages.get(page) else {
                continue;
            };
            let x = (p.x - pdf.layout.offset[0]) as f32;
            let y = (p.y - pdf.layout.offset[1]) as f32;
            let wh = Size::new(p.width as f32, p.height as f32);
            frame.fill_rectangle(
                Point::new(x - 1., y - 1.),
                Size::new(wh.width + 2., wh.height + 2.),
                self.ui.color(T::Border),
            );
            frame.fill_rectangle(
                Point::new(x, y),
                wh,
                crate::ui::UiTheme::document_color(T::Paper),
            );
            let Some(sheet) = pdf.history.sheets.get(page) else {
                continue;
            };
            for tile in &pdf.scene.tiles {
                if tile.page == page
                    && Some(tile.id) == sheet.id()
                    && tile.turn == sheet.turn
                    && tile.scale == p.scale
                    && tile.dpi == pdf.dpi
                {
                    let factor = (1. / tile.dpi) as f32;
                    frame.draw_image(
                        Rectangle {
                            x: x + tile.rect.x as f32 * factor,
                            y: y + tile.rect.y as f32 * factor,
                            width: tile.rect.width as f32 * factor,
                            height: tile.rect.height as f32 * factor,
                        },
                        iced::advanced::image::Image::new(tile.handle.clone()).opacity(
                            if pdf.motion_enabled {
                                let t = tile.appeared.map_or(1., |at| {
                                    at.elapsed().as_secs_f32() / motion::DURATION.as_secs_f32()
                                });
                                motion::ease(t)
                            } else {
                                1.
                            },
                        ),
                    );
                }
            }
            if let Ok(vp) = pdf.layout.transform(&pdf.history.sheets, page) {
                for mark in &sheet.marks {
                    match mark {
                        Mark::Highlight(quads, c) => {
                            for q in quads.iter() {
                                polygon(&mut frame, &vp, *q, Color::from_rgba8(c.r, c.g, c.b, 0.4))
                            }
                        }
                        Mark::TextLine(quads, c, strike) => {
                            for q in quads.iter() {
                                let q = vp.to_view_quad(*q);
                                let t = if *strike { 0.5 } else { 0.08 };
                                let pt = |a: P, b: P| {
                                    Point::new(
                                        (a.x + (b.x - a.x) * t) as f32,
                                        (a.y + (b.y - a.y) * t) as f32,
                                    )
                                };
                                let [a, b, c0, d] = q.points;
                                frame.stroke(
                                    &Path::line(pt(c0, a), pt(d, b)),
                                    iced::widget::canvas::Stroke::default()
                                        .with_color(Color::from_rgba8(c.r, c.g, c.b, 1.))
                                        .with_width(1.3),
                                );
                            }
                        }
                        Mark::Note(at, _) => {
                            let q = Quad {
                                points: [
                                    P {
                                        x: at.x,
                                        y: at.y + 18.,
                                    },
                                    P {
                                        x: at.x + 18.,
                                        y: at.y + 18.,
                                    },
                                    *at,
                                    P {
                                        x: at.x + 18.,
                                        y: at.y,
                                    },
                                ],
                            };
                            polygon(&mut frame, &vp, q, self.ui.color(T::Warning));
                        }
                    }
                }
                for (i, (pg, hit)) in pdf
                    .hits
                    .hits
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.0 == page)
                {
                    let color = self
                        .ui
                        .color(if i == pdf.hit {
                            T::Warning
                        } else {
                            T::Interaction
                        })
                        .scale_alpha(0.30);
                    let _ = pg;
                    for q in &hit.quads {
                        polygon(&mut frame, &vp, *q, color)
                    }
                }
                if let Some((pg, hit)) = &pdf.selection
                    && *pg == page
                {
                    let flash = pdf
                        .arrival
                        .filter(|_| pdf.motion_enabled)
                        .map_or(0., |start| {
                            (1. - start.elapsed().as_secs_f32() / 0.88).clamp(0., 1.)
                        });
                    for q in &hit.quads {
                        polygon(
                            &mut frame,
                            &vp,
                            *q,
                            self.ui
                                .color(T::Interaction)
                                .scale_alpha(0.36 + 0.28 * flash),
                        );
                    }
                }
            }
        }
        vec![frame.into_geometry()]
    }
    fn mouse_interaction(
        &self,
        _: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) {
            if self.pdf.note_mode {
                mouse::Interaction::Crosshair
            } else {
                mouse::Interaction::Text
            }
        } else {
            mouse::Interaction::default()
        }
    }
}
fn polygon(frame: &mut Frame, v: &Viewport, quad: Quad, color: Color) {
    let q = v.to_view_quad(quad);
    let p = |i: usize| Point::new(q.points[i].x as f32, q.points[i].y as f32);
    let path = Path::new(|b| {
        b.move_to(p(0));
        b.line_to(p(1));
        b.line_to(p(3));
        b.line_to(p(2));
        b.close();
    });
    frame.fill(&path, color);
}
