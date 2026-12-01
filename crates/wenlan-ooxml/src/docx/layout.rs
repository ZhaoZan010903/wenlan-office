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
    /// A section ends at the first paragraph section break at or after the editing block.
    pub fn edit_section_at(
        &mut self,
        block: usize,
        edit: impl FnOnce(&mut Section),
    ) -> io::Result<()> {
        self.check_editable()?;
        self.ensure_word_prefix()?;
        let mut rank = 0;
        let body = self.body_mut();
        for child in body.elements_mut() {
            let section = if child.is("w", "sectPr") {
                Some(child)
            } else {
                let past = rank >= block;
                rank += 1;
                if past && child.is("w", "p") {
                    child
                        .child_mut("w", "pPr")
                        .and_then(|p| p.child_mut("w", "sectPr"))
                } else {
                    None
                }
            };
            if let Some(node) = section {
                let mut sec = Section::read(node)?;
                edit(&mut sec);
                *node = sec.element();
                return Ok(());
            }
        }
        let mut sec = Section::default();
        edit(&mut sec);
        body.push(sec.element());
        Ok(())
    }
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
    pub fn added_binary(&self, path: &str) -> Option<&[u8]> {
        self.additions
            .iter()
            .find(|p| !p.external && p.name == path)?
            .binary
            .as_deref()
    }
    pub fn load_theme_fonts<R: Read + Seek>(&mut self, pkg: &mut Package<R>) -> io::Result<()> {
        if let Some(name) = self
            .known_relationships
            .iter()
            .find(|r| !r.external && r.kind.ends_with("/theme"))
            .map(|r| r.target.clone())
            && !self.parts.contains_key(&name)
        {
            let (root, source) = read_xml(pkg, &name, &mut 1_000_000)?;
            self.parts.insert(name.clone(), root);
            self.sources.insert(name, source);
        }
        Ok(())
    }
    fn font_alias(&self, name: &str) -> Option<String> {
        let (group, face) = match name {
            "+mj-ea" => ("majorFont", "ea"),
            "+mn-ea" => ("minorFont", "ea"),
            "+mj-lt" => ("majorFont", "latin"),
            "+mn-lt" => ("minorFont", "latin"),
            _ => return None,
        };
        let theme = self.parts.values().find(|p| p.is("a", "theme"));
        let family = theme.and_then(|t| t.descendants("a", group).first().copied());
        let key = family
            .and_then(|f| f.child("a", face))
            .and_then(|n| n.attr("typeface"))
            .filter(|v| !v.is_empty())
            .or_else(|| {
                if face != "ea" {
                    return None;
                }
                family?
                    .children_named("a", "font")
                    .find(|n| n.attr("script") == Some("Hans"))
                    .and_then(|n| n.attr("typeface"))
            });
        Some(
            key.unwrap_or(if face == "ea" { "SimSun" } else { "Cambria" })
                .into(),
        )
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
        for slot in [&mut out.ascii, &mut out.east_asia, &mut out.high_ansi] {
            if let Some(font) = slot.as_deref().and_then(|name| self.font_alias(name)) {
                *slot = Some(font);
            }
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
    pub underline: bool,
    pub strike: bool,
    pub alignment: Option<String>,
    pub color: Option<String>,
    pub highlight: Option<String>,
    pub indent_left: Option<Twips>,
    pub indent_right: Option<Twips>,
    pub line: Option<i64>,
    pub line_rule: Option<String>,
    pub tabs: Vec<i64>,
    pub tab_alignment: BTreeMap<i64, String>,
    pub shading: Option<String>,
    pub edges: [Option<(String, i64)>; 4],
    pub first_line_indent: Option<Twips>,
    pub list_num_id: Option<i64>,
    pub list_ilvl: Option<u8>,
}
impl ResolvedStyle {
    fn merge(&mut self, pr: &Element, style: bool) -> io::Result<()> {
        if let Some(sp) = pr.child("w", "spacing") {
            if let Some(v) = sp.attr("w:line") {
                self.line = Some(v.parse().map_err(invalid)?);
            }
            if let Some(v) = sp.attr("w:lineRule") {
                self.line_rule = Some(v.into());
            }
        }
        if let Some(ind) = pr
            .child("w", "ind")
            .and_then(|n| n.attr("w:end").or_else(|| n.attr("w:right")))
        {
            self.indent_right = Some(Twips(ind.parse().map_err(invalid)?));
        }
        if let Some(tabs) = pr.child("w", "tabs") {
            for t in tabs.children_named("w", "tab") {
                if let Some(pos) = t.attr("w:pos").and_then(|n| n.parse().ok()) {
                    self.tabs.retain(|x| *x != pos);
                    self.tab_alignment.remove(&pos);
                    if t.attr("w:val") != Some("clear") {
                        self.tabs.push(pos);
                        if let Some(kind @ ("right" | "end" | "center" | "decimal")) =
                            t.attr("w:val")
                        {
                            self.tab_alignment.insert(pos, kind.to_owned());
                        }
                    }
                }
            }
            self.tabs.sort_unstable();
        }
        if let Some(shd) = pr.child("w", "shd") {
            self.shading = shd
                .attr("w:fill")
                .filter(|s| *s != "auto")
                .map(str::to_string);
        }
        if let Some(border) = pr.child("w", "pBdr") {
            for (i, k) in ["top", "right", "bottom", "left"].iter().enumerate() {
                if let Some(n) = border.child("w", k) {
                    self.edges[i] =
                        (!matches!(n.attr("w:val"), None | Some("nil" | "none"))).then(|| {
                            (
                                n.attr("w:color").unwrap_or("auto").to_owned(),
                                n.attr("w:sz").and_then(|v| v.parse().ok()).unwrap_or(4),
                            )
                        });
                }
            }
        }
        if let Some(f) = pr.child("w", "rFonts") {
            for (slot, k) in [
                (&mut self.east_asia, "w:eastAsia"),
                (&mut self.ascii, "w:ascii"),
                (&mut self.high_ansi, "w:hAnsi"),
            ] {
                if let Some(v) = f.attr(match k {
                    "w:eastAsia" => "w:eastAsiaTheme",
                    "w:ascii" => "w:asciiTheme",
                    _ => "w:hAnsiTheme",
                }) {
                    *slot = Some(
                        match v {
                            "minorEastAsia" => "+mn-ea",
                            "majorEastAsia" => "+mj-ea",
                            "minorAscii" | "minorHAnsi" => "+mn-lt",
                            "majorAscii" | "majorHAnsi" => "+mj-lt",
                            x => x,
                        }
                        .into(),
                    );
                } else if let Some(v) = f.attr(k) {
                    *slot = Some(v.into())
                }
            }
        }
        for (slot, k) in [
            (&mut self.bold, "b"),
            (&mut self.italic, "i"),
            (&mut self.strike, "strike"),
        ] {
            if let Some(n) = pr.child("w", k) {
                let v = on(n.attr("w:val"));
                if style { *slot ^= v } else { *slot = v }
            }
        }
        if let Some(n) = pr.child("w", "dstrike") {
            let v = on(n.attr("w:val"));
            if style {
                self.strike ^= v;
            } else if v {
                self.strike = true;
            }
        }
        if let Some(u) = pr.child("w", "u") {
            self.underline = !matches!(u.attr("w:val"), Some("none" | "0" | "false"));
        }
        if let Some(n) = pr.child("w", "sz") {
            self.size = number(n.attr("w:val"))?.map(HalfPoints)
        }
        for (slot, k) in [(&mut self.color, "color"), (&mut self.alignment, "jc")] {
            if let Some(v) = pr.child("w", k).and_then(|e| e.attr("w:val")) {
                if !v.eq_ignore_ascii_case("auto") {
                    *slot = Some(v.into())
                }
            }
        }
        if let Some(v) = pr.child("w", "highlight").and_then(|e| e.attr("w:val")) {
            if !v.eq_ignore_ascii_case("none") {
                self.highlight = Some(v.into());
            } else {
                self.highlight = None;
            }
        } else if let Some(v) = pr.child("w", "shd").and_then(|e| e.attr("w:fill")) {
            if !v.eq_ignore_ascii_case("auto") && !v.eq_ignore_ascii_case("clear") && !v.is_empty()
            {
                self.highlight = Some(v.into());
            }
        }
        if let Some(ind) = pr.child("w", "ind") {
            if let Some(left) = measure(Some(ind), "w:left")?.or(measure(Some(ind), "w:start")?) {
                self.indent_left = Some(left);
            }
            if let Some(first) = measure(Some(ind), "w:firstLine")? {
                self.first_line_indent = Some(first);
            } else if let Some(hanging) = measure(Some(ind), "w:hanging")? {
                self.first_line_indent = Some(Twips(-hanging.0));
            }
        }
        if let Some(num_pr) = pr.child("w", "numPr") {
            if let Some(id) = number(num_pr.child("w", "numId").and_then(|e| e.attr("w:val")))? {
                self.list_num_id = (id > 0).then_some(id);
            }
            if let Some(lvl) = number(num_pr.child("w", "ilvl").and_then(|e| e.attr("w:val")))? {
                self.list_ilvl = u8::try_from(lvl.clamp(0, 8)).ok();
            }
        }
        Ok(())
    }
}

/// One resolved text run inside a Word paragraph with its own style.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StyledRunData {
    pub text: String,
    pub style: ResolvedStyle,
}

