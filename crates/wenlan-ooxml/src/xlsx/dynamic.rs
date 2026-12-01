//! Dynamic-array formula markers and their cached result cells in SpreadsheetML.
use super::super::*;
/// Excel encodes future functions by their wire names. Literal strings, explicit
/// sheet names, and longer identifiers are copied without substitution.
pub(in crate::xlsx) fn formula(source: &str) -> Option<String> {
    let bytes = source.as_bytes();
    let mut i = 0;
    let mut last = 0;
    let mut output = String::new();
    let mut found = false;
    while i < bytes.len() {
        let start = i;
        let c = bytes[i];
        i += 1;
        if c == b'"' || c == b'\'' {
            while i < bytes.len() {
                if bytes[i] == c {
                    i += 1;
                    if bytes.get(i) != Some(&c) {
                        break;
                    }
                }
                i += 1;
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'.'))
            {
                i += 1;
            }
            let next = bytes[i..]
                .iter()
                .copied()
                .find(|b| !b.is_ascii_whitespace());
            if next != Some(b'(') {
                continue;
            }
            let name = source[start..i].to_ascii_uppercase();
            let name = name
                .trim_start_matches("_XLFN.")
                .trim_start_matches("_XLWS.");
            let prefix = match name {
                "FILTER" | "SORT" => "_xlfn._xlws.",
                "SORTBY" | "XLOOKUP" | "UNIQUE" | "SEQUENCE" | "TEXTSPLIT" => "_xlfn.",
                _ => continue,
            };
            found = true;
            output.push_str(&source[last..start]);
            output.push_str(prefix);
            output.push_str(name);
            last = i;
        }
    }
    if !found {
        return None;
    }
    output.push_str(&source[last..]);
    Some(output)
}
pub(in crate::xlsx) fn add_metadata(parts: &mut Parts) -> io::Result<()> {
    let part = "xl/metadata.xml";
    parts.content_type(
        part,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheetMetadata+xml",
    )?;
    parts.rel(
        super::BOOK,
        "rIdWenlanDynamicArray",
        &format!("{REL}/sheetMetadata"),
        part,
    )?;
    let xml = format!(
        r#"{HEADER}<metadata xmlns="{MAIN}" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="1"><metadataType name="XLDAPR" minSupportedVersion="120000" cellMeta="1" copy="1" pasteAll="1" pasteValues="1" merge="1" splitFirst="1" rowColShift="1" clearFormats="1" clearComments="1" assign="1" coerce="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="1"><bk><rc t="1" v="0"/></bk></cellMetadata></metadata>"#
    );
    parts.put(part, xml.into_bytes())
}
/// Cached followers have no authored input. Sweep physical cells only, even for
/// a tall array at XFD. Overlapping array ownership is an invalid workbook.
pub(in crate::xlsx) fn remove_cached_inputs(
    sheet: &mut Worksheet,
    ranges: &[Rect],
) -> io::Result<()> {
    let mut events = Vec::with_capacity(ranges.len() * 2);
    for a in ranges {
        events.push((a.top, true, a.left, a.right, a.top));
        events.push((a.bottom + 1, false, a.left, a.right, a.top));
    }
    events.sort_unstable();
    let mut events = events.into_iter().peekable();
    let mut active = BTreeMap::<u32, (u32, u32)>::new();
    for (&(r, c), cell) in &mut sheet.cells {
        while events.peek().is_some_and(|x| x.0 <= r) {
            let (_, begin, left, right, top) = events.next().unwrap();
            if begin {
                if active
                    .range(..=right)
                    .next_back()
                    .is_some_and(|(_, (end, _))| *end >= left)
                {
                    return Err(bad("overlapping dynamic array ranges"));
                }
                active.insert(left, (right, top));
            } else {
                active.remove(&left);
            }
        }
        if let Some((&left, &(right, top))) = active.range(..=c).next_back()
            && c <= right
            && (r, c) != (top, left)
        {
            if cell.formula.is_some() {
                return Err(bad("a spill cache contains another formula"));
            }
            cell.value = Scalar::Blank;
        }
    }
    Ok(())
}
