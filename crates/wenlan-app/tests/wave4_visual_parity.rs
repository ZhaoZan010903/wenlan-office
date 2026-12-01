//! Three-suite (Word / Excel / PPT) LibreOffice 26.8.3 vs WenLan Office visual parity harness.
//! Run explicitly via:
//!   cargo test -p wenlan-app --test wave4_visual_parity -- --ignored --nocapture
use image::{Rgba as Px, RgbaImage};
use std::{
    env,
    fs::{self, File},
    io::{self, Cursor},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Instant,
};
use wenlan_app::office::Preview;
use wenlan_calc::{
    Rect as CellRect, Scalar,
    style::{Border, CellStyle, Horizontal, NumberFormat, Side},
};
use wenlan_model::{files::FileFormat, id::SheetId};
use wenlan_ooxml::{
    opc::{Package, Parts},
    xlsx::{Cell, Spreadsheet, Worksheet, Xf},
};
use wenlan_pdf::{
    PdfDocument,
    tiles::{PixelRect, TileRenderer},
};

fn build_dirty_finance_xlsx() -> io::Result<Vec<u8>> {
    let mut sheet = Worksheet::new(
        SheetId::from_u128(9).unwrap(),
        "季度财务决算",
        "xl/worksheets/sheet1.xml",
    );
    let mut book = Spreadsheet::new(sheet.clone());
    // Style 1: dark navy banner bold white centered
    let mut title_xf = Xf::new(CellStyle {
        bold: Some(true),
        horizontal: Some(Horizontal::Center),
        fill: Some([15, 23, 42]),
        color: Some([255, 255, 255]),
        ..Default::default()
    });
    title_xf.format_code = None;
    let s_title = book.styles.len();
    book.styles.push(title_xf);

    // Style 2: header tint blue + bold + bottom border
    let mut hdr_borders = std::collections::BTreeMap::new();
    hdr_borders.insert(Side::Bottom, Border::Medium);
    let hdr_xf = Xf::new(CellStyle {
        bold: Some(true),
        horizontal: Some(Horizontal::Center),
        fill: Some([219, 234, 254]),
        color: Some([30, 64, 175]),
        borders: Some(hdr_borders),
        ..Default::default()
    });
    let s_hdr = book.styles.len();
    book.styles.push(hdr_xf);

    // Style 3: currency CNY
    let cur_xf = Xf::new(CellStyle {
        horizontal: Some(Horizontal::Right),
        number: Some(NumberFormat::Currency),
        ..Default::default()
    });
    let s_cur = book.styles.len();
    book.styles.push(cur_xf);

    // Style 4: percent
    let pct_xf = Xf::new(CellStyle {
        horizontal: Some(Horizontal::Right),
        number: Some(NumberFormat::Percent),
        ..Default::default()
    });
    let s_pct = book.styles.len();
    book.styles.push(pct_xf);

    // Style 5: summary row bold soft green fill
    let mut sum_borders = std::collections::BTreeMap::new();
    sum_borders.insert(Side::Top, Border::Thin);
    sum_borders.insert(Side::Bottom, Border::Double);
    let sum_xf = Xf::new(CellStyle {
        bold: Some(true),
        horizontal: Some(Horizontal::Right),
        fill: Some([209, 250, 229]),
        color: Some([6, 95, 70]),
        number: Some(NumberFormat::Currency),
        borders: Some(sum_borders),
        ..Default::default()
    });
    let s_sum = book.styles.len();
    book.styles.push(sum_xf);

    let set_styled = |s: &mut Worksheet, addr: &str, mut c: Cell, style: usize| -> io::Result<()> {
        c.style = style;
        s.set(addr, c)
    };

    sheet.merges.push(CellRect::new(0, 0, 0, 4).unwrap());
    set_styled(
        &mut sheet,
        "A1",
        Cell::new(Scalar::Text("2026 Q3 部门预算执行与差异分析表".into())),
        s_title,
    )?;
    for (addr, label) in [
        ("A2", "部门名称"),
        ("B2", "季度预算 (¥)"),
        ("C2", "实际支出 (¥)"),
        ("D2", "结余金额 (¥)"),
        ("E2", "执行率"),
    ] {
        set_styled(
            &mut sheet,
            addr,
            Cell::new(Scalar::Text(label.into())),
            s_hdr,
        )?;
    }

    let rows = [
        ("核心研发部", 480_000.0, 442_500.0),
        ("政企交付部", 320_000.0, 298_400.0),
        ("质量保障部", 165_000.0, 151_200.0),
        ("市场与生态", 240_000.0, 255_800.0),
        ("客户成功部", 190_000.0, 174_600.0),
    ];
    for (i, (dept, budget, actual)) in rows.iter().enumerate() {
        let r = i + 3;
        sheet.set(&format!("A{r}"), Cell::new(Scalar::Text((*dept).into())))?;
        set_styled(
            &mut sheet,
            &format!("B{r}"),
            Cell::new(Scalar::Number(*budget)),
            s_cur,
        )?;
        set_styled(
            &mut sheet,
            &format!("C{r}"),
            Cell::new(Scalar::Number(*actual)),
            s_cur,
        )?;
        set_styled(
            &mut sheet,
            &format!("D{r}"),
            Cell::formula(&format!("=B{r}-C{r}"), Scalar::Number(budget - actual)),
            s_cur,
        )?;
        set_styled(
            &mut sheet,
            &format!("E{r}"),
            Cell::formula(&format!("=C{r}/B{r}"), Scalar::Number(actual / budget)),
            s_pct,
        )?;
    }

    set_styled(
        &mut sheet,
        "A8",
        Cell::new(Scalar::Text("全公司合计".into())),
        s_hdr,
    )?;
    set_styled(
        &mut sheet,
        "B8",
        Cell::formula("=SUM(B3:B7)", Scalar::Number(1_395_000.0)),
        s_sum,
    )?;
    set_styled(
        &mut sheet,
        "C8",
        Cell::formula("=SUM(C3:C7)", Scalar::Number(1_322_500.0)),
        s_sum,
    )?;
    set_styled(
        &mut sheet,
        "D8",
        Cell::formula("=SUM(D3:D7)", Scalar::Number(72_500.0)),
        s_sum,
    )?;
    set_styled(
        &mut sheet,
        "E8",
        Cell::formula("=C8/B8", Scalar::Number(1_322_500.0 / 1_395_000.0)),
        s_pct,
    )?;

    book.sheets[0] = sheet;
    let mut base = Vec::new();
    book.write(&mut base)?;

    // Also attach a real xl/theme/theme1.xml so LibreOffice & WenLan share identical theme slots
    let mut pkg = Package::open(Cursor::new(&base), Default::default())?;
    let mut parts = Parts::new();
    parts.content_type(
        "xl/theme/theme1.xml",
        "application/vnd.openxmlformats-officedocument.theme+xml",
    )?;
    parts.rel(
        "xl/workbook.xml",
        "rIdTheme1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
        "xl/theme/theme1.xml",
    )?;
    let theme_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="WenLanFinance">
  <a:themeElements>
    <a:clrScheme name="WenLanFinance">
      <a:dk1><a:srgbClr val="0F172A"/></a:dk1>
      <a:lt1><a:srgbClr val="FFFFFF"/></a:lt1>
      <a:dk2><a:srgbClr val="334155"/></a:dk2>
      <a:lt2><a:srgbClr val="F1F5F9"/></a:lt2>
      <a:accent1><a:srgbClr val="1E40AF"/></a:accent1>
      <a:accent2><a:srgbClr val="1E6146"/></a:accent2>
      <a:accent3><a:srgbClr val="B54A2E"/></a:accent3>
      <a:accent4><a:srgbClr val="593E8A"/></a:accent4>
      <a:accent5><a:srgbClr val="49535E"/></a:accent5>
      <a:accent6><a:srgbClr val="3B82F6"/></a:accent6>
      <a:hlink><a:srgbClr val="1D4ED8"/></a:hlink>
      <a:folHlink><a:srgbClr val="6D28D9"/></a:folHlink>
    </a:clrScheme>
    <a:fontScheme name="Office">
      <a:majorFont><a:latin typeface="Microsoft YaHei"/><a:ea typeface="Microsoft YaHei"/><a:cs typeface=""/></a:majorFont>
      <a:minorFont><a:latin typeface="Microsoft YaHei"/><a:ea typeface="Microsoft YaHei"/><a:cs typeface=""/></a:minorFont>
    </a:fontScheme>
    <a:fmtScheme name="Office">
      <a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst>
      <a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst>
      <a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>
      <a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst>
    </a:fmtScheme>
  </a:themeElements>
</a:theme>"#;
    parts.put("xl/theme/theme1.xml", theme_xml.as_bytes().to_vec())?;
    let mut out = Vec::new();
    pkg.rewrite(parts, &mut out)?;
    Ok(out)
}

