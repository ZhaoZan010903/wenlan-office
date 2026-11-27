use super::*;

pub(super) fn extension(uri: &str, tag: &str, body: &str) -> String {
    format!(
        r#"<extLst><ext uri="{uri}" xmlns:x14="{X14}"><x14:{tag}>{body}</x14:{tag}></ext></extLst>"#
    )
}
impl SlicerView {
    pub fn new(field: u32, report: usize, index: usize, caption: &str) -> Self {
        let left = (6 + index * 3).min(16_379) as u32;
        Self {
            field,
            name: format!("Filter_{report}_{}", index + 1),
            cache_name: format!("Slicer_{report}_{}", index + 1),
            caption: caption.into(),
            columns: 1,
            row_height: 209550,
            style: None,
            anchor: Anchor::TwoCell {
                from: Marker::cell(0, left),
                to: Marker::cell(9, left + 3),
            },
        }
    }
    pub(super) fn xml(&self) -> String {
        let style = self
            .style
            .as_ref()
            .map(|s| format!(r#" style="{}""#, esc(s)))
            .unwrap_or_default();
        format!(
            r#"<slicer name="{}" cache="{}" caption="{}" rowHeight="{}" columnCount="{}"{style}/>"#,
            esc(&self.name),
            esc(&self.cache_name),
            esc(&self.caption),
            self.row_height,
            self.columns
        )
    }
    pub(super) fn shape(&self, id: usize) -> String {
        let body = graphic(
            id,
            &self.name,
            SHAPE,
            &format!(
                r#"<sle:slicer xmlns:sle="{SHAPE}" name="{}"/>"#,
                esc(&self.name)
            ),
        );
        let name = esc(&self.name);
        let shape = format!(
            r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="a14" xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main">{body}</mc:Choice><mc:Fallback><xdr:sp><xdr:nvSpPr><xdr:cNvPr id="{id}" name="{name}"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp></mc:Fallback></mc:AlternateContent>"#
        );
        anchor_xml(self.anchor, &shape)
    }
}
pub(super) fn write(
    parts: &mut Parts,
    workbook: &str,
    p: &PivotTable,
    sheet_num: usize,
    n: usize,
    i: usize,
    view: &SlicerView,
    filter: &Slicer,
    members: &[Member],
    field_name: &str,
) -> io::Result<()> {
    if view.name.is_empty()
        || view.cache_name.is_empty()
        || view.columns == 0
        || view.row_height == 0
    {
        return Err(bad("invalid slicer name or dimensions"));
    }
    let path = format!("xl/slicerCaches/slicerCache{n}_{}.xml", i + 1);
    let mut xml = format!(
        r#"{HEADER}<slicerCacheDefinition xmlns="{X14}" name="{}" sourceName="{}"><pivotTables><pivotTable tabId="{sheet_num}" name="{}"/></pivotTables><data><tabular pivotCacheId="{n}"><items count="{}">"#,
        esc(&view.cache_name),
        esc(field_name),
        esc(&p.name),
        members.len()
    );
    for (idx, m) in members.iter().enumerate() {
        let pick = filter.selected.as_ref().is_none_or(|v| v.contains(m));
        xml.push_str(&format!(r#"<i x="{idx}" s="{}"/>"#, usize::from(pick)))
    }
    xml.push_str("</items></tabular></data></slicerCacheDefinition>");
    write_part(
        parts,
        &path,
        "application/vnd.ms-excel.slicerCache+xml",
        xml,
    )?;
    parts.rel(
        workbook,
        &format!("rIdSlicerCache{n}_{}", i + 1),
        &format!("{MSREL}/slicerCache"),
        &path,
    )
}
