use super::{Diagnostic, DiagnosticKind, MAX_DEPTH, MAX_ITEMS, Statement, plain_label};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Participant {
    pub key: String,
    pub label: String,
    pub actor: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteSide {
    Left,
    Right,
    Over,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fragment {
    Loop,
    Alt,
    Opt,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowHead {
    None,
    Open,
    Filled,
    Cross,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SequenceEvent {
    Message {
        from: usize,
        to: usize,
        label: String,
        dashed: bool,
        head: ArrowHead,
    },
    Note {
        from: usize,
        to: usize,
        side: NoteSide,
        label: String,
    },
    Activation {
        actor: usize,
        open: bool,
    },
    Begin {
        kind: Fragment,
        label: String,
    },
    Else(String),
    End,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    pub title: String,
    pub participants: Vec<Participant>,
    pub events: Vec<SequenceEvent>,
}

struct Builder {
    diagram: Sequence,
    ids: BTreeMap<String, usize>,
    depth: Vec<u8>,
    stack: Vec<Fragment>,
}
impl Builder {
    fn actor(
        &mut self,
        key: &str,
        label: Option<&str>,
        actor: bool,
        legacy: bool,
        at: Statement<'_>,
    ) -> Result<usize, Diagnostic> {
        let key = key.trim();
        if key.len() > 256 {
            return Err(at.err(
                DiagnosticKind::Limit,
                "participant identifier exceeds 256 bytes",
            ));
        }
        if key.is_empty()
            || key.chars().any(|c| {
                c.is_control()
                    || (!legacy && c.is_whitespace())
                    || matches!(c, ':' | '[' | ']' | '{' | '}' | '>' | '<')
            })
        {
            return Err(at.err(DiagnosticKind::Syntax, "invalid participant identifier"));
        }
        if let Some(i) = self.ids.get(key).copied() {
            if let Some(label) = label {
                self.diagram.participants[i].label = unescape(label, legacy);
                self.diagram.participants[i].actor = actor;
            }
            return Ok(i);
        }
        let i = self.diagram.participants.len();
        if i >= MAX_ITEMS {
            return Err(at.err(DiagnosticKind::Limit, "participant limit"));
        }
        self.diagram.participants.push(Participant {
            key: key.into(),
            label: unescape(label.unwrap_or(key), legacy),
            actor,
        });
        self.ids.insert(key.into(), i);
        self.depth.push(0);
        Ok(i)
    }
    fn activate(&mut self, id: usize, open: bool, at: Statement<'_>) -> Result<(), Diagnostic> {
        let depth = &mut self.depth[id];
        if open {
            if usize::from(*depth) >= MAX_DEPTH {
                return Err(at.err(DiagnosticKind::Limit, "activation nesting limit"));
            }
            *depth += 1;
        } else {
            *depth = depth
                .checked_sub(1)
                .ok_or_else(|| at.err(DiagnosticKind::Syntax, "deactivation without activation"))?;
        }
        self.diagram
            .events
            .push(SequenceEvent::Activation { actor: id, open });
        Ok(())
    }
}
fn unescape(s: &str, legacy: bool) -> String {
    let label = plain_label(s);
    if legacy {
        label.replace("\\n", "\n")
    } else {
        label
    }
}

pub(super) fn parse(lines: &[Statement<'_>], legacy: bool) -> Result<Sequence, Diagnostic> {
    let mut b = Builder {
        ids: BTreeMap::new(),
        depth: vec![],
        stack: vec![],
        diagram: Sequence {
            participants: vec![],
            events: vec![],
            title: String::new(),
        },
    };
    for &at in lines {
        let s = at.text;
        let (keyword, rest) = s
            .split_once(char::is_whitespace)
            .map(|(a, b)| (a, b.trim()))
            .unwrap_or((s, ""));
        let keyword = keyword.to_ascii_lowercase();
        match keyword.as_str() {
            "title:" | "title" => b.diagram.title = unescape(rest, legacy),
            "participant" | "actor" => {
                let (key, label) = if let Some((a, z)) = rest.split_once(" as ") {
                    if legacy { (z, Some(a)) } else { (a, Some(z)) }
                } else {
                    (rest, Some(rest))
                };
                b.actor(key, label, keyword == "actor", legacy, at)?;
            }
            "note" => {
                let (where_, label) = rest
                    .split_once(':')
                    .ok_or_else(|| at.err(DiagnosticKind::Syntax, "expected note text"))?;
                let lower = where_.to_ascii_lowercase();
                let (side, n) = if lower.starts_with("left of ") {
                    (NoteSide::Left, 8)
                } else if lower.starts_with("right of ") {
                    (NoteSide::Right, 9)
                } else if lower.starts_with("over ") {
                    (NoteSide::Over, 5)
                } else {
                    return Err(
                        at.err(DiagnosticKind::Syntax, "expected left of, right of or over")
                    );
                };
                let (a, z) = where_[n..]
                    .split_once(',')
                    .map(|(a, z)| (a, Some(z)))
                    .unwrap_or((&where_[n..], None));
                if z.is_some_and(|z| z.contains(',')) || (z.is_some() && side != NoteSide::Over) {
                    return Err(at.err(DiagnosticKind::Syntax, "invalid note participants"));
                }
                let from = b.actor(a, None, false, legacy, at)?;
                let to = if let Some(z) = z {
                    b.actor(z, None, false, legacy, at)?
                } else {
                    from
                };
                b.diagram.events.push(SequenceEvent::Note {
                    from,
                    to,
                    side,
                    label: unescape(label, legacy),
                });
            }
            "activate" | "deactivate" if !legacy => {
                let actor = b.actor(rest, None, false, false, at)?;
                b.activate(actor, keyword == "activate", at)?;
            }
            "loop" | "alt" | "opt" if !legacy => {
                if b.stack.len() >= MAX_DEPTH {
                    return Err(at.err(DiagnosticKind::Limit, "fragment nesting limit"));
                }
                let kind = match keyword.as_str() {
                    "alt" => Fragment::Alt,
                    "loop" => Fragment::Loop,
                    _ => Fragment::Opt,
                };
                b.stack.push(kind);
                b.diagram.events.push(SequenceEvent::Begin {
                    kind,
                    label: plain_label(rest),
                });
            }
            "else" if !legacy => {
                if b.stack.last() != Some(&Fragment::Alt) {
                    return Err(
                        at.err(DiagnosticKind::Syntax, "else requires an open alt fragment")
                    );
                }
                b.diagram
                    .events
                    .push(SequenceEvent::Else(plain_label(rest)));
            }
            "end" if !legacy => {
                if !rest.is_empty() || b.stack.pop().is_none() {
                    return Err(at.err(DiagnosticKind::Syntax, "unmatched fragment end"));
                }
                b.diagram.events.push(SequenceEvent::End);
            }
            _ => {
                let (actors, label) = s.split_once(':').ok_or_else(|| {
                    at.err(
                        DiagnosticKind::Unsupported,
                        "unsupported sequence statement",
                    )
                })?;
                let mut arrow = None;
                for (i, _) in actors.match_indices('-') {
                    for op in [
                        "-->>", "->>", "-->", "->", "--x", "-x", "--)", "-)", "--", "-",
                    ] {
                        if !legacy && matches!(op, "-" | "--") {
                            continue;
                        }
                        if actors[i..].starts_with(op) {
                            arrow = Some((i, op));
                            break;
                        }
                    }
                    if arrow.is_some() {
                        break;
                    }
                }
                let (i, op) = arrow.ok_or_else(|| {
                    at.err(DiagnosticKind::Syntax, "expected sequence message arrow")
                })?;
                let source = &actors[..i];
                let dest = actors[i + op.len()..].trim();
                let (activate, dest) = if let Some(s) = dest.strip_prefix('+') {
                    (Some(true), s)
                } else if let Some(s) = dest.strip_prefix('-') {
                    (Some(false), s)
                } else {
                    (None, dest)
                };
                let from = b.actor(source, None, false, legacy, at)?;
                let to = b.actor(dest, None, false, legacy, at)?;
                let head = if op.ends_with('x') {
                    ArrowHead::Cross
                } else if op.ends_with(')') || (legacy && op.ends_with(">>")) {
                    ArrowHead::Open
                } else if op.ends_with(">>") || (legacy && op.ends_with('>')) {
                    ArrowHead::Filled
                } else {
                    ArrowHead::None
                };
                b.diagram.events.push(SequenceEvent::Message {
                    from,
                    to,
                    label: unescape(label, legacy),
                    dashed: op.starts_with("--"),
                    head,
                });
                if let Some(open) = activate {
                    b.activate(if open { to } else { from }, open, at)?;
                }
            }
        }
        if b.diagram.events.len() + b.diagram.participants.len() > MAX_ITEMS {
            return Err(at.err(DiagnosticKind::Limit, "sequence event limit"));
        }
    }
    let end = lines
        .last()
        .copied()
        .unwrap_or(Statement { text: "", start: 0 });
    if !b.stack.is_empty() {
        return Err(end.err(DiagnosticKind::Syntax, "missing fragment end"));
    }
    if b.diagram.participants.is_empty() {
        return Err(end.err(DiagnosticKind::Syntax, "expected a participant or message"));
    }
    Ok(b.diagram)
}