fn render_pdf_page(pdf_path: &Path, page: usize, scale: f64) -> io::Result<(RgbaImage, usize)> {
    let cancel = AtomicBool::new(false);
    let doc = PdfDocument::open(File::open(pdf_path)?, Default::default(), &cancel)?;
    let pages = doc.pages().len();
    let mut renderer = TileRenderer::default();
    let tile = renderer.render(
        &doc,
        page,
        scale,
        0,
        PixelRect {
            x: 0,
            y: 0,
            width: 4096,
            height: 4096,
        },
        &cancel,
    )?;
    let img = RgbaImage::from_raw(tile.rect.width, tile.rect.height, tile.rgba.to_vec())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "invalid RGBA tile buffer"))?;
    Ok((img, pages))
}

fn non_white_ratio(img: &RgbaImage) -> f64 {
    let total = (img.width() as u64 * img.height() as u64).max(1);
    let ink = img
        .pixels()
        .filter(|p| p[0] < 245 || p[1] < 245 || p[2] < 245)
        .count() as u64;
    (ink as f64 / total as f64) * 100.0
}

fn compose_side_by_side(left: &RgbaImage, right: &RgbaImage) -> RgbaImage {
    let gap = 16u32;
    let pad = 16u32;
    let w = pad + left.width() + gap + right.width() + pad;
    let h = pad + left.height().max(right.height()) + pad;
    let mut canvas = RgbaImage::from_pixel(w, h, Px([226, 232, 240, 255]));
    // Copy left (LibreOffice 26.8.3)
    for y in 0..left.height() {
        for x in 0..left.width() {
            canvas.put_pixel(pad + x, pad + y, *left.get_pixel(x, y));
        }
    }
    // Center divider stripe
    let div_x = pad + left.width() + gap / 2;
    for y in pad..(h - pad) {
        for dx in 0..2 {
            canvas.put_pixel(div_x + dx, y, Px([100, 116, 139, 255]));
        }
    }
    // Copy right (WenLan Office Wave 4)
    let rx = pad + left.width() + gap;
    for y in 0..right.height() {
        for x in 0..right.width() {
            canvas.put_pixel(rx + x, pad + y, *right.get_pixel(x, y));
        }
    }
    canvas
}

