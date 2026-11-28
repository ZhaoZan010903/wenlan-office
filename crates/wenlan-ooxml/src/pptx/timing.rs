use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TransitionKind {
    Cut,
    Fade,
    Other(String),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    pub after_ms: Option<u32>,
    pub on_click: bool,
}
impl Transition {
    pub(super) fn xml(&self) -> io::Result<String> {
        let kind = match self.kind {
            TransitionKind::Cut => "cut",
            TransitionKind::Fade => "fade",
            TransitionKind::Other(_) => return Err(invalid("unsupported new transition")),
        };
        Ok(format!(
            "<p:transition xmlns:p=\"{P}\" advClick=\"{}\"{}><p:{kind}/></p:transition>",
            u8::from(self.on_click),
            self.after_ms
                .map(|v| format!(" advTm=\"{v}\""))
                .unwrap_or_default()
        ))
    }
}
pub(super) fn read_transition(t: &Tree) -> io::Result<Option<Transition>> {
    let Some(id) = t.direct(0, P, "transition") else {
        return Ok(None);
    };
    let n = &t.nodes[id];
    let kind = match n.children.first().map(|i| t.nodes[*i].name.as_str()) {
        Some("cut") | None => TransitionKind::Cut,
        Some("fade") => TransitionKind::Fade,
        Some(k) => TransitionKind::Other(k.into()),
    };
    Ok(Some(Transition {
        kind,
        on_click: n.attr("advClick").is_none_or(|s| s == "true" || s == "1"),
        after_ms: n
            .attr("advTm")
            .map(str::parse)
            .transpose()
            .map_err(invalid)?,
    }))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Click,
    WithPrevious,
    AfterPrevious,
}
impl Trigger {
    fn label(self) -> &'static str {
        match self {
            Self::Click => "clickEffect",
            Self::WithPrevious => "withEffect",
            Self::AfterPrevious => "afterEffect",
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum MotionSegment {
    Line(f64, f64),
    Cubic([f64; 6]),
}
#[derive(Clone, Debug, PartialEq)]
pub enum EffectKind {
    Appear,
    Fade,
    Wipe,
    FlyIn,
    Spin { degrees: i32 },
    Motion(Vec<MotionSegment>),
    Other { class: String, preset: u32 },
}
/// Numeric targets are scoped to the page that owns this timeline. Each paragraph effect has its own paragraph index.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub target: ObjectId,
    pub kind: EffectKind,
    pub trigger: Trigger,
    pub delay_ms: u32,
    pub duration_ms: u32,
    pub paragraph: Option<u32>,
}
impl Effect {
    pub fn click(target: ObjectId, kind: EffectKind) -> Self {
        Self {
            target,
            kind,
            trigger: Trigger::Click,
            delay_ms: 0,
            duration_ms: 500,
            paragraph: None,
        }
    }
}
fn parse_path(input: &str) -> Option<Vec<MotionSegment>> {
    let mut parts = input
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|v| !v.is_empty());
    let num = |s: &str| s.parse::<f64>().ok().filter(|v| v.is_finite());
    if parts.next()? != "M" || num(parts.next()?)? != 0. || num(parts.next()?)? != 0. {
        return None;
    }
    let mut out = Vec::new();
    while let Some(cmd) = parts.next() {
        match cmd {
            "L" => out.push(MotionSegment::Line(
                num(parts.next()?)?,
                num(parts.next()?)?,
            )),
            "C" => {
                let mut v = [0.; 6];
                for x in &mut v {
                    *x = num(parts.next()?)?
                }
                out.push(MotionSegment::Cubic(v))
            }
            "E" if !out.is_empty() && parts.next().is_none() => return Some(out),
            _ => return None,
        }
    }
    None
}
pub(super) fn read(t: &Tree) -> io::Result<Vec<Effect>> {
    let Some(timing) = t.direct(0, P, "timing") else {
        return Ok(vec![]);
    };
    let mut effects = vec![];
    for node in t
        .descendants(timing)
        .filter(|id| t.nodes[*id].is(P, "cTn") && t.nodes[*id].attr("presetClass").is_some())
    {
        let n = &t.nodes[node];
        let class = n.attr("presetClass").unwrap_or("");
        let preset = n.attr("presetID").and_then(|s| s.parse().ok()).unwrap_or(0);
        let Some(target_node) = t.under(node, P, "spTgt") else {
            continue;
        };
        let target = ObjectId(t.nodes[target_node].num("spid")?);
        let unknown = || EffectKind::Other {
            class: class.into(),
            preset,
        };
        let kind = match (class, preset) {
            ("entr", 1) => EffectKind::Appear,
            ("entr", 10) => EffectKind::Fade,
            ("entr", 22) => EffectKind::Wipe,
            ("entr", 2) => EffectKind::FlyIn,
            ("emph", 8) => EffectKind::Spin {
                degrees: t
                    .under(node, P, "animRot")
                    .and_then(|i| t.nodes[i].attr("by"))
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(21_600_000)
                    / 60000,
            },
            ("path", 0 | 63) => t
                .under(node, P, "animMotion")
                .and_then(|i| t.nodes[i].attr("path"))
                .and_then(parse_path)
                .map(EffectKind::Motion)
                .unwrap_or_else(unknown),
            _ => unknown(),
        };
        let trigger = match n.attr("nodeType") {
            Some("withEffect") => Trigger::WithPrevious,
            Some("afterEffect") => Trigger::AfterPrevious,
            _ => Trigger::Click,
        };
        let duration_ms = t
            .descendants(node)
            .filter(|i| t.nodes[*i].is(P, "cTn"))
            .filter_map(|i| t.nodes[i].attr("dur")?.parse().ok())
            .max()
            .unwrap_or(500);
        let delay_ms = t
            .down(node, &[(P, "stCondLst"), (P, "cond")])
            .and_then(|i| t.nodes[i].attr("delay"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let paragraph = t
            .under(target_node, P, "pRg")
            .and_then(|i| t.nodes[i].attr("st"))
            .and_then(|s| s.parse().ok());
        effects.push(Effect {
            target,
            kind,
            trigger,
            duration_ms,
            delay_ms,
            paragraph,
        })
    }
    Ok(effects)
}
pub(super) fn editable(t: &Tree) -> io::Result<bool> {
    let effects = read(t)?;
    if effects.is_empty()
        || effects
            .iter()
            .any(|e| matches!(e.kind, EffectKind::Other { .. }))
    {
        return Ok(false);
    }
    let Some(timing) = t.direct(0, P, "timing") else {
        return Ok(false);
    };
    // A new timeline can only replace the exact authoring vocabulary. Native properties not
    // represented by Effect (direction, speed curves, media, triggers, etc.) remain opaque.
    for id in t.descendants(timing) {
        let n = &t.nodes[id];
        if n.namespace != P
            || !matches!(
                n.name.as_str(),
                "tnLst"
                    | "par"
                    | "cTn"
                    | "childTnLst"
                    | "seq"
                    | "stCondLst"
                    | "cond"
                    | "set"
                    | "cBhvr"
                    | "tgtEl"
                    | "spTgt"
                    | "attrNameLst"
                    | "attrName"
                    | "to"
                    | "strVal"
                    | "animEffect"
                    | "anim"
                    | "tavLst"
                    | "tav"
                    | "val"
                    | "animRot"
                    | "animMotion"
                    | "prevCondLst"
                    | "sldTgt"
                    | "nextCondLst"
                    | "bldLst"
                    | "bldP"
                    | "txEl"
                    | "pRg"
            )
        {
            return Ok(false);
        }
        if n.attrs.keys().any(|k| {
            !matches!(
                k.as_str(),
                "id" | "dur"
                    | "fill"
                    | "delay"
                    | "restart"
                    | "nodeType"
                    | "presetClass"
                    | "presetID"
                    | "presetSubtype"
                    | "grpId"
                    | "spid"
                    | "st"
                    | "end"
                    | "build"
                    | "evt"
                    | "concurrent"
                    | "nextAc"
                    | "transition"
                    | "filter"
                    | "by"
                    | "origin"
                    | "path"
                    | "pathEditMode"
                    | "calcmode"
                    | "valueType"
                    | "tm"
                    | "val"
            )
        }) {
            return Ok(false);
        }
        if n.is(P, "pRg") && n.attr("st") != n.attr("end") {
            return Ok(false);
        }
        if matches!(n.attr("presetID"), Some("2" | "22")) && n.attr("presetSubtype") != Some("4") {
            return Ok(false);
        }
        if n.attr("evt")
            .is_some_and(|v| v != "onNext" && v != "onPrev")
        {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(super) fn replace_element(
    t: &Tree,
    name: &str,
    xml: &str,
    after: &[&str],
) -> io::Result<String> {
    let range = if let Some(id) = t.direct(0, P, name) {
        t.nodes[id].full.clone()
    } else {
        let end = after
            .iter()
            .find_map(|s| t.direct(0, P, s))
            .map(|i| t.nodes[i].full.start)
            .unwrap_or(t.nodes[0].inside.end);
        end..end
    };
    apply(t.xml.clone(), vec![(range, t.dialect(xml.into()))])
}
pub(super) fn editable_transition(t: &Tree) -> bool {
    let Some(id) = t.direct(0, P, "transition") else {
        return true;
    };
    let n = &t.nodes[id];
    n.attrs
        .keys()
        .all(|k| matches!(k.as_str(), "advClick" | "advTm"))
        && n.children.len() <= 1
        && n.children.iter().all(|i| {
            let c = &t.nodes[*i];
            c.namespace == P
                && matches!(c.name.as_str(), "cut" | "fade")
                && c.attrs.is_empty()
                && c.children.is_empty()
        })
}
fn tag(time: &mut u64, props: &str, children: &str) -> String {
    *time += 1;
    format!("<p:cTn id=\"{time}\" {props}>{children}</p:cTn>")
}
fn condition(delay: &str) -> String {
    format!("<p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst>")
}
fn group(time: &mut u64, delay: &str, body: &str) -> String {
    let contents = format!("{}<p:childTnLst>{body}</p:childTnLst>", condition(delay));
    format!("<p:par>{}</p:par>", tag(time, "fill=\"hold\"", &contents))
}
fn path_value(path: &[MotionSegment]) -> io::Result<String> {
    if path.is_empty() || path.len() > 4096 {
        return Err(invalid("invalid motion path length"));
    }
    let mut out = String::from("M 0 0");
    for seg in path {
        match seg {
            MotionSegment::Line(x, y) if x.is_finite() && y.is_finite() => {
                out.push_str(&format!(" L {x} {y}"))
            }
            MotionSegment::Cubic(p) if p.iter().all(|x| x.is_finite()) => out.push_str(&format!(
                " C {} {} {} {} {} {}",
                p[0], p[1], p[2], p[3], p[4], p[5]
            )),
            _ => return Err(invalid("non-finite motion path")),
        }
    }
    out.push_str(" E");
    Ok(out)
}
fn effect_xml(time: &mut u64, e: &Effect, group_id: usize) -> io::Result<String> {
    let paragraph = e
        .paragraph
        .map(|n| format!("<p:txEl><p:pRg st=\"{n}\" end=\"{n}\"/></p:txEl>"))
        .unwrap_or_default();
    let target = format!(
        "<p:tgtEl><p:spTgt spid=\"{}\">{paragraph}</p:spTgt></p:tgtEl>",
        e.target.0
    );
    let mut behavior = |attrs: &[&str]| {
        let props = format!("dur=\"{}\" fill=\"hold\"", e.duration_ms);
        let mut names = String::new();
        if !attrs.is_empty() {
            names.push_str("<p:attrNameLst>");
            for a in attrs {
                names.push_str(&format!("<p:attrName>{a}</p:attrName>"))
            }
            names.push_str("</p:attrNameLst>")
        }
        format!(
            "<p:cBhvr>{}{target}{names}</p:cBhvr>",
            tag(time, &props, "")
        )
    };
    let mut action = if matches!(
        e.kind,
        EffectKind::Appear | EffectKind::Fade | EffectKind::Wipe | EffectKind::FlyIn
    ) {
        format!(
            "<p:set>{}<p:to><p:strVal val=\"visible\"/></p:to></p:set>",
            behavior(&["style.visibility"])
        )
    } else {
        String::new()
    };
    let (preset, class, sub) = match &e.kind {
        EffectKind::Appear => (1, "entr", 0),
        EffectKind::Fade | EffectKind::Wipe => {
            let fade = e.kind == EffectKind::Fade;
            let filter = if fade { "fade" } else { "wipe(down)" };
            action.push_str(&format!(
                "<p:animEffect transition=\"in\" filter=\"{filter}\">{}</p:animEffect>",
                behavior(&[])
            ));
            if fade {
                (10, "entr", 0)
            } else {
                (22, "entr", 4)
            }
        }
        EffectKind::FlyIn => {
            action.push_str(&format!("<p:anim calcmode=\"lin\" valueType=\"num\">{}<p:tavLst><p:tav tm=\"0\"><p:val><p:strVal val=\"1+#ppt_h/2\"/></p:val></p:tav><p:tav tm=\"100000\"><p:val><p:strVal val=\"#ppt_y\"/></p:val></p:tav></p:tavLst></p:anim>",behavior(&["ppt_y"])));
            (2, "entr", 4)
        }
        EffectKind::Spin { degrees } => {
            let by = degrees
                .checked_mul(60000)
                .ok_or_else(|| invalid("spin outside DrawingML angle range"))?;
            action = format!("<p:animRot by=\"{by}\">{}</p:animRot>", behavior(&["r"]));
            (8, "emph", 0)
        }
        EffectKind::Motion(path) => {
            let value = path_value(path)?;
            action = format!(
                "<p:animMotion origin=\"layout\" path=\"{value}\" pathEditMode=\"relative\">{}</p:animMotion>",
                behavior(&["ppt_x", "ppt_y"])
            );
            (63, "path", 0)
        }
        EffectKind::Other { .. } => return Err(invalid("unknown native effect is read-only")),
    };
    let props = format!(
        "presetID=\"{preset}\" presetClass=\"{class}\" presetSubtype=\"{sub}\" fill=\"hold\" grpId=\"{group_id}\" nodeType=\"{}\"",
        e.trigger.label()
    );
    let inside = format!(
        "{}<p:childTnLst>{action}</p:childTnLst>",
        condition(&e.delay_ms.to_string())
    );
    Ok(format!("<p:par>{}</p:par>", tag(time, &props, &inside)))
}
pub(super) fn write(effects: &[Effect], shapes: &[Shape]) -> io::Result<String> {
    if effects.is_empty() {
        return Ok(String::new());
    }
    let mut id = 2;
    let mut sequence = String::new();
    let mut builds = String::new();
    let mut groups = BTreeMap::new();
    let mut i = 0;
    while i < effects.len() {
        let begin = i;
        i += 1;
        while i < effects.len() && effects[i].trigger != Trigger::Click {
            i += 1
        }
        let mut starts = BTreeMap::<u64, String>::new();
        let mut cursor = 0;
        let mut end = 0;
        for (j, e) in effects[begin..i].iter().enumerate() {
            let shape = shapes
                .iter()
                .find(|s| s.id == e.target)
                .ok_or_else(|| invalid("animation target not on this slide"))?;
            if e.duration_ms == 0
                || e.paragraph
                    .is_some_and(|p| p as usize >= shape.paragraphs.len())
            {
                return Err(invalid("invalid duration or paragraph target"));
            }
            let gid = if e.paragraph.is_some() {
                *groups.entry(e.target).or_insert(begin + j)
            } else {
                begin + j
            };
            if gid == begin + j {
                builds.push_str(&format!(
                    "<p:bldP spid=\"{}\" grpId=\"{gid}\"{}/>",
                    e.target.0,
                    if e.paragraph.is_some() {
                        " build=\"p\""
                    } else {
                        ""
                    }
                ))
            }
            if e.trigger == Trigger::AfterPrevious {
                cursor = end
            }
            starts
                .entry(cursor)
                .or_default()
                .push_str(&effect_xml(&mut id, e, gid)?);
            end = end.max(cursor + u64::from(e.delay_ms) + u64::from(e.duration_ms));
        }
        let mut inner = String::new();
        for (start, body) in starts {
            inner.push_str(&group(&mut id, &start.to_string(), &body))
        }
        sequence.push_str(&group(
            &mut id,
            if effects[begin].trigger == Trigger::Click {
                "indefinite"
            } else {
                "0"
            },
            &inner,
        ))
    }
    let event = |name, evt| {
        format!(
            "<p:{name}><p:cond evt=\"{evt}\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:{name}>"
        )
    };
    Ok(format!(
        "<p:timing xmlns:p=\"{P}\"><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{sequence}</p:childTnLst></p:cTn>{}{}</p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst>{builds}</p:bldLst></p:timing>",
        event("prevCondLst", "onPrev"),
        event("nextCondLst", "onNext")
    ))
}
