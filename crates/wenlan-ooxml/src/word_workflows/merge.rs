use super::{paragraph, text_run, word};
use crate::{
    csv,
    docx::{Content, Document, Element},
    opc::invalid,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

/// Produce one independent section per selected recipient. Indices are zero-based
/// relative to nonempty data records (the first CSV record contains field names).
/// The result remains bound to the template and can be saved with its original package.
pub fn mail_merge(
    template: &Document,
    data: &csv::Document,
    indices: &[usize],
) -> io::Result<Document> {
    template.check_editable()?;
    let (header, rows) = data
        .records
        .split_first()
        .ok_or_else(|| invalid("mail merge needs a header"))?;
    let mut columns = BTreeMap::new();
    for (i, field) in header.fields.iter().enumerate() {
        let field = field.trim();
        if field.is_empty()
            || field.contains(['"', '\\', '\r', '\n'])
            || columns.insert(field, i).is_some()
        {
            return Err(invalid(
                "mail merge column names must be unique and nonempty",
            ));
        }
    }
    let rows: Vec<_> = rows
        .iter()
        .filter(|r| r.fields.iter().any(|f| !f.is_empty()))
        .collect();
    if indices.is_empty()
        || columns.is_empty()
        || rows.iter().any(|r| r.fields.len() != columns.len())
    {
        return Err(invalid(
            "empty merge selection or inconsistent recipient column count",
        ));
    }
    let body = template.body();
    let sections = body.descendants("w", "sectPr");
    if sections.len() != 1 || body.elements().last() != Some(sections[0]) {
        return Err(invalid("mail merge needs one terminal template section"));
    }
    let section = sections[0];
    // Replicating these identifiers would also require cloning an external story
    // or changing an unmodelled cross-reference. Leave the source intact.
    for local in [
        "commentRangeStart",
        "commentReference",
        "footnoteReference",
        "endnoteReference",
        "ins",
        "del",
        "moveFrom",
        "moveTo",
        "sdt",
        "altChunk",
        "permStart",
        "customXml",
        "pict",
        "object",
    ] {
        if !body.descendants("w", local).is_empty() {
            return Err(invalid(format!("unsupported mail merge boundary: {local}")));
        }
    }
    let fragments: Vec<_> = body
        .children
        .iter()
        .filter(|c| !c.as_element().is_some_and(|e| e.is("w", "sectPr")))
        .collect();
    let mut ids = CopyIds::new(template)?;
    let mut nodes = 0usize;
    body.visit(&mut |_| nodes += 1);
    let bytes = body.xml().len();
    if nodes.saturating_mul(indices.len()) > 1_000_000
        || bytes.saturating_mul(indices.len()) > OUTPUT_BUDGET
    {
        return Err(invalid("merged document exceeds node or byte budget"));
    }

    let mut result = template.clone();
    result.ensure_word_prefix()?;
    // Output is a finished set of letters. Native Word must not re-open the
    // template's former recipient connection when the recipient opens the copy.
    for settings in result.parts.values_mut().filter(|e| e.is("w", "settings")) {
        settings
            .children
            .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "mailMerge")));
    }
    let out = &mut result.body_mut().children;
    out.clear();
    let mut remaining_bytes = OUTPUT_BUDGET - bytes.saturating_mul(indices.len());
    for (copy, &row) in indices.iter().enumerate() {
        let fields = &rows
            .get(row)
            .ok_or_else(|| invalid("recipient index outside CSV data"))?
            .fields;
        let names = if copy == 0 {
            BTreeMap::new()
        } else {
            ids.bookmark_names(body)?
        };
        let mut bookmark_ids = BTreeMap::new();
        let mut matches = 0;
        for fragment in &fragments {
            let mut fragment = (*fragment).clone();
            if let Some(element) = fragment.as_element_mut() {
                let mut state = Substitution {
                    columns: &columns,
                    fields,
                    matches: &mut matches,
                    remaining: &mut remaining_bytes,
                    names: &names,
                };
                state.apply(element)?;
                if copy > 0 {
                    ids.renumber(element, &names, &mut bookmark_ids)?;
                }
            }
            out.push(fragment);
        }
        if matches == 0 {
            return Err(invalid("template contains no editable MERGEFIELD"));
        }
        if !bookmark_ids.is_empty() {
            return Err(invalid("unpaired bookmark in merge template"));
        }
        let mut properties = section.clone();
        if indices.len() > 1 {
            if let Some(ty) = properties.child_mut("w", "type") {
                ty.set_attr("w:val", "nextPage");
            } else {
                let at = properties
                    .children
                    .iter()
                    .position(|c| {
                        c.as_element().is_some_and(|e| {
                            ![
                                "headerReference",
                                "footerReference",
                                "footnotePr",
                                "endnotePr",
                            ]
                            .iter()
                            .any(|l| e.is("w", l))
                        })
                    })
                    .unwrap_or(properties.children.len());
                properties.children.insert(
                    at,
                    Content::Element(word("type").with_attr("w:val", "nextPage")),
                );
            }
        }
        if copy + 1 == indices.len() {
            out.push(Content::Element(properties));
        } else if let Some(last) = out
            .iter_mut()
            .rev()
            .find_map(Content::as_element_mut)
            .filter(|e| e.is("w", "p"))
        {
            if last.child("w", "pPr").is_none() {
                last.children.insert(0, Content::Element(word("pPr")));
            }
            let props = last
                .child_mut("w", "pPr")
                .ok_or_else(|| invalid("missing paragraph properties"))?;
            let at = props
                .children
                .iter()
                .position(|c| c.as_element().is_some_and(|e| e.is("w", "pPrChange")))
                .unwrap_or(props.children.len());
            props.children.insert(at, Content::Element(properties));
        } else {
            let mut p = paragraph("");
            p.children.clear();
            p.push(word("pPr").with(properties));
            out.push(Content::Element(p));
        }
    }
    // A complex instruction may be split over multiple runs in a shared
    // header, or nested inside a conditional field. Never publish a letter
    // with recipient-dependent content still pointing at the template row.
    if result
        .fields()?
        .iter()
        .any(|f| command(&f.instruction).0.eq_ignore_ascii_case("MERGEFIELD"))
    {
        return Err(invalid(
            "unresolved nested or auxiliary MERGEFIELD in merged document",
        ));
    }
    Ok(result)
}

