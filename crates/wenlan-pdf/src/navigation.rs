//! Local PDF navigation. External actions are never executed.
use crate::{PageId, PdfDocument, cancelled, invalid};
use lopdf::{Dictionary, Document, Object, ObjectId, StringFormat};
use std::{
    collections::{BTreeMap, HashSet},
    io,
    sync::atomic::AtomicBool,
};

#[derive(Debug, Clone, PartialEq)]
pub enum DestinationView {
    Xyz {
        left: Option<f64>,
        top: Option<f64>,
        zoom: Option<f64>,
    },
    Fit,
    FitH(Option<f64>),
    FitV(Option<f64>),
    FitR([f64; 4]),
    FitB,
    FitBH(Option<f64>),
    FitBV(Option<f64>),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub page: PageId,
    pub view: DestinationView,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub title: String,
    /// Missing, deleted, remote or unsupported targets have no local destination.
    pub destination: Option<Destination>,
    pub children: Vec<Bookmark>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Navigation {
    pub outlines: Vec<Bookmark>,
    pub named: BTreeMap<String, Destination>,
    pub page_labels: Vec<String>,
}

struct Budget<'a> {
    remaining: usize,
    bytes: usize,
    cancel: &'a AtomicBool,
}
impl Budget<'_> {
    fn visit(&mut self) -> io::Result<()> {
        cancelled(self.cancel)?;
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or_else(|| invalid("PDF navigation object budget exceeded"))?;
        Ok(())
    }
    fn string(&mut self, n: usize) -> io::Result<()> {
        self.bytes = self
            .bytes
            .checked_sub(n)
            .ok_or_else(|| invalid("PDF navigation text budget exceeded"))?;
        Ok(())
    }
}
fn resolve<'a>(doc: &'a Document, o: &'a Object) -> io::Result<&'a Object> {
    doc.dereference(o).map(|(_, o)| o).map_err(invalid)
}
fn dict<'a>(doc: &'a Document, o: &'a Object) -> io::Result<&'a Dictionary> {
    resolve(doc, o)?.as_dict().map_err(invalid)
}
fn string(o: &Object) -> io::Result<String> {
    match o {
        Object::Name(n) => {
            lopdf::decode_text_string(&Object::String(n.clone(), StringFormat::Literal))
                .map_err(invalid)
        }
        Object::String(..) => lopdf::decode_text_string(o).map_err(invalid),
        _ => Err(invalid("expected a PDF name or text string")),
    }
}
fn tree<'a>(
    doc: &'a Document,
    root: &'a Object,
    key: &[u8],
    budget: &mut Budget<'_>,
    mut visit: impl FnMut(&'a Object, &'a Object, &mut Budget<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let mut stack = vec![(root, 0usize)];
    let mut seen = HashSet::new();
    while let Some((node, depth)) = stack.pop() {
        budget.visit()?;
        if depth > 64 || node.as_reference().is_ok_and(|id| !seen.insert(id)) {
            return Err(invalid("cyclic or overly deep PDF navigation tree"));
        }
        let node = dict(doc, node)?;
        if let Ok(kids) = node.get(b"Kids") {
            let kids = resolve(doc, kids)?.as_array().map_err(invalid)?;
            if kids.len().saturating_add(stack.len()) > budget.remaining {
                return Err(invalid("PDF navigation tree exceeds budget"));
            }
            stack.extend(kids.iter().rev().map(|o| (o, depth + 1)));
        }
        if let Ok(entries) = node.get(key) {
            let entries = resolve(doc, entries)?.as_array().map_err(invalid)?;
            if entries.len() % 2 != 0 {
                return Err(invalid("unpaired PDF navigation key"));
            }
            for pair in entries.chunks_exact(2) {
                budget.visit()?;
                visit(resolve(doc, &pair[0])?, &pair[1], budget)?;
            }
        }
    }
    Ok(())
}
fn target(
    doc: &Document,
    o: &Object,
    pages: &BTreeMap<ObjectId, PageId>,
    named: &BTreeMap<String, Destination>,
) -> io::Result<Option<Destination>> {
    let mut o = resolve(doc, o)?;
    if let Object::Dictionary(d) = o {
        let Ok(dest) = d.get(b"D") else {
            return Ok(None);
        };
        o = resolve(doc, dest)?;
    }
    if matches!(o, Object::Name(_) | Object::String(..)) {
        return Ok(named.get(&string(o)?).cloned());
    }
    let Object::Array(arr) = o else {
        return Ok(None);
    };
    let Some((&page, kind)) = arr
        .first()
        .and_then(|p| p.as_reference().ok())
        .and_then(|id| pages.get(&id))
        .zip(arr.get(1))
    else {
        return Ok(None);
    };
    let kind = resolve(doc, kind)?.as_name().map_err(invalid)?;
    let number = |i: usize| -> io::Result<Option<f64>> {
        let Some(value) = arr.get(i) else {
            return Err(invalid("missing PDF destination operand"));
        };
        match resolve(doc, value)? {
            Object::Null => Ok(None),
            Object::Integer(i) => Ok(Some(*i as f64)),
            Object::Real(f) if f.is_finite() => Ok(Some(f64::from(*f))),
            _ => Err(invalid("invalid PDF destination coordinate")),
        }
    };
    let view = match kind {
        b"XYZ" => DestinationView::Xyz {
            left: number(2)?,
            top: number(3)?,
            zoom: number(4)?,
        },
        b"Fit" => DestinationView::Fit,
        b"FitB" => DestinationView::FitB,
        b"FitH" => DestinationView::FitH(number(2)?),
        b"FitV" => DestinationView::FitV(number(2)?),
        b"FitBH" => DestinationView::FitBH(number(2)?),
        b"FitBV" => DestinationView::FitBV(number(2)?),
        b"FitR" => {
            let mut v = [0.; 4];
            for (i, s) in v.iter_mut().enumerate() {
                *s = number(i + 2)?.ok_or_else(|| invalid("null FitR coordinate"))?;
            }
            DestinationView::FitR(v)
        }
        _ => return Ok(None),
    };
    Ok(Some(Destination { page, view }))
}
fn outlines(
    doc: &Document,
    first: Option<&Object>,
    pages: &BTreeMap<ObjectId, PageId>,
    names: &BTreeMap<String, Destination>,
    seen: &mut HashSet<ObjectId>,
    budget: &mut Budget<'_>,
    depth: usize,
) -> io::Result<Vec<Bookmark>> {
    let mut node = first;
    let mut siblings = Vec::new();
    while let Some(raw) = node {
        budget.visit()?;
        if depth > 64 || raw.as_reference().is_ok_and(|id| !seen.insert(id)) {
            return Err(invalid("cyclic or overly deep PDF outlines"));
        }
        let d = dict(doc, raw)?;
        let title = string(d.get_deref(b"Title", doc).map_err(invalid)?)?;
        budget.string(title.len())?;
        let dest = if let Ok(dest) = d.get(b"Dest") {
            Some(dest)
        } else if let Ok(action) = d.get(b"A") {
            let a = dict(doc, action)?;
            if a.get(b"S").and_then(Object::as_name).ok() == Some(b"GoTo") {
                a.get(b"D").ok()
            } else {
                None
            }
        } else {
            None
        };
        siblings.push(Bookmark {
            title,
            destination: dest
                .map(|o| target(doc, o, pages, names))
                .transpose()?
                .flatten(),
            children: outlines(
                doc,
                d.get(b"First").ok(),
                pages,
                names,
                seen,
                budget,
                depth + 1,
            )?,
        });
        node = d.get(b"Next").ok();
    }
    Ok(siblings)
}
struct Label {
    prefix: String,
    style: Vec<u8>,
    start: u64,
}
fn suffix(style: &[u8], n: u64, budget: usize) -> io::Result<String> {
    match style {
        b"" => Ok(String::new()),
        b"D" => Ok(n.to_string()),
        b"A" | b"a" => {
            let len = usize::try_from(1 + (n - 1) / 26).map_err(invalid)?;
            if len > budget {
                return Err(invalid("PDF alpha label exceeds budget"));
            }
            let letter = (if style == b"A" { b'A' } else { b'a' }) + ((n - 1) % 26) as u8;
            Ok(char::from(letter).to_string().repeat(len))
        }
        b"R" | b"r" => {
            if n / 1000 > budget as u64 {
                return Err(invalid("PDF roman label exceeds budget"));
            }
            let mut s = String::new();
            let mut left = n;
            for &(v, k) in &[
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
            ] {
                let count = usize::try_from(left / v).map_err(invalid)?;
                if count.saturating_mul(k.len()).saturating_add(s.len()) > budget {
                    return Err(invalid("PDF roman label exceeds budget"));
                }
                s.push_str(&k.repeat(count));
                left %= v;
            }
            if style == b"r" {
                s.make_ascii_lowercase()
            }
            Ok(s)
        }
        _ => Err(invalid("unknown PDF page label style")),
    }
}
impl PdfDocument {
    pub fn navigation(&self, cancel: &AtomicBool) -> io::Result<Navigation> {
        cancelled(cancel)?;
        let mut budget = Budget {
            remaining: self.limits.max_objects,
            bytes: self.limits.max_decoded_bytes,
            cancel,
        };
        let doc = &self.parsed;
        let catalog = doc.catalog().map_err(invalid)?;
        let pages = self.pages.iter().map(|p| (p.object, p.id)).collect();
        let mut names = BTreeMap::new();
        let mut add = |key: String, o: &Object, budget: &mut Budget<'_>| -> io::Result<()> {
            budget.string(key.len())?;
            if let Some(dest) = target(doc, o, &pages, &names)? {
                names.insert(key, dest);
            }
            Ok(())
        };
        if let Ok(dests) = catalog.get(b"Dests") {
            for (k, v) in dict(doc, dests)? {
                budget.visit()?;
                add(string(&Object::Name(k.clone()))?, v, &mut budget)?;
            }
        }
        if let Ok(names) = catalog.get(b"Names") {
            if let Ok(root) = dict(doc, names)?.get(b"Dests") {
                tree(doc, root, b"Names", &mut budget, |k, v, b| {
                    add(string(k)?, v, b)
                })?;
            }
        }
        let outlines = if let Ok(root) = catalog.get(b"Outlines") {
            outlines(
                doc,
                dict(doc, root)?.get(b"First").ok(),
                &pages,
                &names,
                &mut HashSet::new(),
                &mut budget,
                0,
            )?
        } else {
            Vec::new()
        };
        let mut labels = BTreeMap::from([(
            0usize,
            Label {
                prefix: String::new(),
                style: b"D".to_vec(),
                start: 1,
            },
        )]);
        if let Ok(root) = catalog.get(b"PageLabels") {
            tree(doc, root, b"Nums", &mut budget, |k, o, budget| {
                let index = usize::try_from(k.as_i64().map_err(invalid)?).map_err(invalid)?;
                if index >= self.pages.len() {
                    return Err(invalid("page label index outside document"));
                }
                let d = dict(doc, o)?;
                let prefix = d
                    .get(b"P")
                    .ok()
                    .map(|o| string(resolve(doc, o)?))
                    .transpose()?
                    .unwrap_or_default();
                budget.string(prefix.len())?;
                let style = d
                    .get(b"S")
                    .ok()
                    .map(|o| resolve(doc, o)?.as_name().map(Vec::from).map_err(invalid))
                    .transpose()?
                    .unwrap_or_default();
                let start = d
                    .get(b"St")
                    .ok()
                    .map(|o| resolve(doc, o)?.as_i64().map_err(invalid))
                    .transpose()?
                    .unwrap_or(1);
                if start < 1 {
                    return Err(invalid("page label counter must be positive"));
                }
                labels.insert(
                    index,
                    Label {
                        prefix,
                        style,
                        start: start as u64,
                    },
                );
                Ok(())
            })?;
        }
        let mut page_labels = Vec::with_capacity(self.pages.len());
        for i in 0..self.pages.len() {
            cancelled(cancel)?;
            let (&j, label) = labels
                .range(..=i)
                .next_back()
                .expect("default label at zero");
            budget.string(label.prefix.len())?;
            let number = label
                .start
                .checked_add((i - j) as u64)
                .ok_or_else(|| invalid("page label overflow"))?;
            let suffix = suffix(&label.style, number, budget.bytes)?;
            budget.string(suffix.len())?;
            let mut s = label.prefix.clone();
            s.push_str(&suffix);
            page_labels.push(s);
        }
        Ok(Navigation {
            outlines,
            named: names,
            page_labels,
        })
    }
}
