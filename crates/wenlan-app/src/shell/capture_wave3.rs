use super::*;
use desktop::{AppTheme, Preference};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Wave {
    Light,
    Dark,
    Warm,
    Software,
    Review,
    Analysis,
    Design,
    Toolkit,
    Shortcuts,
}
impl Wave {
    pub(super) fn screens(software: bool) -> Vec<Screen> {
        use Wave::*;
        let stages: &[_] = if software {
            &[Software]
        } else {
            &[
                Light, Dark, Warm, Review, Analysis, Design, Toolkit, Shortcuts,
            ]
        };
        stages.iter().copied().map(Screen::Wave).collect()
    }
    pub(super) fn theme(self) -> Option<AppTheme> {
        match self {
            Self::Light => Some(AppTheme::Light),
            Self::Dark | Self::Software => Some(AppTheme::Dark),
            Self::Warm => Some(AppTheme::Warm),
            _ => None,
        }
    }
    pub(super) fn base(self) -> Screen {
        match self {
            Self::Review => Screen::Word,
            Self::Analysis => Screen::Excel,
            Self::Design => Screen::Slides,
            Self::Toolkit => Screen::Pdf,
            _ => Screen::Home,
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Light => "01-home-light-gpu",
            Self::Dark => "02-home-dark-gpu",
            Self::Warm => "03-home-warm-gpu",
            Self::Software => "04-home-dark-software",
            Self::Review => "05-word-review-drawer",
            Self::Analysis => "06-excel-analysis-charts",
            Self::Design => "07-ppt-design-table",
            Self::Toolkit => "08-pdf-toolkit",
            Self::Shortcuts => "09-shortcuts-cheatsheet",
        }
    }
}
pub(super) fn review(doc: &mut wenlan_ooxml::docx::Document) -> Result<()> {
    use wenlan_ooxml::docx::{Position, Reviewer};
    doc.add_comment_on_paragraph(
        2,
        "林悦",
        "2026-11-30T09:15:00Z",
        "请将交付清单与预算执行表一并归档。",
    )?;
    doc.set_tracking(true)?;
    let at = |character| Position {
        paragraph: 1,
        character,
    };
    doc.track_replace(
        at(0),
        at(2),
        "交付",
        Reviewer {
            author: "陈明",
            date: "2026-11-30T09:30:00Z",
        },
    )?;
    Ok(())
}
pub(super) fn budget(book: &mut wenlan_ooxml::xlsx::Spreadsheet) -> Result<()> {
    use wenlan_calc::{
        Rect,
        pivot::{Pivot, Summary},
        style::CellStyle,
    };
    use wenlan_ooxml::{
        objects::{Chart, ChartKind, PivotTable},
        xlsx::Conditional,
    };
    let sheet = &mut book.sheets[0];
    let source = Rect::new(0, 0, 4, 3)?;
    let mut chart = Chart::from_range(
        sheet,
        Rect::new(0, 0, 4, 1)?,
        ChartKind::Bar,
        &[[42, 115, 92]],
    )?;
    chart.title = "各项目季度预算".into();
    let pivot = Pivot::new(sheet.id, source, vec![0], 2, Summary::Sum);
    let mut table = PivotTable::new(sheet.id, "支出汇总", 8, 0, pivot)?;
    sheet.conditions.push(Conditional {
        ranges: vec![Rect::new(1, 3, 4, 3)?],
        kind: "cellIs".into(),
        operator: Some("greaterThan".into()),
        priority: 1,
        dxf: Some(0),
        formulas: vec!["10000".into()],
        stop_if_true: false,
    });
    book.differential_styles.push(CellStyle {
        fill: Some([211, 239, 223]),
        color: Some([26, 91, 61]),
        ..Default::default()
    });
    table.refresh(&mut book.sheets)?;
    book.objects.pivots.push(table);
    book.objects.charts.push(chart);
    Ok(())
}
pub(super) fn design(bytes: &[u8]) -> Result<Vec<u8>> {
    use wenlan_ooxml::pptx::{Presentation, ThemePalette};
    let mut deck = Presentation::open(std::io::Cursor::new(bytes), Default::default())?;
    let slide = deck.slides()[0].clone();
    deck.apply_theme_palette(slide.id, &ThemePalette::presets()[1])?;
    deck.add_default_table(
        slide.id,
        &[
            vec!["交付项目".into(), "负责人".into(), "本季进度".into()],
            vec!["产品研发".into(), "产品组".into(), "已交付".into()],
            vec!["用户研究".into(), "研究组".into(), "已归档".into()],
        ],
    )?;
    let mut out = vec![];
    deck.write_copy(deck.digest(), &mut out)?;
    Ok(out)
}
impl Shell {
    pub(super) fn prepare_wave(&mut self, w: Wave) -> Result<Task<Msg>> {
        use wenlan_app::office::{FindEvent as F, Message as O, SheetCmd, SheetEvent};
        if let Some(theme) = w.theme() {
            let start = Instant::now();
            let result = self.set_preference(Preference::Theme(theme))?;
            if let Some(c) = &mut self.capture
                && w != Wave::Light
            {
                c.theme_switch = Some((start, start.elapsed().as_secs_f64() * 1000.));
            }
            return Ok(result);
        }
        let id = self.active;
        let mut tasks = vec![];
        if self.desktop.prefs.app_theme != AppTheme::Light {
            tasks.push(self.set_preference(Preference::Theme(AppTheme::Light))?);
        }
        match w {
            Wave::Review => {
                tasks.push(self.action(Act::EditorTab(4))?);
                for e in [
                    F::Open(true),
                    F::Query("交付".into()),
                    F::Replacement("交付成果".into()),
                ] {
                    tasks.push(self.office_action(id, O::Find(e))?);
                }
            }
            Wave::Analysis => {
                tasks.push(self.action(Act::EditorTab(2))?);
                tasks.push(self.office_action(id, O::Sheet(SheetEvent::Select((1, 3), false)))?);
                tasks.push(self.office_action(id, O::Sheet(SheetEvent::Cmd(SheetCmd::Inspect)))?);
            }
            Wave::Design => tasks.push(self.action(Act::EditorTab(2))?),
            Wave::Toolkit => {
                let cap = self.capture.as_ref().context("缺少验收样例")?;
                let path = cap
                    .sandbox
                    .path()
                    .join("交付资料")
                    .join(Screen::Pdf.sample().context("缺少 PDF")?);
                let cancel = AtomicBool::new(false);
                let doc = wenlan_pdf::PdfDocument::open(
                    fs::File::open(path)?,
                    Default::default(),
                    &cancel,
                )?;
                let layer = doc.text_layer(0, &cancel)?;
                tasks.push(self.pdf_msg(id, PdfMessage::Tab(PdfTab::Annotate))?);
                for (needle, action) in [
                    ("当前上下文", PdfMessage::Underline),
                    ("重点文字", PdfMessage::Strikeout),
                ] {
                    let hit = layer
                        .find(needle, &cancel)?
                        .into_iter()
                        .next()
                        .context("样例缺少批注文字")?;
                    tasks.push(self.pdf_msg(id, PdfMessage::RevealText(hit))?);
                    tasks.push(self.pdf_msg(id, action)?);
                }
                tasks
                    .push(self.pdf_msg(id, PdfMessage::Zoom(wenlan_app::pdf_view::Zoom::FitPage))?);
                tasks.push(self.pdf_msg(id, PdfMessage::Goto(0))?);
            }
            Wave::Shortcuts => tasks.push(self.show_modal(Modal::Shortcuts(String::new()))?),
            _ => {}
        }
        Ok(Task::batch(tasks))
    }
}