const OUTPUT_BUDGET: usize = 256 << 20;
type Names = BTreeMap<String, String>;

struct Substitution<'a> {
    columns: &'a BTreeMap<&'a str, usize>,
    fields: &'a [String],
    matches: &'a mut usize,
    remaining: &'a mut usize,
    names: &'a Names,
}

fn argument(s: &str) -> io::Result<(&str, std::ops::Range<usize>)> {
    let start = s.len() - s.trim_start().len();
    let rest = &s[start..];
    if let Some(quoted) = rest.strip_prefix('"') {
        let end = quoted
            .find('"')
            .ok_or_else(|| invalid("unterminated quoted field argument"))?;
        return Ok((&quoted[..end], start + 1..start + 1 + end));
    }
    let len = rest
        .find(|c: char| c.is_whitespace() || c == '\\')
        .unwrap_or(rest.len());
    if len == 0 {
        return Err(invalid("field is missing a name"));
    }
    Ok((&rest[..len], start..start + len))
}

fn command(instruction: &str) -> (&str, &str) {
    let text = instruction.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    (&text[..end], &text[end..])
}

fn remap_reference(code: &str, names: &Names) -> io::Result<Option<String>> {
    let (cmd, tail) = command(code);
    if names.is_empty() {
        return Ok(None);
    }
    let target = if cmd.eq_ignore_ascii_case("REF")
        || cmd.eq_ignore_ascii_case("PAGEREF")
        || cmd.eq_ignore_ascii_case("NOTEREF")
    {
        tail
    } else if cmd.eq_ignore_ascii_case("HYPERLINK") && tail.trim_start().starts_with("\\l ") {
        &tail.trim_start()[2..]
    } else {
        return Ok(None);
    };
    let (name, span) = argument(target)?;
    if let Some(new) = names.get(&name.to_lowercase()) {
        let start = code.len() - target.len();
        let mut output = code.to_string();
        output.replace_range(start + span.start..start + span.end, new);
        Ok(Some(output))
    } else {
        Ok(None)
    }
}

