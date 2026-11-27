use super::*;
pub const EMU_PER_POINT: i64 = 12_700;
pub const EMU_PER_TWIP: i64 = 635;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Twips(pub i64);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HalfPoints(pub i64);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Emu(pub i64);
impl Twips {
    pub fn emu(self) -> Option<Emu> {
        self.0.checked_mul(EMU_PER_TWIP).map(Emu)
    }
}
impl HalfPoints {
    pub fn emu(self) -> Option<Emu> {
        self.0.checked_mul(EMU_PER_POINT / 2).map(Emu)
    }
}
fn number(n: Option<&str>) -> io::Result<Option<i64>> {
    n.map(|v| v.parse().map_err(invalid)).transpose()
}
fn measure(e: Option<&Element>, name: &str) -> io::Result<Option<Twips>> {
    number(e.and_then(|e| e.attr(name))).map(|n| n.map(Twips))
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub width: Option<Twips>,
    pub space: Option<Twips>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub break_type: Option<String>,
    pub width: Option<Twips>,
    pub height: Option<Twips>,
    pub orientation: Option<String>,
    pub margins: [Option<Twips>; 4],
    pub columns: Vec<Column>,
    pub equal_width: Option<bool>,
    pub column_count: Option<i64>,
    pub column_gap: Option<Twips>,
    pub first_page: bool,
    pub bands: BTreeMap<(String, String), String>,
    pub source: Element,
}
fn on(s: Option<&str>) -> bool {
    !matches!(s, Some("0" | "false" | "off"))
}
impl Section {
    /// Clamp a user-entered margin for a newly authored section. Imported signed
    /// margins are retained by read() and element(), including negative vertical margins.
    pub fn set_authoring_margins(&mut self, margins: [Twips; 4]) {
        self.margins = margins.map(|n| Some(Twips(n.0.max(0))))
    }
    pub fn read(e: &Element) -> io::Result<Self> {
        let size = e.child("w", "pgSz");
        let margin = e.child("w", "pgMar");
        let cols = e.child("w", "cols");
        let mut bands = BTreeMap::new();
        for n in e
            .elements()
            .filter(|n| n.is("w", "headerReference") || n.is("w", "footerReference"))
        {
            if let (Some(t), Some(id)) = (n.attr("w:type"), n.attr("r:id")) {
                bands.insert(
                    (n.local().trim_end_matches("Reference").into(), t.into()),
                    id.into(),
                );
            }
        }
        Ok(Self {
            break_type: e
                .child("w", "type")
                .and_then(|n| n.attr("w:val"))
                .map(str::to_owned),
            width: measure(size, "w:w")?,
            height: measure(size, "w:h")?,
            orientation: size.and_then(|n| n.attr("w:orient")).map(str::to_owned),
            margins: [
                measure(margin, "w:top")?,
                measure(margin, "w:right")?,
                measure(margin, "w:bottom")?,
                measure(margin, "w:left")?,
            ],
            columns: cols
                .into_iter()
                .flat_map(|c| c.children_named("w", "col"))
                .map(|c| {
                    Ok(Column {
                        width: measure(Some(c), "w:w")?,
                        space: measure(Some(c), "w:space")?,
                    })
                })
                .collect::<io::Result<_>>()?,
            equal_width: cols
                .and_then(|c| c.attr("w:equalWidth"))
                .map(|v| on(Some(v))),
            column_count: number(cols.and_then(|c| c.attr("w:num")))?,
            column_gap: measure(cols, "w:space")?,
            first_page: e.child("w", "titlePg").is_some_and(|v| on(v.attr("w:val"))),
            bands,
            source: e.clone(),
        })
    }
    /// Missing band relationships at section N inherit from the preceding section.
    pub fn link_to_previous(&self, kind: &str, variant: &str) -> bool {
        !self.bands.contains_key(&(kind.into(), variant.into()))
    }
    pub fn effective_band<'a>(
        sections: &'a [Self],
        index: usize,
        kind: &str,
        variant: &str,
    ) -> Option<&'a str> {
        sections.get(..=index)?.iter().rev().find_map(|s| {
            s.bands
                .get(&(kind.into(), variant.into()))
                .map(String::as_str)
        })
    }
    pub fn element(&self) -> Element {
        let mut n = self.source.clone();
        // Keep unrelated section properties (numbering, line numbers, borders, etc.)
        // in their original order; insert changed children in ECMA-376 sequence.
        const ORDER: &[&str] = &[
            "headerReference",
            "footerReference",
            "footnotePr",
            "endnotePr",
            "type",
            "pgSz",
            "pgMar",
            "paperSrc",
            "pgBorders",
            "lnNumType",
            "pgNumType",
            "cols",
            "formProt",
            "vAlign",
            "noEndnote",
            "titlePg",
            "textDirection",
            "bidi",
            "rtlGutter",
            "docGrid",
            "printerSettings",
            "sectPrChange",
        ];
        fn replace(n: &mut Element, tag: &str, new: Vec<Element>) {
            let old = n
                .elements()
                .filter(|e| e.is("w", tag))
                .cloned()
                .collect::<Vec<_>>();
            if old == new {
                return;
            }
            let rank = |name: &str| ORDER.iter().position(|&s| s == name).unwrap_or(usize::MAX);
            n.children
                .retain(|c| !c.as_element().is_some_and(|e| e.is("w", tag)));
            let at = n
                .children
                .iter()
                .position(|c| c.as_element().is_some_and(|e| rank(e.local()) > rank(tag)))
                .unwrap_or(n.children.len());
            n.children
                .splice(at..at, new.into_iter().map(Content::Element));
        }
        fn attrs(n: &mut Element, tag: &str, values: &[(&str, Option<String>)]) {
            let old = n.child("w", tag).cloned();
            if old.is_none() && values.iter().all(|(_, v)| v.is_none()) {
                return;
            }
            let mut child = old.unwrap_or_else(|| Element::word(tag));
            for (name, val) in values {
                if let Some(v) = val {
                    child.set_attr(name, v)
                } else {
                    child.remove_attr(name)
                }
            }
            replace(n, tag, vec![child]);
        }
        for (kind, tag) in [("header", "headerReference"), ("footer", "footerReference")] {
            let mut out = vec![];
            for ((k, var), id) in &self.bands {
                if k == kind {
                    let mut e = n
                        .children_named("w", tag)
                        .find(|e| e.attr("w:type") == Some(var))
                        .cloned()
                        .unwrap_or_else(|| Element::word(tag));
                    e.set_attr("w:type", var);
                    e.set_attr("r:id", id);
                    out.push(e);
                }
            }
            replace(&mut n, tag, out);
        }
        attrs(&mut n, "type", &[("w:val", self.break_type.clone())]);
        let raw = |v: Option<Twips>| v.map(|n| n.0.to_string());
        attrs(
            &mut n,
            "pgSz",
            &[
                ("w:w", raw(self.width)),
                ("w:h", raw(self.height)),
                ("w:orient", self.orientation.clone()),
            ],
        );
        attrs(
            &mut n,
            "pgMar",
            &[
                ("w:top", raw(self.margins[0])),
                ("w:right", raw(self.margins[1])),
                ("w:bottom", raw(self.margins[2])),
                ("w:left", raw(self.margins[3])),
            ],
        );
        attrs(
            &mut n,
            "cols",
            &[
                (
                    "w:equalWidth",
                    self.equal_width.map(|v| u8::from(v).to_string()),
                ),
                ("w:num", self.column_count.map(|v| v.to_string())),
                ("w:space", raw(self.column_gap)),
            ],
        );
        if let Some(cols) = n.child_mut("w", "cols") {
            let old = cols.children_named("w", "col").cloned().collect::<Vec<_>>();
            let new = self
                .columns
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let mut e = old.get(i).cloned().unwrap_or_else(|| Element::word("col"));
                    for (k, v) in [("w:w", c.width), ("w:space", c.space)] {
                        if let Some(t) = v {
                            e.set_attr(k, t.0.to_string())
                        } else {
                            e.remove_attr(k)
                        }
                    }
                    e
                })
                .collect::<Vec<_>>();
            if old != new {
                cols.children
                    .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "col")));
                for e in new {
                    cols.push(e)
                }
            }
        }
        if self.first_page != n.child("w", "titlePg").is_some_and(|e| on(e.attr("w:val"))) {
            replace(
                &mut n,
                "titlePg",
                if self.first_page {
                    vec![Element::word("titlePg")]
                } else {
                    vec![]
                },
            );
        }
        n
    }
}
impl Default for Section {
    fn default() -> Self {
        Self {
            break_type: Some("nextPage".into()),
            width: Some(Twips(11906)),
            height: Some(Twips(16838)),
            orientation: None,
            margins: [
                Some(Twips(1440)),
                Some(Twips(1803)),
                Some(Twips(1440)),
                Some(Twips(1803)),
            ],
            columns: vec![],
            equal_width: None,
            column_count: Some(1),
            column_gap: Some(Twips(720)),
            first_page: false,
            bands: BTreeMap::new(),
            source: Element::word("sectPr"),
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FloatingObject {
    pub x: Option<Emu>,
    pub y: Option<Emu>,
    pub width: Emu,
    pub height: Emu,
    pub horizontal_relative_to: Option<String>,
    pub vertical_relative_to: Option<String>,
    pub has_text_box: bool,
}
impl FloatingObject {
    fn read(n: &Element) -> io::Result<Self> {
        let h = n.child("wp", "positionH");
        let v = n.child("wp", "positionV");
        let ext = n
            .child("wp", "extent")
            .ok_or_else(|| invalid("missing floating object extent"))?;
        let offset = |axis: Option<&Element>| -> io::Result<Option<Emu>> {
            number(
                axis.and_then(|v| v.child("wp", "posOffset"))
                    .map(Element::text)
                    .as_deref(),
            )
            .map(|n| n.map(Emu))
        };
        Ok(Self {
            x: offset(h)?,
            y: offset(v)?,
            width: Emu(number(ext.attr("cx"))?.ok_or_else(|| invalid("missing cx"))?),
            height: Emu(number(ext.attr("cy"))?.ok_or_else(|| invalid("missing cy"))?),
            horizontal_relative_to: h.and_then(|h| h.attr("relativeFrom")).map(str::to_owned),
            vertical_relative_to: v.and_then(|v| v.attr("relativeFrom")).map(str::to_owned),
            has_text_box: !n.descendants("w", "txbxContent").is_empty(),
        })
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    pub instruction: String,
    pub locked: bool,
    pub cached: String,
    pub complex: bool,
}
impl Document {
    pub fn sections(&self) -> io::Result<Vec<Section>> {
        self.body()
            .descendants("w", "sectPr")
            .into_iter()
            .map(Section::read)
            .collect()
    }
    pub fn floating_objects(&self) -> io::Result<Vec<FloatingObject>> {
        self.main
            .descendants("wp", "anchor")
            .into_iter()
            .map(FloatingObject::read)
            .collect()
    }
    pub fn fields(&self) -> io::Result<Vec<Field>> {
        let mut fields = vec![];
        for root in std::iter::once(&self.main).chain(self.parts.values().filter(|n| {
            ["hdr", "ftr", "footnotes", "endnotes"]
                .iter()
                .any(|s| n.is("w", s))
        })) {
            let mut open = vec![];
            scan_fields(root, &mut fields, &mut open)?;
            if !open.is_empty() {
                return Err(invalid("unclosed complex field"));
            }
        }
        Ok(fields)
    }
    /// Resolve style defaults, basedOn chains, character styles and direct formatting.
    pub fn resolved_style(&self, p: &Element, r: &Element) -> io::Result<ResolvedStyle> {
        let styles = self.parts.values().find(|e| e.is("w", "styles"));
        let mut out = ResolvedStyle::default();
        let pp = p.child("w", "pPr");
        let rp = r.child("w", "rPr");
        if let Some(s) = styles {
            if let Some(defaults) = s.child("w", "docDefaults") {
                if let Some(n) = defaults
                    .child("w", "rPrDefault")
                    .and_then(|n| n.child("w", "rPr"))
                {
                    out.merge(n, false)?
                }
                if let Some(n) = defaults
                    .child("w", "pPrDefault")
                    .and_then(|n| n.child("w", "pPr"))
                {
                    out.merge(n, false)?
                }
            }
            for (ty, explicit) in [
                ("paragraph", pp.and_then(|p| p.child("w", "pStyle"))),
                ("character", rp.and_then(|p| p.child("w", "rStyle"))),
            ] {
                let id = explicit.and_then(|v| v.attr("w:val")).or_else(|| {
                    s.children_named("w", "style")
                        .find(|v| {
                            v.attr("w:type") == Some(ty)
                                && v.attr("w:default").is_some_and(|s| on(Some(s)))
                        })
                        .and_then(|v| v.attr("w:styleId"))
                });
                let mut seen = BTreeSet::new();
                let mut chain = vec![];
                let mut next = id;
                while let Some(id) = next {
                    if !seen.insert(id) {
                        return Err(invalid("cyclic Word style inheritance"));
                    }
                    let Some(n) = s
                        .children_named("w", "style")
                        .find(|n| n.attr("w:styleId") == Some(id))
                    else {
                        break;
                    };
                    chain.push(n);
                    next = n.child("w", "basedOn").and_then(|e| e.attr("w:val"));
                }
                for n in chain.into_iter().rev() {
                    for e in n
                        .elements()
                        .filter(|e| e.is("w", "rPr") || e.is("w", "pPr"))
                    {
                        out.merge(e, true)?
                    }
                }
            }
        }
        for n in pp.into_iter().chain(rp) {
            out.merge(n, false)?
        }
        Ok(out)
    }
}
#[derive(Clone, Default, Debug, Eq, PartialEq)]
pub struct ResolvedStyle {
    pub east_asia: Option<String>,
    pub ascii: Option<String>,
    pub high_ansi: Option<String>,
    pub size: Option<HalfPoints>,
    pub bold: bool,
    pub italic: bool,
    pub alignment: Option<String>,
    pub color: Option<String>,
}
impl ResolvedStyle {
    fn merge(&mut self, pr: &Element, style: bool) -> io::Result<()> {
        if let Some(f) = pr.child("w", "rFonts") {
            for (slot, k) in [
                (&mut self.east_asia, "w:eastAsia"),
                (&mut self.ascii, "w:ascii"),
                (&mut self.high_ansi, "w:hAnsi"),
            ] {
                if let Some(v) = f.attr(k) {
                    *slot = Some(v.into())
                }
            }
        }
        for (slot, k) in [(&mut self.bold, "b"), (&mut self.italic, "i")] {
            if let Some(n) = pr.child("w", k) {
                let v = on(n.attr("w:val"));
                if style { *slot ^= v } else { *slot = v }
            }
        }
        if let Some(n) = pr.child("w", "sz") {
            self.size = number(n.attr("w:val"))?.map(HalfPoints)
        }
        for (slot, k) in [(&mut self.color, "color"), (&mut self.alignment, "jc")] {
            if let Some(v) = pr.child("w", k).and_then(|e| e.attr("w:val")) {
                *slot = Some(v.into())
            }
        }
        Ok(())
    }
}
fn scan_fields(
    root: &Element,
    fields: &mut Vec<Field>,
    open: &mut Vec<(Field, bool)>,
) -> io::Result<()> {
    if root.is("w", "fldSimple") {
        fields.push(Field {
            instruction: root.attr("w:instr").unwrap_or("").into(),
            locked: root.attr("w:fldLock").is_some_and(|s| on(Some(s))),
            cached: root
                .descendants("w", "t")
                .iter()
                .map(|e| e.text())
                .collect(),
            complex: false,
        });
        return Ok(());
    }
    if root.is("w", "fldChar") {
        match root.attr("w:fldCharType") {
            Some("begin") => open.push((
                Field {
                    instruction: String::new(),
                    locked: root.attr("w:fldLock").is_some_and(|s| on(Some(s))),
                    cached: String::new(),
                    complex: true,
                },
                false,
            )),
            Some("separate") => {
                open.last_mut()
                    .ok_or_else(|| invalid("field separator outside field"))?
                    .1 = true
            }
            Some("end") => {
                let (f, _) = open.pop().ok_or_else(|| invalid("unmatched field end"))?;
                if let Some((outer, true)) = open.last_mut() {
                    outer.cached.push_str(&f.cached)
                }
                fields.push(f)
            }
            _ => return Err(invalid("unknown field character")),
        }
    }
    if let Some((field, cache)) = open.last_mut() {
        if root.is("w", "instrText") && !*cache {
            field.instruction.push_str(&root.text())
        } else if root.is("w", "t") && *cache {
            field.cached.push_str(&root.text())
        }
    }
    for e in root.elements() {
        scan_fields(e, fields, open)?
    }
    Ok(())
}
pub fn simple_field(instruction: &str, locked: bool, cached: &str) -> Element {
    let mut n = Element::word("fldSimple")
        .with_attr("w:instr", instruction)
        .with(run(cached));
    if locked {
        n.set_attr("w:fldLock", "1")
    }
    n
}

/// Word's local editor addresses text using UTF-16 story positions. Each paragraph
/// has an opening and closing position and each inline non-text object occupies one.
/// Field results, revisions and inline objects split the searchable ordinary runs.
pub fn find_body_text(body: &Element, needle: &str) -> Vec<std::ops::Range<usize>> {
    let mut hits = vec![];
    if needle.is_empty() {
        return hits;
    }
    fn flush(s: &mut String, start: usize, needle: &str, hits: &mut Vec<std::ops::Range<usize>>) {
        let mut prior = 0;
        let mut utf16 = start;
        for (pos, value) in s.match_indices(needle) {
            utf16 += s[prior..pos].encode_utf16().count();
            let end = utf16 + value.encode_utf16().count();
            hits.push(utf16..end);
            prior = pos + value.len();
            utf16 = end;
        }
        s.clear();
    }
    let mut at = 0;
    let mut field = 0usize;
    for n in body.elements() {
        if !n.is("w", "p") {
            if !n.is("w", "sectPr") {
                at += 1
            }
            continue;
        }
        at += 1;
        let mut start = at;
        let mut segment = String::new();
        for c in n.elements() {
            if c.is("w", "pPr") {
                continue;
            }
            if !c.is("w", "r") {
                flush(&mut segment, start, needle, &mut hits);
                at += 1;
                start = at;
                continue;
            }
            for child in c.elements() {
                if child.is("w", "rPr") {
                    continue;
                }
                if child.is("w", "t") && field == 0 {
                    let s = child.text();
                    at += s.encode_utf16().count();
                    segment.push_str(&s);
                } else {
                    flush(&mut segment, start, needle, &mut hits);
                    if child.is("w", "fldChar") {
                        match child.attr("w:fldCharType") {
                            Some("begin") => field += 1,
                            Some("end") => field = field.saturating_sub(1),
                            _ => (),
                        }
                    }
                    at += if child.is("w", "t") {
                        child.text().encode_utf16().count()
                    } else {
                        1
                    };
                    start = at;
                }
            }
        }
        flush(&mut segment, start, needle, &mut hits);
        at += 1;
    }
    hits
}
