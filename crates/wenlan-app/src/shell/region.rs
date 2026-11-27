use super::Msg;
use iced::advanced::{
    Clipboard, InputMethod, Layout, Shell, Widget, input_method, layout, renderer, widget::Tree,
};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, mouse, window};
pub struct Region<'a> {
    pub content: Element<'a, Msg>,
    pub bounds: Rectangle,
    pub cpu: bool,
    pub caret: Option<Rectangle>,
}
impl Widget<Msg, Theme, Renderer> for Region<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, t: &mut Tree) {
        t.diff_children(&[&self.content]);
    }
    fn layout(&mut self, t: &mut Tree, r: &Renderer, l: &layout::Limits) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut t.children[0], r, l)
    }
    fn update(
        &mut self,
        _: &mut Tree,
        e: &Event,
        l: Layout<'_>,
        _: mouse::Cursor,
        r: &Renderer,
        _: &mut dyn Clipboard,
        s: &mut Shell<'_, Msg>,
        _: &Rectangle,
    ) {
        if matches!(e, Event::Window(window::Event::RedrawRequested(_))) {
            let cpu = matches!(r, Renderer::Secondary(_));
            if self.bounds != l.bounds() || cpu != self.cpu {
                s.publish(Msg::Region(l.bounds(), cpu));
            }
            if let Some(cursor) = self.caret {
                s.request_input_method(&InputMethod::<String>::Enabled {
                    cursor,
                    purpose: input_method::Purpose::Normal,
                    preedit: None,
                });
            }
        }
    }
    fn draw(
        &self,
        t: &Tree,
        r: &mut Renderer,
        th: &Theme,
        s: &renderer::Style,
        l: Layout<'_>,
        c: mouse::Cursor,
        v: &Rectangle,
    ) {
        self.content
            .as_widget()
            .draw(&t.children[0], r, th, s, l, c, v)
    }
    fn mouse_interaction(
        &self,
        _: &Tree,
        l: Layout<'_>,
        c: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if c.is_over(l.bounds()) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}
