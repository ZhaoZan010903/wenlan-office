use super::*;
use crate::opc::invalid;
fn val(tag: &str, v: impl ToString) -> Element {
    Element::word(tag).with_attr("w:val", v.to_string())
}
pub fn page_break() -> Element {
    Element::word("r").with(Element::word("br").with_attr("w:type", "page"))
}
pub fn hyperlink(id: &str, runs: impl IntoIterator<Item = Element>) -> Element {
    let mut h = Element::word("hyperlink").with_attr("r:id", id);
    for r in runs {
        h.push(r)
    }
    h
}
pub fn numbered_paragraph(text: &str, num_id: i64, level: u8) -> io::Result<Element> {
    if num_id < 0 || level > 8 {
        return Err(invalid("invalid numbering reference"));
    }
    Ok(Element::word("p")
        .with(
            Element::word("pPr").with(
                Element::word("numPr")
                    .with(val("ilvl", level))
                    .with(val("numId", num_id)),
            ),
        )
        .with(run(text)))
}
pub fn image_run(
    id: &str,
    object_id: u32,
    width: Emu,
    height: Emu,
    alt: &str,
) -> io::Result<Element> {
    if width.0 <= 0 || height.0 <= 0 {
        return Err(invalid("invalid inline picture size"));
    }
    let esc = quick_xml::escape::escape;
    Element::from_xml(&format!(
        r#"<w:r xmlns:w="{WORD}" xmlns:wp="{WPD}" xmlns:a="{}" xmlns:pic="{}" xmlns:r="{REL}"><w:drawing><wp:inline><wp:extent cx="{}" cy="{}"/><wp:docPr id="{}" name="Picture {}" descr="{}"/><a:graphic><a:graphicData uri="{}"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="Picture"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#,
        tree::namespace("a"),
        tree::namespace("pic"),
        width.0,
        height.0,
        object_id,
        object_id,
        esc(alt),
        tree::namespace("pic"),
        esc(id),
        width.0,
        height.0
    ))
}
pub fn floating_text_box(
    object_id: u32,
    offset: (Emu, Emu),
    size: (Emu, Emu),
    text: &str,
) -> io::Result<Element> {
    if size.0.0 <= 0 || size.1.0 <= 0 {
        return Err(invalid("text box has nonpositive dimensions"));
    }
    let (x, y) = (offset.0.0, offset.1.0);
    let (w, h) = (size.0.0, size.1.0);
    let shape = tree::namespace("wps");
    Element::from_xml(&format!(
        r#"<w:r xmlns:w="{WORD}" xmlns:wp="{WPD}" xmlns:a="{}" xmlns:wps="{shape}"><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>{x}</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>{y}</wp:posOffset></wp:positionV><wp:extent cx="{w}" cy="{h}"/><wp:wrapNone/><wp:docPr id="{object_id}" name="Text box {object_id}"/><a:graphic><a:graphicData uri="{shape}"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#,
        tree::namespace("a"),
        paragraph(text).xml()
    ))
}
#[derive(Clone, Debug)]
pub struct TableCell {
    pub blocks: Vec<Element>,
    pub column_span: u16,
    pub row_span: u16,
}
impl TableCell {
    pub fn text(s: &str) -> Self {
        Self {
            blocks: vec![paragraph(s)],
            column_span: 1,
            row_span: 1,
        }
    }
}
/// Construct a native rectangular grid including explicit vertical merge continuation cells.
pub fn table(rows: &[Vec<TableCell>]) -> io::Result<Element> {
    if rows.is_empty() {
        return Err(invalid("table needs a row"));
    }
    let width: usize = rows[0].iter().map(|c| usize::from(c.column_span)).sum();
    if width == 0 || width > 4096 || width.saturating_mul(rows.len()) > 1_000_000 {
        return Err(invalid("Word table exceeds grid budget"));
    }
    let mut vertical = vec![0; width];
    let mut spans = vec![1; width];
    let mut tbl = Element::word("tbl").with(Element::word("tblPr"));
    let mut grid = Element::word("tblGrid");
    for _ in 0..width {
        grid.push(Element::word("gridCol"))
    }
    tbl.push(grid);
    for (i, cells) in rows.iter().enumerate() {
        let mut col = 0;
        let mut cells = cells.iter();
        let mut row = Element::word("tr");
        while col < width {
            let mut props = Element::word("tcPr");
            let mut cell = Element::word("tc");
            let (span, blocks) = if vertical[col] > 0 {
                let span = spans[col];
                for x in &mut vertical[col..col + span] {
                    *x -= 1
                }
                props.push(Element::word("vMerge"));
                (span, vec![Element::word("p")])
            } else {
                let spec = cells.next().ok_or_else(|| invalid("short table row"))?;
                let span = usize::from(spec.column_span);
                if span == 0
                    || spec.row_span == 0
                    || col + span > width
                    || vertical[col..col + span].iter().any(|n| *n > 0)
                    || usize::from(spec.row_span) > rows.len() - i
                {
                    return Err(invalid("overlapping or out-of-bounds table cell"));
                }
                if spec.row_span > 1 {
                    props.push(val("vMerge", "restart"));
                    vertical[col..col + span].fill(spec.row_span - 1);
                    spans[col] = span;
                }
                let mut blocks = spec.blocks.clone();
                if !blocks.last().is_some_and(|p| p.is("w", "p")) {
                    blocks.push(Element::word("p"))
                }
                (span, blocks)
            };
            if span > 1 {
                props
                    .children
                    .insert(0, Content::Element(val("gridSpan", span)))
            }
            if !props.children.is_empty() {
                cell.push(props)
            }
            for p in blocks {
                cell.push(p)
            }
            row.push(cell);
            col += span;
        }
        if cells.next().is_some() {
            return Err(invalid("long table row"));
        }
        tbl.push(row);
    }
    Ok(tbl)
}
impl Document {
    pub(super) fn related_root_mut(&mut self, kind: &str) -> io::Result<&mut Element> {
        let path = if let Some(r) = self
            .known_relationships
            .iter()
            .find(|r| !r.external && r.kind.ends_with(&format!("/{kind}")))
        {
            r.target.clone()
        } else {
            let path = format!("word/{kind}.xml");
            let mut root = Element::word(kind);
            if matches!(kind, "footnotes" | "endnotes") {
                let singular = kind.trim_end_matches('s');
                for (id, ty, tag) in [
                    (-1, "separator", "separator"),
                    (0, "continuationSeparator", "continuationSeparator"),
                ] {
                    root.push(
                        Element::word(singular)
                            .with_attr("w:type", ty)
                            .with_attr("w:id", id.to_string())
                            .with(
                                Element::word("p")
                                    .with(Element::word("r").with(Element::word(tag))),
                            ),
                    );
                }
            }
            self.add_xml(kind, &path, root)?;
            path
        };
        self.parts
            .get_mut(&path)
            .ok_or_else(|| invalid("missing related part"))
    }
    pub fn add_numbering(&mut self, start: i64, format: &str) -> io::Result<i64> {
        self.check_editable()?;
        if start < 0 {
            return Err(invalid("negative list start"));
        }
        let n = self.related_root_mut("numbering")?;
        let next = |tag: &str, key: &str| -> io::Result<i64> {
            let mut occupied = 0i64;
            for c in n.children_named("w", tag) {
                occupied = occupied.max(
                    c.attr(key)
                        .ok_or_else(|| invalid("missing numbering id"))?
                        .parse::<i64>()
                        .map_err(invalid)?,
                );
            }
            occupied
                .checked_add(1)
                .ok_or_else(|| invalid("numbering id overflow"))
        };
        let abs = next("abstractNum", "w:abstractNumId")?;
        let id = next("num", "w:numId")?;
        let mut ab = Element::word("abstractNum")
            .with_attr("w:abstractNumId", abs.to_string())
            .with(val("multiLevelType", "multilevel"));
        for lvl in 0..9 {
            ab.push(
                Element::word("lvl")
                    .with_attr("w:ilvl", lvl.to_string())
                    .with(val("start", 1))
                    .with(val("numFmt", format))
                    .with(val(
                        "lvlText",
                        if format == "bullet" {
                            "•".into()
                        } else {
                            format!("%{}.", lvl + 1)
                        },
                    )),
            );
        }
        let at = n
            .children
            .iter()
            .position(|v| v.as_element().is_some_and(|c| c.is("w", "num")))
            .unwrap_or(n.children.len());
        n.children.insert(at, Content::Element(ab));
        n.push(
            Element::word("num")
                .with_attr("w:numId", id.to_string())
                .with(val("abstractNumId", abs))
                .with(
                    Element::word("lvlOverride")
                        .with_attr("w:ilvl", "0")
                        .with(val("startOverride", start)),
                ),
        );
        Ok(id)
    }
    pub fn add_note(&mut self, endnote: bool, text: &str) -> io::Result<Element> {
        self.check_editable()?;
        let kind = if endnote { "endnote" } else { "footnote" };
        let root = self.related_root_mut(&format!("{kind}s"))?;
        let id = next_id(root, kind)?;
        root.push(
            Element::word(kind).with_attr("w:id", id.to_string()).with(
                Element::word("p")
                    .with(Element::word("r").with(Element::word(&format!("{kind}Ref"))))
                    .with(run(text)),
            ),
        );
        Ok(Element::word("r")
            .with(Element::word(&format!("{kind}Reference")).with_attr("w:id", id.to_string())))
    }
    /// Endpoints are character offsets; the XML range markers may overlap
    /// other comments/bookmarks and extend into another body paragraph.
    pub fn add_comment(
        &mut self,
        from: Position,
        to: Position,
        reviewer: Reviewer<'_>,
        message: &str,
    ) -> io::Result<i64> {
        self.check_editable()?;
        if from >= to {
            return Err(invalid("empty comment range"));
        }
        let mut staged = self.clone();
        staged.ensure_word_prefix()?;
        let root = staged.related_root_mut("comments")?;
        let id = next_id(root, "comment")?;
        root.push(
            Element::word("comment")
                .with_attr("w:id", id.to_string())
                .with_attr("w:author", reviewer.author)
                .with_attr("w:date", reviewer.date)
                .with(paragraph(message)),
        );
        anchor(
            staged.body_mut(),
            to,
            vec![
                Element::word("commentRangeEnd").with_attr("w:id", id.to_string()),
                Element::word("r")
                    .with(Element::word("commentReference").with_attr("w:id", id.to_string())),
            ],
        )?;
        anchor(
            staged.body_mut(),
            from,
            vec![Element::word("commentRangeStart").with_attr("w:id", id.to_string())],
        )?;
        *self = staged;
        Ok(id)
    }
    pub fn add_bookmark(&mut self, from: Position, to: Position, name: &str) -> io::Result<i64> {
        self.check_editable()?;
        if from > to
            || name.is_empty()
            || name.chars().count() > 40
            || name.contains(char::is_whitespace)
            || self
                .main
                .descendants("w", "bookmarkStart")
                .iter()
                .any(|b| b.attr("w:name") == Some(name))
        {
            return Err(invalid("invalid or duplicate bookmark"));
        }
        let id = next_id(&self.main, "bookmarkStart")?;
        let mut staged = self.clone();
        staged.ensure_word_prefix()?;
        anchor(
            staged.body_mut(),
            to,
            vec![Element::word("bookmarkEnd").with_attr("w:id", id.to_string())],
        )?;
        anchor(
            staged.body_mut(),
            from,
            vec![
                Element::word("bookmarkStart")
                    .with_attr("w:id", id.to_string())
                    .with_attr("w:name", name),
            ],
        )?;
        *self = staged;
        Ok(id)
    }
}
fn next_id(root: &Element, tag: &str) -> io::Result<i64> {
    let mut next = if tag.ends_with("note") { 1 } else { 0 };
    for n in root.descendants("w", tag) {
        if let Some(s) = n.attr("w:id") {
            let v: i64 = s.parse().map_err(invalid)?;
            next = next.max(
                v.checked_add(1)
                    .ok_or_else(|| invalid("object id overflow"))?,
            );
        }
    }
    Ok(next)
}
fn anchor(body: &mut Element, pos: Position, markers: Vec<Element>) -> io::Result<()> {
    let p = body
        .elements_mut()
        .filter(|e| e.is("w", "p"))
        .nth(pos.paragraph)
        .ok_or_else(|| invalid("anchor paragraph missing"))?;
    let mut offset = 0;
    let markers = markers
        .into_iter()
        .map(Content::Element)
        .collect::<Vec<_>>();
    for i in 0..p.children.len() {
        let Some(n) = p.children[i].as_element() else {
            continue;
        };
        if n.is("w", "pPr") {
            continue;
        }
        if pos.character == offset {
            p.children.splice(i..i, markers);
            return Ok(());
        }
        let len = n
            .descendants("w", "t")
            .iter()
            .map(|t| t.text().chars().count())
            .sum::<usize>();
        if pos.character < offset + len {
            if !n.is("w", "r") || n.elements().any(|e| !e.is("w", "rPr") && !e.is("w", "t")) {
                return Err(invalid("anchor enters protected run"));
            }
            let split = pos.character - offset;
            let left = review::slice_run(n, 0, split)?;
            let right = review::slice_run(n, split, len)?;
            let mut replacement = vec![Content::Element(left)];
            replacement.extend(markers);
            replacement.push(Content::Element(right));
            p.children.splice(i..=i, replacement);
            return Ok(());
        }
        offset += len;
    }
    if pos.character != offset {
        return Err(invalid("anchor offset outside text"));
    }
    p.children.extend(markers);
    Ok(())
}
