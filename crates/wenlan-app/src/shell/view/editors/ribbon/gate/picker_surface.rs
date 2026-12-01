//! Give the shared picker enough horizontal room for Chinese action labels at desktop text sizes.
use super::{E, Msg};
use iced::advanced::{
    Clipboard, Layout, Shell, Widget, layout, overlay, renderer,
    widget::{Operation, Tree},
};
use iced::{Event, Length, Rectangle, Renderer, Size, Theme, mouse};

pub(super) fn surface(content: E<'_>) -> E<'_> {
    iced::Element::new(PickerSurface(content))
}
struct PickerSurface<'a>(E<'a>);
impl Widget<Msg, Theme, Renderer> for PickerSurface<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(244.), Length::Shrink)
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }
    fn diff(&self, t: &mut Tree) {
        t.diff_children(std::slice::from_ref(&self.0));
    }
    fn layout(&mut self, t: &mut Tree, r: &Renderer, limits: &layout::Limits) -> layout::Node {
        let min = limits.min_width(244.);
        self.0.as_widget_mut().layout(&mut t.children[0], r, &min)
    }
    fn draw(
        &self,
        t: &Tree,
        r: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        l: Layout<'_>,
        c: mouse::Cursor,
        v: &Rectangle,
    ) {
        self.0
            .as_widget()
            .draw(&t.children[0], r, theme, style, l, c, v);
    }
    fn update(
        &mut self,
        t: &mut Tree,
        e: &Event,
        l: Layout<'_>,
        c: mouse::Cursor,
        r: &Renderer,
        clip: &mut dyn Clipboard,
        s: &mut Shell<'_, Msg>,
        v: &Rectangle,
    ) {
        self.0
            .as_widget_mut()
            .update(&mut t.children[0], e, l, c, r, clip, s, v);
        if matches!(e, Event::Mouse(mouse::Event::WheelScrolled { .. })) && c.is_over(l.bounds()) {
            s.capture_event();
        }
    }
    fn mouse_interaction(
        &self,
        t: &Tree,
        l: Layout<'_>,
        c: mouse::Cursor,
        v: &Rectangle,
        r: &Renderer,
    ) -> mouse::Interaction {
        self.0
            .as_widget()
            .mouse_interaction(&t.children[0], l, c, v, r)
    }
    fn operate(&mut self, t: &mut Tree, l: Layout<'_>, r: &Renderer, o: &mut dyn Operation) {
        self.0.as_widget_mut().operate(&mut t.children[0], l, r, o);
    }
    fn overlay<'a>(
        &'a mut self,
        t: &'a mut Tree,
        l: Layout<'a>,
        r: &Renderer,
        v: &Rectangle,
        tr: iced::Vector,
    ) -> Option<overlay::Element<'a, Msg, Theme, Renderer>> {
        self.0
            .as_widget_mut()
            .overlay(&mut t.children[0], l, r, v, tr)
    }
}
