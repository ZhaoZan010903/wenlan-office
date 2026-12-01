//! Gate 1 drives the production editors. Measurements and pixel reads exist only in capture mode.
use super::*;
#[path = "capture_wave56.rs"]
mod wave56;
use iced::widget::{Action, canvas};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use wave56::Scene;
use wenlan_app::office::{
    Message as O, RibbonEvent as R, RibbonMenu, SheetCmd as S, SheetEvent as E, WordEvent,
    workbook::Edges,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Screen {
    Workspace(Scene),
    Palette,
    Spotlight,
    Wide,
    Narrow,
    Bench,
}
impl Screen {
    const CASES: [Self; 5] = [
        Self::Palette,
        Self::Spotlight,
        Self::Wide,
        Self::Narrow,
        Self::Bench,
    ];
    pub(super) fn wave56() -> Vec<super::Screen> {
        Scene::ALL
            .into_iter()
            .map(|s| super::Screen::Gate(Self::Workspace(s)))
            .collect()
    }
    pub(super) fn all() -> Vec<super::Screen> {
        Self::CASES.map(super::Screen::Gate).into()
    }
    pub(super) fn parse(s: &str) -> Option<Self> {
        Self::CASES
            .into_iter()
            .chain(Scene::ALL.into_iter().map(Self::Workspace))
            .find(|v| v.name() == s)
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Workspace(s) => s.name(),
            Self::Palette => "excel-palette",
            Self::Spotlight => "excel-spotlight",
            Self::Wide => "word-wide",
            Self::Narrow => "word-narrow",
            Self::Bench => "excel-scroll",
        }
    }
    pub(super) fn base(self) -> super::Screen {
        match self {
            Self::Workspace(s) => s.base(),
            Self::Wide | Self::Narrow => super::Screen::Word,
            _ => super::Screen::Excel,
        }
    }
}
pub(super) fn ledger(b: &mut wenlan_ooxml::xlsx::Spreadsheet) -> Result<()> {
    use wenlan_calc::Scalar;
    use wenlan_ooxml::xlsx::{Cell, ColumnLayout};
    let s = &mut b.sheets[0];
    s.columns.push(ColumnLayout {
        first: 0,
        last: 0,
        width: Some(29.),
        hidden: false,
        style: None,
    });
    for r in 5..160 {
        s.cells.insert(
            (r, 0),
            Cell::new(Scalar::Text(format!("第 {r:03} 项 · 采购与归档"))),
        );
        for c in 1..4 {
            s.cells.insert(
                (r, c),
                Cell::new(Scalar::Number(f64::from((r + 1) * (c + 7) * 123))),
            );
        }
    }
    s.cells.insert(
        (2, 0),
        Cell::new(Scalar::Text("用户研究与可用性测试\n需求评估".into())),
    );
    Ok(())
}
fn epoch_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.
}
#[derive(Clone, Default)]
pub(super) struct Bench {
    data: Arc<Mutex<Samples>>,
    count: usize,
    before: Option<(Vec<u8>, Instant)>,
    feedback_samples: Vec<f64>,
    changed_pixels: Vec<usize>,
    delivered: bool,
}
#[derive(Default)]
struct Samples {
    armed: Option<(usize, Instant)>,
    completed: usize,
    intervals: Vec<f64>,
    latencies: Vec<f64>,
    last: Option<Instant>,
    cpu_backend: Option<bool>,
    first_wall: f64,
    last_wall: f64,
}
const FRAMES: usize = 64;
const INPUT_SAMPLES: usize = 12;
struct Pulse {
    epoch: usize,
    data: Arc<Mutex<Samples>>,
}
impl canvas::Program<Msg> for Pulse {
    type State = ();
    fn update(
        &self,
        _: &mut (),
        event: &iced::Event,
        _: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Option<Action<Msg>> {
        if !matches!(
            event,
            iced::Event::Window(window::Event::RedrawRequested(_))
        ) {
            return None;
        }
        let pending = self.data.lock().ok()?.armed?;
        (pending.0 == self.epoch).then(|| Action::publish(Msg::CaptureReady))
    }
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        _: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        if let Ok(mut s) = self.data.lock()
            && let Some((epoch, start)) = s.armed
            && epoch == self.epoch
        {
            let now = Instant::now();
            let wall = epoch_ms();
            s.armed = None;
            s.completed = epoch;
            s.cpu_backend = Some(matches!(renderer, iced::Renderer::Secondary(_)));
            if epoch > 4 {
                if let Some(prev) = s.last {
                    s.intervals.push((now - prev).as_secs_f64() * 1000.);
                }
                s.latencies.push((now - start).as_secs_f64() * 1000.);
                if epoch == 5 {
                    s.first_wall = wall;
                }
                s.last_wall = wall;
            }
            s.last = Some(now);
        }
        Vec::new()
    }
}
struct BackendProbe(Arc<std::sync::atomic::AtomicU8>);
impl canvas::Program<Msg> for BackendProbe {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &iced::Theme,
        _: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        self.0.store(
            if matches!(renderer, iced::Renderer::Primary(_)) {
                1
            } else {
                2
            },
            std::sync::atomic::Ordering::Relaxed,
        );
        Vec::new()
    }
}
impl Shell {
    pub(in crate::shell) fn with_gate_probe<'a>(&self, body: Elt<'a>) -> Elt<'a> {
        if let Some(c) = &self.capture
            && matches!(
                c.screens.get(c.index),
                Some(super::Screen::Gate(Screen::Workspace(_)))
            )
        {
            return iced::widget::stack![
                body,
                iced::widget::canvas(BackendProbe(c.render_backend.clone()))
                    .width(2)
                    .height(2)
            ]
            .into();
        }
        let Some(bench) = self.capture.as_ref().and_then(|c| c.benchmark.as_ref()) else {
            return body;
        };
        let pulse = iced::widget::canvas(Pulse {
            epoch: bench.count,
            data: bench.data.clone(),
        })
        .width(2)
        .height(2);
        iced::widget::stack![body, pulse].into()
    }
    pub(super) fn prepare_gate(&mut self, screen: Screen) -> Result<Task<Msg>> {
        let id = self.active;
        let window = self.window.context("验收窗口尚未就绪")?;
        if let Screen::Workspace(s) = screen {
            return self.prepare_workspace(s, window);
        }
        let mut tasks = vec![window::resize(
            window,
            Size::new(
                if screen == Screen::Narrow {
                    860.
                } else {
                    1200.
                },
                740.,
            ),
        )];
        if matches!(screen, Screen::Wide | Screen::Narrow) {
            tasks.push(self.action(Act::EditorTab(4))?);
            // The first comment in our freshly generated Word fixture anchors its rich paragraph.
            tasks.push(self.office_action(id, O::Word(WordEvent::CommentAnchor(0)))?);
            if screen == Screen::Narrow {
                tasks.push(self.office_action(id, O::Ribbon(R::Open(RibbonMenu::ReviewMore)))?);
            }
        } else {
            tasks.push(self.action(Act::EditorTab(0))?);
            tasks.push(self.office_action(id, O::Sheet(E::Select((2, 1), false)))?);
            match screen {
                Screen::Palette => {
                    tasks.push(self.office_action(id, O::Ribbon(R::Open(RibbonMenu::Fill)))?)
                }
                Screen::Spotlight => {
                    tasks.push(self.office_action(id, O::Sheet(E::Select((2, 0), false)))?);
                    let Body::Office(p) = &self.tab().body else {
                        anyhow::bail!("工作表未打开")
                    };
                    let color = p.ribbon.palette.theme_swatch(4, 2);
                    for m in [
                        O::Ribbon(R::Pick(RibbonMenu::Fill, color)),
                        O::Sheet(E::Cmd(S::Wrap)),
                        O::Sheet(E::Cmd(S::Edges(Edges::DoubleBottom))),
                        O::Sheet(E::Cmd(S::Spotlight)),
                    ] {
                        tasks.push(self.office_action(id, m)?);
                    }
                }
                Screen::Bench => {
                    tasks.push(self.office_action(id, O::Sheet(E::Select((9, 1), false)))?);
                    self.capture.as_mut().context("验收上下文已关闭")?.benchmark =
                        Some(Bench::default());
                }
                _ => {}
            }
        }
        Ok(Task::batch(tasks))
    }
    pub(super) fn gate_measure(&mut self, _: window::Id) -> Result<bool> {
        let cap = self.capture.as_mut().context("验收上下文已关闭")?;
        let bench = cap.benchmark.as_mut().context("缺少滚动采样器")?;
        {
            let mut s = bench
                .data
                .lock()
                .map_err(|_| anyhow::anyhow!("帧计时器异常"))?;
            if s.completed < bench.count {
                return Ok(true);
            }
            if bench.count == FRAMES {
                return Ok(false);
            }
            bench.count += 1;
            s.armed = Some((bench.count, Instant::now()));
        }
        let delta = if bench.count.is_multiple_of(2) { -1 } else { 1 };
        let idx = self.index(self.active).context("缺少工作表")?;
        if let Body::Office(p) = &mut self.tabs[idx].body {
            p.update(O::Sheet(E::Scroll(delta, 0)))?;
        }
        Ok(true)
    }
}
type Elt<'a> = iced::Element<'a, Msg>;
pub(super) fn feedback(
    cap: &mut Capture,
    shot: &window::Screenshot,
    win: Option<window::Id>,
) -> Result<Option<Task<Msg>>> {
    let bench = cap.benchmark.as_mut().context("缺少帧样本")?;
    if bench.delivered {
        return Ok(None);
    }
    let win = win.context("验收窗口已关闭")?;
    let width = shot.size.width as usize;
    let height = shot.size.height as usize;
    let region = &shot.rgba[height / 3 * width * 4..height * 4 / 5 * width * 4];
    let capture = move || window::screenshot(win).map(|s| Msg::Shot(s, None));
    let dispatch = |sample: usize| {
        use iced::keyboard::key::{Code, Named, Physical};
        let (named, code) = if sample.is_multiple_of(2) {
            (Named::ArrowDown, Code::ArrowDown)
        } else {
            (Named::ArrowUp, Code::ArrowUp)
        };
        let event = iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(named),
            modified_key: iced::keyboard::Key::Named(named),
            physical_key: Physical::Code(code),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        };
        Task::done(Msg::Event(
            win,
            iced::Event::Keyboard(event),
            iced::event::Status::Ignored,
        ))
        .chain(capture())
    };
    let Some((old, at)) = &bench.before else {
        bench.before = Some((region.to_vec(), Instant::now()));
        return Ok(Some(dispatch(0)));
    };
    let pixels = old
        .chunks_exact(4)
        .zip(region.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    if pixels < 10 {
        anyhow::ensure!(
            at.elapsed() < Duration::from_secs(8),
            "方向键后未观察到网格像素变化"
        );
        return Ok(Some(capture()));
    }
    bench
        .feedback_samples
        .push(at.elapsed().as_secs_f64() * 1000.);
    bench.changed_pixels.push(pixels);
    if bench.feedback_samples.len() < INPUT_SAMPLES {
        bench.before = Some((region.to_vec(), Instant::now()));
        return Ok(Some(dispatch(bench.feedback_samples.len())));
    }
    let mut feedback = bench.feedback_samples.clone();
    feedback.sort_by(f64::total_cmp);
    let input_p95 = feedback[(feedback.len() * 95).div_ceil(100) - 1];
    let s = bench
        .data
        .lock()
        .map_err(|_| anyhow::anyhow!("缺少帧记录"))?;
    let data = serde_json::json!({"scroll_intervals_ms":s.intervals,"dispatch_to_draw_ms":s.latencies,"input_to_verified_pixels_upper_ms":input_p95,"input_samples_ms":bench.feedback_samples,"changed_pixels":bench.changed_pixels,"software_renderer":s.cpu_backend,"start_wall_ms":s.first_wall,"end_wall_ms":s.last_wall,"warmup":4,"scroll_samples":s.latencies.len()});
    fs::write(
        cap.folder.join("frames.json"),
        serde_json::to_vec_pretty(&data)?,
    )?;
    bench.delivered = true;
    bench.before = None;
    Ok(None)
}
