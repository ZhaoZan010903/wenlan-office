use super::*;
#[path = "colors.rs"]
mod colors;
pub(super) use colors::Palette;
use wenlan_calc::style::{Border, Horizontal, NumberFormat, Side, StyleColor, Underline, Vertical};
mod theme;
pub(super) use theme::{patch_theme, write_theme};
impl Spreadsheet {
    /// Resolve the actual workbook relationship, including nonstandard part paths.
    pub fn theme_slots<R: Read + Seek>(pkg: &mut Package<R>) -> io::Result<[[u8; 3]; 10]> {
        let mut palette = Palette::default();
        let book = pkg
            .relationships("")
            .iter()
            .find(|r| !r.external && r.kind.ends_with("/officeDocument"))
            .ok_or_else(|| bad("missing workbook relationship"))?;
        if let Some(part) = pkg
            .relationships(&book.target)
            .iter()
            .find(|r| !r.external && r.kind.ends_with("/theme"))
            .map(|r| r.target.clone())
        {
            palette.load(pkg.xml_part(&part)?)?;
        }
        Ok(palette.slots())
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Xf {
    pub style: CellStyle,
    // An explicit RGB is already represented in CellStyle. Store theme and automatic identities separately.
    pub font_source: Option<StyleColor>,
    pub fill_source: Option<StyleColor>,
    pub num_fmt: u32,
    pub format_code: Option<String>,
}
impl Xf {
    pub fn swatch(&self, fill: bool) -> StyleColor {
        let (source, rgb) = if fill {
            (self.fill_source, self.style.fill)
        } else {
            (self.font_source, self.style.color)
        };
        source
            .or_else(|| rgb.map(StyleColor::Rgb))
            .unwrap_or(if fill {
                StyleColor::None
            } else {
                StyleColor::Auto
            })
    }
    pub fn set_swatch(&mut self, fill: bool, color: StyleColor) {
        let source = match color {
            StyleColor::Theme { .. } | StyleColor::Auto => Some(color),
            _ => None,
        };
        if fill {
            self.fill_source = source;
            self.style.fill = color.preview();
        } else {
            self.font_source = source;
            self.style.color = color.preview();
        }
    }
    pub fn new(style: CellStyle) -> Self {
        let n = match style.number {
            Some(NumberFormat::Number) => 2,
            Some(NumberFormat::Currency) => 7,
            Some(NumberFormat::Percent) => 10,
            Some(NumberFormat::PercentWhole) => 9,
            Some(NumberFormat::GroupedDecimal) => 4,
            Some(NumberFormat::Scientific) => 11,
            _ => 0,
        };
        Self {
            style,
            font_source: None,
            fill_source: None,
            num_fmt: n,
            format_code: None,
        }
    }
}
fn read_font(n: &Node, s: &mut CellStyle, palette: &Palette) -> io::Result<()> {
    for a in &n.children {
        match a.tag.as_str() {
            "name" | "rFont" => s.font = a.a("val").map(String::from),
            "sz" => s.size = Some(val(a.req("val")?)?),
            "color" => s.color = palette.resolve(a),
            "b" => s.bold = Some(a.a("val").is_none_or(|v| yes(Some(v)))),
            "i" => s.italic = Some(a.a("val").is_none_or(|v| yes(Some(v)))),
            "strike" => s.strike = Some(a.a("val").is_none_or(|v| yes(Some(v)))),
            "u" => {
                s.underline = match a.a("val") {
                    Some("none") => None,
                    Some("double" | "doubleAccounting") => Some(Underline::Double),
                    _ => Some(Underline::Single),
                }
            }
            _ => (),
        }
    }
    Ok(())
}
fn read_fill(n: &Node, s: &mut CellStyle, palette: &Palette) {
    s.fill = if let Some(p) = n.child("patternFill") {
        match p.a("patternType").unwrap_or("none") {
            "none" | "gray125" => None,
            "solid" => p.child("fgColor").and_then(|c| palette.resolve(c)),
            _ => p
                .child("bgColor")
                .or_else(|| p.child("fgColor"))
                .and_then(|c| palette.resolve(c)),
        }
    } else {
        n.child("gradientFill").and_then(|g| {
            g.all("stop")
                .find_map(|s| s.child("color").and_then(|c| palette.resolve(c)))
        })
    };
}
fn read_border(n: &Node, s: &mut CellStyle, palette: &Palette) {
    let mut map = BTreeMap::new();
    for (key, side) in [
        ("left", Side::Left),
        ("right", Side::Right),
        ("top", Side::Top),
        ("bottom", Side::Bottom),
    ] {
        if let Some(style) = n.child(key).and_then(|n| n.a("style")) {
            if let Some(c) = n
                .child(key)
                .and_then(|n| n.child("color"))
                .and_then(|c| palette.resolve(c))
            {
                s.border_colors
                    .get_or_insert_with(BTreeMap::new)
                    .insert(side, c);
            }
            map.insert(
                side,
                match style {
                    "dashed" | "mediumDashed" => Border::Dashed,
                    "dotted" | "hair" => Border::Dotted,
                    "dashDot" | "mediumDashDot" => Border::DashDot,
                    "dashDotDot" | "mediumDashDotDot" | "slantDashDot" => Border::DashDotDot,
                    "double" => Border::Double,
                    "medium" | "thick" => Border::Medium,
                    _ => Border::Thin,
                },
            );
        }
    }
    if !map.is_empty() {
        s.borders = Some(map)
    }
}
fn alignment(n: &Node, s: &mut CellStyle) {
    s.wrap_text = n.a("wrapText").map(|v| yes(Some(v)));
    s.shrink_to_fit = n.a("shrinkToFit").map(|v| yes(Some(v)));
    s.indent = n.a("indent").and_then(|v| v.parse().ok());
    s.rotation = n.a("textRotation").and_then(|v| v.parse().ok());
    s.horizontal = match n.a("horizontal") {
        Some("justify" | "distributed") => Some(Horizontal::Justify),
        Some("left") => Some(Horizontal::Left),
        Some("center" | "centerContinuous") => Some(Horizontal::Center),
        Some("right") => Some(Horizontal::Right),
        _ => None,
    };
    s.vertical = match n.a("vertical") {
        Some("top") => Some(Vertical::Top),
        Some("center") => Some(Vertical::Center),
        Some("bottom") => Some(Vertical::Bottom),
        _ => None,
    };
}
pub(super) fn read(
    read: impl Read,
    palette: &mut Palette,
) -> io::Result<(Vec<Xf>, Vec<CellStyle>)> {
    let n = doc(read, "styleSheet")?;
    palette.overrides(&n);
    let table = |k: &str| {
        n.child(k)
            .map(|n| n.children.as_slice())
            .unwrap_or_default()
    };
    let mut codes: BTreeMap<u32, String> = BTreeMap::new();
    for x in table("numFmts").iter().filter(|n| n.tag == "numFmt") {
        codes.insert(val(x.req("numFmtId")?)?, x.req("formatCode")?.to_string());
    }
    let mut xfs = vec![];
    for x in table("cellXfs").iter().filter(|n| n.tag == "xf") {
        let num: u32 = val(x.a("numFmtId").unwrap_or("0"))?;
        let mut s = CellStyle::default();
        let (mut font_source, mut fill_source) = (None, None);
        for (kind, id) in [
            ("fonts", "fontId"),
            ("fills", "fillId"),
            ("borders", "borderId"),
        ] {
            if let Some(index) = x.a(id) {
                let elems = table(kind);
                let i: usize = val(index)?;
                if elems.is_empty() && i == 0 {
                    continue;
                }
                let part = elems
                    .get(i)
                    .ok_or_else(|| bad(format!("invalid {id} {i}")))?;
                match kind {
                    "fonts" => {
                        read_font(part, &mut s, palette)?;
                        font_source = part
                            .child("color")
                            .and_then(|n| palette.semantic(n))
                            .filter(|s| !matches!(s, StyleColor::Rgb(_)));
                    }
                    "fills" => {
                        read_fill(part, &mut s, palette);
                        fill_source = part
                            .child("patternFill")
                            .filter(|p| p.a("patternType") == Some("solid"))
                            .and_then(|p| p.child("fgColor"))
                            .and_then(|n| palette.semantic(n))
                            .filter(|s| !matches!(s, StyleColor::Rgb(_)));
                    }
                    _ => read_border(part, &mut s, palette),
                }
            }
        }
        if let Some(a) = x.child("alignment") {
            alignment(a, &mut s)
        }
        s.number = match num {
            1 | 2 => Some(NumberFormat::Number),
            3 | 4 => Some(NumberFormat::GroupedDecimal),
            5..=8 | 37..=44 => Some(NumberFormat::Currency),
            9 => Some(NumberFormat::PercentWhole),
            10 => Some(NumberFormat::Percent),
            11 | 48 => Some(NumberFormat::Scientific),
            _ => None,
        };
        xfs.push(Xf {
            style: s,
            font_source,
            fill_source,
            num_fmt: num,
            format_code: codes.get(&num).cloned(),
        });
    }
    if xfs.is_empty() {
        xfs.push(Xf::default())
    }
    let mut dxfs = vec![];
    for x in table("dxfs").iter().filter(|n| n.tag == "dxf") {
        let mut s = CellStyle::default();
        if let Some(n) = x.child("font") {
            read_font(n, &mut s, palette)?
        }
        if let Some(n) = x.child("fill") {
            read_fill(n, &mut s, palette)
        }
        if let Some(n) = x.child("border") {
            read_border(n, &mut s, palette)
        }
        if let Some(n) = x.child("alignment") {
            alignment(n, &mut s)
        }
        dxfs.push(s)
    }
    Ok((xfs, dxfs))
}
fn rgb(c: [u8; 3]) -> String {
    format!("FF{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}
fn color_xml(tag: &str, color: StyleColor) -> String {
    let attr = match color {
        StyleColor::Auto => "auto=\"1\"".into(),
        StyleColor::None => return String::new(),
        StyleColor::Rgb(v) => format!("rgb=\"{}\"", rgb(v)),
        StyleColor::Theme {
            slot, tint_milli, ..
        } => {
            if tint_milli == 0 {
                format!("theme=\"{slot}\"")
            } else {
                format!(
                    "theme=\"{slot}\" tint=\"{}\"",
                    f64::from(tint_milli) / 1000.
                )
            }
        }
    };
    format!("<{tag} {attr}/>")
}
fn font(s: &CellStyle, source: Option<StyleColor>) -> String {
    let mut x = String::from("<font>");
    for (k, v) in [("b", s.bold), ("i", s.italic), ("strike", s.strike)] {
        if let Some(v) = v {
            x += &format!("<{k} val=\"{}\"/>", u8::from(v))
        }
    }
    if let Some(v) = s.underline {
        x += &format!(
            "<u val=\"{}\"/>",
            if v == Underline::Double {
                "double"
            } else {
                "single"
            }
        )
    }
    if let Some(v) = s.size {
        x += &format!("<sz val=\"{v}\"/>")
    }
    if let Some(v) = source.or_else(|| s.color.map(StyleColor::Rgb)) {
        x += &color_xml("color", v)
    }
    if let Some(v) = &s.font {
        x += &format!("<name val=\"{}\"/>", esc(v))
    }
    x += "</font>";
    x
}
fn fill(s: &CellStyle, source: Option<StyleColor>) -> String {
    match source.or_else(|| s.fill.map(StyleColor::Rgb)) {
        Some(c) => format!(
            "<fill><patternFill patternType=\"solid\">{}<bgColor indexed=\"64\"/></patternFill></fill>",
            color_xml("fgColor", c)
        ),
        None => "<fill><patternFill patternType=\"none\"/></fill>".into(),
    }
}
fn border(s: &CellStyle) -> String {
    let mut x = String::from("<border>");
    for (k, side) in [
        ("left", Side::Left),
        ("right", Side::Right),
        ("top", Side::Top),
        ("bottom", Side::Bottom),
    ] {
        if let Some(v) = s.borders.as_ref().and_then(|m| m.get(&side)) {
            let style = match v {
                Border::Dashed => "dashed",
                Border::Dotted => "dotted",
                Border::DashDot => "dashDot",
                Border::DashDotDot => "dashDotDot",
                Border::Thin => "thin",
                Border::Medium => "medium",
                Border::Double => "double",
            };
            if let Some(color) = s.border_colors.as_ref().and_then(|cs| cs.get(&side)) {
                x += &format!(
                    "<{k} style=\"{style}\"><color rgb=\"{}\"/></{k}>",
                    rgb(*color)
                );
            } else {
                x += &format!("<{k} style=\"{style}\"/>");
            }
        } else {
            x += &format!("<{k}/>")
        }
    }
    x += "<diagonal/></border>";
    x
}
fn align(s: &CellStyle) -> String {
    if s.horizontal.is_none()
        && s.vertical.is_none()
        && s.wrap_text.is_none()
        && s.shrink_to_fit.is_none()
        && s.indent.is_none()
        && s.rotation.is_none()
    {
        return String::new();
    }
    let mut x = String::from("<alignment");
    for (k, v) in [
        ("wrapText", s.wrap_text.map(u16::from)),
        ("shrinkToFit", s.shrink_to_fit.map(u16::from)),
        ("indent", s.indent),
        ("textRotation", s.rotation),
    ] {
        if let Some(n) = v {
            x += &format!(" {k}=\"{n}\"")
        }
    }
    if let Some(v) = s.horizontal {
        x += &format!(
            " horizontal=\"{}\"",
            match v {
                Horizontal::Justify => "justify",
                Horizontal::Center => "center",
                Horizontal::Left => "left",
                Horizontal::Right => "right",
            }
        )
    }
    if let Some(v) = s.vertical {
        x += &format!(
            " vertical=\"{}\"",
            match v {
                Vertical::Center => "center",
                Vertical::Top => "top",
                Vertical::Bottom => "bottom",
            }
        )
    }
    x += "/>";
    x
}
pub(super) fn write(xs: &[Xf], dxfs: &[CellStyle]) -> io::Result<Vec<u8>> {
    if xs.is_empty() {
        return Err(bad("workbook needs a default style"));
    }
    let mut x = format!("{HEADER}<styleSheet xmlns=\"{MAIN}\">");
    let mut formats = BTreeMap::new();
    for x in xs {
        if let Some(code) = &x.format_code {
            if formats
                .insert(x.num_fmt, code)
                .is_some_and(|old| old != code)
            {
                return Err(bad("conflicting custom number format"));
            }
        }
    }
    if !formats.is_empty() {
        x += &format!("<numFmts count=\"{}\">", formats.len());
        for (id, s) in formats {
            x += &format!("<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", esc(s))
        }
        x += "</numFmts>"
    }
    x += &format!("<fonts count=\"{}\">", xs.len());
    for f in xs {
        x += &font(&f.style, f.font_source)
    }
    x += "</fonts>";
    x += &format!(
        "<fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>",
        xs.len() + 2
    );
    for f in xs {
        x += &fill(&f.style, f.fill_source)
    }
    x += "</fills>";
    x += &format!("<borders count=\"{}\">", xs.len());
    for f in xs {
        x += &border(&f.style)
    }
    x += "</borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>";
    x += &format!("<cellXfs count=\"{}\">", xs.len());
    for (i, f) in xs.iter().enumerate() {
        x += &format!(
            "<xf numFmtId=\"{}\" fontId=\"{i}\" fillId=\"{}\" borderId=\"{i}\" xfId=\"0\" applyNumberFormat=\"1\" applyFont=\"1\" applyFill=\"1\" applyBorder=\"1\" applyAlignment=\"1\">{}</xf>",
            f.num_fmt,
            i + 2,
            align(&f.style)
        )
    }
    x += "</cellXfs><cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>";
    if !dxfs.is_empty() {
        x += &format!("<dxfs count=\"{}\">", dxfs.len());
        for f in dxfs {
            x += "<dxf>";
            if f.bold.is_some()
                || f.italic.is_some()
                || f.color.is_some()
                || f.font.is_some()
                || f.underline.is_some()
                || f.strike.is_some()
                || f.size.is_some()
            {
                x += &font(f, None)
            }
            if f.fill.is_some() {
                x += &fill(f, None)
            }
            if f.borders.is_some() {
                x += &border(f)
            }
            x += &align(f);
            x += "</dxf>"
        }
        x += "</dxfs>"
    }
    x += "</styleSheet>";
    Ok(x.into_bytes())
}

#[cfg(test)]
mod gate_theme_tests {
    use super::*;
    use crate::opc::Parts;
    use std::io::Cursor;
    #[test]
    fn seventy_document_colors_survive_real_relationship_and_independently_interned_tables()
    -> io::Result<()> {
        let sheet = Worksheet::new(
            wenlan_model::id::SheetId::from_u128(71).unwrap(),
            "财报",
            "xl/worksheets/sheet1.xml",
        );
        let mut seed = vec![];
        Spreadsheet::new(sheet).write(&mut seed)?;
        let mut package = Package::open(Cursor::new(seed), Default::default())?;
        let mut parts = Parts::new();
        let name = "xl/themes/actual.xml";
        parts.content_type(
            name,
            "application/vnd.openxmlformats-officedocument.theme+xml",
        )?;
        parts.rel(
            "xl/workbook.xml",
            "themeGate",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme",
            name,
        )?;
        let theme=br#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="book"><a:accent1><a:srgbClr val="FF0000"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#;
        parts.put(name, theme.to_vec())?;
        let orig=br#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font/><font><i/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellXfs count="1"><xf fontId="0" fillId="0" borderId="0" numFmtId="0"/></cellXfs></styleSheet>"#;
        parts.put("xl/styles.xml", orig.to_vec())?;
        let mut source = vec![];
        package.rewrite(parts, &mut source)?;
        let mut pkg = Package::open(Cursor::new(source), Default::default())?;
        let mut workbook = Spreadsheet::read(&mut pkg)?;
        let slots = Spreadsheet::theme_slots(&mut pkg)?;
        assert_eq!(slots[4], [255, 0, 0]);
        let mut colors = Vec::new();
        for tint in [0, 800, 600, 400, -250, -500] {
            for (slot, base) in slots.into_iter().enumerate() {
                let rgb = colors::tint(base, f64::from(tint) / 1000.);
                colors.push(StyleColor::Theme {
                    slot: slot as u8,
                    tint_milli: tint,
                    rgb,
                });
            }
        }
        colors.extend(
            [
                [192, 0, 0],
                [255, 0, 0],
                [255, 192, 0],
                [255, 255, 0],
                [146, 208, 80],
                [0, 176, 80],
                [0, 176, 240],
                [0, 112, 192],
                [0, 32, 96],
                [112, 48, 160],
            ]
            .map(StyleColor::Rgb),
        );
        let mut expected = Vec::new();
        for (i, &c) in colors.iter().enumerate() {
            let ink = colors[(i + 1) % 70];
            let mut xf = Xf::default();
            xf.set_swatch(false, ink);
            xf.set_swatch(true, c);
            let mut cell = Cell::new(Scalar::Number(i as f64));
            cell.style = workbook.styles.len();
            workbook.styles.push(xf);
            workbook.sheets[0].cells.insert((i as u32, 0), cell);
            expected.push((ink, c));
        }
        let mut f = Xf::default();
        f.set_swatch(false, StyleColor::Auto);
        f.set_swatch(true, StyleColor::None);
        workbook.styles.push(f);
        let mut out = Vec::new();
        workbook.save(&mut pkg, &mut out)?;
        let mut pkg = Package::open(Cursor::new(out), Default::default())?;
        assert_eq!(pkg.bytes(name)?, theme);
        let xml = String::from_utf8(pkg.bytes("xl/styles.xml")?).unwrap();
        for s in [
            r#"theme="4""#,
            r#"tint="-0.25""#,
            r#"rgb="FFFF0000""#,
            r#"auto="1""#,
            "<font><i/></font>",
        ] {
            assert!(xml.contains(s), "{s}");
        }
        let reopened = Spreadsheet::read(&mut pkg)?;
        for (i, (ink, fill)) in expected.into_iter().enumerate() {
            let xf = &reopened.styles[reopened.sheets[0].cells[&(i as u32, 0)].style];
            assert_eq!((xf.swatch(false), xf.swatch(true)), (ink, fill));
        }
        assert_eq!(
            reopened.styles.last().unwrap().swatch(false),
            StyleColor::Auto
        );
        assert_eq!(
            reopened.styles.last().unwrap().swatch(true),
            StyleColor::None
        );
        Ok(())
    }
}