impl Substitution<'_> {
    fn run(&mut self, code: &str, properties: Option<&Element>) -> io::Result<Element> {
        let (name, span) = argument(command(code).1)?;
        let tail = command(code).1[span.end..].trim_start_matches('"').trim();
        if !tail.is_empty()
            && !["\\* MERGEFORMAT", "\\* CHARFORMAT"]
                .iter()
                .any(|s| s.eq_ignore_ascii_case(tail))
        {
            return Err(invalid("unsupported MERGEFIELD formatting switch"));
        }
        let column = self
            .columns
            .get(name)
            .ok_or_else(|| invalid(format!("missing recipient column {name}")))?;
        let value = &self.fields[*column];
        if value.chars().any(|c| {
            (c < ' ' && !matches!(c, '\t' | '\r' | '\n')) || matches!(c, '\u{fffe}' | '\u{ffff}')
        }) {
            return Err(invalid(
                "recipient value contains a character forbidden in Word XML",
            ));
        }
        // XML escaping and explicit line-break/tab runs can expand a recipient's text.
        let cost = value.len().saturating_mul(6).saturating_add(
            value
                .bytes()
                .filter(|b| matches!(b, b'\r' | b'\n' | b'\t'))
                .count()
                .saturating_mul(60),
        );
        *self.remaining = self
            .remaining
            .checked_sub(cost)
            .ok_or_else(|| invalid("mail merge field expansion exceeds budget"))?;
        *self.matches += 1;
        Ok(text_run(properties, value))
    }

    fn apply(&mut self, parent: &mut Element) -> io::Result<()> {
        let mut i = 0;
        while i < parent.children.len() {
            let Some(node) = parent.children[i].as_element_mut() else {
                i += 1;
                continue;
            };
            if node.is("w", "fldSimple") {
                let instruction = node.attr("w:instr").unwrap_or_default();
                if command(instruction).0.eq_ignore_ascii_case("MERGEFIELD") {
                    if locked(node) {
                        return Err(invalid("locked MERGEFIELD"));
                    }
                    if !node.elements().all(|r| {
                        r.is("w", "r") && r.elements().all(|e| e.is("w", "t") || e.is("w", "rPr"))
                    }) {
                        return Err(invalid("complex cached result inside simple MERGEFIELD"));
                    }
                    let properties = node.descendants("w", "rPr").first().copied();
                    let run = self.run(instruction, properties)?;
                    parent.children[i] = Content::Element(run);
                } else if let Some(code) = remap_reference(instruction, self.names)? {
                    node.set_attr("w:instr", code);
                }
            } else if node.is("w", "r")
                && let Some(marker) = node.child("w", "fldChar")
            {
                if marker.attr("w:fldCharType") != Some("begin") {
                    return Err(invalid(
                        "field crosses an unsupported paragraph or container boundary",
                    ));
                }
                let is_locked = locked(marker);
                let group = field_group(&parent.children, i)?;
                let end = group.end;
                if command(&group.code).0.eq_ignore_ascii_case("MERGEFIELD") {
                    if group.nested || group.ambiguous || is_locked {
                        return Err(invalid("nested, overlapping or locked MERGEFIELD"));
                    }
                    let run = self.run(&group.code, group.props)?;
                    parent.children.splice(i..=end, [Content::Element(run)]);
                } else {
                    if group.nested && !self.names.is_empty() {
                        return Err(invalid(
                            "nested fields cannot safely rebind duplicated bookmarks",
                        ));
                    }
                    if let Some(code) = remap_reference(&group.code, self.names)? {
                        if group.ambiguous || group.instructions.is_empty() {
                            return Err(invalid("cannot rebind complex field"));
                        }
                        for (pos, &index) in group.instructions.iter().enumerate() {
                            let instr = parent.children[index]
                                .as_element_mut()
                                .and_then(|e| e.child_mut("w", "instrText"))
                                .ok_or_else(|| invalid("missing field code run"))?;
                            instr.set_text(if pos == 0 { &code } else { "" });
                        }
                    }
                    i = end;
                }
            } else if !node.is("m", "oMath") && !node.is("m", "oMathPara") {
                self.apply(node)?;
            }
            i += 1;
        }
        Ok(())
    }
}

fn locked(element: &Element) -> bool {
    element
        .attr("w:fldLock")
        .is_some_and(|v| !matches!(v, "0" | "false" | "off"))
}
struct Group<'a> {
    end: usize,
    code: String,
    props: Option<&'a Element>,
    instructions: Vec<usize>,
    nested: bool,
    ambiguous: bool,
}
fn field_group(children: &[Content], begin: usize) -> io::Result<Group<'_>> {
    let mut group = Group {
        end: begin,
        code: String::new(),
        props: None,
        instructions: vec![],
        nested: false,
        ambiguous: false,
    };
    let mut depth = 0;
    let mut result = false;
    for (i, child) in children.iter().enumerate().skip(begin) {
        let Some(run) = child.as_element() else {
            continue;
        };
        if !run.is("w", "r") {
            group.ambiguous = true;
            continue;
        }
        let content: Vec<_> = run.elements().filter(|e| !e.is("w", "rPr")).collect();
        for el in &content {
            if el.is("w", "fldChar") {
                group.ambiguous |= content.len() != 1;
                match el.attr("w:fldCharType") {
                    Some("begin") => {
                        depth += 1;
                        group.nested |= depth > 1
                    }
                    Some("separate") if depth == 1 => result = true,
                    Some("end") => {
                        depth -= 1;
                        if depth == 0 {
                            group.end = i;
                            return Ok(group);
                        }
                    }
                    _ => (),
                }
            } else if depth == 1 && !result && el.is("w", "instrText") {
                group.code.push_str(&el.text());
                group.instructions.push(i);
                group.ambiguous |= content.len() != 1;
            } else if depth == 1 && result && el.is("w", "t") {
                if group.props.is_none() {
                    group.props = run.child("w", "rPr");
                }
            } else {
                group.ambiguous = true;
            }
        }
    }
    Err(invalid("unterminated or cross-paragraph Word field"))
}

