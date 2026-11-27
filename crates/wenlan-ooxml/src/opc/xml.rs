use super::{Relation, invalid, path};
use quick_xml::{
    XmlVersion,
    events::{BytesStart, Event},
    name::ResolveResult,
    reader::NsReader,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead},
};

pub(super) const CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
pub(super) const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
pub(super) const DOC_REL: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const STRICT_REL: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
#[derive(Default)]
pub(super) struct Types {
    pub defaults: BTreeMap<String, String>,
    pub overrides: BTreeMap<String, String>,
}
impl Types {
    pub fn mime(&self, name: &str) -> Option<&str> {
        self.overrides
            .get(&name.to_ascii_lowercase())
            .or_else(|| {
                name.rsplit_once('.')
                    .and_then(|(_, ext)| self.defaults.get(&ext.to_ascii_lowercase()))
            })
            .map(String::as_str)
    }
}
#[derive(Default)]
pub(super) struct Scan {
    pub types: Types,
    pub relations: Vec<Relation>,
    pub references: BTreeSet<String>,
}
fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}')
}
fn attr(e: &BytesStart<'_>, key: &str) -> io::Result<String> {
    let attr = e
        .try_get_attribute(key)
        .map_err(invalid)?
        .ok_or_else(|| invalid("required OPC attribute missing"))?;
    Ok(attr
        .normalized_value(XmlVersion::Implicit1_0)
        .map_err(invalid)?
        .into_owned())
}
pub(super) fn scan(
    input: impl BufRead,
    name: &str,
    depth_limit: usize,
    item_limit: usize,
) -> io::Result<Scan> {
    let mut result = Scan::default();
    let mut r = NsReader::from_reader(quick_xml::encoding::DecodingReader::new(input));
    r.config_mut().check_comments = true;
    let mut buf = Vec::new();
    let mut depth = 0usize;
    let mut root_seen = false;
    let rel_source = path::rel_source(name);
    let expected = if name == "[Content_Types].xml" {
        Some((CT, "Types"))
    } else {
        rel_source.as_ref().map(|_| (REL, "Relationships"))
    };
    let mut ids = BTreeSet::new();
    loop {
        let event = r.read_event_into(&mut buf).map_err(invalid)?;
        match &event {
            Event::Empty(e) | Event::Start(e) => {
                let (ns, local) = r.resolver().resolve_element(e.name());
                let ns = match ns {
                    ResolveResult::Bound(n) => n.0,
                    ResolveResult::Unbound => "",
                    ResolveResult::Unknown(_) => {
                        return Err(invalid("undeclared XML element namespace"));
                    }
                };
                let local = local.as_ref();
                if depth == 0 {
                    if root_seen {
                        return Err(invalid("multiple XML document elements"));
                    }
                    root_seen = true;
                    if let Some((space, root)) = expected
                        && (ns != space || local != root)
                    {
                        return Err(invalid("wrong OPC metadata root or namespace"));
                    }
                }
                if depth >= depth_limit {
                    return Err(invalid("XML nesting budget exceeded"));
                }
                for a in e.attributes() {
                    let a = a.map_err(invalid)?;
                    if a.value.contains(['<', '&']) {
                        if a.value.contains('<')
                            || !a
                                .normalized_value(XmlVersion::Implicit1_0)
                                .map_err(invalid)?
                                .chars()
                                .all(xml_char)
                        {
                            return Err(invalid("invalid XML attribute value"));
                        }
                    } else if !a.value.chars().all(xml_char) {
                        return Err(invalid("invalid XML attribute character"));
                    }
                    let (space, _) = r.resolver().resolve_attribute(a.key);
                    if matches!(space, ResolveResult::Unknown(_)) {
                        return Err(invalid("undeclared XML attribute namespace"));
                    }
                    if let ResolveResult::Bound(s) = space
                        && (s.as_ref() == DOC_REL || s.as_ref() == STRICT_REL)
                    {
                        result.references.insert(
                            a.normalized_value(XmlVersion::Implicit1_0)
                                .map_err(invalid)?
                                .into_owned(),
                        );
                        if result.references.len() > item_limit {
                            return Err(invalid("too many XML relationship references"));
                        }
                    }
                }
                if depth == 1 && name == "[Content_Types].xml" && ns == CT {
                    let (map, key) = match local {
                        "Default" => (
                            &mut result.types.defaults,
                            attr(e, "Extension")?.to_ascii_lowercase(),
                        ),
                        "Override" => {
                            let uri = attr(e, "PartName")?;
                            let key = uri.strip_prefix('/').ok_or_else(|| {
                                invalid("expected absolute content type PartName")
                            })?;
                            path::part_name(key)?;
                            (&mut result.types.overrides, key.to_ascii_lowercase())
                        }
                        _ => return Err(invalid("unknown content type record")),
                    };
                    let mime = attr(e, "ContentType")?;
                    if key.is_empty() || !mime.contains('/') || map.insert(key, mime).is_some() {
                        return Err(invalid("invalid or duplicate content type"));
                    }
                    if map.len() > item_limit {
                        return Err(invalid("too many content type declarations"));
                    }
                }
                if depth == 1
                    && let Some(source) = &rel_source
                    && ns == REL
                    && local == "Relationship"
                {
                    let id = attr(e, "Id")?;
                    let kind = attr(e, "Type")?;
                    let target = attr(e, "Target")?;
                    let mode = e
                        .try_get_attribute("TargetMode")
                        .map_err(invalid)?
                        .map(|a| {
                            a.normalized_value(XmlVersion::Implicit1_0)
                                .map(|v| v.into_owned())
                        })
                        .transpose()
                        .map_err(invalid)?;
                    let external = match mode.as_deref() {
                        None | Some("Internal") => false,
                        Some("External") => true,
                        _ => return Err(invalid("invalid relationship mode")),
                    };
                    if id.is_empty()
                        || kind.is_empty()
                        || target.is_empty()
                        || !ids.insert(id.clone())
                    {
                        return Err(invalid("empty or duplicate relationship"));
                    }
                    let fragment = if external {
                        None
                    } else {
                        target.split_once('#').map(|(_, f)| f.to_owned())
                    };
                    let target = if external {
                        target
                    } else {
                        path::resolve(source, &target)?
                    };
                    result.relations.push(Relation {
                        id,
                        kind,
                        target,
                        fragment,
                        external,
                    });
                    if result.relations.len() > item_limit {
                        return Err(invalid("too many OPC relationships"));
                    }
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| invalid("unexpected XML end"))?
            }
            Event::DocType(_) => return Err(invalid("DTD is forbidden in OPC XML")),
            Event::Text(t)
                if depth == 0 && !t.as_ref().bytes().all(|c| c.is_ascii_whitespace()) =>
            {
                return Err(invalid("text outside XML root"));
            }
            Event::Text(t) if !t.as_ref().chars().all(xml_char) => {
                return Err(invalid("invalid XML text character"));
            }
            Event::GeneralRef(re) => {
                let valid = match re.resolve_char_ref().map_err(invalid)? {
                    Some(c) => xml_char(c),
                    None => matches!(re.as_ref(), "lt" | "gt" | "amp" | "quot" | "apos"),
                };
                if depth == 0 || !valid {
                    return Err(invalid("invalid XML character or entity reference"));
                }
            }
            Event::CData(_) if depth == 0 => return Err(invalid("CDATA outside XML root")),
            Event::Eof => break,
            _ => (),
        }
        buf.clear();
    }
    if !root_seen || depth != 0 {
        return Err(invalid("incomplete XML document"));
    }
    Ok(result)
}
pub(super) fn escape(s: &str) -> String {
    quick_xml::escape::escape(s).into_owned()
}
