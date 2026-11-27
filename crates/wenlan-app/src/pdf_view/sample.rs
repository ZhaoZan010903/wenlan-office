//! Local, reproducible PDF for the capture run and integration tests.
use std::{
    fs, io,
    sync::atomic::{AtomicBool, AtomicU64},
};
use wenlan_doc::{
    display::{rect_path, shaped_text},
    output::{self, Bookmark, ExportOptions, Page},
    shaping::{Shaper, TextStyle},
};
use wenlan_model::drawing::{
    ColorToken as T, DisplayList, DrawCommand, DrawItem, Paint, PaintedPath, Rect, Theme,
};
use wenlan_pdf::{Limits, PdfDocument, Point, pages::SignaturePolicy};
fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}
fn fill(d: &mut DisplayList, r: Rect, t: T) {
    d.items.push(DrawItem {
        anchor: None,
        command: DrawCommand::Path(PaintedPath {
            path: rect_path(r),
            fill: Some(Paint::Theme(t)),
            stroke: None,
        }),
    });
}
fn line(
    d: &mut DisplayList,
    s: &mut Shaper,
    y: f64,
    text: &str,
    size: f64,
    token: T,
    bold: bool,
) -> io::Result<()> {
    shaped_text(
        d,
        s,
        text,
        &TextStyle {
            size_pt: size,
            bold,
            paint: Paint::Theme(token),
            ..Default::default()
        },
        rect(44., y, 452., 43.),
        None,
    )
    .map(|_| ())
}
pub fn demo_pdf() -> io::Result<Vec<u8>> {
    let folder = tempfile::tempdir()?;
    let src = folder.path().join("source.pdf");
    let out = folder.path().join("review.pdf");
    let flag = AtomicBool::new(false);
    let mut sh = Shaper::new();
    let mut pages = vec![];
    for i in 0..2 {
        let mut d = DisplayList {
            page: rect(0., 0., 540., 655.),
            items: vec![],
        };
        fill(&mut d, rect(44., 43., 35., 3.), T::Primary);
        line(
            &mut d,
            &mut sh,
            60.,
            "WENLAN   /   PRODUCT RESEARCH",
            9.,
            T::Primary,
            true,
        )?;
        line(
            &mut d,
            &mut sh,
            87.,
            if i == 0 {
                "文澜桌面体验研究"
            } else {
                "访谈记录与后续验证"
            },
            25.,
            T::Text,
            true,
        )?;
        line(
            &mut d,
            &mut sh,
            130.,
            if i == 0 {
                "设计评审摘要     ·     2026 年 11 月"
            } else {
                "附录 A     ·     研究方法"
            },
            11.,
            T::SecondaryText,
            false,
        )?;
        fill(&mut d, rect(44., 162., 452., 0.8), T::Border);
        for (n, (head, body)) in (if i == 0 {
            [
                (
                    "01    核心发现",
                    "编辑者需要在阅读与批注之间保留当前上下文。",
                ),
                (
                    "02    工作流",
                    "选取重点文字，添加批注，再将评审结果另存为独立副本。",
                ),
                (
                    "03    验证范围",
                    "文字层、页面方向与批注位置均可在本地完成复核。",
                ),
            ]
        } else {
            [
                (
                    "01    观察方法",
                    "记录阅读页序与标注位置，用文稿回读检验结果。",
                ),
                (
                    "02    输入方式",
                    "以鼠标拖选文字，并使用中文输入法录入便签。",
                ),
                (
                    "03    归档约定",
                    "保留原件，保存已批注的定稿并核对来源摘要。",
                ),
            ]
        })
        .into_iter()
        .enumerate()
        {
            let y = 187. + n as f64 * 81.;
            line(&mut d, &mut sh, y, head, 15., T::Text, true)?;
            line(&mut d, &mut sh, y + 28., body, 11., T::Text, false)?;
        }
        fill(&mut d, rect(44., 465., 452., 62.), T::Selected);
        line(&mut d, &mut sh, 477., "  评审结论", 12., T::Primary, true)?;
        line(
            &mut d,
            &mut sh,
            498.,
            "  原件与批注副本分别存档，保留完整的阅读记录。",
            10.,
            T::ImportantText,
            false,
        )?;
        fill(&mut d, rect(44., 598., 452., 0.7), T::Border);
        line(
            &mut d,
            &mut sh,
            608.,
            &format!(
                "文澜研究档案    /    REVIEW                                        {}  /  2",
                i + 1
            ),
            8.,
            T::SecondaryText,
            false,
        )?;
        pages.push(Page {
            display: d,
            links: vec![],
        });
    }
    let marks = vec![
        Bookmark {
            title: "核心发现".into(),
            page: 0,
            x: 44.,
            y: 187.,
        },
        Bookmark {
            title: "附录 · 访谈记录".into(),
            page: 1,
            x: 44.,
            y: 87.,
        },
    ];
    output::export(
        &pages,
        sh.fonts(),
        &marks,
        &ExportOptions::new(1),
        &AtomicU64::new(1),
        &flag,
        &src,
    )?;
    let pdf = PdfDocument::open(fs::File::open(src)?, Limits::default(), &flag)?;
    let mut edit = pdf.edit_pages();
    let layer = pdf.text_layer(0, &flag)?;
    if let Some(hit) = layer.find("阅读与批注", &flag)?.first() {
        edit.add_highlight(
            0,
            &hit.quads,
            Theme::corporate_clean_light().color(T::Warning),
        )?;
    }
    edit.add_note(0, Point { x: 468., y: 426. }, "请核对评审页序与原始批注。")?;
    edit.save_copy(&out, SignaturePolicy::Preserve, &flag)?;
    fs::read(out)
}
