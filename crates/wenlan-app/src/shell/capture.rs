//! Acceptance uses the same desktop, file bindings and compositor as an interactive launch.
use super::*;
use std::{
    ffi::OsString,
    fs,
    io::BufWriter,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use wenlan_app::pdf_view::PdfTab;
use wenlan_doc::markdown::InsertBlock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Wave(Wave),
    Gate(gate::Screen),
    Home,
    Files,
    Library,
    Markdown,
    Txt,
    Pdf,
    Settings,
    Backups,
    Theme,
    Insert,
    Language,
    PdfNotes,
    PdfPages,
    Office,
    Excel,
    Word,
    Slides,
    Show,
    Legacy,
    Rtf,
    Thumbs,
    ThumbsEnd,
    Menu,
    Close,
}
#[path = "capture_gate.rs"]
mod gate;
#[path = "capture_wave3.rs"]
mod wave3;
use wave3::Wave;
impl Screen {
    fn base(self) -> Self {
        match self {
            Self::Wave(w) => w.base(),
            Self::Gate(s) => s.base(),
            s => s,
        }
    }
    const ALL: [Self; 4] = [Self::Home, Self::Markdown, Self::Txt, Self::Pdf];
    const STEP7: [Self; 10] = [
        Self::Home,
        Self::Markdown,
        Self::Txt,
        Self::Pdf,
        Self::Files,
        Self::Settings,
        Self::Backups,
        Self::Theme,
        Self::Menu,
        Self::Close,
    ];
    fn parse(name: &str) -> Result<Self> {
        if let Some(s) = gate::Screen::parse(name) {
            return Ok(Self::Gate(s));
        }
        match name {
            "home" => Ok(Self::Home),
            "files" => Ok(Self::Files),
            "library" => Ok(Self::Library),
            "markdown" => Ok(Self::Markdown),
            "txt" => Ok(Self::Txt),
            "pdf" => Ok(Self::Pdf),
            "settings" => Ok(Self::Settings),
            "backups" => Ok(Self::Backups),
            "theme" => Ok(Self::Theme),
            "insert" => Ok(Self::Insert),
            "language" => Ok(Self::Language),
            "pdf-notes" => Ok(Self::PdfNotes),
            "pdf-pages" => Ok(Self::PdfPages),
            "office" => Ok(Self::Office),
            "excel" => Ok(Self::Excel),
            "word" => Ok(Self::Word),
            "slides" => Ok(Self::Slides),
            "show" => Ok(Self::Show),
            "legacy" => Ok(Self::Legacy),
            "rtf" => Ok(Self::Rtf),
            "thumbs" => Ok(Self::Thumbs),
            "thumbs-end" => Ok(Self::ThumbsEnd),
            "menu" => Ok(Self::Menu),
            "close" => Ok(Self::Close),
            _ => bail!("未知验收视图 {name}"),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Wave(w) => w.name(),
            Self::Gate(s) => s.name(),
            Self::Home => "01-file-center",
            Self::Files => "05-files",
            Self::Library => "06-library",
            Self::Markdown => "02-markdown",
            Self::Txt => "03-text",
            Self::Pdf => "04-pdf",
            Self::Settings => "06-settings",
            Self::Backups => "07-backups",
            Self::Theme => "08-theme",
            Self::Insert => "11-markdown-insert",
            Self::Language => "12-code-language",
            Self::PdfNotes => "13-pdf-annotate",
            Self::PdfPages => "14-pdf-organize",
            Self::Office => "15-office-preview",
            Self::Excel => "16-excel-edit",
            Self::Word => "17-word-edit",
            Self::Slides => "18-slides-edit",
            Self::Show => "19-slideshow",
            Self::Legacy => "20-disguised-doc",
            Self::Rtf => "21-rtf-import",
            Self::Thumbs => "22-pdf-thumbnails",
            Self::ThumbsEnd => "23-pdf-last-thumbnail",
            Self::Menu => "09-markdown-menu",
            Self::Close => "10-close",
        }
    }
    fn sample(self) -> Option<&'static str> {
        match self {
            Self::Wave(w) => w.base().sample(),
            Self::Gate(s) => s.base().sample(),
            Self::Home | Self::Files | Self::Library | Self::Settings | Self::Backups => None,
            Self::Markdown
            | Self::Theme
            | Self::Insert
            | Self::Language
            | Self::Menu
            | Self::Close => Some("项目交付手记.md"),
            Self::Txt => Some("发布验证记录.txt"),
            Self::Office => Some("项目交接说明.docx"),
            Self::Excel => Some("季度预算.xlsx"),
            Self::Word => Some("季度交付报告.docx"),
            Self::Slides | Self::Show => Some("项目评审.pptx"),
            Self::Legacy => Some("历史项目通告.doc"),
            Self::Rtf => Some("会议记录.rtf"),
            Self::Thumbs | Self::ThumbsEnd => Some("项目阅读资料.pdf"),
            Self::Pdf | Self::PdfNotes | Self::PdfPages => Some("本地文档阅读报告.pdf"),
        }
    }
}

