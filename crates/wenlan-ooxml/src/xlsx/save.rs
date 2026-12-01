//! Three-way editing of a verified SpreadsheetML source. Canonical projections
//! identify changed fields; original bytes supply every unmodified XML region.
use super::*;
use crate::preserve::wire::{self, Wire};
use quick_xml::{
    Reader, XmlVersion,
    events::{BytesStart, Event},
};
use sha2::{Digest, Sha256};
use std::{fs::File, ops::Range};

fn canonical(b: &Spreadsheet) -> io::Result<Package<File>> {
    let mut f = tempfile::tempfile()?;
    book::write(b, &mut f)?;
    f.rewind()?;
    Package::open(f, crate::opc::Limits::default())
}
fn digest(read: impl Read) -> io::Result<[u8; 32]> {
    let mut d = Sha256::new();
    io::copy(&mut { read }, &mut d)?;
    Ok(d.finalize().into())
}
/// Only the part under edit is decoded. A valid UTF-16 code unit takes at most
/// three UTF-8 bytes per two source bytes. Both the source reader and the final
/// encoded write continue to use the package's original byte limit.
fn decoded_part<R: Read + Seek>(pkg: &mut Package<R>, path: &str) -> io::Result<(Wire, Vec<u8>)> {
    let budget = pkg.limits().max_part_bytes;
    let bound = budget.saturating_add(budget.div_ceil(2));
    let (wire, read) = wire::decoded(pkg.part(path)?)?;
    let mut xml = Vec::new();
    read.take(bound.saturating_add(1)).read_to_end(&mut xml)?;
    if xml.len() as u64 > bound {
        return Err(bad("decoded XML exceeds source budget"));
    }
    Ok((wire, xml))
}
fn conflict(what: &str) -> io::Error {
    bad(format!(
        "lossless edit unavailable for {what}; original package is unmodified"
    ))
}
impl Spreadsheet {
    /// Apply edits made to the imported workbook. Unmodified parts and XML siblings
    /// are carried from the verified original, including unrecognized extensions.
    pub fn save<R: Read + Seek>(
        &self,
        package: &mut Package<R>,
        out: impl Write,
    ) -> io::Result<()> {
        if self.original != Some(package.digest()) {
            return Err(bad("missing or mismatched source workbook"));
        }
        if self.restricted {
            return Err(bad(
                "signed and macro-enabled workbooks require restricted original-package mode",
            ));
        }
        let src = book::read(package, self.binding)?;
        let mut before = canonical(&src)?;
        let mut after = canonical(self)?;
        let a = before.names().map(String::from).collect::<BTreeSet<_>>();
        let b = after.names().map(String::from).collect::<BTreeSet<_>>();
        let source = package.names().map(String::from).collect::<BTreeSet<_>>();
        let mut parts = Parts::with_limits(package.limits());
        for removed in a.difference(&b) {
            if !source.contains(removed)
                || digest(package.part(removed)?)? != digest(before.part(removed)?)?
            {
                return Err(conflict(&format!(
                    "removal of unmodeled content in {removed}"
                )));
            }
            parts.remove(removed)?;
        }
        let mut touched_sheet = false;
        let mut book_edit = None;
        let main = package
            .relationships("")
            .iter()
            .find(|r| !r.external && r.kind.ends_with("/officeDocument"))
            .ok_or_else(|| bad("missing workbook relationship"))?
            .target
            .clone();
        let styles_part = package
            .relationships(&main)
            .iter()
            .find(|r| !r.external && r.kind.ends_with("/styles"))
            .map(|r| r.target.clone());
        let theme_part = package
            .relationships(&main)
            .iter()
            .find(|r| !r.external && r.kind.ends_with("/theme"))
            .map(|r| r.target.clone());
        for path in &b {
            let original = if path == "xl/styles.xml" {
                styles_part.as_deref().unwrap_or(path)
            } else if path == "xl/theme/theme1.xml" {
                theme_part.as_deref().unwrap_or(path)
            } else if path == "xl/workbook.xml" {
                &main
            } else {
                path
            };
            if !a.contains(path) {
                if source.contains(original) {
                    return Err(conflict("occupied part name"));
                }
                parts.stream(original, |w| {
                    io::copy(&mut after.part(path)?, w).map(|_| ())
                })?;
                continue;
            }
            if digest(before.part(path)?)? == digest(after.part(path)?)? {
                continue;
            }
            if !source.contains(original) {
                return Err(conflict(&format!("part mapping for {path}")));
            }
            let (wire, raw) = decoded_part(package, original)?;
            let old = before.bytes(path)?;
            let new = after.bytes(path)?;
            if !path.ends_with(".xml") && !path.ends_with(".rels") && !path.ends_with(".vml") {
                return Err(conflict("editing binary source resources"));
            }
            if self.sheets.iter().any(|s| s.part == *original) {
                touched_sheet = true;
                let pivot_target = package
                    .relationships(original)
                    .iter()
                    .any(|r| !r.external && r.kind.ends_with("/pivotTable"));
                let unlock = src
                    .sheets
                    .iter()
                    .find(|s| s.part == *original)
                    .is_some_and(|s| s.protection == SheetProtection::Simple)
                    && self
                        .sheets
                        .iter()
                        .any(|s| s.part == *original && s.protection == SheetProtection::Off);
                if protected(&raw, unlock)? || pivot_target {
                    let before_sheet = src
                        .sheets
                        .iter()
                        .find(|s| s.part == *original)
                        .ok_or_else(|| conflict("worksheet identity"))?;
                    let after_sheet = self
                        .sheets
                        .iter()
                        .find(|s| s.part == *original)
                        .ok_or_else(|| conflict("worksheet identity"))?;
                    let changes = guarded_constants(before_sheet, after_sheet, &old, &new)?;
                    let edits = changes
                        .into_iter()
                        .map(|(p, value)| crate::preserve::CellEdit {
                            sheet: before_sheet.name.clone(),
                            address: p.address(),
                            value,
                        })
                        .collect::<Vec<_>>();
                    let mut patched = tempfile::tempfile()?;
                    crate::preserve::patch_constants(
                        package,
                        package.digest(),
                        &edits,
                        &mut patched,
                    )?;
                    patched.rewind()?;
                    let mut verified = Package::open(patched, package.limits())?;
                    parts.stream(original, |out| {
                        io::copy(&mut verified.part(original)?, out).map(|_| ())
                    })?;
                    continue;
                }
            }
            let merged = if path == "xl/theme/theme1.xml" {
                styles::patch_theme(
                    &raw,
                    self.theme_colors
                        .ok_or_else(|| bad("missing theme colors"))?,
                )?
            } else if path == "xl/styles.xml"
                && self.styles.len() > src.styles.len()
                && self.styles.starts_with(&src.styles)
                && self.differential_styles == src.differential_styles
            {
                append_styles(&raw, &new, src.styles.len())?
            } else {
                merge_document(&raw, &old, &new).map_err(|e| bad(format!("{path}: {e}")))?
            };
            if *original == main {
                book_edit = Some((wire, merged))
            } else {
                parts.stream(original, |w| {
                    wire.encode(w, |encoded| encoded.write_all(&merged))
                })?
            }
        }
        if touched_sheet {
            let (wire, raw) = match book_edit.take() {
                Some(x) => x,
                None => decoded_part(package, &main)?,
            };
            book_edit = Some((wire, force_recalc(&raw)?))
        }
        if let Some((wire, raw)) = book_edit {
            parts.stream(&main, |w| wire.encode(w, |encoded| encoded.write_all(&raw)))?
        }
        package.rewrite(parts, out)
    }
}
/// Special cells and pivot output are copied from the source by the same validated
/// constant patcher used for XLSM. Only an ordinary constant may change here.
fn guarded_constants(
    before: &Worksheet,
    after: &Worksheet,
    old: &[u8],
    new: &[u8],
) -> io::Result<BTreeMap<crate::preserve::worksheet::Point, crate::preserve::Constant>> {
    use crate::preserve::{Constant, worksheet::Point};
    fn layout(xml: &[u8]) -> io::Result<Vec<&[u8]>> {
        Ok(fragment(xml)?
            .children
            .into_iter()
            .filter(|c| !matches!(local(&c.name), "sheetData" | "dimension"))
            .map(|c| &xml[c.span])
            .collect())
    }
    if before.rows != after.rows || layout(old)? != layout(new)? {
        return Err(conflict("structural edit on a metadata worksheet"));
    }
    let mut out = BTreeMap::new();
    for &p in before.cells.keys().chain(after.cells.keys()) {
        let (a, b) = (before.cells.get(&p), after.cells.get(&p));
        if a == b {
            continue;
        }
        if a.map_or(0, |x| x.style) != b.map_or(0, |x| x.style)
            || a.and_then(|x| x.formula.as_ref()) != b.and_then(|x| x.formula.as_ref())
        {
            return Err(conflict("formula or style edit on a metadata worksheet"));
        }
        if a.is_some_and(|x| x.formula.is_some()) {
            continue;
        }
        let value = match b.map(|x| &x.value).unwrap_or(&Scalar::Blank) {
            Scalar::Blank => Constant::Blank,
            Scalar::Number(v) => Constant::Number(*v),
            Scalar::Boolean(v) => Constant::Bool(*v),
            Scalar::Text(v) => Constant::Text(v.clone()),
            Scalar::Error(_) => return Err(conflict("error constant on a metadata worksheet")),
        };
        out.insert(Point(p.0 + 1, p.1 + 1), value);
    }
    Ok(out)
}
fn protected(xml: &[u8], unlock: bool) -> io::Result<bool> {
    let mut r = Reader::from_reader(xml);
    loop {
        match r.read_event().map_err(bad)? {
            Event::Start(e) | Event::Empty(e) => {
                let tag = e.local_name();
                if tag.as_ref() == "sheetProtection" && !unlock {
                    return Err(conflict("protected worksheet"));
                }
                if tag.as_ref() == "pivotTableParts" {
                    return Ok(true);
                }
                for a in e.attributes() {
                    let a = a.map_err(bad)?;
                    if tag.as_ref() == "c" && matches!(a.key.0, "vm" | "cm")
                        || tag.as_ref() == "f"
                            && a.key.0 == "t"
                            && matches!(a.value.as_ref(), "array" | "dataTable")
                    {
                        return Ok(true);
                    }
                }
            }
            Event::Eof => return Ok(false),
            _ => (),
        }
    }
}
fn force_recalc(raw: &[u8]) -> io::Result<Vec<u8>> {
    let root = fragment(raw)?;
    let mut edits = vec![];
    if let Some(c) = root.children.iter().find(|c| local(&c.name) == "calcPr") {
        let n = fragment(&raw[c.span.clone()])?;
        let mut attrs = n.attrs.clone();
        attrs.insert("fullCalcOnLoad".into(), "1".into());
        attrs.insert("forceFullCalc".into(), "1".into());
        attrs.insert("calcCompleted".into(), "0".into());
        let tag = change_open(&raw[c.span.clone()], &n, &attrs)?;
        edits.push((c.span.start + n.open_start..c.span.start + n.open_end, tag))
    } else {
        let end = root
            .children
            .iter()
            .find(|c| {
                matches!(
                    local(&c.name),
                    "oleSize"
                        | "customWorkbookViews"
                        | "pivotCaches"
                        | "smartTagPr"
                        | "smartTagTypes"
                        | "webPublishing"
                        | "fileRecoveryPr"
                        | "webPublishObjects"
                        | "extLst"
                )
            })
            .map_or(root.close_start, |c| c.span.start);
        let prefix = root
            .name
            .rsplit_once(':')
            .map(|v| format!("{}:", v.0))
            .unwrap_or_default();
        edits.push((
            end..end,
            format!(
                "<{prefix}calcPr fullCalcOnLoad=\"1\" forceFullCalc=\"1\" calcCompleted=\"0\"/>"
            )
            .into_bytes(),
        ))
    }
    apply(raw, edits)
}
type Attrs = BTreeMap<String, String>;
fn attrs(e: &BytesStart<'_>) -> io::Result<Attrs> {
    let mut v = Attrs::new();
    for a in e.attributes() {
        let a = a.map_err(bad)?;
        v.insert(
            a.key.0.to_string(),
            a.normalized_value(XmlVersion::Implicit1_0)
                .map_err(bad)?
                .into_owned(),
        );
    }
    Ok(v)
}
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}
#[derive(Debug)]
struct PartChild {
    name: String,
    key: (String, usize),
    span: Range<usize>,
}
struct Fragment {
    name: String,
    attrs: Attrs,
    open_start: usize,
    open_end: usize,
    close_start: usize,
    empty: bool,
    children: Vec<PartChild>,
}
fn fragment(bytes: &[u8]) -> io::Result<Fragment> {
    let mut reader = Reader::from_reader(bytes);
    let mut root = None;
    let mut depth = 0usize;
    let mut counts = BTreeMap::new();
    loop {
        let start = reader.buffer_position() as usize;
        let e = reader.read_event().map_err(bad)?;
        let end = reader.buffer_position() as usize;
        let empty = matches!(&e, Event::Empty(_));
        match e {
            Event::Start(n) | Event::Empty(n) => {
                let name = n.name().0.to_string();
                if depth == 0 {
                    if root.is_some() {
                        return Err(bad("multiple XML roots"));
                    }
                    root = Some(Fragment {
                        name,
                        attrs: attrs(&n)?,
                        open_start: start,
                        open_end: end,
                        close_start: end,
                        empty,
                        children: vec![],
                    })
                } else if depth == 1 {
                    let mut k = name.clone();
                    let keys: &[&str] = match local(&name) {
                        "row" | "c" => &["r"],
                        "sheet" => &["sheetId"],
                        "Relationship" => &["Id"],
                        "Override" => &["PartName"],
                        "Default" => &["Extension"],
                        "col" => &["min"],
                        "comment" | "mergeCell" => &["ref"],
                        "filterColumn" => &["colId"],
                        "ext" => &["uri"],
                        "definedName" => &["name", "localSheetId"],
                        "numFmt" => &["numFmtId"],
                        _ => &[],
                    };
                    if !keys.is_empty() {
                        let a = attrs(&n)?;
                        for &attr in keys {
                            k.push('\0');
                            k.push_str(a.get(attr).map_or("", String::as_str))
                        }
                    }
                    let idx = counts.entry(k.clone()).or_insert(0usize);
                    root.as_mut()
                        .expect("opened root")
                        .children
                        .push(PartChild {
                            name,
                            key: (k, *idx),
                            span: start..end,
                        });
                    *idx += 1
                }
                if !empty {
                    depth += 1
                }
            }
            Event::End(_) => {
                depth = depth.checked_sub(1).ok_or_else(|| bad("unbalanced XML"))?;
                if depth == 0 {
                    root.as_mut()
                        .ok_or_else(|| bad("missing root"))?
                        .close_start = start
                } else if depth == 1 {
                    root.as_mut()
                        .expect("opened root")
                        .children
                        .last_mut()
                        .expect("enclosed child")
                        .span
                        .end = end
                }
            }
            Event::DocType(_) => return Err(bad("DTD is forbidden")),
            Event::Eof => {
                if depth != 0 {
                    return Err(bad("truncated XML"));
                }
                return root.ok_or_else(|| bad("missing XML root"));
            }
            _ => (),
        }
    }
}
type Edit = (Range<usize>, Vec<u8>);
fn apply(bytes: &[u8], mut edits: Vec<Edit>) -> io::Result<Vec<u8>> {
    edits.sort_by_key(|(r, _)| (r.start, r.end));
    let mut pos = 0;
    let mut out = Vec::new();
    for (r, v) in edits {
        if r.start < pos || r.end > bytes.len() {
            return Err(bad("overlapping XML edits"));
        }
        out.extend_from_slice(&bytes[pos..r.start]);
        out.extend(v);
        pos = r.end
    }
    out.extend_from_slice(&bytes[pos..]);
    Ok(out)
}
// Replace only the attribute token being edited, preserving all other tokens,
// their entity spelling, prefixes, whitespace and quotation marks.
fn change_open(bytes: &[u8], f: &Fragment, next: &Attrs) -> io::Result<Vec<u8>> {
    let tag = &bytes[f.open_start..f.open_end];
    let mut i = 1 + f.name.len();
    let mut edits = vec![];
    let ws = |b: u8| b.is_ascii_whitespace();
    while i < tag.len() {
        let begin = i;
        while i < tag.len() && ws(tag[i]) {
            i += 1
        }
        if i == tag.len() || matches!(tag[i], b'/' | b'>') {
            break;
        }
        let start = i;
        while i < tag.len() && !ws(tag[i]) && tag[i] != b'=' {
            i += 1
        }
        let key = std::str::from_utf8(&tag[start..i]).map_err(bad)?;
        while i < tag.len() && ws(tag[i]) {
            i += 1
        }
        if tag.get(i) != Some(&b'=') {
            return Err(bad("invalid attribute"));
        }
        i += 1;
        while i < tag.len() && ws(tag[i]) {
            i += 1
        }
        let q = *tag.get(i).ok_or_else(|| bad("unclosed attribute"))?;
        i += 1;
        let v = i;
        while i < tag.len() && tag[i] != q {
            i += 1
        }
        if i == tag.len() {
            return Err(bad("unclosed attribute"));
        }
        match next.get(key) {
            Some(s) if f.attrs.get(key) != Some(s) => edits.push((v..i, esc(s).into_bytes())),
            None => edits.push((begin..i + 1, vec![])),
            _ => (),
        }
        i += 1
    }
    let at = tag.len() - if f.empty { 2 } else { 1 };
    let mut new = String::new();
    for (k, v) in next {
        if !f.attrs.contains_key(k) {
            new += &format!(" {k}=\"{}\"", esc(v))
        }
    }
    if !new.is_empty() {
        edits.push((at..at, new.into_bytes()))
    }
    apply(tag, edits)
}
/// Excel independently interns fonts, fills, borders and cellXfs. Append resources using the
/// source table lengths. Existing indices, including producer-private style properties, stay valid.
fn append_styles(raw: &[u8], canonical: &[u8], old_xfs: usize) -> io::Result<Vec<u8>> {
    let root = fragment(raw)?;
    let generated = fragment(canonical)?;
    let specs = [
        ("numFmts", "numFmt"),
        ("fonts", "font"),
        ("fills", "fill"),
        ("borders", "border"),
        ("cellXfs", "xf"),
    ];
    let order = [
        "numFmts",
        "fonts",
        "fills",
        "borders",
        "cellStyleXfs",
        "cellXfs",
        "cellStyles",
        "dxfs",
        "tableStyles",
        "colors",
        "extLst",
    ];
    let mut edits = Vec::new();
    let mut offsets = [0; 3];
    for (table, item) in specs {
        let Some(new_group) = generated.children.iter().find(|c| c.name == table) else {
            continue;
        };
        let new_bytes = &canonical[new_group.span.clone()];
        let new = fragment(new_bytes)?;
        let source = root.children.iter().find(|c| local(&c.name) == table);
        let source_bytes = source.map(|s| &raw[s.span.clone()]);
        let old = source_bytes.map(fragment).transpose()?;
        let existing = old.as_ref().map_or(0, |s| {
            s.children.iter().filter(|n| local(&n.name) == item).count()
        });
        if table == "cellXfs" && existing != old_xfs {
            return Err(conflict("cellXfs index correspondence"));
        }
        let offset = usize::from(table == "fills") * 2;
        let first = if table == "numFmts" {
            0
        } else {
            old_xfs + offset
        };
        let mut added = Vec::new();
        let mut count = 0;
        for node in new.children.iter().filter(|c| c.name == item).skip(first) {
            let body = &new_bytes[node.span.clone()];
            let n = fragment(body)?;
            let mut attrs = n.attrs.clone();
            if table == "numFmts" {
                let mut present = false;
                if let (Some(old), Some(bytes)) = (&old, source_bytes) {
                    for old_node in old.children.iter().filter(|c| local(&c.name) == item) {
                        let fmt = fragment(&bytes[old_node.span.clone()])?;
                        if fmt.attrs.get("numFmtId") == attrs.get("numFmtId") {
                            if fmt.attrs.get("formatCode") != attrs.get("formatCode") {
                                return Err(conflict("custom number format ID collision"));
                            }
                            present = true;
                            break;
                        }
                    }
                }
                if present {
                    continue;
                }
            }
            if table == "cellXfs" {
                for (attr, base) in ["fontId", "fillId", "borderId"].into_iter().zip(offsets) {
                    attrs.insert(attr.into(), (base + count).to_string());
                }
                if !root
                    .children
                    .iter()
                    .any(|c| local(&c.name) == "cellStyleXfs")
                {
                    attrs.remove("xfId");
                }
            }
            // Qualify appended subtrees even where the source uses a prefix for SpreadsheetML.
            attrs.insert("xmlns".into(), MAIN.into());
            added.extend(change_open(body, &n, &attrs)?);
            added.extend_from_slice(&body[n.open_end..]);
            count += 1;
        }
        match table {
            "fonts" => offsets[0] = existing,
            "fills" => offsets[1] = existing,
            "borders" => offsets[2] = existing,
            _ => {}
        }
        if count == 0 {
            continue;
        }
        if let (Some(old), Some(source), Some(bytes)) = (old, source, source_bytes) {
            let mut a = old.attrs.clone();
            a.insert("count".into(), (existing + count).to_string());
            let mut open = change_open(bytes, &old, &a)?;
            if old.empty {
                open.truncate(open.len() - 2);
                open.push(b'>');
                open.extend(added);
                open.extend(format!("</{}>", old.name).bytes());
            } else {
                let end = old
                    .children
                    .iter()
                    .rev()
                    .find(|c| local(&c.name) == item)
                    .map_or(old.open_end, |c| c.span.end);
                edits.push((source.span.start + end..source.span.start + end, added));
            }
            edits.push((
                source.span.start + old.open_start..source.span.start + old.open_end,
                open,
            ));
        } else {
            let rank = |name: &str| order.iter().position(|s| *s == name).unwrap_or(order.len());
            let at = root
                .children
                .iter()
                .find(|c| rank(local(&c.name)) > rank(table))
                .map_or(root.close_start, |c| c.span.start);
            let mut group = format!("<{table} xmlns=\"{MAIN}\" count=\"{count}\">").into_bytes();
            group.extend(added);
            group.extend(format!("</{table}>").bytes());
            edits.push((at..at, group));
        }
    }
    apply(raw, edits)
}

