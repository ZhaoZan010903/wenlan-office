use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Geometry {
    pub x: i64,
    pub y: i64,
    pub cx: i64,
    pub cy: i64,
    /// Units of 1/60,000 degree.
    pub rotation: i32,
}
impl Geometry {
    /// Authoring helper. Fractions are rounded once at the page boundary; imported EMU never pass through floats.
    pub fn fractions(page: (i64, i64), x: f64, y: f64, w: f64, h: f64) -> io::Result<Self> {
        if page.0 <= 0 || page.1 <= 0 || ![x, y, w, h].iter().all(|v| v.is_finite()) {
            return Err(invalid("invalid page or normalized geometry"));
        }
        let (w, h) = (w.clamp(0.04, 1.), h.clamp(0.04, 1.));
        Ok(Self {
            x: (x.clamp(0., 1. - w) * page.0 as f64).round() as i64,
            y: (y.clamp(0., 1. - h) * page.1 as f64).round() as i64,
            cx: (w * page.0 as f64).round() as i64,
            cy: (h * page.1 as f64).round() as i64,
            rotation: 0,
        })
    }
    pub fn rotate_degrees(&mut self, degrees: i32) {
        self.rotation = degrees.rem_euclid(360) * 60_000
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub latin: Option<String>,
    pub east_asian: Option<String>,
    pub size_hundredths: Option<i32>,
    pub color: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<String>,
}
impl TextStyle {
    pub(super) fn cascade(&mut self, other: &Self) {
        macro_rules! take {($($f:ident),*)=>{$(if other.$f.is_some(){self.$f=other.$f.clone()})*}}
        take!(
            latin,
            east_asian,
            size_hundredths,
            color,
            bold,
            italic,
            underline
        );
    }
    pub(super) fn parse(t: &Tree, id: usize) -> Self {
        let n = &t.nodes[id];
        let font = |tag| {
            t.direct(id, A, tag)
                .and_then(|x| t.nodes[x].attr("typeface"))
                .map(str::to_owned)
        };
        Self {
            latin: font("latin"),
            east_asian: font("ea"),
            size_hundredths: n.attr("sz").and_then(|s| s.parse().ok()),
            bold: n.attr("b").map(on),
            italic: n.attr("i").map(on),
            underline: n.attr("u").map(str::to_owned),
            color: color(t, id),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub style: TextStyle,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paragraph {
    pub runs: Vec<Run>,
    pub align: Option<String>,
    pub level: u8,
    pub default_style: TextStyle,
}
impl Paragraph {
    pub fn plain(text: &str) -> Self {
        Self {
            runs: vec![Run {
                text: text.into(),
                style: Default::default(),
            }],
            ..Default::default()
        }
    }
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Shape(String),
    Picture { relationship: String },
    Other(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub id: ObjectId,
    pub name: String,
    pub kind: ObjectKind,
    pub geometry: Option<Geometry>,
    pub paragraphs: Vec<Paragraph>,
    pub fill: Option<String>,
    pub stroke: Option<String>,
    /// False for an explicit noFill, gradient or other native paint.
    pub inherit_fill: bool,
    pub inherit_stroke: bool,
    pub placeholder: Option<(String, u32)>,
    pub list_defaults: BTreeMap<u8, TextStyle>,
}
impl Shape {
    pub fn text_box(id: ObjectId, name: &str, text: &str, geometry: Geometry) -> Self {
        Self {
            id,
            name: name.into(),
            kind: ObjectKind::Shape("rect".into()),
            geometry: Some(geometry),
            paragraphs: text.split('\n').map(Paragraph::plain).collect(),
            fill: None,
            stroke: None,
            inherit_fill: false,
            inherit_stroke: true,
            placeholder: None,
            list_defaults: BTreeMap::new(),
        }
    }
    pub fn text(&self) -> String {
        self.paragraphs
            .iter()
            .map(Paragraph::text)
            .collect::<Vec<_>>()
            .join("\n")
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    pub background: Option<String>,
    pub show_master_shapes: bool,
    pub objects: Vec<Shape>,
    /// Includes gradient, image, scheme and effect data when a source has an explicit background.
    pub native_background: Option<String>,
    /// Master titleStyle/bodyStyle/otherStyle mapped by zero-based paragraph level.
    pub styles: BTreeMap<(String, u8), TextStyle>,
}
fn on(v: &str) -> bool {
    matches!(v, "1" | "true" | "on")
}
fn color(t: &Tree, id: usize) -> Option<String> {
    let fill = t.direct(id, A, "solidFill")?;
    if let Some(rgb) = t.direct(fill, A, "srgbClr") {
        Some(t.nodes[rgb].attr("val")?.to_ascii_uppercase())
    } else {
        Some(format!(
            "scheme:{}",
            t.nodes[t.direct(fill, A, "schemeClr")?].attr("val")?
        ))
    }
}
pub(super) fn sp_tree(t: &Tree) -> io::Result<usize> {
    t.down(0, &[(P, "cSld"), (P, "spTree")])
        .ok_or_else(|| invalid("missing presentation shape tree"))
}
fn shape_ids(t: &Tree) -> io::Result<Vec<(ObjectId, usize)>> {
    let mut ids = BTreeSet::new();
    let mut v = Vec::new();
    for &i in &t.nodes[sp_tree(t)?].children {
        let n = &t.nodes[i];
        if n.namespace != P
            || !matches!(
                n.name.as_str(),
                "sp" | "pic" | "graphicFrame" | "grpSp" | "cxnSp" | "contentPart"
            )
        {
            continue;
        }
        let id = t
            .under(i, P, "cNvPr")
            .ok_or_else(|| invalid("shape missing nonvisual ID"))?;
        let id = ObjectId(t.nodes[id].num("id")?);
        if !ids.insert(id) {
            return Err(invalid("duplicate shape ID"));
        }
        v.push((id, i));
    }
    Ok(v)
}
pub(super) fn object_node(t: &Tree, id: ObjectId) -> io::Result<usize> {
    shape_ids(t)?
        .into_iter()
        .find(|(i, _)| *i == id)
        .map(|(_, n)| n)
        .ok_or_else(|| invalid("unknown shape id"))
}
pub(super) fn tx(t: &Tree, id: usize) -> io::Result<usize> {
    t.direct(id, P, "txBody")
        .ok_or_else(|| invalid("object has no text body"))
}
pub(super) fn read_layer(t: &Tree) -> io::Result<Layer> {
    let root = &t.nodes[0];
    let bg = t
        .down(0, &[(P, "cSld"), (P, "bg"), (P, "bgPr")])
        .and_then(|i| color(t, i));
    let mut layer = Layer {
        background: bg,
        native_background: t
            .down(0, &[(P, "cSld"), (P, "bg")])
            .map(|i| t.raw(i).to_owned()),
        show_master_shapes: root.attr("showMasterSp").is_none_or(on),
        ..Default::default()
    };
    if let Some(styles) = t.direct(0, P, "txStyles") {
        for &base in &t.nodes[styles].children {
            for (level, style) in levels(t, base) {
                layer
                    .styles
                    .insert((t.nodes[base].name.clone(), level), style);
            }
        }
    }
    for (id, i) in shape_ids(t)? {
        let n = &t.nodes[i];
        let name = t
            .under(i, P, "cNvPr")
            .and_then(|j| t.nodes[j].attr("name"))
            .unwrap_or("")
            .into();
        let sp = t.direct(i, P, "spPr").or_else(|| t.direct(i, P, "grpSpPr"));
        let transform = sp
            .and_then(|j| t.direct(j, A, "xfrm"))
            .or_else(|| t.direct(i, P, "xfrm"));
        let geometry = if let Some(x) = transform {
            match (t.direct(x, A, "off"), t.direct(x, A, "ext")) {
                (Some(o), Some(e)) => Some(Geometry {
                    x: t.nodes[o].num("x")?,
                    y: t.nodes[o].num("y")?,
                    cx: t.nodes[e].num("cx")?,
                    cy: t.nodes[e].num("cy")?,
                    rotation: t.nodes[x]
                        .attr("rot")
                        .unwrap_or("0")
                        .parse()
                        .map_err(invalid)?,
                }),
                _ => None,
            }
        } else {
            None
        };
        let kind = match n.name.as_str() {
            "sp" => ObjectKind::Shape(
                sp.and_then(|j| t.direct(j, A, "prstGeom"))
                    .and_then(|j| t.nodes[j].attr("prst"))
                    .unwrap_or("")
                    .into(),
            ),
            "pic" => ObjectKind::Picture {
                relationship: t
                    .under(i, A, "blip")
                    .and_then(|j| t.nodes[j].attr("r:embed").or(t.nodes[j].attr("r:link")))
                    .unwrap_or("")
                    .into(),
            },
            k => ObjectKind::Other(k.into()),
        };
        let placeholder = t.under(i, P, "ph").map(|j| {
            let p = &t.nodes[j];
            (
                p.attr("type").unwrap_or("obj").into(),
                p.attr("idx").and_then(|s| s.parse().ok()).unwrap_or(0),
            )
        });
        let fill = sp.and_then(|j| color(t, j));
        let stroke = sp
            .and_then(|j| t.direct(j, A, "ln"))
            .and_then(|j| color(t, j));
        let mut paragraphs = Vec::new();
        let mut list_defaults = BTreeMap::new();
        if let Some(body) = t.direct(i, P, "txBody") {
            if let Some(lst) = t.direct(body, A, "lstStyle") {
                list_defaults = levels(t, lst)
            }
            for p in t.all(body, A, "p") {
                let props = t.direct(p, A, "pPr");
                let mut paragraph = Paragraph {
                    align: props
                        .and_then(|j| t.nodes[j].attr("algn"))
                        .map(str::to_owned),
                    level: props
                        .and_then(|j| t.nodes[j].attr("lvl"))
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    default_style: props
                        .and_then(|j| t.direct(j, A, "defRPr"))
                        .map(|j| TextStyle::parse(t, j))
                        .unwrap_or_default(),
                    ..Default::default()
                };
                for &run in &t.nodes[p].children {
                    let n = &t.nodes[run];
                    if n.is(A, "br") {
                        paragraph.runs.push(Run {
                            text: "\n".into(),
                            ..Default::default()
                        });
                        continue;
                    }
                    if !n.is(A, "r") && !n.is(A, "fld") {
                        continue;
                    }
                    if let Some(text) = t.direct(run, A, "t") {
                        paragraph.runs.push(Run {
                            text: t.text(text)?,
                            style: t
                                .direct(run, A, "rPr")
                                .map(|i| TextStyle::parse(t, i))
                                .unwrap_or_default(),
                        })
                    }
                }
                paragraphs.push(paragraph)
            }
        }
        // Expose text carried inside native graphic frames and groups. These do
        // not have a direct p:txBody (tables store one a:txBody in each cell).
        if paragraphs.is_empty() && matches!(kind, ObjectKind::Other(_)) {
            if let Some(table) = t.under(i, A, "tbl") {
                for row in t.all(table, A, "tr") {
                    let mut values = Vec::new();
                    for cell in t.all(row, A, "tc") {
                        let text = t
                            .descendants(cell)
                            .filter(|n| t.nodes[*n].is(A, "t"))
                            .map(|n| t.text(n))
                            .collect::<io::Result<Vec<_>>>()?
                            .join("");
                        values.push(text);
                    }
                    paragraphs.push(Paragraph::plain(&values.join("\t")));
                }
            } else {
                for p in t.descendants(i).filter(|n| t.nodes[*n].is(A, "p")) {
                    let value = t
                        .descendants(p)
                        .filter(|n| t.nodes[*n].is(A, "t"))
                        .map(|n| t.text(n))
                        .collect::<io::Result<Vec<_>>>()?
                        .join("");
                    if !value.is_empty() {
                        paragraphs.push(Paragraph::plain(&value));
                    }
                }
            }
        }
        let inherit_fill = sp.is_none_or(|j| {
            !t.nodes[j].children.iter().any(|id| {
                t.nodes[*id].namespace == A
                    && matches!(
                        t.nodes[*id].name.as_str(),
                        "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill"
                    )
            })
        });
        let inherit_stroke = sp.is_none_or(|j| t.direct(j, A, "ln").is_none());
        layer.objects.push(Shape {
            id,
            name,
            kind,
            geometry,
            placeholder,
            paragraphs,
            fill,
            stroke,
            inherit_fill,
            inherit_stroke,
            list_defaults,
        });
    }
    Ok(layer)
}
fn levels(t: &Tree, base: usize) -> BTreeMap<u8, TextStyle> {
    (0u8..9)
        .filter_map(|l| {
            let p = t
                .direct(base, A, &format!("lvl{}pPr", l + 1))
                .or_else(|| t.direct(base, A, "defPPr"))?;
            Some((l, TextStyle::parse(t, t.direct(p, A, "defRPr")?)))
        })
        .collect()
}
pub(super) fn edit_style(
    t: &Tree,
    run: usize,
    style: &TextStyle,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> io::Result<()> {
    if style == &TextStyle::default() {
        return Ok(());
    }
    let generated = author::style("rPr", style)?;
    let Some(rpr) = t.direct(run, A, "rPr") else {
        let at = t.nodes[run].inside.start;
        edits.push((
            at..at,
            t.dialect(generated.replacen("<a:rPr", &format!("<a:rPr xmlns:a=\"{A}\""), 1)),
        ));
        return Ok(());
    };
    let element = &t.nodes[rpr];
    let mut props = Vec::new();
    for (key, value) in [
        ("sz", style.size_hundredths.map(|v| v.to_string())),
        ("b", style.bold.map(|v| u8::from(v).to_string())),
        ("i", style.italic.map(|v| u8::from(v).to_string())),
        ("u", style.underline.clone()),
    ] {
        if let Some(v) = value {
            props.push(t.attr_edit(rpr, key, &v)?)
        }
    }
    let mut add = Vec::new();
    fn order(tag: &str) -> usize {
        match tag {
            "ln" => 0,
            "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill" => 1,
            "effectLst" | "effectDag" => 2,
            "highlight" => 3,
            "uLn" | "uLnTx" => 4,
            "uFill" | "uFillTx" => 5,
            "latin" => 6,
            "ea" => 7,
            "cs" => 8,
            "sym" => 9,
            _ => 10,
        }
    }
    for (key, value) in [
        ("solidFill", &style.color),
        ("latin", &style.latin),
        ("ea", &style.east_asian),
    ] {
        let Some(v) = value else { continue };
        if let Some(j) = t.direct(rpr, A, key) {
            if key == "solidFill" {
                let child = t
                    .direct(j, A, "srgbClr")
                    .ok_or_else(|| invalid("complex text color is read-only"))?;
                props.push(t.attr_edit(child, "val", &author::rgb(v)?)?)
            } else {
                props.push(t.attr_edit(j, "typeface", v)?)
            }
        } else {
            if key == "solidFill"
                && element
                    .children
                    .iter()
                    .any(|i| order(&t.nodes[*i].name) == 1)
            {
                return Err(invalid("complex text fill is read-only"));
            }
            let xml = if key == "solidFill" {
                format!(
                    "<a:solidFill xmlns:a=\"{A}\"><a:srgbClr val=\"{}\"/></a:solidFill>",
                    author::rgb(v)?
                )
            } else {
                format!("<a:{key} xmlns:a=\"{A}\" typeface=\"{}\"/>", esc(v))
            };
            let at = element
                .children
                .iter()
                .find(|i| order(&t.nodes[**i].name) > order(key))
                .map(|i| t.nodes[*i].full.start)
                .unwrap_or(element.inside.end);
            add.push((at, t.dialect(xml)));
        }
    }
    if t.raw(rpr).ends_with("/>") && !add.is_empty() {
        let content = add.into_iter().map(|(_, v)| v).collect::<String>();
        props.push((
            element.full.end - 2..element.full.end,
            format!(">{content}</{}>", element.tag),
        ));
    } else {
        props.extend(add.into_iter().map(|(i, s)| (i..i, s)))
    }
    edits.extend(props);
    Ok(())
}
pub(super) fn slot_swap(t: &Tree, old: &[usize], new: &[usize]) -> io::Result<String> {
    if old.len() != new.len() {
        return Err(invalid("permutation size mismatch"));
    }
    let edits = old
        .iter()
        .zip(new)
        .map(|(&o, &n)| (t.nodes[o].full.clone(), t.raw(n).to_owned()))
        .collect();
    apply(t.xml.clone(), edits)
}