#[derive(Clone)]
pub(super) struct Capture {
    folder: PathBuf,
    sandbox: Arc<TempDir>,
    screens: Vec<Screen>,
    index: usize,
    started: Instant,
    fixtures_ms: u128,
    theme_switch: Option<(Instant, f64)>,
    stage: Instant,
    waiting: bool,
    prepared: bool,
    last_caption: Option<Vec<u8>>,
    benchmark: Option<gate::Bench>,
    render_backend: Arc<std::sync::atomic::AtomicU8>,
    hold_ms: u64,
    // Performance-only launches open the ordinary shell with the supplied path/profile.
    measure: bool,
    open: Option<PathBuf>,
}
#[derive(Clone)]
pub(super) struct Launch {
    pub profile: PathBuf,
    pub software: bool,
    pub open: Option<PathBuf>,
    pub capture: Option<Capture>,
}
impl Capture {
    fn trace(&self, event: &str) {
        if std::env::var_os("WENLAN_CAPTURE_TRACE").is_some()
            && let Ok(mut f) = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(self.folder.join("capture.trace"))
        {
            use std::io::Write as _;
            let _ = writeln!(f, "{} ms {event}", self.started.elapsed().as_millis());
        }
    }
}
impl Launch {
    pub fn read() -> Result<Self> {
        Self::parse(std::env::args_os().skip(1))
    }
    fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self> {
        let started = Instant::now();
        let mut args = args.into_iter().peekable();
        let mut dir = None;
        let mut screen = None;
        let mut software = false;
        let mut open = None;
        let mut profile = None;
        let mut hold_ms = 0;
        let mut measure = false;
        let mut capturing = false;
        let mut step7 = false;
        let mut wave3 = false;
        let mut wave5 = false;
        let mut wave56 = false;
        while let Some(arg) = args.next() {
            let word = arg.to_string_lossy();
            match word.as_ref() {
                "--desktop-worker" => (),
                "--software" => software = true,
                "--profile" => {
                    profile = Some(PathBuf::from(args.next().context("--profile 需要目录")?))
                }
                "--capture-screen" => {
                    screen = Some(Screen::parse(
                        &args
                            .next()
                            .context("--capture-screen 需要视图名")?
                            .to_string_lossy(),
                    )?);
                    capturing = true;
                }
                "--capture-hold-ms" => {
                    hold_ms = args
                        .next()
                        .context("--capture-hold-ms 需要毫秒数")?
                        .to_string_lossy()
                        .parse()?
                }
                "--capture-step6" | "--capture-step7" => {
                    step7 = word == "--capture-step7";
                    capturing = true;
                    if args
                        .peek()
                        .is_some_and(|a| !a.to_string_lossy().starts_with('-'))
                    {
                        dir = args.next().map(PathBuf::from);
                    }
                }
                "--capture-wave56" => {
                    wave56 = true;
                    capturing = true;
                    dir = Some(PathBuf::from(
                        args.next().context("--capture-wave56 需要目录")?,
                    ));
                }
                "--capture-wave5" => {
                    wave5 = true;
                    capturing = true;
                    dir = Some(PathBuf::from(
                        args.next().context("--capture-wave5 需要目录")?,
                    ));
                }
                "--capture-wave3" => {
                    capturing = true;
                    wave3 = true;
                    dir = Some(PathBuf::from(
                        args.next().context("--capture-wave3 需要目录")?,
                    ));
                }
                "--measure-step6" => {
                    capturing = true;
                    measure = true;
                    dir = Some(PathBuf::from(
                        args.next().context("--measure-step6 需要标记文件目录")?,
                    ));
                }
                _ if word.starts_with('-') => bail!("未知选项 {word}"),
                _ => {
                    anyhow::ensure!(open.is_none(), "每次启动可指定一个本地文件");
                    open = Some(std::path::absolute(Path::new(&arg))?);
                }
            }
        }
        if !capturing {
            return Ok(Self {
                profile: profile.unwrap_or_else(Local::profile_path),
                software,
                open,
                capture: None,
            });
        }
        let folder = dir.unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join(if step7 {
                "../../target/acceptance/step7"
            } else {
                "../../target/acceptance/step6"
            })
        });
        fs::create_dir_all(&folder)?;
        let folder = folder.canonicalize()?;
        let sandbox = Arc::new(
            tempfile::Builder::new()
                .prefix(if wave3 {
                    "wenlan-wave3-"
                } else if step7 {
                    "wenlan-step7-"
                } else {
                    "wenlan-step6-"
                })
                .tempdir()?,
        );
        let (profile, screens) = if measure {
            let extension = open
                .as_ref()
                .and_then(|p| p.extension())
                .and_then(|v| v.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let inferred = match extension.as_str() {
                _ if open.as_ref().is_some_and(|path| path.is_dir()) => Screen::Files,
                "" if open.is_none() => Screen::Home,
                "md" | "markdown" => Screen::Markdown,
                "txt" => Screen::Txt,
                "pdf" => Screen::Pdf,
                "docx" => Screen::Word,
                "xlsx" | "xlsm" => Screen::Excel,
                "pptx" => Screen::Slides,
                _ => bail!("此文件格式没有桌面采样视图"),
            };
            let screen = screen.unwrap_or(inferred);
            anyhow::ensure!(
                screen == inferred
                    || (open.is_none() && matches!(screen, Screen::Files | Screen::Library)),
                "采样视图与打开文件类型不符"
            );
            (
                profile.unwrap_or_else(|| sandbox.path().join("profile")),
                vec![screen],
            )
        } else {
            anyhow::ensure!(
                open.is_none() && profile.is_none(),
                "视觉样张使用独立临时工作区；可用 --measure-step6 测量指定文件与配置"
            );
            (
                sandbox.path().join("profile"),
                screen.map_or_else(
                    || {
                        if wave56 {
                            gate::Screen::wave56()
                        } else if wave5 {
                            gate::Screen::all()
                        } else if wave3 {
                            Wave::screens(software)
                        } else if step7 {
                            Screen::STEP7.to_vec()
                        } else {
                            Screen::ALL.to_vec()
                        }
                    },
                    |s| vec![s],
                ),
            )
        };
        let cap = Capture {
            folder,
            sandbox,
            screens,
            index: 0,
            started,
            fixtures_ms: 0,
            theme_switch: None,
            stage: Instant::now(),
            waiting: false,
            prepared: false,
            last_caption: None,
            benchmark: None,
            render_backend: Default::default(),
            hold_ms,
            measure,
            open: open.clone(),
        };
        Ok(Self {
            profile,
            software,
            open,
            capture: Some(cap),
        })
    }
}