/// Vertical merge state for a Word table cell (`w:vMerge`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VerticalMerge {
    #[default]
    None,
    Restart,
    Continue,
}

/// Resolved cell border presence / color.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CellBorders {
    /// Top, right, bottom and left widths, in OOXML eighths of a point.
    pub widths: [i64; 4],
    pub top: Option<String>,
    pub right: Option<String>,
    pub bottom: Option<String>,
    pub left: Option<String>,
}

/// Rich parsed Word table cell preserving spans, shading, borders, and per-run text.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ParsedCell {
    pub text: String,
    pub runs: Vec<StyledRunData>,
    pub col_span: usize,
    pub row_span: usize,
    pub v_merge: VerticalMerge,
    pub vertical: Option<String>,
    pub width: Option<Twips>,
    pub fill: Option<String>,
    pub borders: CellBorders,
    pub bold: bool,
    pub alignment: Option<String>,
}

/// Rich parsed Word table row.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ParsedRow {
    pub is_header: bool,
    pub cells: Vec<ParsedCell>,
}

/// Rich parsed Word table (`w:tbl`) preserving grid column widths, merged cells, and shading.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ParsedTable {
    pub grid_cols: Vec<Twips>,
    pub rows: Vec<ParsedRow>,
    pub header_rows: usize,
}

