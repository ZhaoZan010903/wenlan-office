use super::*;

pub(super) struct Written {
    pub headers: Vec<String>,
    pub members: Vec<Vec<Member>>,
    pub slicers: Vec<Slicer>,
}
fn range_for(p: &PivotTable, report: &PivotReport) -> io::Result<Rect> {
    let (rows, cols) = (
        u32::try_from(report.cells.len()).map_err(bad)?,
        report.columns,
    );
    let bottom = p
        .range
        .top
        .checked_add(rows - 1)
        .ok_or_else(|| bad("pivot report row overflow"))?;
    let right = p
        .range
        .left
        .checked_add(cols - 1)
        .ok_or_else(|| bad("pivot report column overflow"))?;
    Rect::new(p.range.top, p.range.left, bottom, right).map_err(bad)
}
impl PivotTable {
    pub fn new(
        sheet: SheetId,
        name: impl Into<String>,
        row: u32,
        col: u32,
        definition: Pivot,
    ) -> io::Result<Self> {
        Ok(Self {
            sheet,
            name: name.into(),
            range: Rect::new(row, col, row, col).map_err(bad)?,
            definition,
            slicer_views: vec![],
            cached_records: 0,
        })
    }
    /// Materialize exactly the current calc report, leaving cells outside the old rectangle intact.
    /// The report and bounds are validated before replacing any worksheet content.
    pub fn refresh(&mut self, sheets: &mut [Worksheet]) -> io::Result<PivotReport> {
        let source = required_sheet(sheets, self.definition.source_sheet)?;
        let report = self.definition.refresh(&Values(source)).map_err(bad)?;
        let new = range_for(self, &report)?;
        if source.id == self.sheet && new.intersects(self.definition.source) {
            return Err(bad("pivot report overlaps its data source"));
        }
        let dest = sheets
            .iter_mut()
            .find(|s| s.id == self.sheet)
            .ok_or_else(|| bad("missing pivot target"))?;
        if dest
            .cells
            .iter()
            .any(|(&(r, c), _)| new.contains(r, c) && !self.range.contains(r, c))
        {
            return Err(bad("pivot refresh would overwrite occupied cells"));
        }
        dest.cells.retain(|&(r, c), _| !self.range.contains(r, c));
        for (i, row) in report.cells.iter().enumerate() {
            for (j, v) in row.nonempty() {
                dest.cells.insert(
                    (new.top + i as u32, new.left + j as u32),
                    Cell::new(v.clone()),
                );
            }
        }
        self.range = new;
        self.definition.slicers = report.slicers.clone();
        self.cached_records = self.definition.source.bottom - self.definition.source.top;
        Ok(report)
    }
}
pub(super) fn member(v: &Scalar) -> Member {
    match v {
        Scalar::Blank => Member::Blank,
        Scalar::Text(v) if v.is_empty() => Member::Blank,
        Scalar::Number(n) => Member::Number(*n),
        Scalar::Text(v) => Member::Text(v.clone()),
        Scalar::Boolean(b) => Member::Boolean(*b),
        Scalar::Error(e) => Member::Error(e.to_string()),
    }
}
fn key(m: &Member) -> (u8, String) {
    match m {
        Member::Blank => (0, String::new()),
        Member::Number(n) => (1, if *n == 0. { "0".into() } else { n.to_string() }),
        Member::Text(s) => (2, s.to_lowercase()),
        Member::Boolean(b) => (3, b.to_string()),
        Member::Error(e) => (4, e.clone()),
    }
}
fn atom(m: &Member) -> String {
    let (t, v) = match m {
        Member::Blank => return "<m/>".into(),
        Member::Number(n) => ("n", n.to_string()),
        Member::Text(s) => ("s", esc(s)),
        Member::Boolean(b) => ("b", u8::from(*b).to_string()),
        Member::Error(e) => ("e", esc(e)),
    };
    format!(r#"<{t} v="{v}"/>"#)
}
pub(super) fn summary(s: Summary) -> &'static str {
    match s {
        Summary::Sum => "sum",
        Summary::Count => "count",
        Summary::Average => "average",
        Summary::Min => "min",
        Summary::Max => "max",
    }
}
#[derive(Default)]
struct Types {
    blank: bool,
    text: bool,
    other: bool,
    min: Option<f64>,
    max: Option<f64>,
    fractional: bool,
    occupied: u32,
}
impl Types {
    fn see(&mut self, m: &Member) {
        self.occupied += 1;
        match m {
            Member::Number(n) => {
                self.min = Some(self.min.map_or(*n, |v| v.min(*n)));
                self.max = Some(self.max.map_or(*n, |v| v.max(*n)));
                self.fractional |= n.fract() != 0.
            }
            Member::Blank => self.blank = true,
            Member::Text(_) => self.text = true,
            _ => self.other = true,
        }
    }
    fn attrs(&self) -> String {
        let num = self.min.is_some();
        let mut s = format!(
            r#" containsString="{}" containsBlank="{}" containsMixedTypes="{}" containsSemiMixedTypes="{}""#,
            self.text as u8,
            self.blank as u8,
            ((self.text as u8 + self.other as u8 + num as u8) > 1) as u8,
            (self.text || self.blank || self.other) as u8
        );
        if let (Some(lo), Some(hi)) = (self.min, self.max) {
            s.push_str(&format!(
                r#" containsNumber="1" containsInteger="{}" minValue="{lo}" maxValue="{hi}""#,
                (!self.fractional) as u8
            ))
        }
        s
    }
}
fn axis_fields(tag: &str, fields: &[u32]) -> String {
    let mut s = format!(r#"<{tag} count="{}">"#, fields.len());
    for f in fields {
        s.push_str(&format!(r#"<field x="{f}"/>"#))
    }
    s.push_str(&format!("</{tag}>"));
    s
}
fn axis_items(tag: &str, items: &[(Vec<usize>, &str)]) -> String {
    let mut s = format!(r#"<{tag} count="{}">"#, items.len());
    let mut prev: &[usize] = &[];
    for (path, kind) in items {
        let repeated = path
            .iter()
            .zip(prev)
            .take(path.len().saturating_sub(1))
            .take_while(|(a, b)| a == b)
            .count();
        s.push_str("<i");
        if !kind.is_empty() {
            s.push_str(&format!(r#" t="{kind}""#))
        }
        if repeated > 0 {
            s.push_str(&format!(r#" r="{repeated}""#))
        }
        s.push('>');
        if path.is_empty() {
            s.push_str("<x/>")
        }
        for &v in &path[repeated..] {
            if v == 0 {
                s.push_str("<x/>")
            } else {
                s.push_str(&format!(r#"<x v="{v}"/>"#))
            }
        }
        s.push_str("</i>");
        prev = path;
    }
    s.push_str(&format!("</{tag}>"));
    s
}
pub(super) fn write(
    parts: &mut Parts,
    book: &str,
    source: &Worksheet,
    dest: &Worksheet,
    p: &PivotTable,
    n: usize,
) -> io::Result<Written> {
    let d = &p.definition;
    let area = d.source;
    let grid = Values(source);
    let report = d.refresh(&grid).map_err(bad)?;
    let range = range_for(p, &report)?;
    if range != p.range {
        return Err(bad(
            "refresh pivot before writing changed report dimensions",
        ));
    }
    if dest.id == source.id && range.intersects(area) {
        return Err(bad("overlapping pivot report and source"));
    }
    let width = area.right - area.left + 1;
    let rows = area.bottom - area.top;
    if u64::from(width) * u64::from(rows) > MAX_CACHE_VALUES {
        return Err(bad("native pivot cache exceeds typed-value write limit"));
    }
    let headers: Vec<_> = (area.left..=area.right)
        .map(|c| grid.cell(source.id, area.top, c).to_string())
        .collect();
    let members = &report.members;
    let indices: Vec<BTreeMap<_, _>> = members
        .iter()
        .map(|values| {
            values
                .iter()
                .enumerate()
                .map(|(i, m)| (key(m), i))
                .collect()
        })
        .collect();
    let mut types: Vec<Types> = (0..width).map(|_| Types::default()).collect();
    grid.visit(
        source.id,
        Rect {
            top: area.top + 1,
            ..area
        },
        &mut |_, c, v| types[(c - area.left) as usize].see(&member(&v)),
    );
    for t in &mut types {
        t.blank |= t.occupied != rows
    }
    let cache = format!("xl/pivotCache/pivotCacheDefinition{n}.xml");
    let records = format!("xl/pivotCache/pivotCacheRecords{n}.xml");
    let table = format!("xl/pivotTables/pivotTable{n}.xml");
    parts.rel(
        book,
        &format!("rIdPivotCache{n}"),
        &format!("{REL}/pivotCacheDefinition"),
        &cache,
    )?;
    parts.rel(
        dest.part.as_str(),
        &format!("rIdPivot{n}"),
        &format!("{REL}/pivotTable"),
        &table,
    )?;
    parts.rel(
        &table,
        "rIdCache",
        &format!("{REL}/pivotCacheDefinition"),
        &cache,
    )?;
    parts.rel(
        &cache,
        "rIdRecords",
        &format!("{REL}/pivotCacheRecords"),
        &records,
    )?;
    parts.content_type(&records, &format!("{SS_MIME}.pivotCacheRecords+xml"))?;
    parts.stream(&records, |w| {
        write!(
            w,
            r#"{HEADER}<pivotCacheRecords xmlns="{MAIN}" count="{rows}">"#
        )?;
        for r in area.top + 1..=area.bottom {
            w.write_all(b"<r>")?;
            for col in 0..width as usize {
                let v = member(&grid.cell(source.id, r, area.left + col as u32));
                if indices[col].is_empty() {
                    w.write_all(atom(&v).as_bytes())?
                } else {
                    let index = indices[col]
                        .get(&key(&v))
                        .ok_or_else(|| bad("missing pivot cache member"))?;
                    write!(w, r#"<x v="{index}"/>"#)?
                }
            }
            w.write_all(b"</r>")?
        }
        w.write_all(b"</pivotCacheRecords>")
    })?;
    let mut x = format!(
        r#"{HEADER}<pivotCacheDefinition xmlns="{MAIN}" xmlns:r="{REL}" r:id="rIdRecords" createdVersion="6" refreshedVersion="6" minRefreshableVersion="3" recordCount="{rows}"><cacheSource type="worksheet"><worksheetSource ref="{}" sheet="{}"/></cacheSource><cacheFields count="{width}">"#,
        reference(area)?,
        esc(&source.name)
    );
    for (i, h) in headers.iter().enumerate() {
        x.push_str(&format!(
            r#"<cacheField name="{}"><sharedItems{}"#,
            esc(h),
            types[i].attrs()
        ));
        if members[i].is_empty() {
            x.push_str("/>")
        } else {
            x.push_str(&format!(r#" count="{}">"#, members[i].len()));
            for m in &members[i] {
                x.push_str(&atom(m))
            }
            x.push_str("</sharedItems>")
        }
        x.push_str("</cacheField>");
    }
    x.push_str("</cacheFields>");
    if !report.slicers.is_empty() {
        x.push_str(&format!(r#"<extLst><ext uri="{{725AE2AE-9491-48be-B2B4-4EB974FC3084}}" xmlns:x14="{X14}"><x14:pivotCacheDefinition pivotCacheId="{n}"/></ext></extLst>"#))
    }
    x.push_str("</pivotCacheDefinition>");
    write_part(
        parts,
        &cache,
        &format!("{SS_MIME}.pivotCacheDefinition+xml"),
        x,
    )?;
    let compact = d.layout == Layout::Compact;
    let labels = if compact { 1 } else { d.row_fields.len() };
    let h = 1 + usize::from(d.column_field.is_some());
    let mut x = format!(
        r#"{HEADER}<pivotTableDefinition xmlns="{MAIN}" name="{}" cacheId="{n}" dataCaption="值" createdVersion="6" updatedVersion="6" minRefreshableVersion="3" compact="{}" compactData="{}" outline="{}" useAutoFormatting="1"><location ref="{}" firstHeaderRow="1" firstDataRow="{h}" firstDataCol="{labels}"/><pivotFields count="{width}">"#,
        esc(&p.name),
        u8::from(compact),
        u8::from(compact),
        u8::from(compact),
        reference(range)?
    );
    let default_sub = d.row_fields[..d.row_fields.len() - 1].to_vec();
    let subtotals = d.subtotal_fields.as_ref().unwrap_or(&default_sub);
    for f in 0..width {
        let i = f as usize;
        x.push_str("<pivotField showAll=\"0\"");
        if !compact {
            x.push_str(" compact=\"0\" outline=\"0\"")
        }
        if !subtotals.contains(&f) {
            x.push_str(" defaultSubtotal=\"0\"")
        }
        if d.data_field == f {
            x.push_str(" dataField=\"1\"")
        }
        if d.row_fields.contains(&f) {
            x.push_str(" axis=\"axisRow\"")
        } else if d.column_field == Some(f) {
            x.push_str(" axis=\"axisCol\"")
        }
        if members[i].is_empty() {
            x.push_str("/>");
            continue;
        }
        let sel = report
            .slicers
            .iter()
            .find(|s| s.field == f)
            .and_then(|s| s.selected.as_ref());
        x.push_str(&format!(
            r#"><items count="{}">"#,
            members[i].len() + usize::from(subtotals.contains(&f))
        ));
        for (j, m) in members[i].iter().enumerate() {
            x.push_str(&format!(
                r#"<item x="{j}"{}/>"#,
                if sel.is_some_and(|s| !s.contains(m)) {
                    " h=\"1\""
                } else {
                    ""
                }
            ))
        }
        if subtotals.contains(&f) {
            x.push_str("<item t=\"default\"/>")
        }
        x.push_str("</items></pivotField>");
    }
    x.push_str("</pivotFields>");
    x.push_str(&axis_fields("rowFields", &d.row_fields));
    let mut rows_xml = vec![];
    let mut last = vec![];
    for i in h..report.cells.len() - 1 {
        let path = if let Some(t) = report.drill_target(i, report.columns as usize - 1) {
            t.row_path
                .iter()
                .zip(&d.row_fields)
                .map(|(m, f)| {
                    indices[*f as usize]
                        .get(&key(m))
                        .copied()
                        .ok_or_else(|| bad("pivot item not in cache"))
                })
                .collect::<io::Result<Vec<_>>>()?
        } else {
            let depth = report.indent[i] as usize;
            let mut path = last[..last.len().min(depth)].to_vec();
            let field = *d
                .row_fields
                .get(depth)
                .ok_or_else(|| bad("invalid pivot indent"))?;
            let label = report.cells[i][0].to_string();
            let pos = members[field as usize]
                .iter()
                .position(|m| match m {
                    Member::Blank => label == "(空白)",
                    Member::Text(v) => v == &label,
                    Member::Number(v) => v.to_string() == label,
                    Member::Boolean(b) => b.to_string().eq_ignore_ascii_case(&label),
                    Member::Error(v) => v == &label,
                })
                .ok_or_else(|| bad("missing group item"))?;
            path.push(pos);
            path
        };
        let kind = if !compact && path.len() < d.row_fields.len() {
            "default"
        } else {
            ""
        };
        last = path.clone();
        rows_xml.push((path, kind));
    }
    rows_xml.push((vec![], "grand"));
    x.push_str(&axis_items("rowItems", &rows_xml));
    if let Some(col) = d.column_field {
        x.push_str(&axis_fields("colFields", &[col]));
        let mut cols = Vec::new();
        for i in labels..report.columns as usize - 1 {
            let m = report
                .drill_target(report.cells.len() - 1, i)
                .and_then(|t| t.column)
                .ok_or_else(|| bad("missing pivot column member"))?;
            cols.push((vec![indices[col as usize][&key(&m)]], ""));
        }
        cols.push((vec![], "grand"));
        x.push_str(&axis_items("colItems", &cols));
    } else {
        x.push_str("<colItems count=\"1\"><i/></colItems>")
    }
    let caption = d.caption.clone().unwrap_or_else(|| {
        format!(
            "{} - {}",
            summary(d.summary),
            headers[d.data_field as usize]
        )
    });
    x.push_str(&format!(r#"<dataFields count="1"><dataField name="{}" fld="{}" subtotal="{}"/></dataFields><pivotTableStyleInfo name="PivotStyleLight16" showRowHeaders="1" showColHeaders="1" showLastColumn="1"/></pivotTableDefinition>"#,esc(&caption),d.data_field,summary(d.summary)));
    write_part(parts, &table, &format!("{SS_MIME}.pivotTable+xml"), x)?;
    Ok(Written {
        headers,
        members: report.members,
        slicers: report.slicers,
    })
}
