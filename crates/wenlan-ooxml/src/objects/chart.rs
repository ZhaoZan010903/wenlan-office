use super::*;

fn absolute(row: u32, col: u32) -> io::Result<String> {
    let a = Address::new(row, col).map_err(bad)?.to_string();
    let pos = a
        .find(|c: char| c.is_ascii_digit())
        .ok_or_else(|| bad("invalid chart address"))?;
    Ok(format!("${}${}", &a[..pos], &a[pos..]))
}
fn source<'a>(sheets: &'a [Worksheet], f: &str) -> io::Result<(&'a Worksheet, Rect)> {
    let (name, range) = f
        .rsplit_once('!')
        .ok_or_else(|| bad("chart references must identify a worksheet"))?;
    let name = name
        .strip_prefix('\'')
        .and_then(|v| v.strip_suffix('\''))
        .unwrap_or(name)
        .replace("''", "'");
    let sheet = sheets
        .iter()
        .find(|s| s.name.to_lowercase() == name.to_lowercase())
        .ok_or_else(|| bad("chart reference identifies a missing sheet"))?;
    let r = rect(range)?;
    if r.top != r.bottom && r.left != r.right {
        return Err(bad("chart series must be a single row or column"));
    }
    Ok((sheet, r))
}
impl Chart {
    /// Rebuild sparse DrawingML caches from current worksheet values, including formula results.
    pub fn refresh(&mut self, sheets: &[Worksheet]) -> io::Result<()> {
        let mut occupied = 0u64;
        for s in &mut self.series {
            let (cats, c) = source(sheets, &s.category_ref)?;
            let (values, v) = source(sheets, &s.value_ref)?;
            let len = |r: Rect| 1 + (r.bottom - r.top) + (r.right - r.left);
            if len(c) != len(v) {
                return Err(bad("category/value series lengths disagree"));
            }
            s.point_count = len(v);
            s.categories.clear();
            s.values.clear();
            Values(cats).visit(cats.id, c, &mut |r, col, value| {
                if !matches!(value, Scalar::Blank) {
                    s.categories
                        .insert((r - c.top) + (col - c.left), value.to_string());
                }
            });
            Values(values).visit(values.id, v, &mut |r, col, value| {
                if let Scalar::Number(n) = value {
                    s.values.insert((r - v.top) + (col - v.left), n);
                }
            });
            occupied += (s.categories.len() + s.values.len()) as u64;
            if occupied > MAX_CACHE_VALUES {
                return Err(bad("native chart cache exceeds point budget"));
            }
            if let Some(f) = &s.title_ref {
                let (ws, r) = source(sheets, f)?;
                if len(r) != 1 {
                    return Err(bad("chart title reference is not one cell"));
                }
                s.title = Values(ws).cell(ws.id, r.top, r.left).to_string();
            }
        }
        Ok(())
    }
    /// First row contains series names and the first column contains category labels.
    pub fn from_range(
        sheet: &Worksheet,
        range: Rect,
        kind: ChartKind,
        colors: &[[u8; 3]],
    ) -> io::Result<Self> {
        Rect::new(range.top, range.left, range.bottom, range.right).map_err(bad)?;
        if range.top == range.bottom || range.left == range.right {
            return Err(bad("chart needs a header row, categories and values"));
        }
        let sheet_ref = format!("'{}'!", sheet.name.replace('\'', "''"));
        let range_ref = |c| {
            Ok::<_, io::Error>(format!(
                "{sheet_ref}{}:{}",
                absolute(range.top + 1, c)?,
                absolute(range.bottom, c)?
            ))
        };
        let mut series = Vec::new();
        for col in range.left + 1..=range.right {
            let title = sheet
                .cells
                .get(&(range.top, col))
                .map(|c| c.value.to_string())
                .unwrap_or_default();
            series.push(ChartSeries {
                category_ref: range_ref(range.left)?,
                value_ref: range_ref(col)?,
                title_ref: Some(format!("{sheet_ref}{}", absolute(range.top, col)?)),
                title,
                color: colors.get((col - range.left - 1) as usize).copied(),
                categories: Default::default(),
                values: Default::default(),
                point_count: range.bottom - range.top,
            });
        }
        let mut labels = BTreeMap::new();
        Values(sheet).visit(sheet.id, range, &mut |r, c, v| {
            if r == range.top {
                return;
            }
            let k = r - range.top - 1;
            if c == range.left {
                if v != Scalar::Blank {
                    labels.insert(k, v.to_string());
                }
            } else if let Scalar::Number(n) = v {
                series[(c - range.left - 1) as usize].values.insert(k, n);
            }
        });
        if (labels.len() as u64).saturating_mul(series.len() as u64) > MAX_CACHE_VALUES {
            return Err(bad("native chart cache exceeds point budget"));
        }
        for s in &mut series {
            s.categories = labels.clone();
        }
        Ok(Self {
            sheet: sheet.id,
            kind,
            title: String::new(),
            anchor: Anchor::default(),
            series,
        })
    }
    pub(super) fn shape(&self, n: usize, id: usize) -> String {
        let link = format!(r#"<c:chart xmlns:c="{CHART}" r:id="rIdChart{n}"/>"#);
        anchor_xml(
            self.anchor,
            &graphic(id, &format!("Chart {n}"), CHART, &link),
        )
    }
    pub(super) fn write_xml(&self, sink: &mut dyn std::io::Write) -> io::Result<()> {
        if self.series.is_empty() {
            return Err(bad("chart has no series"));
        }
        let mut out =
            format!(r#"{HEADER}<c:chartSpace xmlns:c="{CHART}" xmlns:a="{DRAW}"><c:chart>"#);
        if !self.title.is_empty() {
            out.push_str(&format!(r#"<c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx></c:title>"#,esc(&self.title)))
        }
        out.push_str("<c:plotArea><c:layout/>");
        let (kind, options) = match self.kind {
            ChartKind::Column => (
                "barChart",
                r#"<c:barDir val="col"/><c:grouping val="clustered"/>"#,
            ),
            ChartKind::Bar => (
                "barChart",
                r#"<c:barDir val="bar"/><c:grouping val="clustered"/>"#,
            ),
            ChartKind::Line => ("lineChart", r#"<c:grouping val="standard"/>"#),
            ChartKind::Pie => ("pieChart", r#"<c:varyColors val="1"/>"#),
        };
        out.push_str(&format!("<c:{kind}>{options}"));
        for (i, s) in self.series.iter().enumerate() {
            if s.value_ref.is_empty()
                || s.category_ref.is_empty()
                || s.values.values().any(|v| !v.is_finite())
                || s.categories
                    .keys()
                    .chain(s.values.keys())
                    .any(|k| *k >= s.point_count)
            {
                return Err(bad("invalid chart series range or cache"));
            }
            out.push_str(&format!(
                r#"<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx>"#
            ));
            if let Some(f) = &s.title_ref {
                out.push_str(&format!(r#"<c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{}</c:v></c:pt></c:strCache></c:strRef>"#,esc(f),esc(&s.title)))
            } else {
                out.push_str(&format!("<c:v>{}</c:v>", esc(&s.title)))
            }
            out.push_str("</c:tx>");
            if let Some([r, g, b]) = s.color {
                let fill = format!(
                    r#"<a:solidFill><a:srgbClr val="{r:02X}{g:02X}{b:02X}"/></a:solidFill>"#
                );
                if self.kind == ChartKind::Line {
                    out.push_str(&format!("<c:spPr><a:ln>{fill}</a:ln></c:spPr>"))
                } else {
                    out.push_str(&format!("<c:spPr>{fill}</c:spPr>"))
                }
            }
            out.push_str(&format!(
                r#"<c:cat><c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val="{}"/>"#,
                esc(&s.category_ref),
                s.point_count
            ));
            sink.write_all(out.as_bytes())?;
            out.clear();
            for (k, v) in &s.categories {
                write!(sink, r#"<c:pt idx="{k}"><c:v>{}</c:v></c:pt>"#, esc(v))?
            }
            out.push_str(&format!(r#"</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>{}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{}"/>"#,esc(&s.value_ref),s.point_count));
            sink.write_all(out.as_bytes())?;
            out.clear();
            for (k, v) in &s.values {
                write!(sink, r#"<c:pt idx="{k}"><c:v>{v}</c:v></c:pt>"#)?
            }
            out.push_str("</c:numCache></c:numRef></c:val></c:ser>");
        }
        if self.kind != ChartKind::Pie {
            out.push_str(r#"<c:axId val="11"/><c:axId val="12"/>"#)
        }
        out.push_str(&format!("</c:{kind}>"));
        if self.kind != ChartKind::Pie {
            let (cat_pos, val_pos) = if self.kind == ChartKind::Bar {
                ("l", "b")
            } else {
                ("b", "l")
            };
            out.push_str(&format!(r#"<c:catAx><c:axId val="11"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="{cat_pos}"/><c:crossAx val="12"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/></c:catAx><c:valAx><c:axId val="12"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="{val_pos}"/><c:majorGridlines/><c:numFmt formatCode="General" sourceLinked="1"/><c:crossAx val="11"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>"#))
        }
        out.push_str(r#"</c:plotArea><c:legend><c:legendPos val="r"/><c:layout/></c:legend><c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart></c:chartSpace>"#);
        sink.write_all(out.as_bytes())
    }
}
fn first<'a>(n: &'a Node, tag: &str) -> Option<&'a Node> {
    descendants(n, tag).into_iter().next()
}
fn points(n: &Node) -> io::Result<BTreeMap<u32, String>> {
    let mut pts = BTreeMap::new();
    for p in descendants(n, "pt") {
        let i = val(p.req("idx")?)?;
        let text = p
            .child("v")
            .ok_or_else(|| bad("missing chart point value"))?
            .text
            .clone();
        if pts.insert(i, text).is_some() {
            return Err(bad("duplicate chart point"));
        }
    }
    Ok(pts)
}
pub(super) fn parse(root: Node, sheet: SheetId, anchor: Anchor) -> io::Result<Option<Chart>> {
    let Some(plot) = first(&root, "plotArea") else {
        return Ok(None);
    };
    let mut types = plot.children.iter().filter(|c| c.tag.ends_with("Chart"));
    let Some(node) = types.next() else {
        return Ok(None);
    };
    if types.next().is_some() {
        return Ok(None);
    }
    let kind = match node.tag.as_str() {
        "barChart" => {
            if node.child("barDir").and_then(|c| c.a("val")) == Some("bar") {
                ChartKind::Bar
            } else {
                ChartKind::Column
            }
        }
        "pieChart" => ChartKind::Pie,
        "lineChart" => ChartKind::Line,
        _ => return Ok(None),
    };
    let mut series = vec![];
    for ser in node.all("ser") {
        let (Some(cat), Some(v)) = (ser.child("cat"), ser.child("val")) else {
            return Ok(None);
        };
        let (Some(catf), Some(vf)) = (first(cat, "f"), first(v, "f")) else {
            return Ok(None);
        };
        let tx = ser.child("tx");
        let title_ref = tx.and_then(|n| first(n, "f")).map(|n| n.text.clone());
        let title = tx
            .and_then(|n| first(n, "v"))
            .map(|n| n.text.clone())
            .unwrap_or_default();
        let color = ser
            .child("spPr")
            .and_then(|n| first(n, "srgbClr"))
            .and_then(|n| n.a("val"))
            .map(|s| {
                let n = u32::from_str_radix(s, 16).map_err(bad)?;
                if s.len() != 6 {
                    return Err(bad("invalid chart RGB"));
                }
                Ok([(n >> 16) as u8, (n >> 8) as u8, n as u8])
            })
            .transpose()?;
        let categories = points(cat)?;
        let values = points(v)?
            .into_iter()
            .map(|(k, s)| Ok((k, val(&s)?)))
            .collect::<io::Result<BTreeMap<_, _>>>()?;
        let point_count = first(v, "ptCount")
            .and_then(|n| n.a("val"))
            .map(val)
            .transpose()?
            .unwrap_or_default();
        series.push(ChartSeries {
            title,
            title_ref,
            category_ref: catf.text.clone(),
            value_ref: vf.text.clone(),
            color,
            categories,
            values,
            point_count,
        });
    }
    let title = first(&root, "title")
        .map(|n| {
            descendants(n, "t")
                .iter()
                .map(|n| n.text.as_str())
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(Chart {
        sheet,
        anchor,
        kind,
        title,
        series,
    }))
}