/// Tracks list counters across paragraphs per `(numId, ilvl)`.
#[derive(Clone, Debug, Default)]
pub struct ListTracker {
    counters: BTreeMap<(i64, u8), u32>,
}

impl Document {
    /// Resolve every text run inside a paragraph with its own individual `ResolvedStyle`.
    pub fn resolved_runs(&self, p: &Element) -> io::Result<Vec<StyledRunData>> {
        let mut out = Vec::new();
        for child in p.elements() {
            if child.is("w", "r") {
                self.collect_run_data(p, child, &mut out)?;
            } else if child.is("w", "hyperlink") || child.is("w", "ins") || child.is("w", "sdt") {
                for r in child.descendants("w", "r") {
                    self.collect_run_data(p, r, &mut out)?;
                }
            }
        }
        Ok(out)
    }

    fn collect_run_data(
        &self,
        p: &Element,
        r: &Element,
        out: &mut Vec<StyledRunData>,
    ) -> io::Result<()> {
        let mut text = String::new();
        for n in r.elements() {
            if n.is("w", "t") {
                text.push_str(&n.text());
            } else if n.is("w", "tab") {
                text.push('\t');
            } else if n.is("w", "br") && !matches!(n.attr("w:type"), Some("page" | "column")) {
                text.push('\n');
            }
        }
        if text.is_empty() {
            return Ok(());
        }
        let style = self.resolved_style(p, r)?;
        if let Some(prev) = out.last_mut().filter(|prev| prev.style == style) {
            prev.text.push_str(&text);
        } else {
            out.push(StyledRunData { text, style });
        }
        Ok(())
    }