const COVER_BACKGROUND: [u8; 3] = [230, 239, 247];

fn office_fixture(kind: Screen) -> Result<Vec<u8>> {
    use wenlan_calc::{Scalar, style::CellStyle};
    use wenlan_ooxml::{
        docx::{self, Element, RunSpec},
        pptx::{DeckBuilder, LayoutKind, PageId, SlideDraft},
        xlsx::{Cell, Spreadsheet, Worksheet, Xf},
    };
    let mut bytes = vec![];
    match kind.base() {
        Screen::Excel => {
            let mut sheet = Worksheet::new(
                wenlan_model::id::SheetId::from_u128(5)?,
                "预算执行",
                "xl/worksheets/sheet1.xml",
            );
            for (column, label) in ["项目", "季度预算", "实际支出", "结余"]
                .into_iter()
                .enumerate()
            {
                let mut cell = Cell::new(Scalar::Text(label.into()));
                cell.style = 1;
                sheet.cells.insert((0, column as u32), cell);
            }
            for (index, (name, budget, spent)) in [
                ("产品研发", 180000., 162500.),
                ("用户研究", 75000., 64120.),
                ("项目交付", 91000., 88630.),
                ("技术支持", 64000., 57200.),
            ]
            .into_iter()
            .enumerate()
            {
                let row = index as u32 + 1;
                let address = row + 1;
                sheet
                    .cells
                    .insert((row, 0), Cell::new(Scalar::Text(name.into())));
                sheet
                    .cells
                    .insert((row, 1), Cell::new(Scalar::Number(budget)));
                sheet
                    .cells
                    .insert((row, 2), Cell::new(Scalar::Number(spent)));
                sheet.cells.insert(
                    (row, 3),
                    Cell::formula(
                        format!("=B{address}-C{address}"),
                        Scalar::Number(budget - spent),
                    ),
                );
            }
            let mut workbook = Spreadsheet::new(sheet);
            workbook.styles.push(Xf::new(CellStyle {
                bold: Some(true),
                fill: Some([224, 239, 230]),
                ..Default::default()
            }));
            if matches!(kind, Screen::Wave(_)) {
                wave3::budget(&mut workbook)?;
            }
            if matches!(kind, Screen::Gate(_)) {
                gate::ledger(&mut workbook)?;
            }
            workbook.write(&mut bytes)?;
        }
        Screen::Word | Screen::Legacy => {
            let mut doc = docx::Document::new();
            let style = |text: &str, size| RunSpec {
                text: text.into(),
                bold: true,
                size_half_points: Some(size),
                color: Some("234B7A".into()),
                ..Default::default()
            };
            doc.replace_paragraph_runs(0, &[style("季度交付报告", 48)], None)?;
            doc.insert_block(docx::build_paragraph(
                &[style("执行摘要", 30)],
                None,
                Some(1),
            ))?;
            let runs = [
                RunSpec::plain("本季度四项计划均按期交付。"),
                style("交付文件与复核结果", 24),
                RunSpec::plain("已归档，可在各部门工作表中复核。"),
            ];
            doc.insert_block(docx::build_paragraph(&runs, None, None))?;
            let rows = [
                vec!["季度里程碑".into(), "状态".into()],
                vec!["产品研发".into(), "版本交付".into(), "已完成".into()],
                vec!["用户研究".into(), "访谈报告".into(), "已归档".into()],
            ];
            let mut table = docx::build_table(&rows, Some(&[2700, 2700, 2800]), Some("DCE6F2"));
            let header = table.child_mut("w", "tr").context("缺少表头")?;
            header.children.pop(); // build_table rectangularizes the short header row.
            let first = header
                .child_mut("w", "tc")
                .and_then(|c| c.child_mut("w", "tcPr"))
                .context("缺少样例表格的首个单元格")?;
            first.push(Element::word("gridSpan").with_attr("w:val", "2"));
            doc.insert_block(table)?;
            if matches!(kind, Screen::Wave(_) | Screen::Gate(_)) {
                wave3::review(&mut doc)?;
            }
            doc.write_new(&mut bytes)?;
        }
        Screen::Slides | Screen::Show => {
            let mut cover = SlideDraft::new(
                PageId(256),
                LayoutKind::Cover,
                "季度项目评审",
                "产品研发  ·  用户研究  ·  交付进度",
                "",
            );
            if matches!(kind, Screen::Wave(_)) {
                use wenlan_ooxml::pptx::{Geometry, WIDE};
                cover.objects[0].geometry =
                    Some(Geometry::fractions(WIDE, 0.07, 0.12, 0.86, 0.16)?);
                cover.objects[1].geometry =
                    Some(Geometry::fractions(WIDE, 0.07, 0.34, 0.86, 0.12)?);
            }
            if matches!(kind, Screen::Gate(gate::Screen::Workspace(_))) {
                use wenlan_ooxml::pptx::{Geometry, WIDE};
                cover.objects[0].geometry =
                    Some(Geometry::fractions(WIDE, 0.06, 0.015, 0.84, 0.11)?);
                cover.objects[1].geometry =
                    Some(Geometry::fractions(WIDE, 0.06, 0.89, 0.84, 0.08)?);
            }
            cover.notes = "先介绍本季交付目标，再进入预算与进度。".into();
            let [r, g, b] = COVER_BACKGROUND;
            cover.background = Some(format!("{r:02X}{g:02X}{b:02X}"));
            let next = SlideDraft::new(
                PageId(257),
                LayoutKind::Body,
                "交付进度",
                "本季度已完成四项主要里程碑。",
                "",
            );
            let mut deck = DeckBuilder::default();
            deck.slides = vec![cover, next];
            deck.write(&mut bytes)?;
            if matches!(kind, Screen::Wave(_)) {
                bytes = wave3::design(&bytes)?;
            }
        }
        Screen::Rtf => {
            bytes = concat!(
                r"{\rtf1\ansi Quarterly Review\par ",
                r"Project delivery and budget review\par ",
                "All four milestones were completed on schedule.}"
            )
            .as_bytes()
            .to_vec();
        }
        Screen::Thumbs | Screen::ThumbsEnd => {
            let sample = wenlan_app::pdf_view::demo_pdf()?;
            let cancel = AtomicBool::new(false);
            let pdf = wenlan_pdf::PdfDocument::open(
                std::io::Cursor::new(sample),
                Default::default(),
                &cancel,
            )?;
            let mut pages = pdf.edit_pages();
            for _ in 0..4 {
                pages.append(&pdf)?;
            }
            let tmp = tempfile::tempdir()?;
            let path = tmp.path().join("sample.pdf");
            pages.save_copy(&path, wenlan_pdf::pages::SignaturePolicy::Preserve, &cancel)?;
            bytes = fs::read(path)?;
        }
        _ => bail!("不适用的办公样例"),
    }
    Ok(bytes)
}
const JOURNAL: &str = "# 项目交付手记\n\n本次交付把文件校验、构建记录与阅读报告保存在同一个本地工作区。\n\n## 发布前检查\n\n- [x] 核对原件的 SHA-256 摘要\n- [ ] 复核离线发布包的校验记录\n\n## 重现构建\n\n~~~rust\nfn verify_build(path: &Path) -> Result<()> {\n    let manifest = path.join(\"Cargo.toml\");\n    check_locked(&manifest)?;\n    Ok(())\n}\n~~~\n\n完整的操作顺序见[本地发布手册][guide]。\n\n[guide]: ./发布验证记录.txt\n";
const RECORD: &str = "\u{feff}文澜桌面版 · 发布验证记录\r\n版本    0.6.0\r\n范围    本地工作区及文件中心\n\r\n时间       项目                 结果\r\n09:00     检查本地依赖缓存       通过\r\n09:05     核对构建清单           通过\n09:12     验证快照的字符编码     通过\r\n09:18     写入临时验证目录       通过\r\n09:24     检查中文文件名         通过\r\n09:31     核对标记与实际偏移     通过\r\n09:40     生成发布校验记录       通过\r\n\r\n记录人    文档工作组\r\n备注      保留原始编码、字节顺序标记和混合换行。\r\n";

