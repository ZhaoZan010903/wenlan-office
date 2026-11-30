//! Observe a row or column's actual child layouts, including translated scroll offsets.
use iced::{
    Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector,
    advanced::{
        Clipboard, Layout, Shell, Widget, layout, overlay, renderer,
        widget::{self, Tree},
    },
    mouse, window,
};

#[derive(Default)]
struct Gesture<K> {
    pressed: Option<(K, Point)>,
    dragging: bool,
}

pub fn reorderable<'a, M: 'a, K: Copy + Default + Eq + 'static>(
    list: impl Into<Element<'a, M>>,
    keys: Vec<Option<K>>,
    moved: impl Fn(K, K) -> M + 'a,
) -> Element<'a, M> {
    Element::new(List {
        content: list.into(),
        keys,
        moved: Box::new(moved),
    })
}
struct List<'a, M, K> {
    content: Element<'a, M>,
    keys: Vec<Option<K>>,
    moved: Box<dyn Fn(K, K) -> M + 'a>,
}
impl<K: Copy> Gesture<K> {
    fn motion(&mut self, p: Point) {
        if self.pressed.is_some_and(|(_, a)| a.distance(p) >= 5.) {
            self.dragging = true;
        }
    }
    fn finish(&mut self, to: Option<K>) -> Option<(K, K)>
    where
        K: Eq,
    {
        let (from, _) = self.pressed.take()?;
        let drag = std::mem::take(&mut self.dragging);
        to.filter(|k| drag && *k != from).map(|k| (from, k))
    }
}
impl<M, K: Copy + Default + Eq + 'static> Widget<M, Theme, Renderer> for List<'_, M, K> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<Gesture<K>>()
    }
    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(Gesture::<K>::default())
    }
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }
    fn diff(&self, t: &mut Tree) {
        t.diff_children(std::slice::from_ref(&self.content));
    }
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }
    fn layout(&mut self, t: &mut Tree, r: &Renderer, l: &layout::Limits) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut t.children[0], r, l)
    }
    fn update(
        &mut self,
        t: &mut Tree,
        e: &Event,
        l: Layout<'_>,
        mut c: mouse::Cursor,
        r: &Renderer,
        clip: &mut dyn Clipboard,
        s: &mut Shell<'_, M>,
        v: &Rectangle,
    ) {
        let hit = || {
            let p = c.position().filter(|p| v.contains(*p))?;
            l.children()
                .zip(&self.keys)
                .find_map(|(item, k)| item.bounds().contains(p).then_some(*k).flatten())
        };
        let gesture = t.state.downcast_mut::<Gesture<K>>();
        match e {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                gesture.pressed = hit().zip(c.position());
                gesture.dragging = false;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(p) = c.position() {
                    gesture.motion(p);
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let drag = gesture.dragging;
                if let Some((a, b)) = gesture.finish(hit()) {
                    s.publish((self.moved)(a, b));
                }
                if drag {
                    c = mouse::Cursor::Unavailable;
                }
            }
            Event::Window(window::Event::Unfocused) => *gesture = Gesture::default(),
            _ => {}
        }
        self.content
            .as_widget_mut()
            .update(&mut t.children[0], e, l, c, r, clip, s, v);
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
            .draw(&t.children[0], r, th, s, l, c, v);
    }
    fn mouse_interaction(
        &self,
        t: &Tree,
        l: Layout<'_>,
        c: mouse::Cursor,
        v: &Rectangle,
        r: &Renderer,
    ) -> mouse::Interaction {
        if t.state.downcast_ref::<Gesture<K>>().dragging {
            mouse::Interaction::Grabbing
        } else {
            self.content
                .as_widget()
                .mouse_interaction(&t.children[0], l, c, v, r)
        }
    }
    fn operate(
        &mut self,
        t: &mut Tree,
        l: Layout<'_>,
        r: &Renderer,
        op: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut t.children[0], l, r, op);
    }
    fn overlay<'b>(
        &'b mut self,
        t: &'b mut Tree,
        l: Layout<'b>,
        r: &Renderer,
        v: &Rectangle,
        tr: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        self.content
            .as_widget_mut()
            .overlay(&mut t.children[0], l, r, v, tr)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_movement_and_a_distinct_visible_target() {
        let mut g = Gesture {
            pressed: Some((3, Point::ORIGIN)),
            dragging: false,
        };
        g.motion(Point::new(2., 1.));
        assert_eq!(g.finish(Some(4)), None);
        g.pressed = Some((3, Point::ORIGIN));
        g.motion(Point::new(0., 16.));
        assert_eq!(g.finish(Some(9)), Some((3, 9)));
        assert_eq!(g.finish(Some(5)), None);
        g.pressed = Some((4, Point::ORIGIN));
        g.motion(Point::new(20., 0.));
        assert_eq!(g.finish(None), None);
    }
}
