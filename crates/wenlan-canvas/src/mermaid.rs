//! Local, bounded parser for the flowchart and sequence fence languages.
//! Diagnostics are byte ranges in the caller's unmodified UTF-8 source (including CRLF).
mod flow;
mod layout;
mod sequence;

pub use flow::{Direction, FlowEdge, FlowNode, FlowShape, Flowchart, LinkStyle, Subgraph};
pub use layout::to_mermaid;
pub use sequence::{ArrowHead, Fragment, NoteSide, Participant, Sequence, SequenceEvent};
use std::{fmt, ops::Range};

const MAX_BYTES: usize = 1 << 20;
const MAX_ITEMS: usize = 4096;
const MAX_DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub range: Range<usize>,
    pub message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticKind {
    Syntax,
    Unsupported,
    Limit,
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (bytes {}..{})",
            self.message, self.range.start, self.range.end
        )
    }
}
impl std::error::Error for Diagnostic {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Diagram {
    Flowchart(Flowchart),
    Sequence(Sequence),
}

#[derive(Clone, Copy)]
struct Statement<'a> {
    text: &'a str,
    start: usize,
}

impl<'a> Statement<'a> {
    fn err(self, kind: DiagnosticKind, message: &str) -> Diagnostic {
        Diagnostic {
            kind,
            range: self.start..self.start + self.text.len(),
            message: message.into(),
        }
    }
    fn sub(self, part: &'a str) -> Self {
        let part = part.trim();
        Self {
            text: part,
            start: self.start + (part.as_ptr() as usize - self.text.as_ptr() as usize),
        }
    }
}

fn statements<'a>(
    src: &'a str,
    mermaid: bool,
    flow: bool,
) -> Result<Vec<Statement<'a>>, Diagnostic> {
    let mut result = Vec::new();
    let mut offset = 0;
    for line in src.split_inclusive('\n') {
        let line = Statement {
            text: line,
            start: offset,
        };
        offset += line.text.len();
        let line = line.sub(line.text);
        if line.text.is_empty() || (!mermaid && line.text.starts_with('#')) {
            continue;
        }
        if line.text.starts_with("%%{") {
            return Err(line.err(
                DiagnosticKind::Unsupported,
                "Mermaid directives and plugins are unsupported",
            ));
        }
        if line.text.starts_with("%%") {
            continue;
        }
        let mut from = 0;
        let mut quoted = false;
        let mut entity = false;
        let mut depth = 0usize;
        for (i, ch) in line.text.char_indices() {
            if ch == '"' {
                quoted = !quoted;
            }
            if !quoted && flow {
                match ch {
                    '[' | '{' | '(' => depth += 1,
                    ']' | '}' | ')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
            if ch == '#' {
                entity = true;
            }
            if !ch.is_ascii_alphanumeric() && !matches!(ch, '#' | ';') {
                entity = false;
            }
            if ch == ';' && mermaid && !quoted && depth == 0 && !entity {
                let part = line.sub(&line.text[from..i]);
                if !part.text.is_empty() {
                    if result.len() >= MAX_ITEMS * 2 {
                        return Err(line.err(DiagnosticKind::Limit, "too many diagram statements"));
                    }
                    result.push(part);
                }
                from = i + 1;
            }
            if ch == ';' {
                entity = false;
            }
        }
        let part = line.sub(&line.text[from..]);
        if !part.text.is_empty() {
            result.push(part);
        }
        if result.len() > MAX_ITEMS * 2 {
            return Err(line.err(DiagnosticKind::Limit, "too many diagram statements"));
        }
    }
    Ok(result)
}

/// Parse a fence body. No file, network, script, HTML or Mermaid plugin is resolved.
pub fn parse(fence: &str, source: &str) -> Result<Diagram, Diagnostic> {
    let all = Statement {
        text: source,
        start: 0,
    };
    if source.len() > MAX_BYTES {
        return Err(all.err(DiagnosticKind::Limit, "diagram exceeds 1 MiB"));
    }
    let mermaid = fence.eq_ignore_ascii_case("mermaid");
    if fence.eq_ignore_ascii_case("flow") {
        return flow::legacy(&statements(source, false, true)?).map(Diagram::Flowchart);
    }
    if fence.eq_ignore_ascii_case("sequence") {
        return sequence::parse(&statements(source, false, false)?, true).map(Diagram::Sequence);
    }
    if !mermaid {
        return Err(all.err(DiagnosticKind::Unsupported, "unsupported diagram fence"));
    }
    let seq = source
        .lines()
        .map(str::trim)
        .find(|s| !s.is_empty() && !s.starts_with("%%"))
        .is_some_and(|s| {
            s.split(';')
                .next()
                .is_some_and(|v| v.trim() == "sequenceDiagram")
        });
    let lines = statements(source, true, !seq)?;
    let (header, body) = lines
        .split_first()
        .ok_or_else(|| all.err(DiagnosticKind::Syntax, "empty Mermaid diagram"))?;
    if header.text == "sequenceDiagram" {
        return sequence::parse(body, false).map(Diagram::Sequence);
    }
    if let Some(("flowchart" | "graph", dir)) = header.text.split_once(char::is_whitespace) {
        return flow::parse(body, Direction::parse(dir.trim(), *header)?).map(Diagram::Flowchart);
    }
    Err(header.err(
        DiagnosticKind::Unsupported,
        "expected flowchart, graph or sequenceDiagram",
    ))
}

fn plain_label(s: &str) -> String {
    let s = s.trim();
    let s = s
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(s);
    let mut out = String::new();
    let breaks = s
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
        .replace("<br />", "\n");
    let mut chars = breaks.as_str();
    while let Some(i) = chars.find('#') {
        out.push_str(&chars[..i]);
        let rest = &chars[i + 1..];
        if let Some(end) = rest.as_bytes().iter().take(9).position(|b| *b == b';') {
            let entity = &rest[..end];
            let value = entity
                .parse::<u32>()
                .ok()
                .and_then(char::from_u32)
                .or(match entity {
                    "quot" => Some('"'),
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    _ => None,
                });
            if let Some(c) = value {
                out.push(c);
                chars = &rest[end + 1..];
                continue;
            }
        }
        out.push('#');
        chars = rest;
    }
    out.push_str(chars);
    out
}
