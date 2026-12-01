//! Cross-canvas floating Popover overlay for high-density Ribbon menus and color palettes.
//! Enforces the four Wave 5 Popover invariants:
//! 1. Renders in a top-level iced Overlay (index 10.0), independent of scrollable Ribbon/grid clips,
//!    with logical-coordinate viewport flipping (bottom->top, right->left).
//! 2. Click-outside dismissal consumes BOTH the triggering ButtonPressed and its matching
//!    ButtonReleased so underlying spreadsheet cells or Word selections are never perturbed.
//! 3. Respects active IME composition before capturing Escape.
//! 4. Shares identical layout, border radius and hit bounds on GPU (`wgpu`) and `--software` (`tiny-skia`).
use crate::ui::UiTheme;
use iced::{
    Border, Element, Event, Length, Point, Rectangle, Renderer, Shadow, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Renderer as _, Shell, Widget, layout, overlay, renderer,
        widget::{self, Tree},
    },
    keyboard, mouse,
};
use wenlan_model::drawing::ColorToken as T;

const VIEWPORT_MARGIN: f32 = 6.0;
const DEFAULT_GAP: f32 = 4.0;
const POPOVER_RADIUS: f32 = 8.0;

#[derive(Default)]
struct PopoverState {
    swallow_release: bool,
}

/// Compute top-left position for a floating popover anchored to `anchor` within `viewport`.
/// Prefers below the anchor; flips above if bottom overflows; clamps horizontally within margins.
pub fn compute_popover_position(
    anchor: Rectangle,
    content: Size,
    viewport: Size,
    gap: f32,
) -> Point {
    let max_x = (viewport.width - content.width - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
    let x = anchor.x.clamp(VIEWPORT_MARGIN, max_x);

    let below_y = anchor.y + anchor.height + gap;
    let above_y = anchor.y - gap - content.height;
    let y = if below_y + content.height + VIEWPORT_MARGIN <= viewport.height {
        below_y
    } else if above_y >= VIEWPORT_MARGIN {
        above_y
    } else {
        let max_y = (viewport.height - content.height - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
        below_y.clamp(VIEWPORT_MARGIN, max_y)
    };
    Point::new(x, y)
}

/// Wrap an `anchor` element with a floating `content` popover rendered in an independent top-level
/// overlay when `is_open` is true.
pub fn popover<'a, M: Clone + 'a>(
    ui: &UiTheme,
    anchor: impl Into<Element<'a, M>>,
    content: impl Into<Element<'a, M>>,
    is_open: bool,
    on_dismiss: M,
) -> Popover<'a, M> {
    Popover {
        ui: ui.clone(),
        anchor: anchor.into(),
        content: content.into(),
        is_open,
        ime_composing: false,
        gap: DEFAULT_GAP,
        on_dismiss,
    }
}

pub struct Popover<'a, M> {
    ui: UiTheme,
    anchor: Element<'a, M>,
    content: Element<'a, M>,
    is_open: bool,
    ime_composing: bool,
    gap: f32,
    on_dismiss: M,
}

impl<'a, M> Popover<'a, M> {
    /// When `true`, Escape is left unhandled so an active Windows TSF IME composition can consume it first.
    pub fn ime_composing(mut self, composing: bool) -> Self {
        self.ime_composing = composing;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }
}

impl<'a, M: Clone + 'a> From<Popover<'a, M>> for Element<'a, M> {
    fn from(value: Popover<'a, M>) -> Self {
        Element::new(value)
    }
}

impl<M: Clone> Widget<M, Theme, Renderer> for Popover<'_, M> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<PopoverState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(PopoverState::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.anchor), Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.anchor, &self.content]);
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<PopoverState>();
        // Consume the matching ButtonReleased from a click-outside dismissal even after `is_open`
        // has transitioned to false, preventing stray release events from selecting canvas items.
        if state.swallow_release {
            match event {
                Event::Mouse(mouse::Event::ButtonReleased(_)) => {
                    state.swallow_release = false;
                    shell.capture_event();
                    return;
                }
                Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                    state.swallow_release = false;
                }
                _ => {}
            }
        }
        self.anchor.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.anchor.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.anchor
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        if !self.is_open {
            return self.anchor.as_widget_mut().overlay(
                &mut tree.children[0],
                layout,
                renderer,
                viewport,
                translation,
            );
        }
        let anchor_bounds = layout.bounds() + translation;
        let state = tree.state.downcast_mut::<PopoverState>();
        let content_tree = &mut tree.children[1];
        Some(overlay::Element::new(Box::new(PopoverOverlay {
            ui: self.ui.clone(),
            content: &mut self.content,
            tree: content_tree,
            state,
            anchor_bounds,
            gap: self.gap,
            ime_composing: self.ime_composing,
            on_dismiss: self.on_dismiss.clone(),
        })))
    }
}