struct CopyIds {
    next: u32,
    used: BTreeSet<u32>,
    known_names: BTreeSet<String>,
}
impl CopyIds {
    fn new(template: &Document) -> io::Result<Self> {
        let mut used = BTreeSet::from([0x77777777]);
        let mut known_names = BTreeSet::new();
        for root in std::iter::once(&template.main).chain(template.parts.values()) {
            root.visit(&mut |e| {
                if e.is("wp", "docPr") || e.is("w", "bookmarkStart") {
                    if let Some(id) = e
                        .attr(if e.is("wp", "docPr") { "id" } else { "w:id" })
                        .and_then(|s| s.parse::<u32>().ok())
                    {
                        used.insert(id);
                    }
                }
                for key in ["w14:paraId", "w14:textId", "wp14:anchorId", "wp14:editId"] {
                    if let Some(v) = e
                        .attr(key)
                        .filter(|v| *v != "77777777")
                        .and_then(|v| u32::from_str_radix(v, 16).ok())
                    {
                        used.insert(v);
                    }
                }
                if e.is("w", "bookmarkStart") {
                    if let Some(name) = e.attr("w:name") {
                        known_names.insert(name.to_lowercase());
                    }
                }
            });
        }
        Ok(Self {
            next: 0,
            used,
            known_names,
        })
    }
    fn allocate(&mut self) -> io::Result<u32> {
        loop {
            self.next = self
                .next
                .checked_add(1)
                .filter(|id| *id <= 0x7fff_ffff)
                .ok_or_else(|| invalid("mail merge exhausted native ids"))?;
            if self.used.insert(self.next) {
                return Ok(self.next);
            }
        }
    }
    fn bookmark_names(&mut self, body: &Element) -> io::Result<Names> {
        let mut names = BTreeMap::new();
        for mark in body.descendants("w", "bookmarkStart") {
            let old = mark
                .attr("w:name")
                .ok_or_else(|| invalid("bookmark without a name"))?
                .to_lowercase();
            let name = loop {
                let candidate = format!("WenLanMerge_{}", self.allocate()?);
                if self.known_names.insert(candidate.to_lowercase()) {
                    break candidate;
                }
            };
            if names.insert(old, name).is_some() {
                return Err(invalid("duplicate bookmark name in merge template"));
            }
        }
        Ok(names)
    }
    fn renumber(
        &mut self,
        element: &mut Element,
        names: &Names,
        ids: &mut BTreeMap<String, String>,
    ) -> io::Result<()> {
        if element.is("wp", "docPr") {
            element.set_attr("id", self.allocate()?.to_string());
        } else if element.is("w", "bookmarkStart") {
            let old = element
                .attr("w:id")
                .ok_or_else(|| invalid("bookmark without an id"))?
                .to_owned();
            let new = self.allocate()?.to_string();
            if ids.insert(old, new.clone()).is_some() {
                return Err(invalid("duplicate open bookmark id"));
            }
            element.set_attr("w:id", new);
            let name = names
                .get(&element.attr("w:name").unwrap_or_default().to_lowercase())
                .ok_or_else(|| invalid("unknown bookmark name"))?;
            element.set_attr("w:name", name);
        } else if element.is("w", "bookmarkEnd") {
            let next = ids
                .remove(element.attr("w:id").unwrap_or_default())
                .ok_or_else(|| invalid("unmatched bookmark end"))?;
            element.set_attr("w:id", next);
        } else if element.is("w", "hyperlink") {
            if let Some(name) = element
                .attr("w:anchor")
                .and_then(|v| names.get(&v.to_lowercase()))
            {
                element.set_attr("w:anchor", name);
            }
        }
        for key in ["w14:paraId", "w14:textId", "wp14:anchorId", "wp14:editId"] {
            if element.attr(key).is_some_and(|v| v != "77777777") {
                element.set_attr(key, format!("{:08X}", self.allocate()?));
            }
        }
        for child in element.elements_mut() {
            self.renumber(child, names, ids)?;
        }
        Ok(())
    }
}