    /// Resolve a Word list marker (`w:numPr`) using `word/numbering.xml` and update counters.
    pub fn resolve_list_marker(
        &self,
        num_id: i64,
        ilvl: u8,
        tracker: &mut ListTracker,
    ) -> Option<String> {
        if num_id <= 0 {
            return None;
        }
        let numbering = self.parts.values().find(|e| e.is("w", "numbering"));
        let (num_fmt, lvl_text, start_at) = numbering
            .and_then(|root| {
                let num = root.children_named("w", "num").find(|n| {
                    n.attr("w:numId").and_then(|v| v.parse::<i64>().ok()) == Some(num_id)
                })?;
                let abs_id = num.child("w", "abstractNumId")?.attr("w:val")?;
                let abs = root
                    .children_named("w", "abstractNum")
                    .find(|a| a.attr("w:abstractNumId") == Some(abs_id))?;
                let lvl = abs
                    .children_named("w", "lvl")
                    .find(|l| l.attr("w:ilvl").and_then(|v| v.parse::<u8>().ok()) == Some(ilvl))?;
                let fmt = lvl
                    .child("w", "numFmt")
                    .and_then(|e| e.attr("w:val"))
                    .unwrap_or("decimal")
                    .to_owned();
                let txt = lvl
                    .child("w", "lvlText")
                    .and_then(|e| e.attr("w:val"))
                    .unwrap_or("%1.")
                    .to_owned();
                let start = lvl
                    .child("w", "start")
                    .and_then(|e| e.attr("w:val"))
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1);
                Some((fmt, txt, start))
            })
            .unwrap_or_else(|| ("decimal".into(), "%1.".into(), 1));

        // Reset deeper sub-levels when a higher level advances.
        for deeper in (ilvl + 1)..=8 {
            tracker.counters.remove(&(num_id, deeper));
        }
        let next = match tracker.counters.get(&(num_id, ilvl)) {
            Some(&prev) => prev.saturating_add(1),
            None => start_at,
        };
        tracker.counters.insert((num_id, ilvl), next);

        if num_fmt.eq_ignore_ascii_case("bullet") {
            let sym = if lvl_text.is_empty()
                || lvl_text
                    .chars()
                    .all(|c| c.is_control() || c as u32 >= 0xF000)
            {
                match ilvl % 3 {
                    0 => "•",
                    1 => "◦",
                    _ => "▪",
                }
            } else {
                lvl_text.as_str()
            };
            return Some(sym.to_owned());
        }
        if num_fmt.eq_ignore_ascii_case("none") {
            return None;
        }
        let mut rendered = lvl_text;
        for level in 0..=8u8 {
            let token = format!("%{}", level + 1);
            if rendered.contains(&token) {
                let val = tracker.counters.get(&(num_id, level)).copied().unwrap_or(1);
                let fmt_val = format_list_value(&num_fmt, val);
                rendered = rendered.replace(&token, &fmt_val);
            }
        }
        Some(rendered)
    }

    /// Parse a Word `w:tbl` element into column widths, merged cells (`gridSpan`/`vMerge`),
    /// shading, borders, and per-run styled cell content.
    pub fn parse_table(&self, tbl: &Element) -> io::Result<ParsedTable> {
        let grid_cols = tbl
            .child("w", "tblGrid")
            .into_iter()
            .flat_map(|g| g.children_named("w", "gridCol"))
            .filter_map(|col| measure(Some(col), "w:w").ok().flatten())
            .collect::<Vec<_>>();

        let mut rows = Vec::new();
        for tr in tbl.children_named("w", "tr") {
            let is_header = tr
                .child("w", "trPr")
                .and_then(|p| p.child("w", "tblHeader"))
                .is_some_and(|e| on(e.attr("w:val")));
            let mut cells = Vec::new();
            for tc in tr.children_named("w", "tc") {
                let tc_pr = tc.child("w", "tcPr");
                let col_span = tc_pr
                    .and_then(|p| p.child("w", "gridSpan"))
                    .and_then(|g| g.attr("w:val"))
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .clamp(1, 256);
                let v_merge = match tc_pr.and_then(|p| p.child("w", "vMerge")) {
                    None => VerticalMerge::None,
                    Some(vm) => match vm.attr("w:val") {
                        Some("restart") => VerticalMerge::Restart,
                        _ => VerticalMerge::Continue,
                    },
                };
                let width = tc_pr
                    .and_then(|p| p.child("w", "tcW"))
                    .filter(|w| w.attr("w:type").is_none_or(|t| t == "dxa"))
                    .and_then(|w| measure(Some(w), "w:w").ok().flatten());
                let fill = tc_pr
                    .and_then(|p| p.child("w", "shd"))
                    .and_then(|s| s.attr("w:fill"))
                    .filter(|v| {
                        !v.eq_ignore_ascii_case("auto")
                            && !v.eq_ignore_ascii_case("clear")
                            && !v.is_empty()
                    })
                    .map(str::to_owned);
                let borders = parse_cell_borders(tc_pr.and_then(|p| p.child("w", "tcBorders")));
                let mut runs = Vec::new();
                let mut paras_text = Vec::new();
                let mut alignment = None;
                for p in tc.children_named("w", "p") {
                    if alignment.is_none() {
                        alignment = p
                            .child("w", "pPr")
                            .and_then(|pr| pr.child("w", "jc"))
                            .and_then(|jc| jc.attr("w:val"))
                            .map(str::to_owned);
                    }
                    let p_runs = self.resolved_runs(p)?;
                    let line: String = p_runs.iter().map(|r| r.text.as_str()).collect();
                    if !runs.is_empty() && !line.is_empty() {
                        runs.push(StyledRunData {
                            text: "\n".into(),
                            style: ResolvedStyle::default(),
                        });
                    }
                    runs.extend(p_runs);
                    if !line.is_empty() {
                        paras_text.push(line);
                    }
                }
                let bold = !runs.is_empty() && runs.iter().all(|r| r.text == "\n" || r.style.bold);
                cells.push(ParsedCell {
                    text: paras_text.join("\n"),
                    runs,
                    col_span,
                    row_span: 1,
                    v_merge,
                    vertical: tc_pr
                        .and_then(|p| p.child("w", "vAlign"))
                        .and_then(|v| v.attr("w:val"))
                        .map(str::to_owned),
                    width,
                    fill,
                    borders,
                    bold,
                    alignment,
                });
            }
            rows.push(ParsedRow { is_header, cells });
        }

        // Compute `row_span` for every `VerticalMerge::Restart` cell across logical grid columns.
        let mut active_restart: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for r_idx in 0..rows.len() {
            let mut col = 0usize;
            for c_idx in 0..rows[r_idx].cells.len() {
                let span = rows[r_idx].cells[c_idx].col_span;
                match rows[r_idx].cells[c_idx].v_merge {
                    VerticalMerge::Restart => {
                        for k in col..col + span {
                            active_restart.insert(k, (r_idx, c_idx));
                        }
                    }
                    VerticalMerge::Continue => {
                        if let Some(&(orig_r, orig_c)) = active_restart.get(&col) {
                            rows[orig_r].cells[orig_c].row_span += 1;
                        }
                    }
                    VerticalMerge::None => {
                        for k in col..col + span {
                            active_restart.remove(&k);
                        }
                    }
                }
                col += span;
            }
        }

        let header_rows = rows.iter().take_while(|r| r.is_header).count();
        Ok(ParsedTable {
            grid_cols,
            rows,
            header_rows,
        })
    }
}