struct PopoverOverlay<'a, 'b, M> {
    ui: UiTheme,
    content: &'a mut Element<'b, M>,
    tree: &'a mut Tree,
    state: &'a mut PopoverState,
    anchor_bounds: Rectangle,
    gap: f32,
    ime_composing: bool,
    on_dismiss: M,
}

impl<M: Clone> overlay::Overlay<M, Theme, Renderer> for PopoverOverlay<'_, '_, M> {
    fn index(&self) -> f32 {
        10.0
    }

    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let max_w = (bounds.width - VIEWPORT_MARGIN * 2.0).max(40.0);
        let max_h = (bounds.height - VIEWPORT_MARGIN * 2.0).max(40.0);
        let limits = layout::Limits::new(Size::ZERO, Size::new(max_w, max_h));
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let pos = compute_popover_position(self.anchor_bounds, node.size(), bounds, self.gap);
        node.move_to(pos)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let bounds = layout.bounds();
        // Shared surface geometry across GPU and `--software`; avoid full-blur penalty on tiny-skia.
        let shadow = if self.ui.software {
            Shadow::default()
        } else {
            Shadow {
                color: iced::Color::from_rgba8(15, 23, 42, 0.16),
                offset: Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            }
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds,
                border: Border {
                    color: self.ui.color(T::StrongBorder),
                    width: 1.0,
                    radius: POPOVER_RADIUS.into(),
                },
                shadow,
                ..renderer::Quad::default()
            },
            self.ui.color(T::Popover),
        );
        self.content
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        let bounds = layout.bounds();
        if let Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            ..
        }) = event
        {
            if !self.ime_composing {
                shell.publish(self.on_dismiss.clone());
                shell.capture_event();
                return;
            }
        }

        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event {
            if !cursor.is_over(bounds) {
                self.state.swallow_release = true;
                shell.publish(self.on_dismiss.clone());
                shell.capture_event();
                return;
            }
        }

        self.content.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );

        // Keep clicks inside the popover surface from leaking through to underlying canvas layers.
        if let Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::ButtonReleased(_)) =
            event
            && cursor.is_over(bounds)
        {
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        if cursor.is_over(bounds) {
            self.content
                .as_widget()
                .mouse_interaction(self.tree, layout, cursor, &bounds, renderer)
        } else {
            mouse::Interaction::None
        }
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn overlay<'c>(
        &'c mut self,
        layout: Layout<'c>,
        renderer: &Renderer,
    ) -> Option<overlay::Element<'c, M, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            self.tree,
            layout,
            renderer,
            &layout.bounds(),
            Vector::ZERO,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popover_flips_above_and_clamps_within_viewport() {
        let vp = Size::new(1000.0, 600.0);
        // Normal placement below anchor
        let p = compute_popover_position(
            Rectangle::new(Point::new(120.0, 90.0), Size::new(40.0, 24.0)),
            Size::new(240.0, 280.0),
            vp,
            4.0,
        );
        assert_eq!(p, Point::new(120.0, 118.0));

        // Near bottom edge -> flips above anchor
        let flipped = compute_popover_position(
            Rectangle::new(Point::new(120.0, 500.0), Size::new(40.0, 24.0)),
            Size::new(240.0, 280.0),
            vp,
            4.0,
        );
        assert_eq!(flipped, Point::new(120.0, 216.0));

        // Near right edge -> shifts left inside viewport margin
        let clamped_x = compute_popover_position(
            Rectangle::new(Point::new(920.0, 80.0), Size::new(40.0, 24.0)),
            Size::new(240.0, 200.0),
            vp,
            4.0,
        );
        assert_eq!(clamped_x, Point::new(754.0, 108.0));
    }
}
