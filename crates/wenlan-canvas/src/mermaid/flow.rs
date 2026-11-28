use super::{Diagnostic, DiagnosticKind, MAX_DEPTH, MAX_ITEMS, Statement, plain_label};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    TopDown,
    BottomUp,
    LeftRight,
    RightLeft,
}
impl Direction {
    pub(super) fn parse(s: &str, at: Statement<'_>) -> Result<Self, Diagnostic> {
        match s {
            "TD" | "TB" => Ok(Self::TopDown),
            "BT" => Ok(Self::BottomUp),
            "LR" => Ok(Self::LeftRight),
            "RL" => Ok(Self::RightLeft),
            _ => Err(at.err(DiagnosticKind::Syntax, "invalid flowchart direction")),
        }
    }
    pub(super) fn horizontal(self) -> bool {
        matches!(self, Self::LeftRight | Self::RightLeft)
    }
    pub(super) fn reversed(self) -> bool {
        matches!(self, Self::BottomUp | Self::RightLeft)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowShape {
    Rectangle,
    Round,
    Stadium,
    Decision,
    Database,
    Circle,
    DoubleCircle,
    Gateway,
    Subroutine,
    Note,
    Text,
    DataObject,
    EndEvent,
    SlantRight,
    SlantLeft,
    Trapezoid,
    InvertedTrapezoid,
    Flag,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStyle {
    Solid,
    Dotted,
    Thick,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowNode {
    pub key: String,
    pub label: String,
    pub shape: FlowShape,
    pub lane: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlowEdge {
    pub from: String,
    pub to: String,
    pub label: String,
    pub style: LinkStyle,
    pub arrow_start: bool,
    pub arrow_end: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subgraph {
    pub key: String,
    pub label: String,
    pub parent: Option<String>,
    pub direction: Option<Direction>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flowchart {
    pub direction: Direction,
    pub nodes: BTreeMap<String, FlowNode>,
    pub edges: Vec<FlowEdge>,
    pub lanes: BTreeMap<String, Subgraph>,
}

impl Flowchart {
    fn new(direction: Direction) -> Self {
        Self {
            direction,
            nodes: BTreeMap::new(),
            edges: Vec::new(),
            lanes: BTreeMap::new(),
        }
    }
    fn check_size(&self, at: Statement<'_>) -> Result<(), Diagnostic> {
        if self.lanes.len() + self.nodes.len() + self.edges.len() > MAX_ITEMS {
            Err(at.err(DiagnosticKind::Limit, "too many flowchart elements"))
        } else {
            Ok(())
        }
    }
}

struct Cursor<'a> {
    at: Statement<'a>,
    s: &'a str,
}
impl<'a> Cursor<'a> {
    fn trim(&mut self) {
        self.s = self.s.trim_start();
    }
    fn err(&self, msg: &str) -> Diagnostic {
        if self.s.is_empty() {
            self.at.err(DiagnosticKind::Syntax, msg)
        } else {
            self.at.sub(self.s).err(DiagnosticKind::Syntax, msg)
        }
    }
    fn id(&mut self) -> Result<String, Diagnostic> {
        self.trim();
        let mut n = 0;
        for (i, c) in self.s.char_indices() {
            if c.is_alphanumeric()
                || c == '_'
                || (c == '-'
                    && n > 0
                    && self.s[i + 1..]
                        .chars()
                        .next()
                        .is_some_and(char::is_alphanumeric))
            {
                n = i + c.len_utf8();
            } else {
                break;
            }
        }
        if n == 0 {
            return Err(self.err("expected a node identifier"));
        }
        if n > 256 {
            return Err(self.at.err(
                DiagnosticKind::Limit,
                "flowchart identifier exceeds 256 bytes",
            ));
        }
        let key = self.s[..n].to_owned();
        self.s = &self.s[n..];
        self.trim();
        Ok(key)
    }
    fn enclosed(&mut self, ending: &str) -> Result<String, Diagnostic> {
        let mut quote = false;
        for (i, c) in self.s.char_indices() {
            if c == '"' {
                quote = !quote;
                continue;
            }
            if !quote && self.s[i..].starts_with(ending) {
                let label = plain_label(&self.s[..i]);
                self.s = &self.s[i + ending.len()..];
                self.trim();
                return Ok(label);
            }
        }
        Err(self.err("unclosed flowchart label"))
    }
    fn shape(&mut self, key: &str) -> Result<Option<(FlowShape, String)>, Diagnostic> {
        use FlowShape::*;
        if let Some(rest) = self.s.strip_prefix("@{") {
            let mut quoted = false;
            let end = rest
                .char_indices()
                .find_map(|(i, c)| {
                    if c == '"' {
                        quoted = !quoted;
                    }
                    (!quoted && c == '}').then_some(i)
                })
                .ok_or_else(|| self.err("unclosed shape declaration"))?;
            let props = &rest[..end];
            self.s = &rest[end + 1..];
            self.trim();
            let mut name = None;
            let mut label = None;
            let mut quoted = false;
            for prop in props.split(|c: char| {
                if c == '"' {
                    quoted = !quoted;
                }
                !quoted && c == ','
            }) {
                let (k, v) = prop
                    .split_once(':')
                    .ok_or_else(|| self.err("invalid shape property"))?;
                match k.trim() {
                    "shape" if name.is_none() => name = Some(v.trim()),
                    "label" if label.is_none() => label = Some(plain_label(v)),
                    _ => {
                        return Err(self.at.err(
                            DiagnosticKind::Unsupported,
                            "unknown or duplicate shape property",
                        ));
                    }
                }
            }
            let shape = match name {
                Some("rect") => Rectangle,
                Some("rounded") => Round,
                Some("stadium") => Stadium,
                Some("diam") => Decision,
                Some("cyl") => Database,
                Some("circle") => Circle,
                Some("dbl-circ") => DoubleCircle,
                Some("hex") => Gateway,
                Some("subproc") => Subroutine,
                Some("card") => Note,
                Some("text") => Text,
                Some("doc") => DataObject,
                Some("fr-circ") => EndEvent,
                Some("lean-r") => SlantRight,
                Some("lean-l") => SlantLeft,
                Some("trap-b") => Trapezoid,
                Some("trap-t") => InvertedTrapezoid,
                Some("odd") => Flag,
                _ => {
                    return Err(self
                        .at
                        .err(DiagnosticKind::Unsupported, "unknown flowchart shape"));
                }
            };
            return Ok(Some((shape, label.unwrap_or_else(|| key.to_owned()))));
        }
        if self.s.starts_with("[/") || self.s.starts_with("[\\") {
            let opening = self.s.as_bytes()[1];
            self.s = &self.s[2..];
            let mut quoted = false;
            for (i, c) in self.s.char_indices() {
                if c == '"' {
                    quoted = !quoted;
                }
                if !quoted && matches!(c, '/' | '\\') && self.s[i + 1..].starts_with(']') {
                    let kind = match (opening, c) {
                        (b'/', '/') => SlantRight,
                        (b'\\', '\\') => SlantLeft,
                        (b'/', '\\') => Trapezoid,
                        _ => InvertedTrapezoid,
                    };
                    let label = plain_label(&self.s[..i]);
                    self.s = &self.s[i + 2..];
                    self.trim();
                    return Ok(Some((kind, label)));
                }
            }
            return Err(self.err("unclosed slanted flowchart shape"));
        }
        for (left, right, k) in [
            ("(((", ")))", DoubleCircle),
            ("((", "))", Circle),
            ("([", "])", Stadium),
            ("[(", ")]", Database),
            ("[[", "]]", Subroutine),
            ("{{", "}}", Gateway),
            ("{", "}", Decision),
            ("(", ")", Round),
            ("[", "]", Rectangle),
            (">", "]", Flag),
        ] {
            if let Some(rest) = self.s.strip_prefix(left) {
                self.s = rest;
                return Ok(Some((k, self.enclosed(right)?)));
            }
        }
        Ok(None)
    }
    fn group(
        &mut self,
        graph: &mut Flowchart,
        lane: Option<&String>,
    ) -> Result<Vec<String>, Diagnostic> {
        let mut keys = Vec::new();
        loop {
            let key = self.id()?;
            if keys.len() >= MAX_ITEMS {
                return Err(self
                    .at
                    .err(DiagnosticKind::Limit, "too many branch endpoints"));
            }
            let shape = self.shape(&key)?;
            if graph.lanes.contains_key(&key) && shape.is_some() {
                return Err(self.err("subgraph identifier reused by node"));
            }
            if !graph.lanes.contains_key(&key) {
                let n = graph.nodes.entry(key.clone()).or_insert_with(|| FlowNode {
                    key: key.clone(),
                    label: key.clone(),
                    shape: FlowShape::Rectangle,
                    lane: lane.cloned(),
                });
                if let Some((kind, label)) = shape {
                    n.shape = kind;
                    n.label = label;
                    if lane.is_some() {
                        n.lane = lane.cloned();
                    }
                }
            }
            keys.push(key);
            self.trim();
            if let Some(s) = self.s.strip_prefix('&') {
                self.s = s;
            } else {
                break;
            }
        }
        Ok(keys)
    }
    fn link(&mut self) -> Result<(LinkStyle, bool, bool, String), Diagnostic> {
        let mut label = String::new();
        let mut backward = false;
        if let Some(s) = self.s.strip_prefix('<') {
            backward = true;
            self.s = s;
        }
        let mut matched = None;
        for (syntax, style, arrow) in [
            ("-.->", LinkStyle::Dotted, true),
            ("-.-", LinkStyle::Dotted, false),
            ("==>", LinkStyle::Thick, true),
            ("===", LinkStyle::Thick, false),
            ("-->", LinkStyle::Solid, true),
            ("---", LinkStyle::Solid, false),
        ] {
            if let Some(s) = self.s.strip_prefix(syntax) {
                self.s = s;
                matched = Some((style, arrow));
                break;
            }
        }
        if matched.is_none() {
            for (start, end, style) in [
                ("--", "-->", LinkStyle::Solid),
                ("-.", ".->", LinkStyle::Dotted),
                ("==", "==>", LinkStyle::Thick),
            ] {
                if let Some(s) = self.s.strip_prefix(start)
                    && let Some((text, rest)) = s.split_once(end)
                {
                    label = plain_label(text);
                    self.s = rest;
                    matched = Some((style, true));
                    break;
                }
            }
        }
        let (style, arrow) =
            matched.ok_or_else(|| self.err("unknown flowchart edge or statement"))?;
        self.trim();
        if let Some(s) = self.s.strip_prefix('|') {
            self.s = s;
            label = self.enclosed("|")?;
        }
        Ok((style, backward, arrow, label))
    }
}
pub(super) fn parse(
    lines: &[Statement<'_>],
    direction: Direction,
) -> Result<Flowchart, Diagnostic> {
    let mut g = Flowchart::new(direction);
    let mut stack = Vec::<String>::new();
    let mut label_budget = 4 * 1024 * 1024usize;
    for &at in lines {
        let s = at.text;
        if s == "end" {
            stack
                .pop()
                .ok_or_else(|| at.err(DiagnosticKind::Syntax, "unmatched subgraph end"))?;
            continue;
        }
        if let Some(rest) = s.strip_prefix("direction ") {
            let d = Direction::parse(rest.trim(), at)?;
            let current = stack
                .last()
                .and_then(|key| g.lanes.get_mut(key))
                .ok_or_else(|| {
                    at.err(
                        DiagnosticKind::Syntax,
                        "direction requires an open subgraph",
                    )
                })?;
            current.direction = Some(d);
            continue;
        }
        if let Some(rest) = s.strip_prefix("subgraph ") {
            if stack.len() >= MAX_DEPTH {
                return Err(at.err(DiagnosticKind::Limit, "subgraph nesting limit"));
            }

            let rest = rest.trim();
            if rest.is_empty() {
                return Err(at.err(DiagnosticKind::Syntax, "empty subgraph declaration"));
            }
            if rest.starts_with('"') && (rest.len() < 2 || !rest.ends_with('"')) {
                return Err(at.err(DiagnosticKind::Syntax, "unclosed quoted subgraph title"));
            }
            let implicit = || -> Result<(String, String), Diagnostic> {
                if !rest.starts_with('"') && rest.contains(['[', ']', '{', '}', '<', '>', '"']) {
                    return Err(at.err(DiagnosticKind::Syntax, "invalid subgraph title"));
                }
                Ok((format!("@lane{}", g.lanes.len()), plain_label(rest)))
            };
            let mut c = Cursor { at, s: rest };
            let (id, label) = if let Ok(key) = c.id() {
                if c.s.is_empty() {
                    (key.clone(), key)
                } else if let Some(s) = c.s.strip_prefix('[') {
                    c.s = s;
                    let title = c.enclosed("]")?;
                    if !c.s.is_empty() {
                        return Err(c.err("unexpected subgraph suffix"));
                    }
                    (key, title)
                } else {
                    implicit()?
                }
            } else {
                implicit()?
            };
            if g.lanes.contains_key(&id) {
                return Err(at.err(DiagnosticKind::Syntax, "duplicate subgraph identifier"));
            }
            // An earlier edge may have declared this subgraph as an implicit node.
            if let Some(old) = g.nodes.remove(&id)
                && (old.label != id || old.shape != FlowShape::Rectangle)
            {
                return Err(at.err(
                    DiagnosticKind::Syntax,
                    "subgraph identifier conflicts with a shaped node",
                ));
            }
            g.lanes.insert(
                id.clone(),
                Subgraph {
                    key: id.clone(),
                    label,
                    parent: stack.last().cloned(),
                    direction: None,
                },
            );
            stack.push(id);
        } else {
            if matches!(
                s.split_whitespace().next(),
                Some(
                    "click"
                        | "style"
                        | "classDef"
                        | "class"
                        | "linkStyle"
                        | "accTitle"
                        | "accDescr"
                )
            ) {
                return Err(at.err(
                    DiagnosticKind::Unsupported,
                    "unsupported flowchart directive",
                ));
            }
            let mut c = Cursor { at, s };
            let mut left = c.group(&mut g, stack.last())?;
            while !c.s.is_empty() {
                let (style, arrow_start, arrow_end, label) = c.link()?;
                let right = c.group(&mut g, stack.last())?;
                if left.len().saturating_mul(right.len()) > MAX_ITEMS.saturating_sub(g.edges.len())
                {
                    return Err(at.err(DiagnosticKind::Limit, "too many branch connections"));
                }
                label_budget = label_budget
                    .checked_sub(
                        left.len()
                            .saturating_mul(right.len())
                            .saturating_mul(label.len()),
                    )
                    .ok_or_else(|| {
                        at.err(
                            DiagnosticKind::Limit,
                            "expanded branch label budget exceeded",
                        )
                    })?;
                for a in &left {
                    for b in &right {
                        g.edges.push(FlowEdge {
                            from: a.clone(),
                            to: b.clone(),
                            label: label.clone(),
                            style,
                            arrow_start,
                            arrow_end,
                        });
                    }
                }
                left = right;
            }
        }
        g.check_size(at)?;
    }
    if !stack.is_empty() {
        return Err(lines
            .last()
            .copied()
            .unwrap_or(Statement { text: "", start: 0 })
            .err(DiagnosticKind::Syntax, "missing subgraph end"));
    }
    if g.nodes.is_empty() && g.lanes.is_empty() {
        return Err(lines
            .last()
            .copied()
            .unwrap_or(Statement { text: "", start: 0 })
            .err(DiagnosticKind::Syntax, "empty flowchart"));
    }
    Ok(g)
}

pub(super) fn legacy(lines: &[Statement<'_>]) -> Result<Flowchart, Diagnostic> {
    let mut g = Flowchart::new(Direction::TopDown);
    let mut paths = Vec::new();
    for &at in lines {
        if let Some((key, body)) = at.text.split_once("=>") {
            let (kind, label) = body
                .split_once(':')
                .ok_or_else(|| at.err(DiagnosticKind::Syntax, "expected flow symbol and label"))?;
            let shape = match kind.trim() {
                "start" | "end" => FlowShape::Stadium,
                "operation" => FlowShape::Rectangle,
                "condition" => FlowShape::Decision,
                "inputoutput" => FlowShape::DataObject,
                "subroutine" => FlowShape::Subroutine,
                "parallel" => FlowShape::Gateway,
                _ => return Err(at.err(DiagnosticKind::Unsupported, "unsupported flow symbol")),
            };
            let key = key.trim();
            if key.len() > 256 {
                return Err(at.err(
                    DiagnosticKind::Limit,
                    "flow symbol identifier exceeds 256 bytes",
                ));
            }
            if label.contains(":>") || label.contains(":$") || label.contains('|') {
                return Err(at.err(
                    DiagnosticKind::Unsupported,
                    "legacy flow links, callbacks and style states are unsupported",
                ));
            }
            if key.is_empty() || g.nodes.contains_key(key) {
                return Err(at.err(DiagnosticKind::Syntax, "invalid or duplicate flow symbol"));
            }
            g.nodes.insert(
                key.to_owned(),
                FlowNode {
                    key: key.to_owned(),
                    shape,
                    label: label.trim().to_owned(),
                    lane: None,
                },
            );
        } else {
            paths.push(at);
        }
        g.check_size(at)?;
    }
    for at in paths {
        let mut prev = None;
        for segment in at.text.split("->") {
            let segment = segment.trim();
            let (id, modifier) = if let Some((id, m)) = segment.split_once('(') {
                (
                    id.trim(),
                    m.strip_suffix(')')
                        .ok_or_else(|| at.err(DiagnosticKind::Syntax, "unclosed flow branch"))?
                        .trim(),
                )
            } else {
                (segment, "")
            };
            if !g.nodes.contains_key(id) {
                return Err(at.err(DiagnosticKind::Syntax, "unknown flow symbol"));
            }
            if let Some((from, label)) = prev {
                g.edges.push(FlowEdge {
                    from,
                    to: id.to_owned(),
                    label,
                    style: LinkStyle::Solid,
                    arrow_start: false,
                    arrow_end: true,
                });
                g.check_size(at)?;
            }
            let mut modifiers = modifier.split(',').map(str::trim);
            let label = modifiers.next().unwrap_or("");
            if !matches!(
                label,
                "" | "yes"
                    | "no"
                    | "path1"
                    | "path2"
                    | "path3"
                    | "left"
                    | "right"
                    | "top"
                    | "bottom"
            ) || modifiers
                .next()
                .is_some_and(|v| !matches!(v, "left" | "right" | "top" | "bottom"))
                || modifiers.next().is_some()
            {
                return Err(at.err(
                    DiagnosticKind::Unsupported,
                    "unsupported legacy flow branch modifier",
                ));
            }
            prev = Some((
                id.to_owned(),
                match label {
                    "left" | "right" | "top" | "bottom" => String::new(),
                    s => s.to_owned(),
                },
            ));
        }
    }
    if g.nodes.is_empty() {
        return Err(lines
            .last()
            .copied()
            .unwrap_or(Statement { text: "", start: 0 })
            .err(DiagnosticKind::Syntax, "empty flow fence"));
    }
    Ok(g)
}
