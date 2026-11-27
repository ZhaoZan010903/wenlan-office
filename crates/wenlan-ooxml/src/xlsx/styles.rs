use super::*;
use wenlan_calc::style::{Border, Horizontal, NumberFormat, Side, Underline, Vertical};
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Xf {
    pub style: CellStyle,
    pub num_fmt: u32,
    pub format_code: Option<String>,
}
impl Xf {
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
            num_fmt: n,
            format_code: None,
        }
    }
}
fn color(n: &Node) -> Option<[u8; 3]> {
    let a = n.a("rgb")?;
    let s = if a.len() == 8 { &a[2..] } else { a };
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&s[..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..], 16).ok()?,
    ])
}
fn read_font(n: &Node, s: &mut CellStyle) -> io::Result<()> {
    for a in &n.children {
        match a.tag.as_str() {
            "name" | "rFont" => s.font = a.a("val").map(String::from),
            "sz" => s.size = Some(val(a.req("val")?)?),
            "color" => s.color = color(a),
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
fn read_fill(n: &Node, s: &mut CellStyle) {
    if let Some(p) = n.child("patternFill") {
        s.fill = p
            .child("fgColor")
            .and_then(color)
            .or_else(|| p.child("bgColor").and_then(color))
    }
}
fn read_border(n: &Node, s: &mut CellStyle) {
    let mut map = BTreeMap::new();
    for (key, side) in [
        ("left", Side::Left),
        ("right", Side::Right),
        ("top", Side::Top),
        ("bottom", Side::Bottom),
    ] {
        if let Some(style) = n.child(key).and_then(|n| n.a("style")) {
            map.insert(
                side,
                match style {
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
    s.horizontal = match n.a("horizontal") {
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
pub(super) fn read(read: impl Read) -> io::Result<(Vec<Xf>, Vec<CellStyle>)> {
    let n = doc(read, "styleSheet")?;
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
                    "fonts" => read_font(part, &mut s)?,
                    "fills" => read_fill(part, &mut s),
                    _ => read_border(part, &mut s),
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
            read_font(n, &mut s)?
        }
        if let Some(n) = x.child("fill") {
            read_fill(n, &mut s)
        }
        if let Some(n) = x.child("border") {
            read_border(n, &mut s)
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
fn font(s: &CellStyle) -> String {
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
    if let Some(v) = s.color {
        x += &format!("<color rgb=\"{}\"/>", rgb(v))
    }
    if let Some(v) = &s.font {
        x += &format!("<name val=\"{}\"/>", esc(v))
    }
    x += "</font>";
    x
}
fn fill(s: &CellStyle) -> String {
    match s.fill {
        Some(c) => format!(
            "<fill><patternFill patternType=\"solid\"><fgColor rgb=\"{}\"/><bgColor indexed=\"64\"/></patternFill></fill>",
            rgb(c)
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
                Border::Thin => "thin",
                Border::Medium => "medium",
                Border::Double => "double",
            };
            x += &format!("<{k} style=\"{style}\"><color auto=\"1\"/></{k}>")
        } else {
            x += &format!("<{k}/>")
        }
    }
    x += "<diagonal/></border>";
    x
}
fn align(s: &CellStyle) -> String {
    if s.horizontal.is_none() && s.vertical.is_none() {
        return String::new();
    }
    let mut x = String::from("<alignment");
    if let Some(v) = s.horizontal {
        x += &format!(
            " horizontal=\"{}\"",
            match v {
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
        x += &font(&f.style)
    }
    x += "</fonts>";
    x += &format!(
        "<fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>",
        xs.len() + 2
    );
    for f in xs {
        x += &fill(&f.style)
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
                x += &font(f)
            }
            if f.fill.is_some() {
                x += &fill(f)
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
