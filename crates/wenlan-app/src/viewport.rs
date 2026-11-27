use crate::probe::Message;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, renderer, widget::Tree};
use iced::advanced::{InputMethod, input_method};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, mouse, window};

/// Reports the exact rectangle used for composition, pointer hit testing and IME.
pub struct Viewport<'a> {
    pub content: Element<'a, Message>,
    pub bounds: Rectangle,
    pub native_caret: Option<Rectangle>,
    pub software_shell: bool,
}

impl Widget<Message, Theme, Renderer> for Viewport<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content]);
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }
    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        _: mouse::Cursor,
        renderer: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            let bounds = layout.bounds();
            let cpu = matches!(renderer, Renderer::Secondary(_));
            if self.bounds != bounds || self.software_shell != cpu {
                shell.publish(Message::Viewport(bounds, cpu));
            }
            if let Some(cursor) = self.native_caret {
                shell.request_input_method(&InputMethod::<String>::Enabled {
                    cursor,
                    purpose: input_method::Purpose::Normal,
                    preedit: None,
                });
            }
        }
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
        self.content.as_widget().draw(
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
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}
