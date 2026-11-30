//! Playback controls and authored motion commands for the presentation editor.
use super::*;
use crate::ui::Button;
use iced::widget::{Space, canvas, stack};
use std::time::Duration;
use wenlan_ooxml::pptx::{Effect, EffectKind, Transition, TransitionKind};

/// Authored slide backgrounds used by the Design tab.
pub const SLIDE_BACKGROUNDS: [(&str, &str); 3] =
    [("白瓷", "FFFFFF"), ("天青", "E6EFF7"), ("暖砂", "F2E9E2")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Animation {
    Appear,
    Fade,
    FlyIn,
}
#[derive(Clone, Copy, Debug)]
pub enum ShowEvent {
    Pointer(Point),
    Idle,
    Laser,
    Blank(bool),
    Controls(bool),
}
#[derive(Clone)]
pub(super) struct Playback {
    laser: bool,
    mask: Option<bool>,
    pointer: Option<Point>,
    visible: bool,
    over_controls: bool,
    touched: Instant,
    pub(super) entered: Instant,
}
impl Default for Playback {
    fn default() -> Self {
        Self {
            laser: false,
            mask: None,
            pointer: None,
            visible: true,
            over_controls: false,
            touched: Instant::now(),
            entered: Instant::now(),
        }
    }
}
const IDLE: Duration = Duration::from_millis(1800);
impl Playback {
    pub(super) fn update(&mut self, e: ShowEvent) {
        match e {
            ShowEvent::Idle => {
                if !self.over_controls && self.touched.elapsed() >= IDLE {
                    self.visible = false;
                }
                return;
            }
            ShowEvent::Pointer(p) => self.pointer = Some(p),
            ShowEvent::Laser => self.laser = !self.laser,
            ShowEvent::Blank(white) => {
                self.mask = if self.mask == Some(white) {
                    None
                } else {
                    Some(white)
                }
            }
            ShowEvent::Controls(over) => self.over_controls = over,
        }
        self.touched = Instant::now();
        self.visible = true;
    }
}
impl Slides {
    pub(super) fn set_transition(
        p: &mut Presentation<Cursor<&[u8]>>,
        i: usize,
        fade: bool,
        after_ms: Option<u32>,
    ) -> io::Result<()> {
        p.set_transition(
            p.slides()[i].id,
            Some(Transition {
                kind: if fade {
                    TransitionKind::Fade
                } else {
                    TransitionKind::Cut
                },
                after_ms,
                on_click: true,
            }),
        )
    }
    pub(super) fn set_animation(
        p: &mut Presentation<Cursor<&[u8]>>,
        i: usize,
        object: Option<ObjectId>,
        animation: Option<Animation>,
    ) -> io::Result<()> {
        let page = p.slides()[i].id;
        let target = object.ok_or_else(|| invalid("请选择需要设置动画的对象"))?;
        let mut effects = p.timeline(page)?;
        if let Some(a) = animation {
            effects.push(Effect::click(
                target,
                match a {
                    Animation::Appear => EffectKind::Appear,
                    Animation::Fade => EffectKind::Fade,
                    Animation::FlyIn => EffectKind::FlyIn,
                },
            ));
        } else {
            effects.retain(|e| e.target != target);
        }
        p.set_timeline(page, &effects)
    }
    pub(super) fn slideshow<'a>(&'a self, p: &'a Preview, ui: &'a UiTheme) -> Element<'a, Message> {
        let state = &self.playback;
        let msg = |s| Message::Slide(SlideEvent::Playback(s));
        let cmd = |c| Message::Slide(SlideEvent::Cmd(c));
        // The two blackout states and projection letterbox are literal presentation output.
        let surface: Element<_> = if let Some(white) = state.mask {
            container(Space::new())
                .width(Fill)
                .height(Fill)
                .style(move |_| container::Style {
                    background: Some(
                        if white {
                            iced::Color::WHITE
                        } else {
                            iced::Color::BLACK
                        }
                        .into(),
                    ),
                    ..Default::default()
                })
                .into()
        } else {
            self.stage(p, ui)
        };
        let mut layers = stack![
            surface,
            canvas(ShowOverlay {
                state,
                ui,
                page: self.page,
                advance: (self.page + 1 < self.data.pages.len())
                    .then_some(self.meta().after_ms)
                    .flatten()
                    .map(|ms| state.entered + Duration::from_millis(ms.into()))
            })
            .width(Fill)
            .height(Fill)
        ];
        if state.visible {
            let action = |label, m| ui.action(label, m, Button::Plain).padding([3, 6]);
            let controls = row![
                action("上一张", cmd(SlideCmd::Step(-1))),
                iced::widget::pick_list(
                    (1..=self.data.pages.len()).collect::<Vec<_>>(),
                    Some(self.page + 1),
                    |n| Message::Slide(SlideEvent::Page(n - 1))
                )
                .text_size(13),
                action("下一张", cmd(SlideCmd::Step(1))),
                Preview::tool(
                    ui,
                    crate::ui::UiIcon::LaserPointer,
                    if state.laser {
                        "关闭激光笔 (L)"
                    } else {
                        "激光笔 (L)"
                    },
                    Some(msg(ShowEvent::Laser))
                ),
                action("黑屏", msg(ShowEvent::Blank(false))),
                action("白屏", msg(ShowEvent::Blank(true))),
                action("退出", cmd(SlideCmd::Stop))
            ]
            .spacing(2)
            .align_y(iced::Alignment::Center);
            let bar = widget::mouse_area(
                container(controls)
                    .padding(5)
                    .style(move |_| ui.panel(T::Popover, Some(T::Border), 8., true)),
            )
            .on_enter(msg(ShowEvent::Controls(true)))
            .on_exit(msg(ShowEvent::Controls(false)));
            layers = layers.push(
                container(widget::opaque(bar))
                    .width(Fill)
                    .height(Fill)
                    .align_x(iced::Alignment::Center)
                    .align_y(iced::Alignment::End)
                    .padding(12),
            );
        }
        layers.into()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transition_timeline_and_reorder_survive_reopen() -> io::Result<()> {
        let mut bytes = vec![];
        wenlan_ooxml::pptx::DeckBuilder::default().write(&mut bytes)?;
        let mut d = Slides::read(bytes.into())?;
        d.event(SlideEvent::Cmd(SlideCmd::TextBox))?;
        let object = d.selected.unwrap();
        d.event(SlideEvent::Cmd(SlideCmd::Transition(true, Some(5000))))?;
        d.event(SlideEvent::Cmd(SlideCmd::Animate(Some(Animation::Fade))))?;
        d.event(SlideEvent::Cmd(SlideCmd::New))?;
        d.event(SlideEvent::Reorder(0, 1))?;
        let mut saved = Presentation::open(Cursor::new(d.bytes()), Default::default())?;
        let id = saved.slides()[1].id;
        let t = saved.transition(id)?.unwrap();
        assert_eq!(t.kind, TransitionKind::Fade);
        assert_eq!(t.after_ms, Some(5000));
        assert_eq!(saved.timeline(id)?[0].target, object);
        assert_eq!(saved.timeline(id)?[0].kind, EffectKind::Fade);
        d.event(SlideEvent::Cmd(SlideCmd::Show(true)))?;
        let entered = d.playback.entered;
        d.event(SlideEvent::TimedAdvance(0, entered))?;
        assert_eq!(d.page, 1);
        d.event(SlideEvent::Page(0))?;
        d.event(SlideEvent::TimedAdvance(0, entered))?;
        assert_eq!(d.page, 0);
        Ok(())
    }
    #[test]
    fn playback_controls_blank_screens_laser_and_idle_are_transient() {
        let mut state = Playback::default();
        state.update(ShowEvent::Laser);
        state.update(ShowEvent::Pointer(Point::new(15., 22.)));
        assert!(state.laser);
        state.update(ShowEvent::Blank(false));
        assert_eq!(state.mask, Some(false));
        state.update(ShowEvent::Blank(true));
        state.update(ShowEvent::Blank(true));
        assert_eq!(state.mask, None);
        state.touched = Instant::now() - IDLE;
        state.update(ShowEvent::Idle);
        assert!(!state.visible);
        state.update(ShowEvent::Controls(true));
        state.touched = Instant::now() - IDLE;
        state.update(ShowEvent::Idle);
        assert!(state.visible);
    }
}
struct ShowOverlay<'a> {
    state: &'a Playback,
    ui: &'a UiTheme,
    page: usize,
    advance: Option<Instant>,
}
impl Program<Message> for ShowOverlay<'_> {
    type State = ();
    fn update(
        &self,
        _: &mut (),
        e: &Event,
        b: Rectangle,
        c: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let command = match e {
            Event::Window(iced::window::Event::RedrawRequested(now)) => {
                let hide = (self.state.visible && !self.state.over_controls)
                    .then_some(self.state.touched + IDLE);
                if self.advance.is_some_and(|deadline| *now >= deadline) {
                    SlideEvent::TimedAdvance(self.page, self.state.entered)
                } else if hide.is_some_and(|deadline| *now >= deadline) {
                    SlideEvent::Playback(ShowEvent::Idle)
                } else {
                    return hide
                        .into_iter()
                        .chain(self.advance)
                        .min()
                        .map(Action::request_redraw_at);
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                SlideEvent::Playback(ShowEvent::Pointer(c.position_in(b)?))
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if c.is_over(b) => {
                SlideEvent::Cmd(SlideCmd::Step(1))
            }
            _ => return None,
        };
        Some(Action::publish(Message::Slide(command)))
    }
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<CanvasGeometry> {
        let mut f = Frame::new(renderer, b.size());
        if self.state.laser
            && let Some(p) = self.state.pointer
        {
            f.fill(&CanvasPath::circle(p, 5.), self.ui.color(T::Danger));
        }
        vec![f.into_geometry()]
    }
}
