//! Layout-preserving literal text replacement in a bound DOCX, XLSX or PPTX.
//! Preview callbacks receive every editable match. Filesystem saves publish a
//! verified sibling copy exclusively and recheck the disk source before publication.
mod scan;
mod shared;
mod sheet;
mod text;

use crate::{
    opc::{Limits, Package, Parts, invalid},
    preserve::xml::{self, Edit, relation_kind},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Read, Seek, Write},
    ops::Range,
    path::Path,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// One-based paragraph and zero-based contiguous text segment.
    Paragraph {
        number: usize,
        segment: usize,
    },
    Cell(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// OPC story or worksheet path. A shared string used by two editable cells
    /// yields one set of matches at each cell address.
    pub part: String,
    pub location: Location,
    pub utf8: Range<usize>,
    pub context: String,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub matches: u64,
    pub changed_parts: BTreeSet<String>,
}

enum Scope {
    Word(Vec<String>, Vec<String>),
    Slides(Vec<String>),
    Sheets(Vec<String>, Option<String>),
}
fn linked<R: Read + Seek>(pkg: &Package<R>, source: &str, roles: &[&str]) -> Vec<String> {
    pkg.relationships(source)
        .iter()
        .filter(|r| !r.external && roles.iter().any(|s| relation_kind(&r.kind, s)))
        .map(|r| r.target.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
fn scope<R: Read + Seek>(pkg: &Package<R>) -> io::Result<Scope> {
    let main = linked(pkg, "", &["officeDocument"]);
    let [main] = main.as_slice() else {
        return Err(invalid("expected one Office document root"));
    };
    let mime = pkg.content_type(main).unwrap_or("");
    if mime == "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml" {
        let mut parts = vec![main.clone()];
        parts.extend(linked(
            pkg,
            main,
            &["header", "footer", "footnotes", "endnotes"],
        ));
        Ok(Scope::Word(parts, linked(pkg, main, &["settings"])))
    } else if mime
        == "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"
    {
        let mut parts = BTreeSet::new();
        for slide in linked(pkg, main, &["slide"]) {
            parts.extend(linked(pkg, &slide, &["notesSlide"]));
            parts.insert(slide);
        }
        Ok(Scope::Slides(parts.into_iter().collect()))
    } else if mime == "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml" {
        let shared = linked(pkg, main, &["sharedStrings"]);
        if shared.len() > 1 {
            return Err(invalid("multiple shared string tables"));
        }
        Ok(Scope::Sheets(
            linked(pkg, main, &["worksheet"]),
            shared.into_iter().next(),
        ))
    } else {
        Err(invalid("unsupported original Office document type"))
    }
}
fn extend_edits(
    target: &mut Vec<Edit>,
    new: Vec<Edit>,
    size: &mut u64,
    budget: u64,
) -> io::Result<()> {
    for edit in new {
        *size = size.saturating_add((edit.data.len() + std::mem::size_of::<Edit>()) as u64);
        if *size > budget {
            return Err(invalid("replacement edit plan exceeds part budget"));
        }
        target.push(edit);
    }
    Ok(())
}
fn run<R: Read + Seek>(
    pkg: &mut Package<R>,
    expected: [u8; 32],
    needle: &str,
    new: Option<&str>,
    notify: &mut impl FnMut(Hit) -> io::Result<()>,
) -> io::Result<(Report, Parts)> {
    if pkg.digest() != expected {
        return Err(invalid("bound original SHA-256 mismatch"));
    }
    if needle.is_empty() {
        return Err(invalid("empty search text"));
    }
    if let Some(v) = new {
        if v == needle
            || v.chars().any(|c| {
                !matches!(c, '\r' | '\n' | '\t')
                    && (c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}'))
            })
        {
            return Err(invalid("invalid or identical replacement text"));
        }
        if pkg.is_signed() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "digitally signed original is read-only",
            ));
        }
    }
    let budget = pkg.limits().max_part_bytes;
    let mut parts = Parts::with_limits(pkg.limits());
    let mut report = Report::default();
    let scope = scope(pkg)?;
    let word = matches!(scope, Scope::Word(..));
    if let Scope::Word(_, settings) = &scope {
        for path in settings {
            scan::walk(pkg.part(path)?, |open, nodes| {
                let n = nodes
                    .last()
                    .ok_or_else(|| invalid("missing settings element"))?;
                if open
                    && n.is(scan::Ns::Word, "documentProtection")
                    && matches!(n.attr("w:enforcement"), Some("true" | "on" | "1"))
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "Word document enforces editing protection",
                    ));
                }
                Ok(())
            })?;
        }
    }
    match scope {
        Scope::Word(stories, _) | Scope::Slides(stories) => {
            for part in stories {
                let mut edits = Vec::new();
                let mut size = 0;
                text::paragraphs(pkg.part(&part)?, word, |location, group| {
                    let count = text::hits(&group.text, needle, &part, &location, notify)?;
                    report.matches += count;
                    if count != 0
                        && let Some(new) = new
                    {
                        extend_edits(
                            &mut edits,
                            group.edits(needle, new, budget)?,
                            &mut size,
                            budget,
                        )?;
                    }
                    Ok(())
                })?;
                if !edits.is_empty() {
                    parts.stream(&part, |out| xml::emit(edits, pkg.part(&part)?, out))?;
                    report.changed_parts.insert(part);
                }
            }
        }
        Scope::Sheets(sheets, sst) => {
            let mut table = shared::Shared::read(pkg, sst.as_deref(), needle)?;
            // Protection, merges and formula slabs may follow sheetData. Classify
            // every reference before touching a shared entry, including locked uses.
            for part in &sheets {
                let mut guard = sheet::Guard::read(pkg, part)?;
                sheet::cells(pkg.part(part)?, |cell| {
                    let allowed = cell.ordinary && guard.allows(cell.point);
                    let value = match cell.content {
                        sheet::Content::Shared(id, _) => table.occurrence(id, allowed)?,
                        sheet::Content::Inline(g) if allowed => Some(g.text),
                        _ => None,
                    };
                    if let Some(s) = value {
                        report.matches += text::hits(
                            &s,
                            needle,
                            part,
                            &Location::Cell(cell.point.address()),
                            notify,
                        )?
                    }
                    Ok(())
                })?;
            }
            if let Some(new) = new {
                if let Some(part) = sst
                    && table.rewrite(pkg, &part, needle, new, &mut parts)?
                {
                    report.changed_parts.insert(part);
                }
                for part in sheets {
                    let mut guard = sheet::Guard::read(pkg, &part)?;
                    let mut edits = Vec::new();
                    let mut size = 0;
                    sheet::cells(pkg.part(&part)?, |cell| {
                        if !cell.ordinary || !guard.allows(cell.point) {
                            return Ok(());
                        }
                        let delta = match cell.content {
                            sheet::Content::Shared(id, range) => table
                                .split_index(id)?
                                .map(|n| Edit {
                                    range,
                                    data: n.to_string(),
                                })
                                .into_iter()
                                .collect(),
                            sheet::Content::Inline(g) if g.text.contains(needle) => {
                                shared::check_string_len(&g.text, needle, new)?;
                                g.edits(needle, new, budget)?
                            }
                            _ => Vec::new(),
                        };
                        extend_edits(&mut edits, delta, &mut size, budget)
                    })?;
                    if !edits.is_empty() {
                        parts.stream(&part, |out| xml::emit(edits, pkg.part(&part)?, out))?;
                        report.changed_parts.insert(part);
                    }
                }
            }
        }
    }
    Ok((report, parts))
}
/// Byte offsets refer to the original text of the given segment or cell.
pub fn preview<R: Read + Seek>(
    pkg: &mut Package<R>,
    expected: [u8; 32],
    needle: &str,
    mut visit: impl FnMut(Hit) -> io::Result<()>,
) -> io::Result<u64> {
    Ok(run(pkg, expected, needle, None, &mut visit)?.0.matches)
}
/// Build and validate a complete new copy before delivering it to the output stream.
pub fn write_copy<R: Read + Seek>(
    pkg: &mut Package<R>,
    expected: [u8; 32],
    needle: &str,
    new: &str,
    out: impl Write,
) -> io::Result<Report> {
    let (report, parts) = run(pkg, expected, needle, Some(new), &mut |_| Ok(()))?;
    if report.matches == 0 {
        return Err(invalid("no editable text matches"));
    }
    pkg.rewrite(parts, out)?;
    Ok(report)
}
/// The destination must not exist. Publication uses a same-directory temporary
/// file and an exclusive persist; no partial destination remains after failure.
pub fn save_copy(
    source: impl AsRef<Path>,
    expected: [u8; 32],
    needle: &str,
    new: &str,
    destination: impl AsRef<Path>,
    limits: Limits,
) -> io::Result<Report> {
    let source = source.as_ref();
    let dest = destination.as_ref();
    let dir = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut pkg = Package::open(File::open(source)?, limits)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let report = write_copy(&mut pkg, expected, needle, new, tmp.as_file_mut())?;
    tmp.as_file().sync_all()?;
    let mut hash = Sha256::new();
    let mut current = File::open(source)?.take(limits.max_archive_bytes.saturating_add(1));
    if io::copy(&mut current, &mut hash)? > limits.max_archive_bytes
        || <[u8; 32]>::from(hash.finalize()) != expected
    {
        return Err(invalid("disk original changed since preview"));
    }
    tmp.persist_noclobber(dest).map_err(|e| e.error)?;
    Ok(report)
}
