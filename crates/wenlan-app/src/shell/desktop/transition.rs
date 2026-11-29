//! Draw an entrance in its normal stacking position and preserve the child's widget state.
use super::super::Msg;
use iced::{
    Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Transformation, Vector,
    advanced::{
        self, Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{self, Tree},
    },
};

pub(super) struct Entrance<'a> {
    content: Element<'a, Msg>,
    progress: f32,
    surface: Color,
}
impl<'a> Entrance<'a> {
    pub(super) fn new(
        content: Element<'a, Msg>,
        progress: f32,
        surface: Color,
    ) -> Element<'a, Msg> {
        Element::new(Self {
            content,
            progress,
            surface,
        })
    }
    fn transform(&self, bounds: Rectangle) -> Transformation {
        let center = bounds.center();
        Transformation::translate(center.x, center.y)
            * Transformation::scale(0.968 + 0.032 * self.progress)
            * Transformation::translate(-center.x, -center.y)
    }
}
impl Widget<Msg, Theme, Renderer> for Entrance<'_> {
    fn tag(&self) -> widget::tree::Tag {
        self.content.as_widget().tag()
    }
    fn state(&self) -> widget::tree::State {
        self.content.as_widget().state()
    }
    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }
    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Msg>,
        viewport: &Rectangle,
    ) {
        let cursor = cursor * self.transform(layout.bounds()).inverse();
        self.content.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        )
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
        use advanced::Renderer as _;
        if self.progress >= 0.999 {
            self.content
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
            return;
        }
        let bounds = layout.bounds();
        let transform = self.transform(bounds);
        renderer.with_transformation(transform, |renderer| {
            self.content.as_widget().draw(
                tree,
                renderer,
                theme,
                style,
                layout,
                cursor * transform.inverse(),
                viewport,
            );
            renderer.fill_quad(
                renderer::Quad {
                    bounds,
                    border: iced::border::rounded(8),
                    ..renderer::Quad::default()
                },
                self.surface.scale_alpha(1. - self.progress),
            );
        });
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            tree,
            layout,
            cursor * self.transform(layout.bounds()).inverse(),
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
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }
    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Msg, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
}
