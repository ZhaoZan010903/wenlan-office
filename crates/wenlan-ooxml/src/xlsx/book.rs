use super::*;
#[path = "dynamic.rs"]
pub(super) mod dynamic;
const BOOK: &str = "xl/workbook.xml";
const STYLES: &str = "xl/styles.xml";
fn relationship<R: Read + Seek>(pkg: &Package<R>, source: &str, kind: &str) -> Option<String> {
    pkg.relationships(source)
        .iter()
        .find(|r| !r.external && r.kind.rsplit('/').next() == Some(kind))
        .map(|r| r.target.clone())
}
impl Worksheet {
    pub fn copy_as(&self, id: SheetId, name: String, part: String) -> Self {
        let mut copy = self.clone();
        copy.source_number = None;
        copy.source_relation = None;
        copy.id = id;
        copy.name = name;
        copy.part = part;
        copy
    }
}
fn targets(expr: &str) -> Vec<&str> {
    let mut result = vec![];
    let mut start = 0;
    let mut quote = false;
    for (i, c) in expr.char_indices() {
        match c {
            '\'' => quote = !quote,
            ',' if !quote => {
                result.push(&expr[start..i]);
                start = i + 1
            }
            _ => (),
        }
    }
    result.push(&expr[start..]);
    result
}
fn col(s: &str) -> io::Result<u32> {
    coord(&(s.to_owned() + "1")).map(|(_, c)| c)
}
fn names(n: &Node, ss: &mut [Worksheet]) -> io::Result<()> {
    for d in n.all("definedName") {
        let Some(k) = d.a("localSheetId") else {
            continue;
        };
        let s = ss
            .get_mut(val::<usize>(k)?)
            .ok_or_else(|| bad("bad local definedName sheet"))?;
        let key = d.req("name")?;
        for t in targets(&d.text) {
            let Some((_, tail)) = t.rsplit_once('!') else {
                continue;
            };
            let tail = tail.replace('$', "");
            match key {
                "_xlnm.Print_Area" => {
                    if tail != "#REF!" {
                        s.print.areas.push(rect(&tail)?)
                    }
                }
                "_xlnm.Print_Titles" => {
                    let Some((a, b)) = tail.split_once(':') else {
                        continue;
                    };
                    if a.bytes().all(|b| b.is_ascii_digit()) {
                        let a: u32 = val(a)?;
                        let b: u32 = val(b)?;
                        if a == 0 || a > b || b > 1_048_576 {
                            return Err(bad("invalid print title rows"));
                        }
                        s.print.repeat_rows = Some((a - 1, b - 1));
                    } else {
                        s.print.repeat_columns = Some((col(a)?, col(b)?))
                    }
                }
                _ => (),
            }
        }
    }
    Ok(())
}
pub(super) fn read<R: Read + Seek>(
    pkg: &mut Package<R>,
    binding: Option<FileId>,
) -> io::Result<Spreadsheet> {
    let book = relationship(pkg, "", "officeDocument")
        .ok_or_else(|| bad("package has no workbook relationship"))?;
    let root = doc(pkg.xml_part(&book)?, "workbook")?;
    let date1904 = root
        .child("workbookPr")
        .is_some_and(|n| yes(n.a("date1904")));
    let iteration = match root.child("calcPr").filter(|pr| yes(pr.a("iterate"))) {
        Some(pr) => {
            let passes = val(pr.a("iterateCount").unwrap_or("100"))?;
            let delta = val::<f64>(pr.a("iterateDelta").unwrap_or("0.001"))?;
            if !(1..=100_000).contains(&passes) || !delta.is_finite() || delta <= 0. {
                return Err(bad("iteration limits outside calculation budget"));
            }
            Some((passes, delta))
        }
        None => None,
    };
    let mut defined_names = Vec::new();
    let mut palette = styles::Palette::default();
    if let Some(part) = relationship(pkg, &book, "theme") {
        palette.load(pkg.xml_part(&part)?)?;
    }
    let (style_set, differential_styles) = if let Some(p) = relationship(pkg, &book, "styles") {
        styles::read(pkg.xml_part(&p)?, &mut palette)?
    } else {
        (vec![Xf::default()], vec![])
    };
    let mut strings = if let Some(p) = relationship(pkg, &book, "sharedStrings") {
        sheet::strings(pkg.xml_part(&p)?)?
    } else {
        strings::Strings::default()
    };
    let mut ss = vec![];
    let mut copies = vec![];
    let mut used = BTreeSet::new();
    let mut sheet_names = BTreeSet::new();
    let mut numbers = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for n in root
        .child("sheets")
        .ok_or_else(|| bad("missing sheets table"))?
        .all("sheet")
    {
        let rid = n.req("r:id")?;
        let rel = pkg
            .relationships(&book)
            .iter()
            .find(|r| r.id == rid && !r.external && r.kind.ends_with("/worksheet"))
            .ok_or_else(|| bad("missing or unsupported worksheet relationship"))?;
        let part = rel.target.clone();
        if !paths.insert(part.clone()) {
            return Err(bad("duplicate worksheet part"));
        }
        let name = n.req("name")?;
        if name.trim().is_empty()
            || name.encode_utf16().count() > 31
            || name
                .chars()
                .any(|c| c.is_control() || "[]:*?/\\".contains(c))
            || name.starts_with('\'')
            || name.ends_with('\'')
        {
            return Err(bad("invalid worksheet name"));
        }
        let number: u32 = val(n.req("sheetId")?)?;
        if number == 0 || !numbers.insert(number) {
            return Err(bad("invalid or duplicate sheetId"));
        }
        if !sheet_names.insert(name.to_lowercase()) {
            return Err(bad("duplicate sheet name within workbook"));
        }
        let id = if let Some(id) = n.a("wl:id") {
            u128::from_str_radix(id, 16).map_err(bad)?
        } else {
            let sid: u32 = val(n.req("sheetId")?)?;
            if let Some(id) = binding {
                stable(
                    b"wenlan.ooxml.bound.sheet.v1",
                    &id.to_bytes(),
                    &sid.to_be_bytes(),
                )
            } else {
                stable(
                    b"wenlan.ooxml.source.sheet.v1",
                    &pkg.digest(),
                    &sid.to_be_bytes(),
                )
            }
        };
        if !used.insert(id) {
            return Err(bad("duplicate stable sheet identity"));
        }
        let mut s = Worksheet::new(SheetId::from_u128(id).map_err(bad)?, name, part.clone());
        s.source_number = Some(number);
        s.source_relation = Some(rid.to_owned());
        copies.push(sheet::read(
            pkg.xml_part(&part)?,
            &mut s,
            &mut strings,
            style_set.len(),
            &palette,
        )?);
        if let Some(p) = relationship(pkg, &part, "comments") {
            comments::read(pkg.xml_part(&p)?, &mut s)?
        }
        sheet::read_relations(pkg, &mut s)?;
        ss.push(s)
    }
    if ss.is_empty() {
        return Err(bad("workbook has no worksheets"));
    }
    if let Some(d) = root.child("definedNames") {
        names(d, &mut ss)?;
        for item in d.all("definedName") {
            let name = item.req("name")?;
            if !name.starts_with("_xlnm.") {
                let scope = item
                    .a("localSheetId")
                    .map(|v| {
                        val::<usize>(v).and_then(|i| {
                            ss.get(i)
                                .map(|s| s.id)
                                .ok_or_else(|| bad("invalid named range scope"))
                        })
                    })
                    .transpose()?;
                defined_names.push((scope, name.to_string(), item.text.clone()));
            }
        }
    }
    let active = val(root
        .child("bookViews")
        .and_then(|v| v.child("workbookView"))
        .and_then(|v| v.a("activeTab"))
        .unwrap_or("0"))?;
    if active >= ss.len() {
        return Err(bad("active tab out of bounds"));
    }
    let mut result = Spreadsheet {
        theme_colors: relationship(pkg, &book, "theme")
            .map(|_| Spreadsheet::theme_slots(pkg))
            .transpose()?,
        date1904,
        iteration,
        defined_names,
        sheets: ss,
        active,
        styles: style_set,
        differential_styles,
        objects: Objects::default(),
        original: Some(pkg.digest()),
        binding,
        restricted: pkg.is_signed()
            || pkg
                .content_type(&book)
                .is_some_and(|t| t.contains("macroEnabled"))
            || pkg
                .relationships(&book)
                .iter()
                .any(|r| r.kind.to_ascii_lowercase().ends_with("/vbaproject"))
            || pkg
                .names()
                .any(|n| n.to_ascii_lowercase().ends_with("vbaproject.bin")),
    };
    if copies.iter().any(|list| !list.is_empty()) {
        let calc = FormulaBook::from_excel_model(&result.model()?).map_err(bad)?;
        for (s, followers) in result.sheets.iter_mut().zip(copies) {
            for (base, target) in followers {
                let Some(CellInput::Formula(f)) =
                    calc.copy_formula(s.id, base, target).map_err(bad)?
                else {
                    return Err(bad("invalid shared formula master"));
                };
                s.cells
                    .get_mut(&target)
                    .expect("parsed shared formula cell")
                    .formula = Some(f);
            }
        }
    }
    result.objects = Objects::read(pkg, &book, &result.sheets)?;
    Ok(result)
}
fn abs(r: u32, c: u32) -> io::Result<String> {
    let a = address(r, c)?;
    let i = a
        .find(|c: char| c.is_ascii_digit())
        .ok_or_else(|| bad("invalid reference"))?;
    Ok(format!("${}${}", &a[..i], &a[i..]))
}
fn defined(ss: &[Worksheet]) -> io::Result<String> {
    let mut x = String::new();
    for (i, s) in ss.iter().enumerate() {
        let q = esc(&format!("'{}'!", s.name.replace('\'', "''")));
        let defs = |n: &str, v: &str| {
            format!("<definedName name=\"{n}\" localSheetId=\"{i}\">{v}</definedName>")
        };
        if !s.print.areas.is_empty() {
            let mut a = vec![];
            for b in &s.print.areas {
                a.push(format!(
                    "{q}{}:{}",
                    abs(b.top, b.left)?,
                    abs(b.bottom, b.right)?
                ))
            }
            x += &defs("_xlnm.Print_Area", &a.join(","))
        }
        let mut a = vec![];
        if let Some((u, v)) = s.print.repeat_rows {
            a.push(format!("{q}${}:${}", u + 1, v + 1))
        }
        if let Some((u, v)) = s.print.repeat_columns {
            let a1 = address(0, u)?;
            let b1 = address(0, v)?;
            a.push(format!(
                "{q}${}:${}",
                a1.trim_end_matches('1'),
                b1.trim_end_matches('1')
            ))
        }
        if !a.is_empty() {
            x += &defs("_xlnm.Print_Titles", &a.join(","))
        }
    }
    Ok(x)
}
pub(super) fn write(b: &Spreadsheet, out: impl Write) -> io::Result<()> {
    use wenlan_model::Validate;
    if b.active >= b.sheets.len() {
        return Err(bad("invalid active worksheet"));
    }
    let mut p = Parts::default();
    if b.sheets.iter().any(|s| {
        s.cells
            .values()
            .filter_map(|c| c.formula.as_deref())
            .any(|f| dynamic::formula(f).is_some())
    }) {
        dynamic::add_metadata(&mut p)?;
    }
    p.rel("", "rIdMain", &format!("{REL}/officeDocument"), BOOK)?;
    p.content_type(
        BOOK,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
    )?;
    p.content_type(
        STYLES,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
    )?;
    p.rel(BOOK, "rIdStyles", &format!("{REL}/styles"), STYLES)?;
    p.put(STYLES, styles::write(&b.styles, &b.differential_styles)?)?;
    if let Some(colors) = b.theme_colors {
        styles::write_theme(&mut p, colors)?;
    }
    let mut set = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let markup = b.objects.write(&mut p, BOOK, &b.sheets)?;
    let properties = if b.date1904 {
        r#"<workbookPr date1904="1"/>"#
    } else {
        ""
    };
    let mut x = format!(
        "{HEADER}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{REL}\" xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:wl=\"{WL}\" mc:Ignorable=\"wl\">{properties}<bookViews><workbookView activeTab=\"{}\"/></bookViews><sheets>",
        b.active
    );
    let mut reserved: BTreeSet<u32> = b.sheets.iter().filter_map(|s| s.source_number).collect();
    let mut relations: BTreeSet<String> = b
        .sheets
        .iter()
        .filter_map(|s| s.source_relation.clone())
        .collect();
    let mut serial = 1u32;
    let mut next_rel = 1u32;
    for (k, s) in b.sheets.iter().enumerate() {
        let i = k + 1;
        if !set.insert(s.id) || !names.insert(s.name.to_lowercase()) || !paths.insert(&s.part) {
            return Err(bad("duplicate worksheet id, name, or URI"));
        }
        let test_id = |n| AxisRunId::from_u128(s.id.get().wrapping_add(n).max(1)).map_err(bad);
        Sheet::new(s.id, s.name.clone(), test_id(1)?, test_id(2)?)
            .map_err(bad)?
            .validate()
            .map_err(bad)?;
        if s.cells.values().any(|c| c.style >= b.styles.len())
            || s.conditions
                .iter()
                .any(|c| c.dxf.is_some_and(|i| i >= b.differential_styles.len()))
        {
            return Err(bad("invalid authored style reference"));
        }
        let sid = match s.source_number {
            Some(v) => v,
            None => {
                while reserved.contains(&serial) {
                    serial += 1
                }
                reserved.insert(serial);
                serial
            }
        };
        let id = match s.source_relation.as_ref() {
            Some(v) => v.clone(),
            None => loop {
                let id = format!("rIdSheet{next_rel}");
                next_rel += 1;
                if relations.insert(id.clone()) {
                    break id;
                }
            },
        };
        p.rel(BOOK, &id, &format!("{REL}/worksheet"), &s.part)?;
        p.content_type(
            &s.part,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
        )?;
        x += &format!(
            "<sheet name=\"{}\" sheetId=\"{sid}\" r:id=\"{}\" wl:id=\"{}\"/>",
            esc(&s.name),
            esc(&id),
            s.id
        );
        comments::write(&mut p, s, i)?;
        sheet::write_relations(&mut p, s)?;
        p.stream(&s.part, |w| {
            sheet::write(
                w,
                s,
                markup.sheets.get(&s.part).map_or("", String::as_str),
                markup
                    .sheet_extensions
                    .get(&s.part)
                    .map_or("", String::as_str),
            )
        })?
    }
    x += "</sheets>";
    let mut d = defined(&b.sheets)? + &markup.defined_names;
    let mut seen = BTreeSet::new();
    for (scope, name, text) in &b.defined_names {
        if name.is_empty() || !seen.insert((*scope, name.to_lowercase())) {
            return Err(bad("empty or duplicate defined name"));
        }
        // Slicer cache aliases are emitted alongside the native slicer parts.
        let escaped = esc(name);
        if scope.is_none()
            && text == "#N/A"
            && markup
                .defined_names
                .contains(&format!(r#"name="{escaped}""#))
        {
            continue;
        }
        let local = match scope {
            Some(id) => {
                let Some(i) = b.sheets.iter().position(|s| s.id == *id) else {
                    continue;
                };
                format!(r#" localSheetId="{i}""#)
            }
            None => String::new(),
        };
        d += &format!(
            r#"<definedName name="{escaped}"{local}>{}</definedName>"#,
            esc(text)
        );
    }
    if !d.is_empty() {
        x += &format!("<definedNames>{d}</definedNames>")
    }
    if let Some((count, delta)) = b.iteration {
        if !(1..=100_000).contains(&count) || !delta.is_finite() || delta <= 0. {
            return Err(bad("invalid iteration settings"));
        }
        x += &format!(
            r#"<calcPr calcId="191029" fullCalcOnLoad="1" iterate="1" iterateCount="{count}" iterateDelta="{delta}"/>"#
        );
    } else {
        x += r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#;
    }
    x += &markup.workbook;
    x += "</workbook>";
    p.put(BOOK, x.into_bytes())?;
    p.finish(out)
}