fn merge_document(orig: &[u8], old: &[u8], new: &[u8]) -> io::Result<Vec<u8>> {
    if old == new {
        return Ok(orig.to_vec());
    }
    if orig == old {
        return Ok(new.to_vec());
    }
    let o = fragment(orig)?;
    let a = fragment(old)?;
    let b = fragment(new)?;
    if a.name != b.name || a.name != o.name {
        return Err(conflict("qualified element name"));
    }
    if o.name == "c" && old[a.open_end..a.close_start] != new[b.open_end..b.close_start] {
        if let Some(f) = o.children.iter().find(|c| c.name == "f")
            && fragment(&orig[f.span.clone()])?
                .attrs
                .get("t")
                .is_some_and(|t| t == "shared")
        {
            return Err(conflict("editing a shared formula group in place"));
        }
        if matches!(o.attrs.get("t").map(String::as_str), Some("s" | "d"))
            && a.attrs.get("t").map(String::as_str) == Some("inlineStr")
        {
            let index = o
                .children
                .iter()
                .find(|c| c.name == "v")
                .ok_or_else(|| conflict("missing shared-string index"))?;
            let ref_node = fragment(&orig[index.span.clone()])?;
            if !ref_node.attrs.is_empty() || !ref_node.children.is_empty() {
                return Err(conflict("metadata on shared-string index"));
            }
            let prior = a
                .children
                .iter()
                .find(|c| c.name == "is")
                .ok_or_else(|| conflict("missing normalized inline string"))?;
            let mut at = o.attrs.clone();
            at.insert("t".into(), "inlineStr".into());
            let adjusted = apply(
                orig,
                vec![
                    (o.open_start..o.open_end, change_open(orig, &o, &at)?),
                    (index.span.clone(), old[prior.span.clone()].to_vec()),
                ],
            )?;
            return merge_document(&adjusted, old, new);
        }
    }
    if o.name == "is" && o.children.iter().any(|c| c.name == "r") {
        return Err(conflict(
            "preserving rich-text runs while changing the value",
        ));
    }
    let attrs_to_change: BTreeSet<_> = a
        .attrs
        .keys()
        .chain(b.attrs.keys())
        .filter(|k| a.attrs.get(*k) != b.attrs.get(*k))
        .collect();
    let mut result = o.attrs.clone();
    for k in attrs_to_change {
        if o.attrs.contains_key(k) && o.attrs.get(k) != a.attrs.get(k) {
            return Err(conflict(&format!("{}@{k}", o.name)));
        }
        if let Some(v) = b.attrs.get(k) {
            result.insert(k.clone(), v.clone());
        } else {
            result.remove(k);
        }
    }
    // Imported relationship/style indices may differ from the canonical writer's
    // indices. Changed attributes must have an unambiguous source correspondence.
    let mut edits = vec![];
    let mut opening = change_open(orig, &o, &result)?;
    if a.children.is_empty() && b.children.is_empty() {
        let old_text = &old[a.open_end..a.close_start];
        let new_text = &new[b.open_end..b.close_start];
        if old_text != new_text {
            if !o.children.is_empty() {
                return Err(conflict("rich or extension content in changed text"));
            }
            if &orig[o.open_end..o.close_start] != old_text {
                return Err(conflict("text encoding or rich runs"));
            }
            if o.empty {
                opening.truncate(opening.len() - 2);
                opening.push(b'>');
                opening.extend(new_text);
                opening.extend_from_slice(format!("</{}>", o.name).as_bytes());
            } else {
                edits.push((o.open_end..o.close_start, new_text.to_vec()))
            }
        }
        edits.push((o.open_start..o.open_end, opening));
        return apply(orig, edits);
    }
    let ac: BTreeMap<_, _> = a.children.iter().map(|c| (&c.key, c)).collect();
    let bc: BTreeMap<_, _> = b.children.iter().map(|c| (&c.key, c)).collect();
    let oc: BTreeMap<_, _> = o.children.iter().map(|c| (&c.key, c)).collect();
    let mut adds = vec![];
    for c in &a.children {
        if !bc.contains_key(&c.key)
            && let Some(raw) = oc.get(&c.key)
        {
            if orig[raw.span.clone()] != old[c.span.clone()] {
                return Err(conflict("removal of element with unmodeled content"));
            }
            edits.push((raw.span.clone(), vec![]))
        }
    }
    for (i, c) in b.children.iter().enumerate() {
        let updated = &new[c.span.clone()];
        let orig_child = oc.get(&c.key);
        match ac.get(&c.key) {
            Some(prior) if &old[prior.span.clone()] == updated => continue,
            Some(prior) if orig_child.is_some() => {
                let raw = orig_child.expect("checked above");
                edits.push((
                    raw.span.clone(),
                    merge_document(&orig[raw.span.clone()], &old[prior.span.clone()], updated)?,
                ));
                continue;
            }
            None if orig_child.is_some() => {
                return Err(conflict("new child collides with existing source element"));
            }
            _ => (),
        }
        if o.children
            .iter()
            .any(|raw| local(&raw.name) == local(&c.name) && raw.name != c.name)
            || matches!(c.name.as_str(), "row" | "c")
                && o.children
                    .iter()
                    .any(|raw| raw.name == c.name && raw.key.0.ends_with('\0'))
        {
            return Err(conflict("ambiguous qualified or implicit child identity"));
        }
        let at = b
            .children
            .iter()
            .skip(i + 1)
            .find_map(|next| oc.get(&next.key).map(|c| c.span.start))
            .unwrap_or(o.close_start);
        adds.push((at, updated.to_vec()))
    }
    if o.empty && !adds.is_empty() {
        opening.truncate(opening.len() - 2);
        opening.push(b'>');
        for (_, v) in adds {
            opening.extend(v)
        }
        opening.extend_from_slice(format!("</{}>", o.name).as_bytes())
    } else {
        for (at, v) in adds {
            edits.push((at..at, v))
        }
    }
    edits.push((o.open_start..o.open_end, opening));
    apply(orig, edits)
}