fn parse_cell_borders(node: Option<&Element>) -> CellBorders {
    let Some(b) = node else {
        return CellBorders::default();
    };
    let read_side = |name: &str| {
        b.child("w", name)
            .filter(|e| !matches!(e.attr("w:val"), Some("none" | "nil")))
            .map(|e| {
                e.attr("w:color")
                    .filter(|c| !c.eq_ignore_ascii_case("auto"))
                    .unwrap_or("000000")
                    .to_owned()
            })
    };
    let size = |name, alias| {
        b.child("w", name)
            .or_else(|| b.child("w", alias))
            .and_then(|el| el.attr("w:sz"))
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(4)
            .clamp(1, 96)
    };
    CellBorders {
        widths: [
            size("top", "top"),
            size("right", "end"),
            size("bottom", "bottom"),
            size("left", "start"),
        ],
        top: read_side("top"),
        right: read_side("right").or_else(|| read_side("end")),
        bottom: read_side("bottom"),
        left: read_side("left").or_else(|| read_side("start")),
    }
}

fn format_list_value(fmt: &str, val: u32) -> String {
    match fmt {
        "lowerLetter" => alpha_ordinal(val, b'a'),
        "upperLetter" => alpha_ordinal(val, b'A'),
        "lowerRoman" => roman_ordinal(val).to_ascii_lowercase(),
        "upperRoman" => roman_ordinal(val),
        "chineseCountingThousand" | "chineseCounting" | "ideographTraditional" => {
            chinese_ordinal(val)
        }
        _ => val.to_string(),
    }
}

fn alpha_ordinal(mut n: u32, base: u8) -> String {
    if n == 0 {
        return "0".into();
    }
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        chars.push((base + (n % 26) as u8) as char);
        n /= 26;
    }
    chars.reverse();
    chars.into_iter().collect()
}

