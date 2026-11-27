//! Notes are bound to a slide through relationships, independently of display order.
use super::*;

pub(super) fn rels_path(source: &str) -> String {
    match source.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/_rels/{name}.rels"),
        None => format!("_rels/{source}.rels"),
    }
}
impl<Rd: Read + Seek> Presentation<Rd> {
    fn free_part(&self, stem: &str) -> String {
        (1u64..)
            .map(|n| format!("{stem}{n}.xml"))
            .find(|p| {
                !self.new_parts.contains_key(p)
                    && !self.base.names().any(|s| s.eq_ignore_ascii_case(p))
            })
            .expect("finite package")
    }
    fn free_rid(&self, src: &str) -> String {
        (1u64..)
            .map(|n| format!("rIdWenLanNotes{n}"))
            .find(|id| {
                !self.base.relationships(src).iter().any(|r| r.id == *id)
                    && !self.new_rels.iter().any(|(s, i, _, _)| s == src && i == id)
            })
            .expect("finite package")
    }
    /// Replace plain notes or create a notes part, master and theme if absent. Native fields,
    /// mixed run formatting and unsupported markup require run-local editing.
    pub fn set_notes(&mut self, page: PageId, value: &str) -> io::Result<()> {
        if self.protected || self.base.is_signed() {
            return Err(invalid("protected presentation is read-only"));
        }
        let info = self.slide(page)?.clone();
        let mut shape = Shape::text_box(ObjectId(2), "Notes", value, Geometry::default());
        shape.geometry = None;
        shape.placeholder = Some(("body".into(), 1));
        if let Some(path) = info.notes {
            let t = self.tree(&path)?;
            let layer = read_layer(&t)?;
            let bodies: Vec<_> = layer
                .objects
                .iter()
                .filter(|o| o.placeholder.as_ref().is_some_and(|p| p.0 == "body"))
                .collect();
            if bodies.len() != 1 {
                return Err(invalid("ambiguous native speaker notes"));
            }
            let object = object_node(&t, bodies[0].id)?;
            let body = tx(&t, object)?;
            let paragraphs = t.all(body, A, "p");
            if paragraphs.is_empty() {
                return Err(invalid("notes body has no editable paragraphs"));
            }
            let lines: Vec<_> = value.split('\n').collect();
            let mut edits = Vec::new();
            for (n, &pid) in paragraphs.iter().enumerate() {
                let children = &t.nodes[pid].children;
                if children.iter().any(|id| {
                    t.nodes[*id].namespace != A
                        || !matches!(t.nodes[*id].name.as_str(), "pPr" | "r" | "endParaRPr")
                }) || t.all(pid, A, "r").len() > 1
                {
                    return Err(invalid("rich speaker notes need individual run edits"));
                }
                let text = t.down(pid, &[(A, "r"), (A, "t")]);
                let make = |v: &str| -> io::Result<String> {
                    if let Some(tid) = text {
                        let relative = t.nodes[tid].inside.clone();
                        let mut raw = t.raw(pid).to_owned();
                        let start = t.nodes[pid].full.start;
                        if t.raw(tid).ends_with("/>") {
                            let end = t.nodes[tid].full.end - start;
                            raw.replace_range(
                                end - 2..end,
                                &format!(">{}</{}>", esc(v), t.nodes[tid].tag),
                            )
                        } else {
                            raw.replace_range(relative.start - start..relative.end - start, &esc(v))
                        }
                        Ok(raw)
                    } else {
                        Ok(t.dialect(format!(
                            "<a:p xmlns:a=\"{A}\"><a:r><a:t>{}</a:t></a:r></a:p>",
                            esc(v)
                        )))
                    }
                };
                let mut result = String::new();
                if let Some(line) = lines.get(n) {
                    result = make(line)?
                }
                if n + 1 == paragraphs.len() {
                    for line in lines.iter().skip(paragraphs.len()) {
                        result.push_str(&make(line)?)
                    }
                }
                edits.push((t.nodes[pid].full.clone(), result))
            }
            return self.store(&path, apply(t.xml, edits)?);
        }
        let mut staged = BTreeMap::new();
        let mut rels = vec![];
        let mut new_xml = |name: &str, ctype: &str, xml: String| {
            staged.insert(name.to_owned(), (Some(ctype.to_owned()), xml));
        };
        let main = self.main.clone();
        let t = self.tree(&main)?;
        let scope = |v: String| t.dialect(v);
        let ns = scope(format!("xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\""));
        let rel_base = if ns.contains("purl.oclc.org") {
            "http://purl.oclc.org/ooxml/officeDocument/relationships"
        } else {
            R
        };
        let rel = |s: &str, id: &str, kind: &str, target: &str| {
            (
                s.into(),
                id.into(),
                format!("{rel_base}/{kind}"),
                target.into(),
            )
        };
        let path = self.free_part("ppt/notesSlides/wenlanNotes");
        let rid = self.free_rid(&info.part);
        rels.push(rel(&info.part, &rid, "notesSlide", &path));
        rels.push(rel(&path, "rId1", "slide", &info.part));
        let new_master = self
            .new_rels
            .iter()
            .find(|(s, _, k, _)| s == &main && is_rel(k, "notesMaster"))
            .map(|(_, _, _, p)| p.clone());
        let existing = one_rel(&self.base, &main, "notesMaster", false)?.or(new_master);
        let mut main_edit = None;
        let master = if let Some(name) = existing {
            name
        } else {
            if t.direct(0, P, "notesMasterIdLst").is_some() {
                return Err(invalid("inconsistent notes master list"));
            }
            let name = self.free_part("ppt/notesMasters/wenlanMaster");
            let theme = self.free_part("ppt/theme/wenlanNotesTheme");
            let rid = self.free_rid(&main);
            rels.push(rel(&main, &rid, "notesMaster", &name));
            rels.push(rel(&name, "rId1", "theme", &theme));
            new_xml(
                &theme,
                "application/vnd.openxmlformats-officedocument.theme+xml",
                scope(author::theme()),
            );
            let c = "bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"";
            new_xml(
                &name,
                "application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml",
                format!(
                    "<p:notesMaster {ns}><p:cSld>{}</p:cSld><p:clrMap {c}/><p:notesStyle/></p:notesMaster>",
                    author::tree_xml(&[])?
                ),
            );
            let at = t.nodes[0]
                .children
                .iter()
                .find(|i| !t.nodes[**i].is(P, "sldMasterIdLst"))
                .map(|i| t.nodes[*i].full.start)
                .unwrap_or(t.nodes[0].inside.end);
            let frag = format!(
                "<p:notesMasterIdLst {ns}><p:notesMasterId r:id=\"{rid}\"/></p:notesMasterIdLst>"
            );
            main_edit = Some(apply(t.xml.clone(), vec![(at..at, frag)])?);
            name
        };
        rels.push(rel(&path, "rId2", "notesMaster", &master));
        new_xml(
            &path,
            "application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml",
            format!(
                "<p:notes {ns}><p:cSld>{}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>",
                author::tree_xml(&[shape])?
            ),
        );
        if let Some(xml) = main_edit {
            staged.insert(main, (None, xml));
        }
        let mut size: usize = self
            .dirty
            .iter()
            .filter(|(name, _)| !staged.contains_key(*name))
            .map(|(_, xml)| xml.len())
            .sum();
        for (_, xml) in staged.values() {
            size = size.saturating_add(xml.len());
            if size > 128 * 1024 * 1024 || xml.len() as u64 > self.base.limits().max_part_bytes {
                return Err(invalid("new notes exceed part or editing budget"));
            }
        }
        for (name, (mime, xml)) in staged {
            if let Some(mime) = mime {
                self.new_parts.insert(name.clone(), mime);
            }
            self.dirty.insert(name, xml);
        }
        self.new_rels.extend(rels);
        self.pages
            .iter_mut()
            .find(|s| s.id == page)
            .expect("validated page")
            .notes = Some(path);
        Ok(())
    }
}