#[test]
#[ignore = "Generates Wave 4 three-suite LibreOffice vs WenLan side-by-side visual parity artifacts"]
fn generate_three_suite_visual_parity() -> io::Result<()> {
    let root = env::var_os("WENLAN_WAVE4_PARITY_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"target\acceptance\step9-wave4\visual-diff"));
    let corpus_dir = root.join("corpus");
    let wenlan_pdf_dir = root.join("wenlan-pdf");
    let lo_ref_dir = root.join("lo-ref");
    let side_dir = root.join("side-by-side");
    for d in [&corpus_dir, &wenlan_pdf_dir, &lo_ref_dir, &side_dir] {
        fs::create_dir_all(d)?;
    }

    // 1. Write dirty-finance-w4.xlsx into corpus
    let finance_path = corpus_dir.join("dirty-finance-w4.xlsx");
    fs::write(&finance_path, build_dirty_finance_xlsx()?)?;

    // If only preparing corpus before calling LibreOffice, return cleanly
    if env::var_os("WENLAN_WAVE4_ONLY_CORPUS").is_some() {
        eprintln!("Corpus prepared: {}", finance_path.display());
        return Ok(());
    }

    let office10 = Path::new(r"D:\Project\REA\.toolchains\office10-samples");
    let mut targets: Vec<(String, FileFormat, PathBuf)> =
        vec![("dirty-finance-w4".into(), FileFormat::Xlsx, finance_path)];
    let dirty_ppt = corpus_dir.join("dirty-commercial-w4c.pptx");
    if dirty_ppt.exists() {
        targets.push(("dirty-commercial-w4c".into(), FileFormat::Pptx, dirty_ppt));
    }
    for (name, fmt) in [
        ("01-文字排版与原生公式.docx", FileFormat::Docx),
        ("04-文档比较对照表.docx", FileFormat::Docx),
        ("05-远端单元格与分页.xlsx", FileFormat::Xlsx),
        ("06-字符混排与母版.pptx", FileFormat::Pptx),
    ] {
        let p = office10.join(name);
        if p.exists() {
            let stem = Path::new(name)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            targets.push((stem, fmt, p));
        }
    }

    let cancel = AtomicBool::new(false);
    let mut rows = Vec::new();
    for (stem, fmt, path) in &targets {
        let bytes = fs::read(path)?;
        let t0 = Instant::now();
        let preview = Preview::desktop(*fmt, Cursor::new(&bytes))?;
        let wenlan_pdf = wenlan_pdf_dir.join(format!("{stem}.pdf"));
        preview.export_pdf(&wenlan_pdf, &cancel)?;
        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let lo_pdf = lo_ref_dir.join(format!("{stem}.pdf"));
        let mut pages_compared = Vec::new();
        if lo_pdf.exists() {
            let (_, wl_pages) = render_pdf_page(&wenlan_pdf, 0, 1.5)?;
            let (_, lo_pages) = render_pdf_page(&lo_pdf, 0, 1.5)?;
            let max_pages = wl_pages.min(lo_pages).min(2);
            for p in 0..max_pages {
                let (lo_img, _) = render_pdf_page(&lo_pdf, p, 1.5)?;
                let (wl_img, _) = render_pdf_page(&wenlan_pdf, p, 1.5)?;
                let lo_ink = non_white_ratio(&lo_img);
                let wl_ink = non_white_ratio(&wl_img);
                let composed = compose_side_by_side(&lo_img, &wl_img);
                let out_png = side_dir.join(format!("{stem}-p{}.png", p + 1));
                composed
                    .save(&out_png)
                    .map_err(|e| io::Error::other(e.to_string()))?;
                eprintln!(
                    "[PARITY] {stem} p{}: LO={}x{} ({:.2}% ink) | WL={}x{} ({:.2}% ink) -> {}",
                    p + 1,
                    lo_img.width(),
                    lo_img.height(),
                    lo_ink,
                    wl_img.width(),
                    wl_img.height(),
                    wl_ink,
                    out_png.display()
                );
                pages_compared.push(serde_json::json!({
                    "page": p + 1,
                    "lo_size": [lo_img.width(), lo_img.height()],
                    "wl_size": [wl_img.width(), wl_img.height()],
                    "lo_ink_pct": (lo_ink * 100.0).round() / 100.0,
                    "wl_ink_pct": (wl_ink * 100.0).round() / 100.0,
                    "png": out_png.to_string_lossy(),
                }));
            }
            rows.push(serde_json::json!({
                "name": stem,
                "format": format!("{fmt:?}"),
                "source": path.to_string_lossy(),
                "wenlan_export_ms": (export_ms * 10.0).round() / 10.0,
                "lo_pages": lo_pages,
                "wl_pages": wl_pages,
                "compared": pages_compared,
            }));
        } else {
            eprintln!(
                "[WARN] Missing LibreOffice reference PDF for {stem} at {}",
                lo_pdf.display()
            );
        }
    }

    let report_path = root.join("parity-report.json");
    fs::write(&report_path, serde_json::to_string_pretty(&rows).unwrap())?;
    eprintln!("Parity report saved to {}", report_path.display());
    assert!(
        !rows.is_empty(),
        "expected at least one document paired with LibreOffice reference PDF"
    );
    Ok(())
}
