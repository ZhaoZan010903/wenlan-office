//! Author new packages. Existing files use the digest-bound editor and keep native metadata.
use super::*;
const MAIN: &str = "ppt/presentation.xml";
const MASTER: &str = "ppt/slideMasters/slideMaster1.xml";
const LAYOUT: &str = "ppt/slideLayouts/slideLayout1.xml";
const NOTES: &str = "ppt/notesMasters/notesMaster1.xml";
pub const WIDE: (i64, i64) = (12_192_000, 6_858_000);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutKind {
    Cover,
    Body,
    Columns,
}
#[derive(Clone, Debug)]
pub struct SlideDraft {
    pub id: PageId,
    pub layout: LayoutKind,
    pub objects: Vec<Shape>,
    pub notes: String,
    pub background: Option<String>,
    pub transition: Option<Transition>,
    pub effects: Vec<Effect>,
    pub images: Vec<Image>,
}
#[derive(Clone, Debug)]
pub struct Image {
    pub relationship: String,
    pub mime: String,
    pub data: Vec<u8>,
}
impl SlideDraft {
    pub fn new(id: PageId, layout: LayoutKind, title: &str, body: &str, side: &str) -> Self {
        let geom = |x, y, w, h| {
            Geometry::fractions(WIDE, x, y, w, h).expect("fixed finite slide geometry")
        };
        let mut title_box = Shape::text_box(
            ObjectId(2),
            "WenLan title",
            title,
            if layout == LayoutKind::Cover {
                geom(0.07, 0.29, 0.86, 0.27)
            } else {
                geom(0.07, 0.11, 0.86, 0.18)
            },
        );
        for p in &mut title_box.paragraphs {
            for r in &mut p.runs {
                r.style.size_hundredths = Some(3600);
                r.style.bold = Some(true)
            }
        }
        let mut objects = vec![
            title_box,
            Shape::text_box(
                ObjectId(3),
                "WenLan body",
                body,
                match layout {
                    LayoutKind::Cover => geom(0.07, 0.62, 0.86, 0.26),
                    LayoutKind::Columns => geom(0.07, 0.36, 0.4, 0.53),
                    LayoutKind::Body => geom(0.07, 0.36, 0.86, 0.53),
                },
            ),
        ];
        if layout == LayoutKind::Columns {
            objects.push(Shape::text_box(
                ObjectId(4),
                "WenLan columns side",
                side,
                geom(0.53, 0.36, 0.4, 0.53),
            ))
        }
        Self {
            id,
            layout,
            objects,
            notes: String::new(),
            background: None,
            transition: None,
            effects: vec![],
            images: vec![],
        }
    }
    pub fn add_picture(
        &mut self,
        id: ObjectId,
        name: &str,
        g: Geometry,
        mime: &str,
        data: Vec<u8>,
    ) -> io::Result<()> {
        if self.objects.iter().any(|s| s.id == id) {
            return Err(invalid("duplicate shape identity"));
        }
        let valid = match mime {
            "image/png" => data.starts_with(b"\x89PNG\r\n\x1a\n"),
            "image/jpeg" => data.starts_with(&[0xff, 0xd8, 0xff]),
            _ => false,
        };
        if !valid {
            return Err(invalid("image must be PNG or JPEG with matching signature"));
        }
        let relationship = format!("rIdImage{}", id.0);
        let mut shape = Shape::text_box(id, name, "", g);
        shape.paragraphs.clear();
        shape.kind = ObjectKind::Picture {
            relationship: relationship.clone(),
        };
        self.objects.push(shape);
        self.images.push(Image {
            relationship,
            mime: mime.into(),
            data,
        });
        Ok(())
    }
}
pub struct DeckBuilder {
    pub size: (i64, i64),
    pub slides: Vec<SlideDraft>,
    pub master_objects: Vec<Shape>,
    pub master_background: Option<String>,
}
impl Default for DeckBuilder {
    fn default() -> Self {
        Self {
            size: WIDE,
            slides: vec![SlideDraft::new(
                PageId(256),
                LayoutKind::Cover,
                "未命名演示",
                "",
                "",
            )],
            master_objects: vec![],
            master_background: None,
        }
    }
}
fn plain(s: &str) -> String {
    let raw = s.trim_start();
    let mut body = if ["- ", "+ ", "* "].iter().any(|p| raw.starts_with(p)) {
        format!("• {}", &raw[2..])
    } else {
        s.strip_prefix("> ").unwrap_or(s).into()
    };
    for m in ["**", "__"] {
        while let Some(i) = body.find(m) {
            let Some(j) = body[i + 2..].find(m) else {
                break;
            };
            body.replace_range(i + 2 + j..i + 4 + j, "");
            body.replace_range(i..i + 2, "")
        }
    }
    let mut at = 0;
    while let Some(i) = body[at..].find('[') {
        let i = at + i;
        let Some(label) = body[i + 1..].find("](") else {
            break;
        };
        let split = i + 1 + label;
        let Some(end) = body[split + 2..].find(')') else {
            break;
        };
        let text = body[i + 1..split].to_owned();
        let start = if i > 0 && body.as_bytes()[i - 1] == b'!' {
            i - 1
        } else {
            i
        };
        body.replace_range(start..split + 3 + end, &text);
        at = start + text.len()
    }
    body
}
impl DeckBuilder {
    pub fn from_outline(title: &str, markdown: &str) -> Self {
        let mut items = Vec::new();
        let mut title = if title.is_empty() {
            "未命名文档"
        } else {
            title
        }
        .to_owned();
        let mut lines = Vec::new();
        let mut fence = None;
        for line in markdown.lines() {
            let l = line.trim_start_matches(' ');
            let indent = line.len() - l.len();
            let c = l.chars().next().unwrap_or(' ');
            let marker = l.bytes().take_while(|v| *v == c as u8).count();
            if let Some((f, n)) = fence {
                if indent <= 3 && c == f && marker >= n && l[marker..].trim().is_empty() {
                    fence = None
                } else {
                    lines.push(line.into())
                }
                continue;
            }
            if indent <= 3 && matches!(c, '~' | '`') && marker >= 3 {
                fence = Some((c, marker));
                continue;
            }
            if indent <= 3
                && c == '#'
                && (1..=6).contains(&marker)
                && l.as_bytes()
                    .get(marker)
                    .is_some_and(u8::is_ascii_whitespace)
            {
                let mut heading = l[marker..].trim();
                let end = heading.trim_end_matches('#');
                if end.ends_with(char::is_whitespace) {
                    heading = end.trim_end()
                }
                let heading = plain(heading);
                if items.is_empty()
                    && heading == title
                    && lines.iter().all(|s: &String| s.trim().is_empty())
                {
                    continue;
                }
                items.push((title, lines.join("\n").trim().to_owned()));
                title = heading;
                lines.clear()
            } else {
                lines.push(plain(line))
            }
        }
        items.push((title, lines.join("\n").trim().to_owned()));
        let slides = items
            .into_iter()
            .enumerate()
            .map(|(i, (t, b))| {
                SlideDraft::new(
                    PageId(256 + i as u32),
                    if i == 0 {
                        LayoutKind::Cover
                    } else {
                        LayoutKind::Body
                    },
                    &t,
                    &b,
                    "",
                )
            })
            .collect();
        Self {
            slides,
            ..Default::default()
        }
    }
    pub fn move_slide(&mut self, from: usize, delta: isize) -> bool {
        let Some(to) = from.checked_add_signed(delta) else {
            return false;
        };
        if from >= self.slides.len() || to >= self.slides.len() {
            return false;
        }
        let slide = self.slides.remove(from);
        self.slides.insert(to, slide);
        true
    }
    pub fn write(&self, out: impl Write) -> io::Result<()> {
        if self.size.0 <= 0 || self.size.1 <= 0 || self.slides.is_empty() {
            return Err(invalid("empty or invalid presentation"));
        }
        let mut parts = Parts::new();
        let mut ids = BTreeSet::new();
        let mut list = String::new();
        let ns = format!("xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\"");
        let empty = tree_xml(&[])?;
        let rel = |p: &mut Parts, src: &str, id: &str, kind: &str, dst: &str| {
            p.rel(src, id, &format!("{R}/{kind}"), dst)
        };
        let mut body = |path: &str, kind: &str, data: String| -> io::Result<()> {
            parts.content_type(
                path,
                &format!("application/vnd.openxmlformats-officedocument.presentationml.{kind}+xml"),
            )?;
            parts.put(path, data.into_bytes())
        };
        let master_bg = background(self.master_background.as_deref())?;
        let master_tree = tree_xml(&self.master_objects)?;
        let cmap = "<p:clrMap accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" bg1=\"lt1\" bg2=\"lt2\" tx1=\"dk1\" tx2=\"dk2\" hlink=\"hlink\" folHlink=\"folHlink\"/>";
        body(
            MASTER,
            "slideMaster",
            format!(
                "<p:sldMaster {ns}><p:cSld>{master_bg}{master_tree}</p:cSld>{cmap}<p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rIdLayout\"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"
            ),
        )?;
        body(
            LAYOUT,
            "slideLayout",
            format!(
                "<p:sldLayout {ns} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\">{empty}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
            ),
        )?;
        body(
            NOTES,
            "notesMaster",
            format!(
                "<p:notesMaster {ns}><p:cSld>{empty}</p:cSld>{cmap}<p:notesStyle/></p:notesMaster>"
            ),
        )?;
        // PowerPoint requires a dedicated theme part for each master type, even when
        // the two themes have the same colors and typography.
        for name in ["ppt/theme/theme1.xml", "ppt/theme/theme2.xml"] {
            parts.content_type(
                name,
                "application/vnd.openxmlformats-officedocument.theme+xml",
            )?;
            parts.put(name, theme().into_bytes())?;
        }
        rel(&mut parts, "", "rId1", "officeDocument", MAIN)?;
        rel(&mut parts, MAIN, "rIdMaster", "slideMaster", MASTER)?;
        rel(&mut parts, MAIN, "rIdNotes", "notesMaster", NOTES)?;
        rel(&mut parts, MASTER, "rIdLayout", "slideLayout", LAYOUT)?;
        rel(&mut parts, LAYOUT, "rIdMaster", "slideMaster", MASTER)?;
        rel(
            &mut parts,
            MASTER,
            "rIdTheme",
            "theme",
            "ppt/theme/theme1.xml",
        )?;
        rel(
            &mut parts,
            NOTES,
            "rIdTheme",
            "theme",
            "ppt/theme/theme2.xml",
        )?;
        for (i, s) in self.slides.iter().enumerate() {
            if !(256..=0x7fff_ffff).contains(&s.id.0) || !ids.insert(s.id) {
                return Err(invalid("invalid or duplicate slide id"));
            }
            let number = i + 1;
            let path = format!("ppt/slides/slide{number}.xml");
            let notes = format!("ppt/notesSlides/notesSlide{number}.xml");
            let rid = format!("rIdSlide{}", s.id.0);
            rel(&mut parts, MAIN, &rid, "slide", &path)?;
            rel(&mut parts, &path, "rIdLayout", "slideLayout", LAYOUT)?;
            rel(&mut parts, &path, "rIdNotes", "notesSlide", &notes)?;
            rel(&mut parts, &notes, "rIdSlide", "slide", &path)?;
            rel(&mut parts, &notes, "rIdNotesMaster", "notesMaster", NOTES)?;
            for (j, image) in s.images.iter().enumerate() {
                let ext = match image.mime.as_str() {
                    "image/png" => "png",
                    "image/jpeg" => "jpg",
                    _ => return Err(invalid("unsupported presentation image")),
                };
                let part = format!("ppt/media/image{number}-{}.{ext}", j + 1);
                parts.default_content_type(ext, &image.mime)?;
                parts.stream(&part, |w| w.write_all(&image.data))?;
                rel(&mut parts, &path, &image.relationship, "image", &part)?;
            }
            let slide_tree = tree_xml(&s.objects)?;
            let trans = s
                .transition
                .as_ref()
                .map(Transition::xml)
                .transpose()?
                .unwrap_or_default();
            let timeline = timing::write(&s.effects, &s.objects)?;
            parts.content_type(
                &path,
                "application/vnd.openxmlformats-officedocument.presentationml.slide+xml",
            )?;
            parts.put(&path,format!("<p:sld {ns}><p:cSld>{}{slide_tree}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{trans}{timeline}</p:sld>",background(s.background.as_deref())?).into_bytes())?;
            let mut note = Shape::text_box(ObjectId(2), "Notes", &s.notes, Geometry::default());
            note.placeholder = Some(("body".into(), 1));
            note.geometry = None;
            parts.content_type(
                &notes,
                "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml",
            )?;
            parts.put(&notes,format!("<p:notes {ns}><p:cSld>{}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>",tree_xml(&[note])?).into_bytes())?;
            list.push_str(&format!("<p:sldId id=\"{}\" r:id=\"{rid}\"/>", s.id.0))
        }
        parts.content_type(
            MAIN,
            "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml",
        )?;
        parts.put(MAIN,format!("<p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rIdMaster\"/></p:sldMasterIdLst><p:notesMasterIdLst><p:notesMasterId r:id=\"rIdNotes\"/></p:notesMasterIdLst><p:sldIdLst>{list}</p:sldIdLst><p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>",self.size.0,self.size.1).into_bytes())?;
        parts.finish(out)
    }
}
pub(super) fn rgb(v: &str) -> io::Result<String> {
    if v.len() != 6 || !v.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("RGB expects six hex digits"));
    }
    Ok(v.to_ascii_uppercase())
}
fn fill(v: &str) -> io::Result<String> {
    let item = if let Some(s) = v.strip_prefix("scheme:") {
        format!("<a:schemeClr val=\"{}\"/>", esc(s))
    } else {
        format!("<a:srgbClr val=\"{}\"/>", rgb(v)?)
    };
    Ok(format!("<a:solidFill>{item}</a:solidFill>"))
}
fn background(rgb: Option<&str>) -> io::Result<String> {
    rgb.map(|v| {
        Ok(format!(
            "<p:bg><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>",
            fill(v)?
        ))
    })
    .unwrap_or_else(|| Ok(String::new()))
}
pub(super) fn style(tag: &str, s: &TextStyle) -> io::Result<String> {
    let mut out = format!("<a:{tag}");
    for (k, v) in [("b", s.bold), ("i", s.italic)] {
        if let Some(v) = v {
            out.push_str(&format!(" {k}=\"{}\"", u8::from(v)))
        }
    }
    if let Some(sz) = s.size_hundredths {
        if !(100..=400000).contains(&sz) {
            return Err(invalid("invalid hundredth-point font size"));
        }
        out.push_str(&format!(" sz=\"{sz}\""))
    }
    if let Some(u) = &s.underline {
        out.push_str(&format!(" u=\"{}\"", esc(u)))
    }
    out.push('>');
    if let Some(v) = &s.color {
        out.push_str(&fill(v)?)
    }
    for (k, v) in [("latin", &s.latin), ("ea", &s.east_asian)] {
        if let Some(v) = v {
            out.push_str(&format!("<a:{k} typeface=\"{}\"/>", esc(v)))
        }
    }
    out.push_str(&format!("</a:{tag}>"));
    Ok(out)
}
pub(super) fn tree_xml(shapes: &[Shape]) -> io::Result<String> {
    let mut out = String::from(
        "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>",
    );
    out.push_str(&shapes_xml(shapes)?);
    out.push_str("</p:spTree>");
    Ok(out)
}
pub(super) fn shapes_xml(shapes: &[Shape]) -> io::Result<String> {
    let mut ids = BTreeSet::from([ObjectId(1)]);
    let mut out = String::new();
    for o in shapes {
        if o.id.0 == 0 || !ids.insert(o.id) {
            return Err(invalid("duplicate or invalid shape id"));
        }
        let cnv = format!("<p:cNvPr id=\"{}\" name=\"{}\"/>", o.id.0, esc(&o.name));
        let ph = o
            .placeholder
            .as_ref()
            .map(|(kind, idx)| format!("<p:ph type=\"{}\" idx=\"{idx}\"/>", esc(kind)))
            .unwrap_or_default();
        let x = if let Some(g) = o.geometry {
            if g.cx < 0 || g.cy < 0 {
                return Err(invalid("negative shape extent"));
            }
            format!(
                "<a:xfrm rot=\"{}\"><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
                g.rotation, g.x, g.y, g.cx, g.cy
            )
        } else {
            String::new()
        };
        let preset = match &o.kind {
            ObjectKind::Shape(prst) => prst,
            ObjectKind::Picture { relationship } => {
                out.push_str(&format!("<p:pic><p:nvPicPr>{cnv}<p:cNvPicPr/><p:nvPr>{ph}</p:nvPr></p:nvPicPr><p:blipFill><a:blip r:embed=\"{}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{x}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",esc(relationship)));
                continue;
            }
            ObjectKind::Other(_) => {
                return Err(invalid("cannot synthesize unsupported shape type"));
            }
        };
        out.push_str(&format!("<p:sp><p:nvSpPr>{cnv}<p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr>{x}<a:prstGeom prst=\"{}\"><a:avLst/></a:prstGeom>{}",esc(preset),o.fill.as_deref().map(fill).transpose()?.unwrap_or_else(||if o.inherit_fill{String::new()}else{"<a:noFill/>".into()})));
        if let Some(c) = &o.stroke {
            out.push_str(&format!("<a:ln>{}</a:ln>", fill(c)?))
        }
        out.push_str("</p:spPr><p:txBody><a:bodyPr/><a:lstStyle>");
        for (&l, s) in &o.list_defaults {
            if l > 8 {
                return Err(invalid("invalid paragraph level"));
            }
            out.push_str(&format!(
                "<a:lvl{}pPr>{}</a:lvl{}pPr>",
                l + 1,
                style("defRPr", s)?,
                l + 1
            ))
        }
        out.push_str("</a:lstStyle>");
        if o.paragraphs.is_empty() {
            out.push_str("<a:p/>")
        }
        for p in &o.paragraphs {
            if p.level > 8 {
                return Err(invalid("invalid paragraph level"));
            }
            out.push_str(&format!(
                "<a:p><a:pPr lvl=\"{}\"{}>{}</a:pPr>",
                p.level,
                p.align
                    .as_ref()
                    .map(|v| format!(" algn=\"{}\"", esc(v)))
                    .unwrap_or_default(),
                style("defRPr", &p.default_style)?
            ));
            for r in &p.runs {
                out.push_str(&format!(
                    "<a:r>{}<a:t>{}</a:t></a:r>",
                    style("rPr", &r.style)?,
                    esc(&r.text)
                ))
            }
            out.push_str("</a:p>")
        }
        out.push_str("</p:txBody></p:sp>")
    }
    Ok(out)
}
pub(super) fn theme() -> String {
    let palette = [
        ("dk1", "0F172A"),
        ("lt1", "FFFFFF"),
        ("dk2", "475569"),
        ("lt2", "F8FAFC"),
        ("accent1", "1E40AF"),
        ("accent2", "0F766E"),
        ("accent3", "B7472A"),
        ("accent4", "6941C6"),
        ("accent5", "64748B"),
        ("accent6", "3B82F6"),
        ("hlink", "1E40AF"),
        ("folHlink", "6941C6"),
    ];
    let colors = palette
        .iter()
        .map(|(k, v)| format!("<a:{k}><a:srgbClr val=\"{v}\"/></a:{k}>"))
        .collect::<String>();
    let font = |k| {
        format!(
            "<a:{k}><a:latin typeface=\"Aptos\"/><a:ea typeface=\"宋体\"/><a:cs typeface=\"Arial\"/></a:{k}>"
        )
    };
    let solid = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let fills = solid.repeat(3);
    let lines = [6350, 12700, 19050]
        .iter()
        .map(|w| format!("<a:ln w=\"{w}\">{solid}<a:prstDash val=\"solid\"/></a:ln>"))
        .collect::<String>();
    format!(
        "<a:theme xmlns:a=\"{A}\" name=\"WenLan\"><a:themeElements><a:clrScheme name=\"WenLan\">{colors}</a:clrScheme><a:fontScheme name=\"WenLan\">{}{}</a:fontScheme><a:fmtScheme name=\"WenLan\"><a:fillStyleLst>{fills}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst><a:effectStyleLst>{}</a:effectStyleLst><a:bgFillStyleLst>{fills}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>",
        font("majorFont"),
        font("minorFont"),
        "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3)
    )
}
