//! PresentationML slides, layouts, masters, animation timelines and original-part edits.
mod author;
mod graphics;
mod notes;
mod shape;
mod theme;
mod timing;
mod xml;
use crate::opc::{Limits, Package, Parts, invalid};
use crate::preserve::wire::decoded;
pub use author::{DeckBuilder, Image, LayoutKind, SlideDraft, WIDE};
pub use graphics::{
    CustomGeometry, CustomPathCmd, DashStyle, PaintFill, ResolvedVisualSlide, SlideChart,
    SlideChartKind, SlideChartSeries, SlideGraphic, SlideGraphicKind, StrokeStyle, TextAnchorV,
    TextInsets,
};
use sha2::{Digest, Sha256};
use shape::*;
pub use shape::{Geometry, Layer, ObjectKind, Paragraph, Run, Shape, TextStyle};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read, Seek, Write},
};
pub use theme::{
    ShapePreset, SlidePaint, SlideTable, SlideTableCell, ThemePalette, WPS_SHAPE_PRESETS,
};
pub use timing::{Effect, EffectKind, MotionSegment, Transition, TransitionKind, Trigger};
use wenlan_model::id::{FileId, SlideId, SlideObjectId};
use xml::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PageId(pub u32);
/// Shape IDs are scoped by their owning slide or master.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(pub u32);
fn stable_id(kind: &[u8], owner: [u8; 16], value: u32) -> u128 {
    let mut digest = Sha256::new();
    digest.update(b"WenLan/PresentationML/");
    digest.update(kind);
    digest.update(owner);
    digest.update(value.to_be_bytes());
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest.finalize()[..16]);
    u128::from_be_bytes(bytes).max(1)
}
impl PageId {
    /// A file binding survives renames, a changed package digest and slide reordering.
    pub fn in_file(self, file: FileId) -> SlideId {
        SlideId::from_u128(stable_id(b"slide", file.to_bytes(), self.0)).expect("nonzero identity")
    }
}
impl ObjectId {
    pub fn on_slide(self, page: SlideId) -> SlideObjectId {
        SlideObjectId::from_u128(stable_id(b"shape", page.to_bytes(), self.0))
            .expect("nonzero identity")
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlideInfo {
    pub id: PageId,
    pub part: String,
    pub layout: String,
    pub master: String,
    pub notes: Option<String>,
}
pub struct Presentation<Rd> {
    base: Package<Rd>,
    main: String,
    pages: Vec<SlideInfo>,
    size: (i64, i64),
    protected: bool,
    dirty: BTreeMap<String, String>,
    pictures: Vec<AddedPicture>,
    new_parts: BTreeMap<String, String>,
    new_rels: Vec<(String, String, String, String)>,
}
struct AddedPicture {
    owner: String,
    rid: String,
    target: String,
    mime: String,
    data: File,
}
fn one_rel<Rd: Read + Seek>(
    base: &Package<Rd>,
    part: &str,
    kind: &str,
) -> io::Result<Option<String>> {
    let mut rel = base
        .relationships(part)
        .iter()
        .filter(|r| !r.external && is_rel(&r.kind, kind));
    let first = rel.next().map(|r| r.target.clone());
    if rel.next().is_some() {
        return Err(invalid(format!("ambiguous {kind} relationship on {part}")));
    }
    Ok(first)
}
impl<Rd: Read + Seek> Presentation<Rd> {
    pub fn open(read: Rd, limits: Limits) -> io::Result<Self> {
        let mut base = Package::open(read, limits)?;
        let main = one_rel(&base, "", "officeDocument")?
            .ok_or_else(|| invalid("missing officeDocument relationship"))?;
        let t = read_part(&mut base, &main)?;
        if !t.nodes[0].is(P, "presentation") {
            return Err(invalid("not a PresentationML package"));
        }
        let s = t
            .direct(0, P, "sldSz")
            .ok_or_else(|| invalid("missing slide size"))?;
        let size: (i64, i64) = (t.nodes[s].num("cx")?, t.nodes[s].num("cy")?);
        if size.0 <= 0 || size.1 <= 0 {
            return Err(invalid("invalid slide size"));
        }
        let mut seen = BTreeSet::new();
        let mut parts = BTreeSet::new();
        let mut pages = Vec::new();
        if let Some(list) = t.direct(0, P, "sldIdLst") {
            for i in t.all(list, P, "sldId") {
                let n = &t.nodes[i];
                let id = PageId(n.num("id")?);
                let rid = n.attr("r:id");
                let part = base
                    .relationships(&main)
                    .iter()
                    .find(|r| Some(r.id.as_str()) == rid && !r.external && is_rel(&r.kind, "slide"))
                    .ok_or_else(|| invalid("invalid slide relation"))?
                    .target
                    .clone();
                if !seen.insert(id) || !parts.insert(part.clone()) {
                    return Err(invalid("duplicate slide identity"));
                }
                let layout = one_rel(&base, &part, "slideLayout")?
                    .ok_or_else(|| invalid("missing slideLayout relationship"))?;
                let master = one_rel(&base, &layout, "slideMaster")?
                    .ok_or_else(|| invalid("missing slideMaster relationship"))?;
                let notes = one_rel(&base, &part, "notesSlide")?;
                pages.push(SlideInfo {
                    id,
                    part,
                    layout,
                    master,
                    notes,
                })
            }
        }
        let protected = t.direct(0, P, "modifyVerifier").is_some();
        Ok(Self {
            base,
            main,
            pages,
            size,
            protected,
            dirty: BTreeMap::new(),
            pictures: vec![],
            new_parts: BTreeMap::new(),
            new_rels: vec![],
        })
    }
    pub fn digest(&self) -> [u8; 32] {
        self.base.digest()
    }
    pub fn page_size(&self) -> (i64, i64) {
        self.size
    }
    pub fn slides(&self) -> &[SlideInfo] {
        &self.pages
    }
    pub fn slide(&self, id: PageId) -> io::Result<&SlideInfo> {
        self.pages
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| invalid("unknown slide identity"))
    }
    fn tree(&mut self, part: &str) -> io::Result<Tree> {
        if let Some(v) = self.dirty.get(part) {
            Tree::parse(v.clone())
        } else {
            read_part(&mut self.base, part)
        }
    }
    fn store(&mut self, part: &str, s: String) -> io::Result<()> {
        if self.base.is_signed() || self.protected {
            return Err(invalid(
                "signed or modify-protected presentation is read-only",
            ));
        }
        if s.len() as u64 > self.base.limits().max_part_bytes {
            return Err(invalid("edited slide part exceeds budget"));
        }
        // Limit aggregate editable XML resident between writes. Unchanged parts stay in the snapshot.
        let used: usize = self
            .dirty
            .iter()
            .filter(|(p, _)| p.as_str() != part)
            .map(|(_, s)| s.len())
            .sum();
        if used.saturating_add(s.len()) > 128 * 1024 * 1024 {
            return Err(invalid("presentation edit budget exceeded"));
        }
        self.dirty.insert(part.into(), s);
        Ok(())
    }
    pub fn layer(&mut self, part: &str) -> io::Result<Layer> {
        read_layer(&self.tree(part)?)
    }
    pub fn notes(&mut self, page: PageId) -> io::Result<String> {
        let Some(part) = self.slide(page)?.notes.clone() else {
            return Ok(String::new());
        };
        Ok(self
            .layer(&part)?
            .objects
            .iter()
            .filter(|o| o.placeholder.as_ref().is_some_and(|p| p.0 == "body"))
            .map(Shape::text)
            .collect::<Vec<_>>()
            .join("\n"))
    }
    /// Open an embedded image stream. External links stay opaque and are never fetched.
    pub fn copy_picture(
        &mut self,
        part: &str,
        relationship: &str,
        mut output: impl Write,
    ) -> io::Result<u64> {
        if let Some(image) = self
            .pictures
            .iter_mut()
            .find(|i| i.owner == part && i.rid == relationship)
        {
            image.data.rewind()?;
            return io::copy(&mut image.data, &mut output);
        }
        let target = self
            .base
            .relationships(part)
            .iter()
            .find(|r| r.id == relationship && !r.external && is_rel(&r.kind, "image"))
            .ok_or_else(|| invalid("missing internal picture relationship"))?
            .target
            .clone();
        io::copy(&mut self.base.part(&target)?, &mut output)
    }
    /// Insert a shape in front of the page's existing objects, preserving group trees and timelines.
    pub fn add_shape(&mut self, part: &str, shape: &Shape) -> io::Result<()> {
        if !matches!(shape.kind, ObjectKind::Shape(_)) {
            return Err(invalid("add_shape expects a native shape"));
        }
        self.append_object(part, shape)
    }
    fn append_object(&mut self, part: &str, shape: &Shape) -> io::Result<()> {
        let t = self.tree(part)?;
        let tree = sp_tree(&t)?;
        if t.descendants(tree).any(|i| {
            t.nodes[i].is(P, "cNvPr") && t.nodes[i].num::<u32>("id").ok() == Some(shape.id.0)
        }) {
            return Err(invalid("shape id is already used in the native shape tree"));
        }
        let xml = author::shapes_xml(std::slice::from_ref(shape))?;
        let end = xml
            .find('>')
            .ok_or_else(|| invalid("empty shape fragment"))?;
        let mut xml = xml;
        xml.insert_str(
            end,
            &format!(" xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\""),
        );
        let at = t
            .direct(tree, P, "extLst")
            .map(|i| t.nodes[i].full.start)
            .unwrap_or(t.nodes[tree].inside.end);
        let xml = t.dialect(xml);
        self.store(part, apply(t.xml, vec![(at..at, xml)])?)
    }
    /// Spool the new PNG/JPEG to disk. The original XML, relationships and image
    /// parts stay byte-identical except for the owning shape tree and its metadata.
    pub fn add_picture(
        &mut self,
        part: &str,
        id: ObjectId,
        name: &str,
        g: Geometry,
        mime: &str,
        mut source: impl Read,
    ) -> io::Result<()> {
        if self.protected || self.base.is_signed() {
            return Err(invalid("protected presentation is read-only"));
        }
        let ext = match mime {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            _ => return Err(invalid("unknown picture type")),
        };
        let mut header = [0; 8];
        source.read_exact(&mut header)?;
        if (ext == "png" && header != *b"\x89PNG\r\n\x1a\n")
            || (ext == "jpg" && !header.starts_with(&[0xff, 0xd8, 0xff]))
        {
            return Err(invalid("picture content does not match declared type"));
        }
        let limits = self.base.limits();
        if limits.max_part_bytes < 8 {
            return Err(invalid("picture exceeds part budget"));
        }
        let mut data = tempfile::tempfile()?;
        data.write_all(&header)?;
        let count = io::copy(&mut source.take(limits.max_part_bytes - 7), &mut data)? + 8;
        if count > limits.max_part_bytes || self.pictures.len() >= limits.max_parts {
            return Err(invalid("picture exceeds package budget"));
        }
        let mut total = count;
        for old in &self.pictures {
            total = total
                .checked_add(old.data.metadata()?.len())
                .ok_or_else(|| invalid("picture budget overflow"))?
        }
        if total > limits.max_expanded_bytes {
            return Err(invalid("staged picture budget exceeded"));
        }
        let mut n = self.pictures.len() + 1;
        let (rid, target) = loop {
            let rid = format!("rIdWenLanImage{n}");
            let target = format!("ppt/media/wenlan-image-{n}.{ext}");
            if !self.base.names().any(|p| p.eq_ignore_ascii_case(&target))
                && !self.base.relationships(part).iter().any(|r| r.id == rid)
                && !self
                    .pictures
                    .iter()
                    .any(|i| i.target == target || (i.owner == part && i.rid == rid))
            {
                break (rid, target);
            }
            n += 1
        };
        let mut shape = Shape::text_box(id, name, "", g);
        shape.kind = ObjectKind::Picture {
            relationship: rid.clone(),
        };
        self.append_object(part, &shape)?;
        self.pictures.push(AddedPicture {
            owner: part.into(),
            rid,
            target,
            mime: mime.into(),
            data,
        });
        Ok(())
    }
    /// Resolve slide/layout/master placeholders, inherited geometry and paragraph formatting.
    pub fn resolved_layer(&mut self, page: PageId) -> io::Result<Layer> {
        self.resolved_layer_with_owners(page)
            .map(|(layer, _)| layer)
    }
    /// Relationship IDs for a resolved object's media are local to its original part.
    pub fn resolved_layer_with_owners(&mut self, page: PageId) -> io::Result<(Layer, Vec<String>)> {
        let parts = self.slide(page)?.clone();
        let master = self.layer(&parts.master)?;
        let layout = self.layer(&parts.layout)?;
        let mut slide = self.layer(&parts.part)?;
        if slide.native_background.is_none() {
            let base = if layout.native_background.is_some() {
                &layout
            } else {
                &master
            };
            slide.background = base.background.clone();
            slide.native_background = base.native_background.clone()
        }
        let inherited = |s: &Shape, layer: &Layer, by_index: bool| -> Option<Shape> {
            let key = s.placeholder.as_ref()?;
            layer
                .objects
                .iter()
                .find(|p| {
                    p.placeholder.as_ref().is_some_and(|k| {
                        if by_index {
                            k.1 == key.1
                        } else {
                            k.0 == key.0
                                || (matches!(key.0.as_str(), "obj" | "subTitle") && k.0 == "body")
                                || (key.0 == "ctrTitle" && k.0 == "title")
                        }
                    })
                })
                .cloned()
        };
        for obj in &mut slide.objects {
            let lo = inherited(obj, &layout, true);
            let ma = inherited(lo.as_ref().unwrap_or(obj), &master, false);
            obj.geometry = obj
                .geometry
                .or_else(|| lo.as_ref().and_then(|o| o.geometry))
                .or_else(|| ma.as_ref().and_then(|o| o.geometry));
            for base in [lo.as_ref(), ma.as_ref()].into_iter().flatten() {
                if obj.inherit_fill && !base.inherit_fill {
                    obj.fill = base.fill.clone();
                    obj.inherit_fill = false
                }
                if obj.inherit_stroke && !base.inherit_stroke {
                    obj.stroke = base.stroke.clone();
                    obj.inherit_stroke = false
                }
            }
            let category = match lo
                .as_ref()
                .unwrap_or(obj)
                .placeholder
                .as_ref()
                .map(|p| p.0.as_str())
            {
                Some("title" | "ctrTitle") => "titleStyle",
                Some("body" | "obj" | "subTitle") => "bodyStyle",
                _ => "otherStyle",
            };
            for p in &mut obj.paragraphs {
                let mut inherited_align = None;
                let mut defaults = master
                    .styles
                    .get(&(category.into(), p.level))
                    .cloned()
                    .unwrap_or_default();
                for shape in [ma.as_ref(), lo.as_ref()].into_iter().flatten() {
                    if let Some(s) = shape.list_defaults.get(&p.level) {
                        defaults.cascade(s)
                    }
                    if let Some(q) = shape.paragraphs.iter().find(|q| q.level == p.level) {
                        defaults.cascade(&q.default_style);
                        if q.align.is_some() {
                            inherited_align = q.align.clone()
                        }
                    }
                }
                if p.align.is_none() {
                    p.align = inherited_align;
                }
                if let Some(s) = obj.list_defaults.get(&p.level) {
                    defaults.cascade(s)
                }
                defaults.cascade(&p.default_style);
                for run in &mut p.runs {
                    let mut style = defaults.clone();
                    style.cascade(&run.style);
                    run.style = style
                }
            }
        }
        let master_part = parts.master.clone();
        let mut owners = Vec::new();
        if slide.show_master_shapes {
            let mut shared: Vec<_> = if layout.show_master_shapes {
                master
                    .objects
                    .into_iter()
                    .filter(|o| o.placeholder.is_none())
                    .collect()
            } else {
                vec![]
            };
            owners.resize(shared.len(), parts.master);
            shared.extend(
                layout
                    .objects
                    .into_iter()
                    .filter(|o| o.placeholder.is_none()),
            );
            owners.resize(shared.len(), parts.layout);
            shared.append(&mut slide.objects);
            slide.objects = shared;
        }
        let theme = theme::read_theme_colors(self, &master_part)?;
        owners.resize(slide.objects.len(), parts.part);
        theme::apply_theme_to_layer(&mut slide, &theme);
        Ok((slide, owners))
    }
    pub fn set_run(
        &mut self,
        part: &str,
        object: ObjectId,
        paragraph: usize,
        run: usize,
        value: &str,
    ) -> io::Result<()> {
        let t = self.tree(part)?;
        let shape = object_node(&t, object)?;
        let body = tx(&t, shape)?;
        let p = *t
            .all(body, A, "p")
            .get(paragraph)
            .ok_or_else(|| invalid("paragraph index"))?;
        let node = *t.nodes[p]
            .children
            .iter()
            .filter(|&&j| {
                t.nodes[j].namespace == A && matches!(t.nodes[j].name.as_str(), "r" | "fld" | "br")
            })
            .nth(run)
            .ok_or_else(|| invalid("run index"))?;
        if !t.nodes[node].is(A, "r") {
            return Err(invalid("field or line break is read-only"));
        }
        let cell = t
            .direct(node, A, "t")
            .ok_or_else(|| invalid("run has no text"))?;
        let s = t.replace_content(cell, &esc(value));
        self.store(part, s)
    }
    /// Change a word's characters or font within one ordinary text run. Offsets are UTF-8
    /// boundaries. Only this run is split; neighboring runs and unrelated XML remain byte-exact.
    pub fn edit_word(
        &mut self,
        part: &str,
        object: ObjectId,
        paragraph: usize,
        run: usize,
        range: std::ops::Range<usize>,
        text: &str,
        style: &TextStyle,
    ) -> io::Result<()> {
        let t = self.tree(part)?;
        let shape = object_node(&t, object)?;
        let body = tx(&t, shape)?;
        let p = *t
            .all(body, A, "p")
            .get(paragraph)
            .ok_or_else(|| invalid("paragraph index"))?;
        let n = *t.nodes[p]
            .children
            .iter()
            .filter(|&&j| {
                t.nodes[j].namespace == A && matches!(t.nodes[j].name.as_str(), "r" | "fld" | "br")
            })
            .nth(run)
            .ok_or_else(|| invalid("run index"))?;
        if !t.nodes[n].is(A, "r") {
            return Err(invalid("fields and breaks have no editable word"));
        }
        let cell = t
            .direct(n, A, "t")
            .ok_or_else(|| invalid("missing plain text run"))?;
        let old = t.text(cell)?;
        if old.get(range.clone()).is_none() {
            return Err(invalid("word range must lie on UTF-8 boundaries"));
        }
        let splitting = range.start > 0 || range.end < old.len();
        if splitting
            && (!t.nodes[n].attrs.is_empty()
                || t.descendants(n).any(|j| {
                    t.nodes[j].namespace != A
                        || matches!(t.nodes[j].name.as_str(), "extLst" | "fld")
                }))
        {
            return Err(invalid(
                "native extensions prevent safe splitting of this run",
            ));
        }
        let render = |value: &str, change: Option<&TextStyle>| -> io::Result<String> {
            let node = &t.nodes[n];
            let mut edits = vec![];
            let mut run_text = t.raw(cell).to_string();
            if run_text.ends_with("/>") {
                run_text.truncate(run_text.len() - 2);
                run_text.push_str(&format!(">{}</{}>", esc(value), t.nodes[cell].tag))
            } else {
                let off = t.nodes[cell].full.start;
                let inside = &t.nodes[cell].inside;
                run_text.replace_range(inside.start - off..inside.end - off, &esc(value))
            }
            edits.push((t.nodes[cell].full.clone(), run_text));
            if let Some(style) = change {
                shape::edit_style(&t, n, style, &mut edits)?
            }
            for (r, _) in &mut edits {
                r.start -= node.full.start;
                r.end -= node.full.start;
            }
            apply(t.raw(n).to_owned(), edits)
        };
        let mut result = String::new();
        if range.start > 0 {
            result.push_str(&render(&old[..range.start], None)?)
        }
        result.push_str(&render(text, Some(style))?);
        if range.end < old.len() {
            result.push_str(&render(&old[range.end..], None)?)
        }
        let r = t.nodes[n].full.clone();
        self.store(part, apply(t.xml, vec![(r, result)])?)
    }
    pub fn set_geometry(&mut self, part: &str, object: ObjectId, g: Geometry) -> io::Result<()> {
        if g.cx < 0 || g.cy < 0 {
            return Err(invalid("negative shape dimensions"));
        }
        let t = self.tree(part)?;
        let o = object_node(&t, object)?;
        let sp = t
            .direct(o, P, "spPr")
            .ok_or_else(|| invalid("shape properties unavailable"))?;
        let Some(x) = t.direct(sp, A, "xfrm") else {
            let transform=t.dialect(format!("<a:xfrm xmlns:a=\"{A}\" rot=\"{}\"><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",g.rotation,g.x,g.y,g.cx,g.cy));
            let contents = format!("{transform}{}", &t.xml[t.nodes[sp].inside.clone()]);
            return self.store(part, t.replace_content(sp, &contents));
        };
        let off = t
            .direct(x, A, "off")
            .ok_or_else(|| invalid("missing shape offset"))?;
        let ext = t
            .direct(x, A, "ext")
            .ok_or_else(|| invalid("missing shape extent"))?;
        let edits = [
            (off, "x", g.x),
            (off, "y", g.y),
            (ext, "cx", g.cx),
            (ext, "cy", g.cy),
            (x, "rot", i64::from(g.rotation)),
        ]
        .into_iter()
        .map(|(id, k, v)| t.attr_edit(id, k, &v.to_string()))
        .collect::<io::Result<_>>()?;
        self.store(part, apply(t.xml, edits)?)
    }
    pub fn set_background(&mut self, part: &str, rgb: &str) -> io::Result<()> {
        let rgb = author::rgb(rgb)?;
        let t = self.tree(part)?;
        let common = t
            .direct(0, P, "cSld")
            .ok_or_else(|| invalid("missing common slide data"))?;
        if let Some(bg) = t.direct(common, P, "bg") {
            let n = t
                .down(bg, &[(P, "bgPr"), (A, "solidFill"), (A, "srgbClr")])
                .ok_or_else(|| invalid("complex background is read-only"))?;
            let edit = t.attr_edit(n, "val", &rgb)?;
            self.store(part, apply(t.xml, vec![edit])?)
        } else {
            let i = t.nodes[common].inside.start;
            let snippet=t.dialect(format!("<p:bg xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:bgPr><a:solidFill><a:srgbClr val=\"{rgb}\"/></a:solidFill></p:bgPr></p:bg>"));
            self.store(part, apply(t.xml, vec![(i..i, snippet)])?)
        }
    }
    pub fn reorder_objects(&mut self, part: &str, order: &[ObjectId]) -> io::Result<()> {
        let t = self.tree(part)?;
        let shape = sp_tree(&t)?;
        let slots = order
            .iter()
            .map(|id| object_node(&t, *id))
            .collect::<io::Result<Vec<_>>>()?;
        let old: Vec<_> = t.nodes[shape]
            .children
            .iter()
            .copied()
            .filter(|id| slots.contains(id))
            .collect();
        if old.len() != read_layer(&t)?.objects.len() || slots.len() != old.len() {
            return Err(invalid(
                "requested order must contain all objects exactly once",
            ));
        }
        self.store(part, slot_swap(&t, &old, &slots)?)
    }
    pub fn reorder(&mut self, order: &[PageId]) -> io::Result<()> {
        let current: Vec<_> = self.pages.iter().map(|s| s.id).collect();
        if order.len() != current.len()
            || order.iter().copied().collect::<BTreeSet<_>>() != current.iter().copied().collect()
        {
            return Err(invalid("invalid slide permutation"));
        }
        if order == current {
            return Ok(());
        }
        let part = self.main.clone();
        let t = self.tree(&part)?;
        let list = t
            .direct(0, P, "sldIdLst")
            .ok_or_else(|| invalid("missing slide list"))?;
        let old = t.all(list, P, "sldId");
        let nodes: BTreeMap<_, _> = current.iter().copied().zip(old.iter().copied()).collect();
        let replacement = order.iter().map(|i| nodes[i]).collect::<Vec<_>>();
        let pages = order
            .iter()
            .map(|i| self.slide(*i).cloned())
            .collect::<io::Result<_>>()?;
        self.store(&part, slot_swap(&t, &old, &replacement)?)?;
        self.pages = pages;
        Ok(())
    }
    pub fn transition(&mut self, page: PageId) -> io::Result<Option<Transition>> {
        let part = self.slide(page)?.part.clone();
        timing::read_transition(&self.tree(&part)?)
    }
    pub fn timeline(&mut self, page: PageId) -> io::Result<Vec<Effect>> {
        let part = self.slide(page)?.part.clone();
        timing::read(&self.tree(&part)?)
    }
    pub fn native_timing(&mut self, page: PageId) -> io::Result<Option<String>> {
        let part = self.slide(page)?.part.clone();
        let t = self.tree(&part)?;
        Ok(t.direct(0, P, "timing").map(|i| t.raw(i).to_owned()))
    }
    pub fn set_timeline(&mut self, page: PageId, effects: &[Effect]) -> io::Result<()> {
        let part = self.slide(page)?.part.clone();
        let t = self.tree(&part)?;
        if t.direct(0, P, "timing").is_some() && !timing::editable(&t)? {
            return Err(invalid("complex native timeline is read-only"));
        }
        let segment = timing::write(effects, &read_layer(&t)?.objects)?;
        self.store(
            &part,
            timing::replace_element(&t, "timing", &segment, &["extLst"])?,
        )
    }
    pub fn set_transition(&mut self, page: PageId, v: Option<Transition>) -> io::Result<()> {
        let part = self.slide(page)?.part.clone();
        let t = self.tree(&part)?;
        if !timing::editable_transition(&t) {
            return Err(invalid("complex native transition is read-only"));
        }
        let segment = v.map(|v| v.xml()).transpose()?.unwrap_or_default();
        self.store(
            &part,
            timing::replace_element(&t, "transition", &segment, &["timing", "extLst"])?,
        )
    }
    pub fn touched_parts(&self) -> BTreeSet<String> {
        let mut touched: BTreeSet<_> = self.dirty.keys().cloned().collect();
        if !self.new_parts.is_empty() {
            touched.insert("[Content_Types].xml".into());
        }
        for (source, _, _, _) in &self.new_rels {
            touched.insert(notes::rels_path(source));
        }
        for pic in &self.pictures {
            let (dir, name) = pic
                .owner
                .rsplit_once('/')
                .unwrap_or(("", pic.owner.as_str()));
            let prefix = if dir.is_empty() {
                String::new()
            } else {
                format!("{dir}/")
            };
            touched.insert(format!("{prefix}_rels/{name}.rels"));
            touched.insert(pic.target.clone());
            if self.base.content_type(&pic.target) != Some(pic.mime.as_str()) {
                touched.insert("[Content_Types].xml".into());
            }
        }
        touched
    }
    /// Apply edits only to the supplied digest (e.g. independently re-opened disk original).
    pub fn write_copy(&mut self, expected: [u8; 32], output: impl Write) -> io::Result<()> {
        if expected != self.base.digest() {
            return Err(invalid("presentation source digest mismatch"));
        }
        let mut parts = Parts::with_limits(self.base.limits());
        for (name, mime) in &self.new_parts {
            parts.content_type(name, mime)?
        }
        for (source, id, kind, target) in &self.new_rels {
            parts.rel(source, id, kind, target)?
        }
        for pic in &mut self.pictures {
            pic.data.rewind()?;
            parts.stream(&pic.target, |w| io::copy(&mut pic.data, w).map(|_| ()))?;
            if self.base.content_type(&pic.target) != Some(pic.mime.as_str()) {
                parts.content_type(&pic.target, &pic.mime)?
            }
            parts.rel(&pic.owner, &pic.rid, &format!("{R}/image"), &pic.target)?;
        }
        for (part, xml) in &self.dirty {
            if self.new_parts.contains_key(part) {
                parts.put(part, xml.as_bytes().to_vec())?;
                continue;
            }
            let (wire, _) = decoded(self.base.part(part)?)?;
            parts.stream(part, |out| {
                wire.encode(out, |w| w.write_all(xml.as_bytes()))
            })?
        }
        self.base.rewrite(parts, output)
    }
}
fn read_part<Rd: Read + Seek>(base: &mut Package<Rd>, part: &str) -> io::Result<Tree> {
    let limit = base.limits().max_part_bytes;
    let mut xml = String::new();
    let (_, r) = decoded(base.part(part)?)?;
    r.take(limit.saturating_add(1)).read_to_string(&mut xml)?;
    if xml.len() as u64 > limit {
        return Err(invalid(
            "decoded presentation XML exceeds configured part budget",
        ));
    }
    Tree::parse(xml)
}
