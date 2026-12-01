use super::*;
#[derive(Clone, Debug)]
pub struct SheetTable {
    pub id: u32,
    pub name: String,
    pub area: Rect,
    pub columns: Vec<String>,
    pub part: String,
    pub rid: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetLink {
    pub rid: Option<String>,
    pub target: String,
    pub location: Option<String>,
}
pub(in crate::xlsx) fn read_relations<R: Read + Seek>(
    pkg: &mut Package<R>,
    s: &mut Worksheet,
) -> io::Result<()> {
    let rels = pkg.relationships(&s.part).to_vec();
    for h in s.hyperlinks.values_mut() {
        if let Some(id) = &h.rid
            && let Some(r) = rels
                .iter()
                .find(|r| &r.id == id && r.kind.ends_with("/hyperlink"))
        {
            h.target = r.target.clone();
        }
    }
    for r in rels
        .iter()
        .filter(|r| !r.external && r.kind.ends_with("/table"))
    {
        let root = doc(pkg.xml_part(&r.target)?, "table")?;
        let columns = root
            .child("tableColumns")
            .into_iter()
            .flat_map(|n| n.all("tableColumn"))
            .map(|c| c.req("name").map(str::to_owned))
            .collect::<io::Result<_>>()?;
        s.tables.push(SheetTable {
            id: val(root.req("id")?)?,
            name: root.req("displayName")?.into(),
            area: rect(root.req("ref")?)?,
            columns,
            part: r.target.clone(),
            rid: r.id.clone(),
        });
    }
    Ok(())
}
pub(in crate::xlsx) fn write_relations(parts: &mut Parts, s: &Worksheet) -> io::Result<()> {
    let mut links = BTreeMap::new();
    for h in s.hyperlinks.values() {
        if let Some(rid) = &h.rid {
            if let Some(old) = links.insert(rid, &h.target)
                && old != &h.target
            {
                return Err(bad("conflicting hyperlink relationship"));
            }
        }
    }
    for (rid, url) in links {
        parts.external_rel(&s.part, rid, &format!("{REL}/hyperlink"), url)?;
    }
    for t in &s.tables {
        let range = reference(t.area)?;
        let name = esc(&t.name);
        let columns = t
            .columns
            .iter()
            .enumerate()
            .map(|(i, h)| format!(r#"<tableColumn id="{}" name="{}"/>"#, i + 1, esc(h)))
            .collect::<String>();
        let xml = format!(
            r#"{HEADER}<table xmlns="{MAIN}" id="{}" name="{name}" displayName="{name}" ref="{range}" totalsRowShown="0"><autoFilter ref="{range}"/><tableColumns count="{}">{columns}</tableColumns><tableStyleInfo name="TableStyleMedium2" showFirstColumn="0" showLastColumn="0" showRowStripes="1" showColumnStripes="0"/></table>"#,
            t.id,
            t.columns.len()
        );
        parts.rel(&s.part, &t.rid, &format!("{REL}/table"), &t.part)?;
        parts.content_type(
            &t.part,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml",
        )?;
        parts.put(&t.part, xml.into_bytes())?;
    }
    Ok(())
}
