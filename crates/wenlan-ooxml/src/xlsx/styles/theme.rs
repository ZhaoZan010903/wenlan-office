use super::*;
const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NAMES: [&str; 10] = [
    "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
];

pub(in crate::xlsx) fn write_theme(parts: &mut Parts, slots: [[u8; 3]; 10]) -> io::Result<()> {
    let path = "xl/theme/theme1.xml";
    parts.rel(
        "xl/workbook.xml",
        "rIdWenlanTheme",
        &format!("{REL}/theme"),
        path,
    )?;
    parts.content_type(
        path,
        "application/vnd.openxmlformats-officedocument.theme+xml",
    )?;
    let mut colors = String::new();
    for i in [1, 0, 3, 2, 4, 5, 6, 7, 8, 9] {
        let [r, g, b] = slots[i];
        let k = NAMES[i];
        colors += &format!(r#"<a:{k}><a:srgbClr val="{r:02X}{g:02X}{b:02X}"/></a:{k}>"#);
    }
    colors += r#"<a:hlink><a:srgbClr val="0000FF"/></a:hlink><a:folHlink><a:srgbClr val="800080"/></a:folHlink>"#;
    let fonts = |k| {
        format!(
            r#"<a:{k}><a:latin typeface="Aptos"/><a:ea typeface="宋体"/><a:cs typeface="Arial"/></a:{k}>"#
        )
    };
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let fills = fill.repeat(3);
    let strokes = [6350, 12700, 19050]
        .map(|w| format!(r#"<a:ln w="{w}">{fill}<a:prstDash val="solid"/></a:ln>"#))
        .join("");
    let effects = "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3);
    let xml = format!(
        r#"{HEADER}<a:theme xmlns:a="{DRAW}" name="WenLan"><a:themeElements><a:clrScheme name="WenLan">{colors}</a:clrScheme><a:fontScheme name="WenLan">{}{}</a:fontScheme><a:fmtScheme name="WenLan"><a:fillStyleLst>{fills}</a:fillStyleLst><a:lnStyleLst>{strokes}</a:lnStyleLst><a:effectStyleLst>{effects}</a:effectStyleLst><a:bgFillStyleLst>{fills}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#,
        fonts("majorFont"),
        fonts("minorFont")
    );
    parts.put(path, xml.into_bytes())
}
/// Keep fonts, format styles, hyperlinks, vendor data and namespaces byte-identical.
pub(in crate::xlsx) fn patch_theme(raw: &[u8], slots: [[u8; 3]; 10]) -> io::Result<Vec<u8>> {
    use quick_xml::{Reader, events::Event};
    let mut reader = Reader::from_reader(raw);
    let mut depth = 0usize;
    let mut scheme = None;
    let mut slot = None;
    let mut edits = Vec::new();
    loop {
        let at = reader.buffer_position() as usize;
        match reader.read_event().map_err(bad)? {
            Event::Start(e) => {
                if e.local_name().as_ref() == "clrScheme" && scheme.is_none() {
                    scheme = Some(depth);
                } else if scheme == depth.checked_sub(1) && scheme.is_some() {
                    slot = NAMES
                        .iter()
                        .position(|&n| n == e.local_name().as_ref())
                        .map(|i| (i, reader.buffer_position() as usize, e.name().0.to_string()));
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| bad("invalid theme XML"))?;
                if scheme == depth.checked_sub(1)
                    && let Some((i, start, name)) = slot.take()
                {
                    let prefix = name
                        .rsplit_once(':')
                        .map_or(String::new(), |(p, _)| format!("{p}:"));
                    let [r, g, b] = slots[i];
                    edits.push((
                        start,
                        at,
                        format!(r#"<{prefix}srgbClr val="{r:02X}{g:02X}{b:02X}"/>"#),
                    ));
                }
                if scheme == Some(depth) {
                    break;
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if edits.len() != 10 {
        return Err(bad("incomplete workbook theme color scheme"));
    }
    let mut bytes = raw.to_vec();
    for (a, b, new) in edits.into_iter().rev() {
        bytes.splice(a..b, new.bytes());
    }
    Ok(bytes)
}