fn roman_ordinal(mut n: u32) -> String {
    const TABLE: &[(u32, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    let mut out = String::new();
    for &(v, sym) in TABLE {
        while n >= v {
            out.push_str(sym);
            n -= v;
        }
    }
    out
}

fn chinese_ordinal(n: u32) -> String {
    const DIGITS: &[char] = &['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    match n {
        1..=9 => DIGITS[n as usize].to_string(),
        10 => "十".into(),
        11..=19 => format!("十{}", DIGITS[(n - 10) as usize]),
        20..=99 => {
            let tens = (n / 10) as usize;
            let ones = (n % 10) as usize;
            if ones == 0 {
                format!("{}十", DIGITS[tens])
            } else {
                format!("{}十{}", DIGITS[tens], DIGITS[ones])
            }
        }
        _ => n.to_string(),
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

#[cfg(test)]
mod rich_tests {
    use super::*;
    use crate::opc::{Package, Parts};
    use std::io::Cursor;

    #[test]
    fn editing_the_current_section_preserves_the_other_section_and_line_numbering() -> io::Result<()>
    {
        let mut d = Document::new();
        let p = d.body_mut().child_mut("w", "p").unwrap();
        let first = Section::default()
            .element()
            .with(Element::word("lnNumType").with_attr("w:countBy", "5"));
        p.push(Element::word("pPr").with(first));
        d.body_mut()
            .children
            .insert(1, Content::Element(Element::word("p")));
        let last = d.sections()?[1].source.clone();
        d.edit_section_at(0, |s| s.column_count = Some(2))?;
        let sections = d.sections()?;
        assert_eq!(sections[0].column_count, Some(2));
        assert_eq!(sections[1].source, last);
        assert_eq!(
            sections[0]
                .source
                .child("w", "lnNumType")
                .unwrap()
                .attr("w:countBy"),
            Some("5")
        );
        let first = sections[0].source.clone();
        d.edit_section_at(1, |s| s.width = Some(Twips(16000)))?;
        assert_eq!(d.sections()?[0].source, first);
        assert_eq!(d.sections()?[1].width, Some(Twips(16000)));
        Ok(())
    }

    #[test]
    fn resolves_mixed_runs_list_markers_merged_tables_and_docm() -> io::Result<()> {
        let mut doc = Document::new();
        // Configure numbering.xml with decimal multi-level and bullet lists
        let numbering = Element::word("numbering")
            .with(
                Element::word("abstractNum")
                    .with_attr("w:abstractNumId", "1")
                    .with(
                        Element::word("lvl")
                            .with_attr("w:ilvl", "0")
                            .with(Element::word("start").with_attr("w:val", "1"))
                            .with(Element::word("numFmt").with_attr("w:val", "chineseCounting"))
                            .with(Element::word("lvlText").with_attr("w:val", "%1、")),
                    )
                    .with(
                        Element::word("lvl")
                            .with_attr("w:ilvl", "1")
                            .with(Element::word("start").with_attr("w:val", "1"))
                            .with(Element::word("numFmt").with_attr("w:val", "decimal"))
                            .with(Element::word("lvlText").with_attr("w:val", "%2.")),
                    ),
            )
            .with(
                Element::word("num")
                    .with_attr("w:numId", "7")
                    .with(Element::word("abstractNumId").with_attr("w:val", "1")),
            );
        doc.parts.insert("word/numbering.xml".into(), numbering);

        let mut tracker = ListTracker::default();
        assert_eq!(
            doc.resolve_list_marker(7, 0, &mut tracker).as_deref(),
            Some("一、")
        );
        assert_eq!(
            doc.resolve_list_marker(7, 1, &mut tracker).as_deref(),
            Some("1.")
        );
        assert_eq!(
            doc.resolve_list_marker(7, 1, &mut tracker).as_deref(),
            Some("2.")
        );
        assert_eq!(
            doc.resolve_list_marker(7, 0, &mut tracker).as_deref(),
            Some("二、")
        );
        // Sub-level resets after parent level advances
        assert_eq!(
            doc.resolve_list_marker(7, 1, &mut tracker).as_deref(),
            Some("1.")
        );

        // Mixed-style paragraph with bold/red/underline/highlight
        let p = Element::word("p")
            .with(
                Element::word("pPr")
                    .with(Element::word("jc").with_attr("w:val", "center"))
                    .with(
                        Element::word("ind")
                            .with_attr("w:left", "720")
                            .with_attr("w:hanging", "360"),
                    ),
            )
            .with(run("普通"))
            .with(
                Element::word("r")
                    .with(
                        Element::word("rPr")
                            .with(Element::word("b"))
                            .with(Element::word("u").with_attr("w:val", "single"))
                            .with(Element::word("strike"))
                            .with(Element::word("color").with_attr("w:val", "C83E37"))
                            .with(Element::word("highlight").with_attr("w:val", "yellow"))
                            .with(Element::word("sz").with_attr("w:val", "32")),
                    )
                    .with(Element::word("t").with_text("加粗标红")),
            );
        let runs = doc.resolved_runs(&p)?;
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "普通");
        assert!(!runs[0].style.bold);
        assert_eq!(runs[0].style.indent_left, Some(Twips(720)));
        assert_eq!(runs[0].style.first_line_indent, Some(Twips(-360)));
        assert_eq!(runs[1].text, "加粗标红");
        assert!(runs[1].style.bold && runs[1].style.underline && runs[1].style.strike);
        assert_eq!(runs[1].style.color.as_deref(), Some("C83E37"));
        assert_eq!(runs[1].style.highlight.as_deref(), Some("yellow"));
        assert_eq!(runs[1].style.size, Some(HalfPoints(32)));

        // Merged table with gridCol, gridSpan=2, vMerge restart/continue, shading & borders
        let tbl = Element::word("tbl")
            .with(
                Element::word("tblGrid")
                    .with(Element::word("gridCol").with_attr("w:w", "2400"))
                    .with(Element::word("gridCol").with_attr("w:w", "3600"))
                    .with(Element::word("gridCol").with_attr("w:w", "3600")),
            )
            .with(
                Element::word("tr")
                    .with(Element::word("trPr").with(Element::word("tblHeader")))
                    .with(
                        Element::word("tc")
                            .with(
                                Element::word("tcPr")
                                    .with(Element::word("vMerge").with_attr("w:val", "restart"))
                                    .with(Element::word("shd").with_attr("w:fill", "EEF2F6")),
                            )
                            .with(paragraph("类别")),
                    )
                    .with(
                        Element::word("tc")
                            .with(
                                Element::word("tcPr")
                                    .with(Element::word("gridSpan").with_attr("w:val", "2")),
                            )
                            .with(paragraph("季度汇总")),
                    ),
            )
            .with(
                Element::word("tr")
                    .with(
                        Element::word("tc")
                            .with(Element::word("tcPr").with(Element::word("vMerge")))
                            .with(Element::word("p")),
                    )
                    .with(Element::word("tc").with(paragraph("Q1")))
                    .with(Element::word("tc").with(paragraph("Q2"))),
            );
        let parsed = doc.parse_table(&tbl)?;
        assert_eq!(
            parsed.grid_cols,
            vec![Twips(2400), Twips(3600), Twips(3600)]
        );
        assert_eq!(parsed.header_rows, 1);
        assert_eq!(parsed.rows[0].cells[0].row_span, 2);
        assert_eq!(parsed.rows[0].cells[0].fill.as_deref(), Some("EEF2F6"));
        assert_eq!(parsed.rows[0].cells[1].col_span, 2);
        assert_eq!(parsed.rows[1].cells[0].v_merge, VerticalMerge::Continue);

        // .docm macro-enabled main content type is accepted by Document::read
        let mut parts = Parts::new();
        parts.content_type(
            "word/document.xml",
            "application/vnd.ms-word.document.macroEnabled.main+xml",
        )?;
        parts.rel(
            "",
            "rId1",
            &format!("{REL}/officeDocument"),
            "word/document.xml",
        )?;
        parts.stream("word/document.xml", |w| {
            w.write_all(
                br#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Macro Doc</w:t></w:r></w:p></w:body></w:document>"#,
            )
        })?;
        let mut bytes = Vec::new();
        parts.finish(&mut bytes)?;
        let mut pkg = Package::open(Cursor::new(bytes), crate::opc::Limits::default())?;
        let macro_doc = Document::read(&mut pkg)?;
        assert!(macro_doc.try_body().is_ok());
        Ok(())
    }
}