impl Shell {
    pub(super) fn capture_start(&mut self, cap: &Capture) -> Result<Task<Msg>> {
        cap.trace("boot");
        let now = Instant::now();
        if !cap.measure {
            let disk = cap.sandbox.path().join("交付资料");
            fs::create_dir_all(&disk)?;
            let local = self.db_mut()?;
            local.select_root(&disk)?;
            let tree = local.tree()?;
            let home = if let Some(existing) = tree
                .iter()
                .find(|p| p.title == "桌面版交付" && p.parent.is_none())
            {
                existing.id
            } else {
                local.create_note(
                    "桌面版交付",
                    None,
                    "# 桌面版交付\n\n归档验证记录和交付手册。",
                )?
            };
            if !tree
                .iter()
                .any(|p| p.parent == Some(home) && p.title == "离线验证清单")
            {
                local.create_note(
                    "离线验证清单",
                    Some(home),
                    "- [x] 文件签名\n- [ ] 复核样张\n",
                )?;
            }
            if !tree.iter().any(|p| p.id == home && p.favorite) {
                local.favorite(home, true)?;
            }
            local.record_page_open(home)?;
            if cap.screens.contains(&Screen::Library) {
                for (kind, title) in [
                    ("spreadsheet", "交付进度"),
                    ("database", "访谈资料"),
                    ("presentation", "设计评审"),
                    ("board", "发布流程"),
                ] {
                    if !tree
                        .iter()
                        .any(|p| p.title == title && p.parent == Some(home))
                    {
                        local.create_page(kind, title, Some(home))?;
                    }
                }
            }
            if cap.screens.contains(&Screen::Files) {
                for (name, ext) in [
                    ("项目说明.docx", "docx"),
                    ("发布计划.xlsx", "xlsx"),
                    ("自动汇总.xlsm", "xlsm"),
                    ("交付评审.pptx", "pptx"),
                ] {
                    let path = disk.join(name);
                    if !path.exists() {
                        let data = if ext == "xlsm" {
                            // A macro-enabled workbook may contain no active VBA project.
                            use wenlan_ooxml::opc::{Package, Parts};
                            let workbook = files::blank_file("xlsx")?;
                            let mut package =
                                Package::open(std::io::Cursor::new(workbook), Default::default())?;
                            let part = "[Content_Types].xml";
                            let types = String::from_utf8(package.bytes(part)?)?;
                            let mut parts = Parts::new();
                            parts.put(part, types.replace(
                                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
                                "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
                            ).into_bytes())?;
                            let mut data = Vec::new();
                            package.rewrite(parts, &mut data)?;
                            data
                        } else {
                            files::blank_file(ext)?
                        };
                        local.save_as(&path, data.as_slice())?;
                    }
                }
            }
            if cap.screens.contains(&Screen::Office) {
                use wenlan_ooxml::docx::{Document, Element, paragraph};
                let target = disk.join(Screen::Office.sample().context("缺少预览样例名称")?);
                if !target.exists() {
                    let mut doc = Document::new();
                    doc.insert_block(paragraph("项目交接说明"))?;
                    doc.insert_block(paragraph(
                        "本文记录交付文件的位置、负责人，以及归档前需要核对的事项。",
                    ))?;
                    doc.insert_block(Element::word("p").with(
                        Element::word("r").with(Element::word("br").with_attr("w:type", "page")),
                    ))?;
                    doc.insert_block(paragraph("归档清单"))?;
                    let mut bytes = Vec::new();
                    doc.write_new(&mut bytes)?;
                    local.save_as(&target, bytes.as_slice())?;
                }
            }
            // Seed both renderers from the same documents so their Home scenes are comparable.
            let wave_documents = [
                Screen::Wave(Wave::Review),
                Screen::Wave(Wave::Analysis),
                Screen::Wave(Wave::Design),
            ];
            let fixtures = if cap.screens.iter().any(|s| matches!(s, Screen::Wave(_))) {
                &wave_documents[..]
            } else {
                &cap.screens[..]
            };
            for &kind in fixtures {
                if matches!(
                    kind.base(),
                    Screen::Excel
                        | Screen::Word
                        | Screen::Slides
                        | Screen::Show
                        | Screen::Legacy
                        | Screen::Rtf
                        | Screen::Thumbs
                        | Screen::ThumbsEnd
                ) {
                    let file = disk.join(kind.sample().context("缺少办公样例")?);
                    if !file.exists() {
                        let bytes = office_fixture(kind)?;
                        local.save_as(&file, bytes.as_slice())?;
                    }
                }
            }
            for kind in [Screen::Txt, Screen::Pdf, Screen::Markdown] {
                let target = disk.join(kind.sample().context("缺少样例名称")?);
                let file = if target.is_file() {
                    local.inspect(&target)?
                } else {
                    let data = match kind {
                        Screen::Txt => RECORD.as_bytes().to_vec(),
                        Screen::Pdf => wenlan_app::pdf_view::demo_pdf()?,
                        Screen::Markdown => JOURNAL.as_bytes().to_vec(),
                        _ => bail!("该视图没有文件样本"),
                    };
                    local.save_as(&target, data.as_slice())?
                };
                let mut binding = local.bind(&file.metadata)?;
                if cap.screens.contains(&Screen::Backups)
                    && kind == Screen::Txt
                    && local.backups()?.is_empty()
                {
                    local.save(&mut binding, format!("{RECORD}\r\n归档完成。").as_bytes())?;
                }
            }
            self.refresh()?;
        }
        if let Some(c) = &mut self.capture {
            c.fixtures_ms = now.elapsed().as_millis();
            c.stage = Instant::now();
        }
        cap.trace("fixtures ready");
        Ok(Task::batch([self.capture_open()?, Self::capture_timer()]))
    }
    fn capture_open(&mut self) -> Result<Task<Msg>> {
        self.interactions.menu = None;
        self.modal = None;
        let c = self.capture.as_ref().context("验收上下文已关闭")?;
        let path = if c.measure {
            c.open.clone()
        } else {
            c.screens[c.index]
                .sample()
                .map(|s| c.sandbox.path().join("交付资料").join(s))
        };
        let screen = c.screens[c.index];
        match (screen, path) {
            (Screen::Files, Some(directory)) => self.action(Act::SelectRoot(directory)),
            (_, Some(path)) => self.open_file(path, None),
            (Screen::Files, None) => self.action(Act::Nav(Nav::Folder)),
            (Screen::Settings, None) => self.action(Act::Nav(Nav::Settings)),
            (Screen::Backups, None) => self.action(Act::Nav(Nav::Backups)),
            (Screen::Library, None) => self.action(Act::Nav(Nav::Tree)),
            _ => self.select(0),
        }
    }
    pub(super) fn capture_timer() -> Task<Msg> {
        Task::perform(
            async { std::thread::sleep(Duration::from_millis(80)) },
            |()| Msg::CaptureReady,
        )
    }
    pub(super) fn capture_ready(&mut self) -> Result<Task<Msg>> {
        let Some(cap) = &self.capture else {
            return Ok(Task::none());
        };
        let body = match &self.tab().body {
            Body::Home => "home",
            Body::Pdf(_) => "pdf",
            Body::Writing(w) if w.is_markdown() => "markdown",
            Body::Writing(_) => "txt",
            Body::Office(_) => "office",
        };
        let details = format!(
            "target={:?} window={:?} active={} body={} storage={} recent={} pages={} frame={} bitmap={} PDF={} region={:?} notice={}",
            cap.screens[cap.index.min(cap.screens.len() - 1)],
            self.window,
            self.active,
            body,
            self.local.is_some(),
            self.recent.len(),
            self.pages.len(),
            self.frame.is_some(),
            self.bitmap.is_some(),
            matches!(&self.tab().body,Body::Pdf(p) if p.loaded()),
            self.region,
            self.notice
        );
        cap.trace(&details);
        if cap.waiting {
            return Ok(Task::none());
        }
        let screen = cap.screens[cap.index];
        let Some(win) = self.window else {
            return Ok(Self::capture_timer());
        };
        let ready = match (&self.tab().body, screen.base()) {
            (Body::Home, Screen::Files) => {
                self.nav == Nav::Folder
                    && self.local.is_some()
                    && (cap.measure || !self.entries.is_empty())
            }
            (Body::Home, Screen::Library) => {
                self.nav == Nav::Tree
                    && self.local.is_some()
                    && (cap.measure || !self.pages.is_empty())
            }
            (Body::Home, Screen::Home) => {
                self.local.is_some()
                    && (cap.measure || (self.recent.len() >= 3 && self.pages.len() >= 2))
            }
            (Body::Home, Screen::Backups) => self.nav == Nav::Backups && !self.backups.is_empty(),
            (Body::Home, Screen::Settings) => self.nav == Nav::Settings,
            (
                Body::Writing(w),
                Screen::Markdown
                | Screen::Theme
                | Screen::Insert
                | Screen::Language
                | Screen::Menu
                | Screen::Close,
            ) => w.is_markdown() && self.frame.is_some(),
            (
                Body::Office(p),
                Screen::Office
                | Screen::Excel
                | Screen::Word
                | Screen::Slides
                | Screen::Show
                | Screen::Legacy
                | Screen::Rtf,
            ) => p.page_count() > 0 && (!cap.prepared || screen != Screen::Show || p.presenting()),
            (Body::Writing(w), Screen::Txt) => !w.is_markdown() && self.frame.is_some(),
            (Body::Pdf(p), Screen::Pdf | Screen::PdfNotes | Screen::PdfPages | Screen::Thumbs) => {
                p.loaded()
            }
            (Body::Pdf(p), Screen::ThumbsEnd) => {
                p.loaded()
                    && (!cap.prepared
                        || (p.visible_page() == p.page_count()
                            && p.thumbnail_loaded(p.page_count().saturating_sub(1))))
            }
            _ => false,
        };
        if !ready {
            if cap.stage.elapsed() > Duration::from_secs(55) {
                fs::write(
                    cap.folder.join(format!("{}.error.txt", screen.name())),
                    format!("等待视图超时：{details}"),
                )?;
                return Ok(iced::exit());
            }
            return Ok(Self::capture_timer());
        }
        // Give the freshly uploaded page texture or writing primitive a complete frame.
        if !cap.measure && !cap.prepared {
            if screen == Screen::Markdown
                && let Some(w) = self.writer()
            {
                let position = JOURNAL.find("let manifest").context("缺少代码样例")?;
                w.jump_source_byte(position)?;
                w.scroll(-100);
                self.reframe()?;
            }
            let action = match screen {
                Screen::Wave(w) => self.prepare_wave(w)?,
                Screen::Gate(g) => self.prepare_gate(g)?,
                Screen::Excel => {
                    use wenlan_app::office::{Message as O, SheetEvent as S};
                    let _ = self.office_action(self.active, O::Sheet(S::Select((1, 3), false)))?;
                    self.office_action(self.active, O::Sheet(S::Select((4, 3), true)))?
                }
                Screen::Word => {
                    use wenlan_app::office::{Message as O, WordEvent, word_edit::Target};
                    self.office_action(
                        self.active,
                        O::Word(WordEvent::Choose(Target {
                            block: 2,
                            cell: None,
                        })),
                    )?
                }
                Screen::ThumbsEnd => {
                    let Body::Pdf(pdf) = &self.tab().body else {
                        bail!("PDF 尚未就绪")
                    };
                    let last = pdf.page_count().saturating_sub(1);
                    Task::batch([
                        self.dispatch(Msg::Pdf(self.active, PdfMessage::Goto(last)))?,
                        iced::widget::operation::snap_to_end("wenlan-pdf-thumbnails"),
                    ])
                }
                Screen::Slides => self.office_action(
                    self.active,
                    wenlan_app::office::Message::Slide(wenlan_app::office::SlideEvent::Select(
                        Some(wenlan_ooxml::pptx::ObjectId(2)),
                    )),
                )?,
                Screen::Show => self.office_action(
                    self.active,
                    wenlan_app::office::Message::Slide(wenlan_app::office::SlideEvent::Cmd(
                        wenlan_app::office::SlideCmd::Show(true),
                    )),
                )?,
                Screen::Theme => self.action(Act::EditorTab(2))?,
                Screen::Insert => self.action(Act::EditorTab(1))?,
                Screen::Language => {
                    if let Some(w) = self.writer() {
                        w.jump_source_byte(0)?;
                        for _ in 0..2 {
                            w.update(WritingMsg::InsertBlock(InsertBlock::Code))?;
                        }
                        w.update(WritingMsg::LanguagePicker)?;
                        w.scroll(-100);
                    }
                    self.reframe()?;
                    self.action(Act::EditorTab(1))?
                }
                Screen::PdfNotes => {
                    self.dispatch(Msg::Pdf(self.active, PdfMessage::Tab(PdfTab::Annotate)))?
                }
                Screen::PdfPages => {
                    self.dispatch(Msg::Pdf(self.active, PdfMessage::Tab(PdfTab::Organize)))?
                }
                Screen::Menu => {
                    let _ = self.action(Act::EditorTab(0))?;
                    self.mouse = Some(Point::new(self.width * 0.42, self.height * 0.31));
                    let _ = self.context_event(context::Event::Open(context::Target::Editor(
                        self.active,
                    )))?;
                    self.context_event(context::Event::Branch(Some(context::Group::Insert)))?
                }
                Screen::Close => {
                    if let Some(w) = self.writer() {
                        let _ = w.update(WritingMsg::Paste("（待复核）".into()))?;
                    }
                    self.request_close(self.active)?
                }
                _ => Task::none(),
            };
            if let Some(c) = &mut self.capture {
                c.prepared = true;
            }
            if matches!(
                screen,
                Screen::Wave(Wave::Dark | Wave::Warm | Wave::Software)
            ) {
                if let Some(c) = &mut self.capture {
                    c.waiting = true;
                }
                return Ok(Task::batch([
                    action,
                    window::screenshot(win).map(|s| Msg::Shot(s, None)),
                ]));
            }
            return Ok(Task::batch([action, Self::capture_timer()]));
        }
        if screen == Screen::Gate(gate::Screen::Narrow) {
            anyhow::ensure!(
                cap.stage.elapsed() < Duration::from_secs(12),
                "窄窗菜单未能稳定显示"
            );
            if !self.narrow_review() {
                return Ok(Self::capture_timer());
            }
            if matches!(&self.tab().body,Body::Office(p) if p.ribbon.menu!=Some(wenlan_app::office::RibbonMenu::ReviewMore))
            {
                let job = self.office_action(
                    self.active,
                    wenlan_app::office::Message::Ribbon(wenlan_app::office::RibbonEvent::Open(
                        wenlan_app::office::RibbonMenu::ReviewMore,
                    )),
                )?;
                return Ok(Task::batch([job, Self::capture_timer()]));
            }
        }
        if matches!(screen, Screen::Gate(gate::Screen::Bench)) && self.gate_measure(win)? {
            return Ok(Task::none());
        }
        let cap = self.capture.as_ref().context("验收上下文已关闭")?;
        if !cap.measure
            && (self.desktop.now < self.desktop.until
                || screen == Screen::Backups
                    && self
                        .backups
                        .iter()
                        .any(|b| !self.center_state.integrity.contains_key(&(b.id, b.digest)))
                    && cap.stage.elapsed() < Duration::from_secs(5))
        {
            return Ok(Self::capture_timer());
        }
        self.capture.as_mut().expect("active capture").waiting = true;
        if let Some(c) = &self.capture {
            c.trace("screenshot requested");
        }
        Ok(if screen == Screen::Show {
            window::monitor_size(win)
                .then(move |size| window::screenshot(win).map(move |s| Msg::Shot(s, size)))
        } else {
            window::screenshot(win).map(|s| Msg::Shot(s, None))
        })
    }
    pub(super) fn capture_frame(
        &mut self,
        shot: window::Screenshot,
        monitor: Option<iced::Size>,
    ) -> Result<Task<Msg>> {
        let Some(c) = &mut self.capture else {
            return Ok(Task::none());
        };
        if c.screens[c.index] == Screen::Gate(gate::Screen::Bench)
            && let Some(task) = gate::feedback(c, &shot, self.window)?
        {
            return Ok(task);
        }
        if c.screens[c.index] == Screen::Show {
            let expected = monitor.context("无法取得放映显示器尺寸")?;
            // The software compositor may resize its buffer before painting the new scene.
            // Sample the blank portion of the sample slide; the old editor also has a valid size.
            let (w, h) = (shot.size.width as usize, shot.size.height as usize);
            let slide_width = w.min(h * 16 / 9);
            let sample_y = h / 2 + (h.min(w * 9 / 16)) / 3;
            let painted = [w / 2, w / 2 + slide_width / 3].into_iter().all(|x| {
                let at = (sample_y * w + x) * 4;
                shot.rgba.get(at..at + 3).is_some_and(|px| {
                    px.iter()
                        .zip(COVER_BACKGROUND)
                        .all(|(&v, c)| v.abs_diff(c) <= 3)
                })
            });
            if !painted
                || (expected.width * shot.scale_factor - shot.size.width as f32).abs() > 1.
                || (expected.height * shot.scale_factor - shot.size.height as f32).abs() > 1.
            {
                anyhow::ensure!(
                    c.stage.elapsed() < Duration::from_secs(50),
                    "显示器尚未呈现完整放映画面"
                );
                c.waiting = false;
                return Ok(Self::capture_timer());
            }
        }
        if let Screen::Wave(w) = c.screens[c.index]
            && let Some(theme) = w.theme()
        {
            let bg = theme
                .model()
                .color(wenlan_model::drawing::ColorToken::AppShell);
            if !shot
                .rgba
                .chunks_exact(4)
                .step_by(29)
                .any(|p| p[..3] == [bg.r, bg.g, bg.b])
            {
                anyhow::ensure!(
                    c.stage.elapsed() < Duration::from_secs(15),
                    "窗口尚未呈现目标主题"
                );
                c.waiting = false;
                return Ok(Self::capture_timer());
            }
        }
        // Screenshot readback can precede the final glyph upload when an editor tab opens.
        // Compare two actual caption frames after the desktop entrance animation has settled.
        if matches!(
            c.screens[c.index],
            Screen::Wave(
                Wave::Review | Wave::Analysis | Wave::Design | Wave::Toolkit | Wave::Shortcuts
            ) | Screen::Gate(
                gate::Screen::Workspace(_)
                    | gate::Screen::Wide
                    | gate::Screen::Narrow
                    | gate::Screen::Palette
                    | gate::Screen::Spotlight
            )
        ) {
            let stable_height = if matches!(c.screens[c.index], Screen::Gate(_)) {
                156.
            } else {
                platform::CAPTION_HEIGHT as f32
            };
            let rows = ((stable_height * shot.scale_factor).ceil() as usize)
                .min(shot.size.height as usize);
            let caption = &shot.rgba[..rows * shot.size.width as usize * 4];
            if c.last_caption.as_deref() != Some(caption) {
                anyhow::ensure!(
                    c.stage.elapsed() < Duration::from_secs(15),
                    "窗口标题栏未稳定"
                );
                c.last_caption = Some(caption.to_vec());
                c.waiting = false;
                return Ok(Self::capture_timer());
            }
        }
        let switch = c
            .theme_switch
            .take()
            .map(|(t, dispatch)| (t.elapsed().as_secs_f64() * 1000., dispatch));
        c.trace("screenshot received");
        let observed = c.started.elapsed().as_millis();
        let stage_ms = c.stage.elapsed().as_millis();
        let name = c.screens[c.index].name();
        anyhow::ensure!(
            shot.size.width > 0
                && shot.size.height > 0
                && shot.rgba.len() == shot.size.width as usize * shot.size.height as usize * 4,
            "截图像素数不符"
        );
        if !c.measure {
            let mut output = tempfile::NamedTempFile::new_in(&c.folder)?;
            {
                let mut encoder = png::Encoder::new(
                    BufWriter::new(output.as_file_mut()),
                    shot.size.width,
                    shot.size.height,
                );
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder.write_header()?;
                writer.write_image_data(&shot.rgba)?;
                writer.finish()?;
            }
            output.persist(c.folder.join(format!("{name}.png")))?;
        }
        let data = serde_json::json!({"screen":name,"pid":std::process::id(),"width":shot.size.width,"height":shot.size.height,"scale_factor":shot.scale_factor,
            "observed_frame_ms":observed,"fixture_setup_ms":c.fixtures_ms,"view_load_to_observed_frame_ms":stage_ms,"method":"iced window screenshot of rendered frame",
            "theme_switch_to_captured_frame_ms":switch.map(|s|s.0),"theme_dispatch_ms":switch.map(|s|s.1),"renderer":match c.render_backend.load(std::sync::atomic::Ordering::Relaxed){1=>Some("wgpu".into()),2=>Some("tiny-skia".into()),_=>std::env::var("ICED_BACKEND").ok()},"working_set_sample_hold_ms":c.hold_ms,"capture_without_fixtures":c.measure});
        let mut mark = tempfile::NamedTempFile::new_in(&c.folder)?;
        serde_json::to_writer_pretty(&mut mark, &data)?;
        mark.persist(c.folder.join(format!("{name}.json")))?;
        c.index += 1;
        if c.index == c.screens.len() {
            let delay = c.hold_ms;
            return Ok(if delay == 0 {
                iced::exit()
            } else {
                Task::perform(
                    async move { std::thread::sleep(Duration::from_millis(delay)) },
                    |()| Msg::Exit,
                )
            });
        }
        c.stage = Instant::now();
        c.waiting = false;
        c.prepared = false;
        c.last_caption = None;
        Ok(Task::batch([self.capture_open()?, Self::capture_timer()]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_launch_never_creates_a_capture_profile() {
        let launch = Launch::parse(["--desktop-worker", "--software"].map(Into::into)).unwrap();
        assert!(launch.software && launch.capture.is_none() && launch.open.is_none());
        assert_eq!(launch.profile, Local::profile_path());
    }
    #[test]
    fn capture_boot_reopens_its_own_three_real_files_without_duplicating_notes() -> Result<()> {
        let output = tempfile::tempdir()?;
        let cfg = Launch::parse([OsString::from("--capture-step6"), output.path().into()])?;
        let (mut shell, _) = Shell::boot(&cfg.profile, cfg.clone());
        assert!(shell.notice.is_empty(), "{}", shell.notice);
        let pages = shell.pages.len();
        assert!(pages >= 2);
        assert_eq!(shell.recent.len(), 3);
        let _ = shell.capture_start(cfg.capture.as_ref().unwrap())?;
        assert_eq!(shell.recent.len(), 3);
        assert_eq!(shell.pages.len(), pages);
        Ok(())
    }
    #[test]
    fn capture_uses_isolated_profile_and_rejects_unknown_screens() {
        let output = tempfile::tempdir().unwrap();
        let args = [
            OsString::from("--capture-step6"),
            output.path().into(),
            OsString::from("--capture-screen"),
            OsString::from("markdown"),
        ];
        let config = Launch::parse(args).unwrap();
        let c = config.capture.unwrap();
        assert_eq!(c.screens, vec![Screen::Markdown]);
        assert!(config.profile.starts_with(c.sandbox.path()));
        assert!(Launch::parse(["--capture-screen", "other"].map(Into::into)).is_err());
    }
    #[test]
    fn supplementary_channels_show_disk_formats_and_library_kinds_in_their_own_trees() -> Result<()>
    {
        let folder = tempfile::tempdir()?;
        for screen in ["files", "library"] {
            let config = Launch::parse([
                OsString::from("--capture-step6"),
                folder.path().into(),
                OsString::from("--capture-screen"),
                OsString::from(screen),
            ])?;
            let (shell, _) = Shell::boot(&config.profile, config.clone());
            assert!(shell.notice.is_empty(), "{}", shell.notice);
            if screen == "files" {
                assert_eq!(shell.nav, Nav::Folder);
                let extensions: std::collections::BTreeSet<_> = shell
                    .entries
                    .iter()
                    .filter_map(|entry| entry.path.extension()?.to_str())
                    .collect();
                assert_eq!(
                    extensions,
                    ["docx", "md", "pdf", "pptx", "txt", "xlsm", "xlsx"].into()
                );
            } else {
                assert_eq!(shell.nav, Nav::Tree);
                let kinds: std::collections::BTreeSet<_> =
                    shell.pages.iter().map(|page| page.kind.as_str()).collect();
                assert_eq!(
                    kinds,
                    [
                        "board",
                        "database",
                        "document",
                        "presentation",
                        "spreadsheet"
                    ]
                    .into()
                );
            }
        }
        Ok(())
    }
}
