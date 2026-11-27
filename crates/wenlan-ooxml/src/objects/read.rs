use super::*;
use crate::opc::Relation;

fn related<R: Read + Seek>(p: &Package<R>, src: &str, role: &str) -> Vec<Relation> {
    p.relationships(src)
        .iter()
        .filter(|r| !r.external && r.kind.rsplit('/').next() == Some(role))
        .cloned()
        .collect()
}
fn marker(n: &Node) -> io::Result<Marker> {
    let get = |k: &str| {
        let c = n.child(k).ok_or_else(|| bad("incomplete drawing marker"))?;
        val(&c.text)
    };
    let p = Marker {
        col: get("col")?,
        row: get("row")?,
        row_offset: get("rowOff")?,
        col_offset: get("colOff")?,
    };
    Address::new(p.row, p.col).map_err(bad)?;
    Ok(p)
}
fn parse_member(n: &Node) -> io::Result<Option<Member>> {
    Ok(Some(match n.tag.as_str() {
        "s" | "d" => Member::Text(n.req("v")?.into()),
        "n" => {
            let v: f64 = val(n.req("v")?)?;
            if !v.is_finite() {
                return Err(bad("invalid pivot number"));
            }
            Member::Number(v)
        }
        "m" => Member::Blank,
        "b" => Member::Boolean(matches!(n.req("v")?, "1" | "true")),
        "e" => Member::Error(n.req("v")?.into()),
        _ => return Ok(None),
    }))
}
struct Cache {
    headers: Vec<String>,
    members: Vec<Vec<Member>>,
    source: SheetId,
    area: Rect,
    records: u32,
    extension_id: Option<u32>,
}
/// Cache records may be the largest part of an XLSX. Retain field dictionaries, and validate or
/// visit one record at a time without allocating the rectangular cache in memory.
fn records(
    r: impl Read,
    fields: &[Vec<Member>],
    mut visit: impl FnMut(&[Member]) -> io::Result<()>,
) -> io::Result<u32> {
    let mut c = Cursor::with_namespaces(r, KNOWN);
    let root = c.root("pivotCacheRecords")?;
    let expected: Option<u32> = root.a("count").map(val).transpose()?;
    let mut count = 0u32;
    loop {
        match c.next()? {
            Token::Start(n) if n.tag == "r" => {
                count = count
                    .checked_add(1)
                    .ok_or_else(|| bad("pivot cache record overflow"))?;
                if u64::from(count) * fields.len() as u64 > MAX_CACHE_VALUES {
                    return Err(bad("pivot cache exceeds decoded value limit"));
                }
                let mut row = Vec::with_capacity(fields.len().min(64));
                loop {
                    match c.next()? {
                        Token::Start(n) => {
                            let f = fields
                                .get(row.len())
                                .ok_or_else(|| bad("too many pivot cache fields"))?;
                            let v = if n.tag == "x" {
                                let i: usize = val(n.req("v")?)?;
                                f.get(i)
                                    .cloned()
                                    .ok_or_else(|| bad("invalid pivot cache index"))?
                            } else {
                                parse_member(&n)?
                                    .ok_or_else(|| bad("unsupported cache record item"))?
                            };
                            row.push(v);
                            c.skip()?;
                        }
                        Token::End(k) if k == "r" => break,
                        Token::Text(t) if t.trim().is_empty() => (),
                        _ => return Err(bad("malformed pivot record")),
                    }
                }
                if row.len() != fields.len() {
                    return Err(bad("pivot cache field count mismatch"));
                }
                visit(&row)?;
            }
            Token::End(k) if k == "pivotCacheRecords" => break,
            Token::Start(n) if n.tag == "extLst" => c.skip()?,
            Token::Text(t) if t.trim().is_empty() => (),
            _ => return Err(bad("malformed pivot record sequence")),
        }
    }
    if expected.is_some_and(|n| n != count) {
        return Err(bad("pivot record count mismatch"));
    }
    Ok(count)
}
fn cache<R: Read + Seek>(
    p: &mut Package<R>,
    path: &str,
    sheets: &[Worksheet],
) -> io::Result<Option<Cache>> {
    let n = doc(p.xml_part(path)?, "pivotCacheDefinition")?;
    let Some(src) = n
        .child("cacheSource")
        .and_then(|s| s.child("worksheetSource"))
    else {
        return Ok(None);
    };
    let (Some(area), Some(name)) = (src.a("ref"), src.a("sheet")) else {
        return Ok(None);
    };
    let source = sheets
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| bad("pivot source sheet missing"))?;
    let area = rect(area)?;
    let f = n
        .child("cacheFields")
        .ok_or_else(|| bad("pivot cache missing fields"))?;
    let mut headers = vec![];
    let mut members = vec![];
    for el in f.all("cacheField") {
        if el.a("formula").is_some() || el.child("fieldGroup").is_some() {
            return Ok(None);
        }
        headers.push(el.req("name")?.to_string());
        let mut items = vec![];
        if let Some(list) = el.child("sharedItems") {
            for child in &list.children {
                let Some(v) = parse_member(child)? else {
                    return Ok(None);
                };
                items.push(v)
            }
        }
        members.push(items);
    }
    if headers.len() != (area.right - area.left + 1) as usize {
        return Err(bad("cache dimensions differ from source"));
    }
    let mut count = 0;
    let links = related(p, path, "pivotCacheRecords");
    if let Some(link) = links.first() {
        count = records(p.xml_part(&link.target)?, &members, |_| Ok(()))?;
        if n.a("recordCount")
            .map(val::<u32>)
            .transpose()?
            .is_some_and(|v| v != count)
        {
            return Err(bad("cache definition/records disagree"));
        }
    }
    let extension_id = descendants(&n, "pivotCacheDefinition")
        .into_iter()
        .find_map(|q| q.a("pivotCacheId"))
        .map(val)
        .transpose()?;
    Ok(Some(Cache {
        headers,
        members,
        source: source.id,
        area,
        records: count,
        extension_id,
    }))
}
fn fields(n: &Node, section: &str) -> io::Result<Vec<u32>> {
    n.child(section)
        .into_iter()
        .flat_map(|n| n.all("field"))
        .map(|x| val(x.req("x")?))
        .collect()
}
fn table(n: Node, cache: &Cache, owner: SheetId) -> io::Result<Option<PivotTable>> {
    if n.child("pageFields").is_some() || n.child("filters").is_some() {
        return Ok(None);
    }
    let location = n
        .child("location")
        .ok_or_else(|| bad("pivot missing location"))?;
    let rows = fields(&n, "rowFields")?;
    let cols = fields(&n, "colFields")?;
    let data: Vec<_> = n
        .child("dataFields")
        .into_iter()
        .flat_map(|n| n.all("dataField"))
        .collect();
    if rows.is_empty() || cols.len() > 1 || data.len() != 1 {
        return Ok(None);
    }
    if data[0].a("showDataAs").is_some_and(|s| s != "normal") {
        return Ok(None);
    }
    let summary = match data[0].a("subtotal").unwrap_or("sum") {
        "sum" => Summary::Sum,
        "average" => Summary::Average,
        "count" => Summary::Count,
        "min" => Summary::Min,
        "max" => Summary::Max,
        _ => return Ok(None),
    };
    let data_field = val(data[0].req("fld")?)?;
    if rows
        .iter()
        .chain(&cols)
        .chain([&data_field])
        .any(|f| *f as usize >= cache.headers.len())
    {
        return Err(bad("pivot field outside cache"));
    }
    let mut def = Pivot::new(cache.source, cache.area, rows, data_field, summary);
    def.column_field = cols.first().copied();
    def.caption = data[0].a("name").map(str::to_string);
    def.layout = if matches!(n.a("compact"), Some("0" | "false")) {
        Layout::Tabular
    } else {
        Layout::Compact
    };
    let mut subtotal = vec![];
    if let Some(f) = n.child("pivotFields") {
        for (i, field) in f.all("pivotField").enumerate() {
            if i >= cache.members.len() {
                return Err(bad("excess pivot field"));
            }
            if !matches!(field.a("defaultSubtotal"), Some("0" | "false"))
                && def.row_fields.contains(&(i as u32))
            {
                subtotal.push(i as u32)
            }
            if let Some(items) = field.child("items") {
                let mut order = vec![];
                for index in items.all("item").filter_map(|v| v.a("x")) {
                    let j: usize = val(index)?;
                    let m = cache.members[i]
                        .get(j)
                        .ok_or_else(|| bad("pivot field member out of bounds"))?;
                    order.push(m.clone());
                }
                if def.row_fields.contains(&(i as u32)) || def.column_field == Some(i as u32) {
                    def.manual_order.insert(i as u32, order);
                }
            }
        }
    }
    def.subtotal_fields = Some(subtotal);
    Ok(Some(PivotTable {
        sheet: owner,
        name: n.req("name")?.into(),
        range: rect(location.req("ref")?)?,
        definition: def,
        slicer_views: vec![],
        cached_records: cache.records,
    }))
}
struct FilterCache {
    field: String,
    reports: Vec<String>,
    extension_id: u32,
    selected: Vec<(usize, bool)>,
}
pub(super) fn objects<R: Read + Seek>(
    p: &mut Package<R>,
    book: &str,
    sheets: &[Worksheet],
) -> io::Result<Objects> {
    let mut objects = Objects::default();
    let mut filter_caches = BTreeMap::new();
    for rel in related(p, book, "slicerCache") {
        let n = doc(p.xml_part(&rel.target)?, "slicerCacheDefinition")?;
        let Some(t) = n.child("data").and_then(|d| d.child("tabular")) else {
            objects.unsupported.push(rel.target);
            continue;
        };
        let reports = n
            .child("pivotTables")
            .into_iter()
            .flat_map(|s| s.all("pivotTable"))
            .map(|el| Ok(el.req("name")?.to_owned()))
            .collect::<io::Result<Vec<_>>>()?;
        let selected = t
            .child("items")
            .into_iter()
            .flat_map(|s| s.all("i"))
            .map(|el| Ok((val(el.req("x")?)?, matches!(el.a("s"), Some("1" | "true")))))
            .collect::<io::Result<Vec<_>>>()?;
        let id = val(t.req("pivotCacheId")?)?;
        if filter_caches
            .insert(
                n.req("name")?.to_owned(),
                FilterCache {
                    field: n.req("sourceName")?.into(),
                    reports,
                    extension_id: id,
                    selected,
                },
            )
            .is_some()
        {
            return Err(bad("duplicate slicer cache name"));
        }
    }
    let mut caches: BTreeMap<String, Cache> = BTreeMap::new();
    let mut bound = BTreeMap::new();
    let mut views = vec![];
    for ws in sheets {
        let mut places = BTreeMap::new();
        for dr in related(p, &ws.part, "drawing") {
            let drawing = doc(p.xml_part(&dr.target)?, "wsDr")?;
            for el in &drawing.children {
                let anchor = match (
                    el.child("from"),
                    el.child("to"),
                    el.child("pos"),
                    el.child("ext"),
                ) {
                    (Some(f), Some(t), _, _) => Anchor::TwoCell {
                        from: marker(f)?,
                        to: marker(t)?,
                    },
                    (Some(f), _, _, Some(sz)) => Anchor::OneCell {
                        from: marker(f)?,
                        width: val(sz.req("cx")?)?,
                        height: val(sz.req("cy")?)?,
                    },
                    (_, _, Some(pt), Some(sz)) => Anchor::Absolute {
                        x: val(pt.req("x")?)?,
                        y: val(pt.req("y")?)?,
                        width: val(sz.req("cx")?)?,
                        height: val(sz.req("cy")?)?,
                    },
                    _ => {
                        objects.unsupported.push(dr.target.clone());
                        continue;
                    }
                };
                if let Some(c) = descendants(el, "chart").first() {
                    let Some(rel) = related(p, &dr.target, "chart")
                        .into_iter()
                        .find(|r| Some(r.id.as_str()) == c.a("r:id"))
                    else {
                        return Err(bad("missing chart relationship"));
                    };
                    let n = doc(p.xml_part(&rel.target)?, "chartSpace")?;
                    if let Some(chart) = chart::parse(n, ws.id, anchor)? {
                        objects.charts.push(chart)
                    } else {
                        objects.unsupported.push(rel.target)
                    }
                } else if let Some(s) = descendants(el, "slicer").first() {
                    places.insert(s.req("name")?.to_string(), anchor);
                } else {
                    objects.unsupported.push(dr.target.clone())
                }
            }
        }
        for rel in related(p, &ws.part, "pivotTable") {
            let Some(cache_part) = related(p, &rel.target, "pivotCacheDefinition")
                .first()
                .map(|r| r.target.clone())
            else {
                return Err(bad("pivot missing cache relationship"));
            };
            if !caches.contains_key(&cache_part) {
                if let Some(data) = cache(p, &cache_part, sheets)? {
                    caches.insert(cache_part.clone(), data);
                } else {
                    objects.unsupported.push(rel.target);
                    continue;
                }
            }
            let n = doc(p.xml_part(&rel.target)?, "pivotTableDefinition")?;
            if let Some(pt) = table(n, &caches[&cache_part], ws.id)? {
                if bound
                    .insert(pt.name.clone(), (objects.pivots.len(), cache_part))
                    .is_some()
                {
                    return Err(bad("duplicate pivot name"));
                }
                objects.pivots.push(pt)
            } else {
                objects.unsupported.push(rel.target)
            }
        }
        for rel in related(p, &ws.part, "slicer") {
            let root = doc(p.xml_part(&rel.target)?, "slicers")?;
            for n in root.all("slicer") {
                let name = n.req("name")?.to_string();
                let Some(anchor) = places.remove(&name) else {
                    objects.unsupported.push(rel.target.clone());
                    continue;
                };
                views.push((
                    ws.id,
                    SlicerView {
                        field: 0,
                        name,
                        cache_name: n.req("cache")?.into(),
                        caption: n.a("caption").unwrap_or("").into(),
                        style: n.a("style").map(str::to_owned),
                        columns: n.a("columnCount").map(val).transpose()?.unwrap_or(1),
                        row_height: n.a("rowHeight").map(val).transpose()?.unwrap_or(209550),
                        anchor,
                    },
                ));
            }
        }
    }
    for (owner, mut view) in views {
        let Some(f) = filter_caches.get(&view.cache_name) else {
            return Err(bad("missing slicer cache"));
        };
        if f.reports.len() != 1 {
            objects.unsupported.push(view.cache_name);
            continue;
        }
        let Some((idx, part)) = bound.get(&f.reports[0]) else {
            objects.unsupported.push(view.cache_name);
            continue;
        };
        let c = &caches[part];
        let pt = &mut objects.pivots[*idx];
        if owner != pt.sheet || c.extension_id != Some(f.extension_id) {
            objects.unsupported.push(view.cache_name);
            continue;
        }
        let field = c
            .headers
            .iter()
            .position(|h| h == &f.field)
            .ok_or_else(|| bad("missing slicer source field"))?;
        view.field = field as u32;
        let members = &c.members[field];
        let mut values = vec![];
        let mut seen = BTreeSet::new();
        for (i, selected) in &f.selected {
            let v = members
                .get(*i)
                .ok_or_else(|| bad("slicer member index out of range"))?;
            if !seen.insert(i) {
                return Err(bad("duplicate slicer member"));
            }
            if *selected {
                values.push(v.clone())
            }
        }
        if seen.len() != members.len() {
            return Err(bad("incomplete slicer membership"));
        }
        if values.is_empty() && !members.is_empty() {
            objects.unsupported.push(view.cache_name);
            continue;
        }
        pt.definition.slicers.push(Slicer {
            field: field as u32,
            selected: if values.len() == members.len() {
                None
            } else {
                Some(values)
            },
        });
        pt.slicer_views.push(view);
    }
    // A loose slicer cache is enough to put an older or third-party workbook
    // on the preservation path, even when a producer omitted its relationship.
    let linked: BTreeSet<_> = related(p, book, "slicerCache")
        .into_iter()
        .map(|r| r.target.to_lowercase())
        .collect();
    for name in p.names() {
        let path = name.to_lowercase();
        if (path.starts_with("xl/slicercaches/")
            && path.ends_with(".xml")
            && !linked.contains(&path))
            || path.starts_with("xl/timelinecaches/")
            || path.starts_with("xl/timelines/")
        {
            objects.unsupported.push(name.to_owned());
        }
    }
    Ok(objects)
}
