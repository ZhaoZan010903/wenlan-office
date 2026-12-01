//! Bounded software glyph runs for the grid. Canvas text in tiny-skia 0.14 carries an
//! infinite clip, causing a viewport-sized mask clear for every cell. Paragraphs carry
//! their true glyph bounds and only pay for clipping when ink crosses a cell edge.
use super::Message;
use iced::advanced::text::{Paragraph as _, Renderer as _};
use iced::advanced::{
    Layout, Widget, layout, renderer, text,
    widget::{Tree, tree},
};
use iced::{Element, Font, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

type Paragraph = <Renderer as text::Renderer>::Paragraph;
type Run = (Rectangle, iced::widget::canvas::Text);
#[derive(Clone, Default)]
pub(super) struct Labels(Rc<RefCell<Vec<Run>>>);
impl Labels {
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }
    pub(super) fn push(&self, clip: Rectangle, run: iced::widget::canvas::Text) {
        self.0.borrow_mut().push((clip, run));
    }
    pub(super) fn element(self) -> Element<'static, Message> {
        Element::new(self)
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    value: String,
    font: Font,
    size: u32,
    horizontal: text::Alignment,
    vertical: iced::alignment::Vertical,
}
#[derive(Default)]
struct WorkingSet {
    entries: HashMap<Key, (Paragraph, u64)>,
    frame: u64,
}
impl Widget<Message, Theme, Renderer> for Labels {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<RefCell<WorkingSet>>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(RefCell::new(WorkingSet::default()))
    }
    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let Some(viewport) = layout.bounds().intersection(viewport) else {
            return;
        };
        let origin = Vector::new(layout.bounds().x, layout.bounds().y);
        let mut cache = tree
            .state
            .downcast_ref::<RefCell<WorkingSet>>()
            .borrow_mut();
        cache.frame = cache.frame.wrapping_add(1);
        let frame = cache.frame;
        // Keep at most the working set from the current and previous frames.
        cache
            .entries
            .retain(|_, (_, last)| frame.wrapping_sub(*last) <= 1);
        for (clip, run) in self.0.borrow_mut().drain(..) {
            let Some(clip) = (clip + origin).intersection(&viewport) else {
                continue;
            };
            let key = Key {
                value: run.content,
                font: run.font,
                size: run.size.0.to_bits(),
                horizontal: run.align_x,
                vertical: run.align_y,
            };
            let (par, last) = cache.entries.entry(key).or_insert_with_key(|key| {
                (
                    Paragraph::with_text(text::Text {
                        content: &key.value,
                        bounds: Size::INFINITE,
                        size: run.size,
                        line_height: run.line_height,
                        font: key.font,
                        align_x: key.horizontal,
                        align_y: key.vertical,
                        shaping: run.shaping,
                        wrapping: text::Wrapping::None,
                    }),
                    frame,
                )
            });
            *last = frame;
            let anchor = Rectangle::new(
                Point::new(run.position.x + origin.x, run.position.y + origin.y),
                Size::ZERO,
            )
            .anchor(par.min_bounds(), run.align_x, run.align_y);
            renderer.fill_paragraph(par, anchor, run.color, clip);
        }
    }
}
