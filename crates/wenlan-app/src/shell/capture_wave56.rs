//! Each frame is produced by the normal shell, editing commands, and native window surface.
use super::super::Screen as Root;
use super::*;
use wenlan_app::office::{
    SlideCmd, SlideEvent, WordCmd,
    workbook::{Tool, ViewFlag, WorkAction as A},
};
use wenlan_ooxml::{objects::ChartKind, pptx::SlideChartKind, xlsx::SparklineKind};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell::capture) enum Scene {
    Chart,
    Filter,
    Note,
    View,
    Functions,
    WordHome,
    Spacing,
    Layout,
    Slides,
    Gallery,
    SlideHome,
    WordNarrow,
    ExcelNarrow,
}
impl Scene {
    pub(super) const ALL: [Self; 13] = [
        Self::Chart,
        Self::Filter,
        Self::Note,
        Self::Functions,
        Self::WordHome,
        Self::Spacing,
        Self::Layout,
        Self::Slides,
        Self::Gallery,
        Self::SlideHome,
        Self::WordNarrow,
        Self::ExcelNarrow,
        Self::View,
    ];
    pub(super) fn base(self) -> Root {
        match self {
            Self::WordHome | Self::WordNarrow | Self::Spacing | Self::Layout => Root::Word,
            Self::Slides | Self::Gallery | Self::SlideHome => Root::Slides,
            _ => Root::Excel,
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Chart => "excel-chart-sparklines",
            Self::Filter => "excel-filter-list",
            Self::Note => "excel-note",
            Self::View => "excel-warm-page-preview",
            Self::Functions => "excel-function-category",
            Self::WordHome => "word-home",
            Self::WordNarrow => "word-narrow-overflow",
            Self::ExcelNarrow => "excel-narrow-overflow",
            Self::Spacing => "word-line-spacing",
            Self::Layout => "word-layout",
            Self::Slides => "ppt-insert-chart",
            Self::Gallery => "ppt-shape-gallery",
            Self::SlideHome => "ppt-home",
        }
    }
}
impl Shell {
    pub(super) fn prepare_workspace(&mut self, s: Scene, win: window::Id) -> Result<Task<Msg>> {
        let id = self.active;
        let mut tasks = vec![window::resize(
            win,
            Size::new(
                if matches!(s, Scene::WordNarrow | Scene::ExcelNarrow) {
                    880.
                } else {
                    1280.
                },
                780.,
            ),
        )];
        let tab = match s {
            Scene::Chart | Scene::Slides | Scene::Gallery => 1,
            Scene::Filter => 4,
            Scene::Note => 5,
            Scene::View => 6,
            Scene::Functions => 3,
            Scene::Layout => 2,
            _ => 0,
        };
        tasks.push(self.action(Act::EditorTab(tab))?);
        let work = |a| O::Sheet(E::Cmd(S::Work(a)));
        let open = |m| O::Ribbon(R::Open(m));
        let mut events = vec![];
        match s {
            Scene::Chart => {
                events.extend([
                    O::Sheet(E::Select((0, 0), false)),
                    O::Sheet(E::Select((4, 2), true)),
                    work(A::Chart(ChartKind::Column)),
                    work(A::Open(Tool::Spark(SparklineKind::Line))),
                    O::Sheet(E::Field(0, "B2:D5".into())),
                    O::Sheet(E::Field(1, "E2:E5".into())),
                    O::Sheet(E::ApplyTool),
                ]);
            }
            Scene::Filter => events.extend([
                O::Sheet(E::Select((0, 0), false)),
                O::Sheet(E::Select((4, 3), true)),
                work(A::AutoFilter),
                O::Sheet(E::OpenFilter(0)),
            ]),
            Scene::Note => events.extend([
                O::Sheet(E::CloseTool),
                O::Sheet(E::Select((2, 2), false)),
                work(A::Open(Tool::Note)),
                O::Sheet(E::Field(
                    0,
                    "已与财务核对，第二季度预算按评审金额执行。".into(),
                )),
                O::Sheet(E::ApplyTool),
            ]),
            Scene::View => {
                tasks.push(
                    self.set_preference(desktop::Preference::Theme(desktop::AppTheme::Warm))?,
                );
                events.extend([
                    O::Sheet(E::CloseTool),
                    O::Sheet(E::Select((11, 1), false)),
                    work(A::PagePreview(true)),
                    work(A::View(ViewFlag::Breaks)),
                ]);
            }
            Scene::Functions => events.extend([
                O::Sheet(E::CloseTool),
                O::Sheet(E::Select((2, 1), false)),
                open(RibbonMenu::Category(1)),
            ]),
            Scene::WordHome => events.push(O::Word(WordEvent::Cmd(WordCmd::Style(1)))),
            Scene::WordNarrow | Scene::ExcelNarrow => events.push(open(RibbonMenu::ExtraHome)),
            Scene::Spacing => events.push(open(RibbonMenu::Spacing)),
            Scene::Layout => events.push(open(RibbonMenu::Margins)),
            Scene::Slides => events.push(O::Slide(SlideEvent::Cmd(SlideCmd::InsertChart(
                SlideChartKind::Column,
            )))),
            Scene::Gallery => events.push(open(RibbonMenu::SlideShapes)),
            Scene::SlideHome => {}
        }
        for event in events {
            tasks.push(self.office_action(id, event)?);
        }
        Ok(Task::batch(tasks))
    }
}
