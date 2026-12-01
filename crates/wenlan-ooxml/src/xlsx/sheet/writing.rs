use super::*;
fn attrs(a: &[(&str, Option<String>)]) -> String {
    let mut out = String::new();
    for (name, value) in a {
        if let Some(v) = value {
            out += &format!(" {name}=\"{}\"", esc(v))
        }
    }
    out
}
fn sqref(rs: &[Rect]) -> io::Result<String> {
    Ok(rs
        .iter()
        .map(|&r| reference(r))
        .collect::<io::Result<Vec<_>>>()?
        .join(" "))
}
fn emit_cell(w: &mut dyn Write, r: u32, c: u32, v: &Cell) -> io::Result<()> {
    let id = address(r, c)?;
    let typ = match &v.value {
        Scalar::Text(_) if v.formula.is_some() => "str",
        Scalar::Text(_) => "inlineStr",
        Scalar::Boolean(_) => "b",
        Scalar::Error(_) => "e",
        _ => "n",
    };
    let array = v
        .formula
        .as_deref()
        .and_then(super::super::book::dynamic::formula);
    let meta = if array.is_some() { r#" cm="1""# } else { "" };
    write!(w, "<c r=\"{id}\" s=\"{}\" t=\"{typ}\"{meta}>", v.style)?;
    if let Some(f) = array.as_ref().or(v.formula.as_ref()) {
        let formula = esc(f
            .strip_prefix('=')
            .ok_or_else(|| bad("formula requires ="))?);
        if array.is_some() {
            write!(w, r#"<f t="array" ref="{id}">{formula}</f>"#)?
        } else {
            write!(w, "<f>{formula}</f>")?
        }
    }
    match &v.value {
        Scalar::Text(s) if v.formula.is_none() => {
            write!(w, "<is><t xml:space=\"preserve\">{}</t></is>", esc(s))?
        }
        Scalar::Text(s) => write!(w, "<v>{}</v>", esc(s))?,
        Scalar::Boolean(b) => write!(w, "<v>{}</v>", u8::from(*b))?,
        Scalar::Number(n) if n.is_finite() => write!(w, "<v>{n}</v>")?,
        Scalar::Number(_) => return Err(bad("non-finite cell")),
        Scalar::Error(e) => write!(w, "<v>{e}</v>")?,
        Scalar::Blank => (),
    }
    w.write_all(b"</c>")
}
pub(in crate::xlsx) fn write(
    w: &mut dyn Write,
    s: &Worksheet,
    drawing: &str,
    extensions: &str,
) -> io::Result<()> {
    write!(w, "{HEADER}<worksheet xmlns=\"{MAIN}\" xmlns:r=\"{REL}\">")?;
    if matches!(s.print.scale, Scale::Fit { .. }) {
        write!(w, "<sheetPr><pageSetUpPr fitToPage=\"1\"/></sheetPr>")?
    }
    let dim = s
        .cells
        .keys()
        .copied()
        .fold(None, |a: Option<Rect>, (r, c)| {
            Some(match a {
                None => Rect {
                    top: r,
                    bottom: r,
                    left: c,
                    right: c,
                },
                Some(a) => Rect {
                    top: a.top.min(r),
                    bottom: a.bottom.max(r),
                    left: a.left.min(c),
                    right: a.right.max(c),
                },
            })
        });
    if let Some(a) = dim {
        write!(w, "<dimension ref=\"{}\"/>", reference(a)?)?
    }
    write!(w, "<sheetViews><sheetView workbookViewId=\"0\">")?;
    if let Some(p) = &s.pane {
        let top = p.top_left.clone().unwrap_or(address(p.rows, p.columns)?);
        let active = match (p.rows > 0, p.columns > 0) {
            (true, true) => "bottomRight",
            (true, false) => "bottomLeft",
            _ => "topRight",
        };
        write!(
            w,
            "<pane xSplit=\"{}\" ySplit=\"{}\" topLeftCell=\"{}\" activePane=\"{active}\" state=\"frozen\"/>",
            p.columns,
            p.rows,
            esc(&top)
        )?
    }
    write!(
        w,
        "</sheetView></sheetViews><sheetFormatPr defaultRowHeight=\"{}\"{}/>",
        s.default_row_height.unwrap_or(15.),
        attrs(&[(
            "defaultColWidth",
            s.default_column_width.map(|n| n.to_string())
        )])
    )?;
    if !s.columns.is_empty() {
        write!(w, "<cols>")?;
        for c in &s.columns {
            if c.first > c.last || c.last >= MAX_COLUMNS {
                return Err(bad("invalid authored column span"));
            }
            write!(
                w,
                "<col min=\"{}\" max=\"{}\"{} hidden=\"{}\"/>",
                c.first + 1,
                c.last + 1,
                attrs(&[
                    ("width", c.width.map(|t| t.to_string())),
                    ("customWidth", c.width.map(|_| "1".into())),
                    ("style", c.style.map(|v| v.to_string()))
                ]),
                u8::from(c.hidden)
            )?
        }
        write!(w, "</cols>")?
    }
    write!(w, "<sheetData>")?;
    let mut cells = s.cells.iter().peekable();
    let mut rows = s.rows.iter().peekable();
    while cells.peek().is_some() || rows.peek().is_some() {
        let r = cells
            .peek()
            .map(|(p, _)| p.0)
            .unwrap_or(u32::MAX)
            .min(rows.peek().map(|(r, _)| **r).unwrap_or(u32::MAX));
        if r >= MAX_ROWS {
            return Err(bad("invalid authored row"));
        }
        write!(w, "<row r=\"{}\"", r + 1)?;
        if rows.peek().is_some_and(|(k, _)| **k == r) {
            let (_, v) = rows.next().expect("inspected row");
            write!(
                w,
                "{} hidden=\"{}\"",
                attrs(&[
                    ("ht", v.height.map(|n| n.to_string())),
                    ("customHeight", v.height.map(|_| "1".into())),
                    ("s", v.style.map(|n| n.to_string())),
                    ("customFormat", v.style.map(|_| "1".into()))
                ]),
                u8::from(v.hidden)
            )?
        }
        write!(w, ">")?;
        while cells.peek().is_some_and(|(k, _)| k.0 == r) {
            let (&(r, c), v) = cells.next().expect("inspected cell");
            emit_cell(w, r, c, v)?
        }
        write!(w, "</row>")?
    }
    write!(w, "</sheetData>")?;
    s.protection.write(w)?;
    if let Some(f) = &s.filter {
        write!(w, "<autoFilter ref=\"{}\">", reference(f.area)?)?;
        let keys = f.values.keys().chain(&f.blanks).collect::<BTreeSet<_>>();
        for k in keys {
            write!(
                w,
                "<filterColumn colId=\"{k}\"><filters blank=\"{}\">",
                u8::from(f.blanks.contains(k))
            )?;
            for v in f.values.get(k).into_iter().flatten() {
                write!(w, "<filter val=\"{}\"/>", esc(v))?
            }
            write!(w, "</filters></filterColumn>")?
        }
        write!(w, "</autoFilter>")?
    }
    if !s.merges.is_empty() {
        write!(w, "<mergeCells count=\"{}\">", s.merges.len())?;
        for &a in &s.merges {
            write!(w, "<mergeCell ref=\"{}\"/>", reference(a)?)?
        }
        write!(w, "</mergeCells>")?
    }
    for c in &s.conditions {
        write!(
            w,
            "<conditionalFormatting sqref=\"{}\"><cfRule type=\"{}\" priority=\"{}\"{} stopIfTrue=\"{}\">",
            sqref(&c.ranges)?,
            esc(&c.kind),
            c.priority,
            attrs(&[
                ("operator", c.operator.clone()),
                ("dxfId", c.dxf.map(|n| n.to_string()))
            ]),
            u8::from(c.stop_if_true)
        )?;
        if let Some(scale) = s.color_scales.get(&c.priority) {
            scales::write(w, scale)?;
        }
        for f in &c.formulas {
            write!(w, "<formula>{}</formula>", esc(f))?
        }
        write!(w, "</cfRule></conditionalFormatting>")?
    }
    if !s.validations.is_empty() {
        write!(w, "<dataValidations count=\"{}\">", s.validations.len())?;
        for v in &s.validations {
            let key = sqref(&v.ranges)?;
            write!(
                w,
                "<dataValidation type=\"{}\" allowBlank=\"{}\" sqref=\"{}\"{}>",
                esc(&v.kind),
                u8::from(v.allow_blank),
                key,
                attrs(&[
                    ("operator", v.operator.clone()),
                    (
                        "showErrorMessage",
                        s.validation_stops.contains(&key).then(|| "1".into())
                    ),
                    (
                        "showInputMessage",
                        s.validation_prompts.contains_key(&key).then(|| "1".into())
                    ),
                    ("prompt", s.validation_prompts.get(&key).cloned())
                ])
            )?;
            for (k, z) in [("formula1", &v.formula1), ("formula2", &v.formula2)] {
                if let Some(z) = z {
                    write!(w, "<{k}>{}</{k}>", esc(z))?
                }
            }
            write!(w, "</dataValidation>")?
        }
        write!(w, "</dataValidations>")?
    }
    if !s.hyperlinks.is_empty() {
        write!(w, "<hyperlinks>")?;
        for (&(r, c), h) in &s.hyperlinks {
            write!(
                w,
                r#"<hyperlink ref="{}"{}/>"#,
                address(r, c)?,
                attrs(&[("r:id", h.rid.clone()), ("location", h.location.clone())])
            )?;
        }
        write!(w, "</hyperlinks>")?;
    }
    let p = &s.print;
    let m = &p.margins_inches;
    write!(
        w,
        "<printOptions horizontalCentered=\"{}\" verticalCentered=\"{}\" headings=\"{}\" gridLines=\"{}\"/><pageMargins left=\"{}\" right=\"{}\" top=\"{}\" bottom=\"{}\" header=\"{}\" footer=\"{}\"/>",
        u8::from(p.horizontal_center),
        u8::from(p.vertical_center),
        u8::from(p.show_axis_headers),
        u8::from(s.print_gridlines),
        m.left,
        m.right,
        m.top,
        m.bottom,
        s.header_margin,
        s.footer_margin
    )?;
    let paper = match p.paper {
        Paper::Letter => 1,
        Paper::Legal => 5,
        Paper::A3 => 8,
        Paper::A4 => 9,
        Paper::A5 => 11,
    };
    let scale = match p.scale {
        Scale::Percent(n) => format!("scale=\"{n}\""),
        Scale::Fit { wide, tall } => format!(
            "fitToWidth=\"{}\" fitToHeight=\"{}\"",
            wide.unwrap_or(0),
            tall.unwrap_or(0)
        ),
    };
    write!(
        w,
        "<pageSetup paperSize=\"{paper}\" orientation=\"{}\" pageOrder=\"{}\" {scale}{}/>",
        if p.landscape { "landscape" } else { "portrait" },
        if p.order == Order::AcrossThenDown {
            "overThenDown"
        } else {
            "downThenOver"
        },
        attrs(&[
            ("firstPageNumber", s.first_page.map(|n| n.to_string())),
            ("useFirstPageNumber", s.first_page.map(|_| "1".into()))
        ])
    )?;
    for (name, bs, max) in [
        ("rowBreaks", &p.row_breaks, MAX_COLUMNS - 1),
        ("colBreaks", &p.column_breaks, MAX_ROWS - 1),
    ] {
        if !bs.is_empty() {
            write!(
                w,
                "<{name} count=\"{}\" manualBreakCount=\"{}\">",
                bs.len(),
                bs.len()
            )?;
            for n in bs {
                write!(w, "<brk id=\"{n}\" min=\"0\" max=\"{max}\" man=\"1\"/>")?
            }
            write!(w, "</{name}>")?
        }
    }
    write!(w, "{drawing}")?;
    if !s.notes.is_empty() {
        write!(w, "<legacyDrawing r:id=\"rIdNotes\"/>")?
    }
    if !s.tables.is_empty() {
        write!(w, r#"<tableParts count="{}">"#, s.tables.len())?;
        for t in &s.tables {
            write!(w, r#"<tablePart r:id="{}"/>"#, esc(&t.rid))?;
        }
        write!(w, "</tableParts>")?;
    }
    extras::write(w, s, extensions)?;
    write!(w, "</worksheet>")
}
