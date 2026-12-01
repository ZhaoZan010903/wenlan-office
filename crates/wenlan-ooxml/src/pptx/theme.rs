//! PresentationML theme palette resolution, slide tables (`a:tbl`), bullets, and
//! editable slide operations (add/duplicate/delete/move slides, shape text & delete).
use super::*;

/// Curated PresentationML color theme palette for one-click `theme1.xml` updates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemePalette {
    pub id: &'static str,
    pub name: &'static str,
    pub dk1: &'static str,
    pub lt1: &'static str,
    pub dk2: &'static str,
    pub lt2: &'static str,
    pub accent1: &'static str,
    pub accent2: &'static str,
    pub accent3: &'static str,
    pub accent4: &'static str,
    pub accent5: &'static str,
    pub accent6: &'static str,
}

impl ThemePalette {
    /// Five enterprise presentation themes matching WenLan Corporate Clean design language.
    pub fn presets() -> &'static [ThemePalette] {
        &[
            ThemePalette {
                id: "corporate_blue",
                name: "商务蓝 · Corporate Clean",
                dk1: "0F172A",
                lt1: "FFFFFF",
                dk2: "475569",
                lt2: "F1F5F9",
                accent1: "1E40AF",
                accent2: "1E6146",
                accent3: "B54A2E",
                accent4: "593E8A",
                accent5: "49535E",
                accent6: "3B82F6",
            },
            ThemePalette {
                id: "emerald_finance",
                name: "青松财务 · Emerald Finance",
                dk1: "0F241D",
                lt1: "FFFFFF",
                dk2: "335449",
                lt2: "ECFDF5",
                accent1: "1E6146",
                accent2: "10B981",
                accent3: "0F766E",
                accent4: "1E40AF",
                accent5: "64748B",
                accent6: "D97706",
            },
            ThemePalette {
                id: "terracotta_pitch",
                name: "暖陶路演 · Terracotta Pitch",
                dk1: "271C19",
                lt1: "FFFDFB",
                dk2: "5C4742",
                lt2: "FEF3EC",
                accent1: "B54A2E",
                accent2: "D97706",
                accent3: "234B7A",
                accent4: "7C2D12",
                accent5: "57534E",
                accent6: "0D9488",
            },
            ThemePalette {
                id: "midnight_slate",
                name: "静夜墨蓝 · Midnight Slate",
                dk1: "F1F5F9",
                lt1: "0F172A",
                dk2: "94A3B8",
                lt2: "1E293B",
                accent1: "38BDF8",
                accent2: "34D399",
                accent3: "FB923C",
                accent4: "A78BFA",
                accent5: "64748B",
                accent6: "60A5FA",
            },
            ThemePalette {
                id: "xuan_ink",
                name: "宣纸墨韵 · Xuan Paper Ink",
                dk1: "2C2620",
                lt1: "FAF7F0",
                dk2: "5C5248",
                lt2: "F2ECE1",
                accent1: "234B7A",
                accent2: "8C5A3C",
                accent3: "3F6212",
                accent4: "6B3A5B",
                accent5: "78716C",
                accent6: "B45309",
            },
        ]
    }
}

/// Curated WPS-aligned DrawingML shape preset that renders natively across WenLan, PowerPoint, and LibreOffice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapePreset {
    pub prst: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub default_w: f64,
    pub default_h: f64,
}

/// 20 high-frequency WPS Presentation shapes backed natively by `wenlan_doc::display::ppt`.
pub const WPS_SHAPE_PRESETS: &[ShapePreset] = &[
    // 基本形状
    ShapePreset {
        prst: "rect",
        label: "矩形",
        category: "基本形状",
        default_w: 0.28,
        default_h: 0.18,
    },
    ShapePreset {
        prst: "roundRect",
        label: "圆角矩形",
        category: "基本形状",
        default_w: 0.28,
        default_h: 0.18,
    },
    ShapePreset {
        prst: "ellipse",
        label: "椭圆",
        category: "基本形状",
        default_w: 0.22,
        default_h: 0.22,
    },
    ShapePreset {
        prst: "triangle",
        label: "等腰三角形",
        category: "基本形状",
        default_w: 0.22,
        default_h: 0.22,
    },
    ShapePreset {
        prst: "diamond",
        label: "菱形",
        category: "基本形状",
        default_w: 0.22,
        default_h: 0.22,
    },
    ShapePreset {
        prst: "parallelogram",
        label: "平行四边形",
        category: "基本形状",
        default_w: 0.28,
        default_h: 0.18,
    },
    ShapePreset {
        prst: "pentagon",
        label: "五边形",
        category: "基本形状",
        default_w: 0.22,
        default_h: 0.22,
    },
    ShapePreset {
        prst: "hexagon",
        label: "六边形",
        category: "基本形状",
        default_w: 0.24,
        default_h: 0.20,
    },
    ShapePreset {
        prst: "octagon",
        label: "八边形",
        category: "基本形状",
        default_w: 0.22,
        default_h: 0.22,
    },
    ShapePreset {
        prst: "donut",
        label: "同心圆环",
        category: "基本形状",
        default_w: 0.22,
        default_h: 0.22,
    },
    ShapePreset {
        prst: "plus",
        label: "十字形",
        category: "基本形状",
        default_w: 0.20,
        default_h: 0.20,
    },
    ShapePreset {
        prst: "cloud",
        label: "云形",
        category: "基本形状",
        default_w: 0.28,
        default_h: 0.20,
    },
    // 箭头与流程
    ShapePreset {
        prst: "rightArrow",
        label: "右箭头",
        category: "箭头与流程",
        default_w: 0.26,
        default_h: 0.14,
    },
    ShapePreset {
        prst: "leftArrow",
        label: "左箭头",
        category: "箭头与流程",
        default_w: 0.26,
        default_h: 0.14,
    },
    ShapePreset {
        prst: "upArrow",
        label: "上箭头",
        category: "箭头与流程",
        default_w: 0.14,
        default_h: 0.26,
    },
    ShapePreset {
        prst: "downArrow",
        label: "下箭头",
        category: "箭头与流程",
        default_w: 0.14,
        default_h: 0.26,
    },
    ShapePreset {
        prst: "chevron",
        label: "燕尾箭头",
        category: "箭头与流程",
        default_w: 0.28,
        default_h: 0.16,
    },
    ShapePreset {
        prst: "flowChartTerminator",
        label: "流程起止",
        category: "箭头与流程",
        default_w: 0.28,
        default_h: 0.14,
    },
    // 星形与标注
    ShapePreset {
        prst: "star5",
        label: "五角星",
        category: "星形与标注",
        default_w: 0.22,
        default_h: 0.22,
    },
    ShapePreset {
        prst: "wedgeRectCallout",
        label: "矩形标注",
        category: "星形与标注",
        default_w: 0.30,
        default_h: 0.20,
    },
];

/// Semantic PresentationML paint for shape fills, shape outlines, and slide backgrounds.
/// Preserves `<a:schemeClr>` + `<a:lumMod>`/`<a:lumOff>` links when picking from the 70-color theme matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlidePaint {
    None,
    Rgb([u8; 3]),
    /// DrawingML scheme color slot (e.g. `"lt1"`, `"dk1"`, `"accent1"`) with signed tint in
    /// thousandths (`-500` = 50% darker shade, `+800` = 80% lighter tint).
    Scheme {
        slot: &'static str,
        tint_milli: i16,
    },
}

impl SlidePaint {
    /// Convert a 0..=9 theme palette column index (`[lt1, dk1, lt2, dk2, accent1..6]`) + tint
    /// into a semantic `SlidePaint::Scheme`.
    pub fn from_theme_slot(slot_index: u8, tint_milli: i16) -> Self {
        const SLOTS: [&str; 10] = [
            "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4", "accent5",
            "accent6",
        ];
        let slot = SLOTS[(slot_index as usize).min(9)];
        Self::Scheme {
            slot,
            tint_milli: tint_milli.clamp(-990, 990),
        }
    }

    pub(super) fn to_fill_xml(self) -> String {
        match self {
            Self::None => "<a:noFill/>".into(),
            Self::Rgb([r, g, b]) => {
                format!("<a:solidFill><a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\"/></a:solidFill>")
            }
            Self::Scheme { slot, tint_milli } => {
                let t = tint_milli.clamp(-990, 990);
                if t == 0 {
                    format!("<a:solidFill><a:schemeClr val=\"{slot}\"/></a:solidFill>")
                } else if t > 0 {
                    let lum_mod = (1000 - i32::from(t)) * 100;
                    let lum_off = i32::from(t) * 100;
                    format!(
                        "<a:solidFill><a:schemeClr val=\"{slot}\"><a:lumMod val=\"{lum_mod}\"/><a:lumOff val=\"{lum_off}\"/></a:schemeClr></a:solidFill>"
                    )
                } else {
                    let lum_mod = (1000 + i32::from(t)) * 100;
                    format!(
                        "<a:solidFill><a:schemeClr val=\"{slot}\"><a:lumMod val=\"{lum_mod}\"/></a:schemeClr></a:solidFill>"
                    )
                }
            }
        }
    }
}

/// One cell inside a PowerPoint `a:tbl` table shape.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlideTableCell {
    pub text: String,
    pub col_span: usize,
    pub row_span: usize,
    pub h_merge: bool,
    pub v_merge: bool,
    pub fill: Option<String>,
    /// Authored DrawingML runs, with paragraph defaults and the slide color map applied.
    pub runs: Vec<Run>,
    pub bold: bool,
    pub align: Option<String>,
}

/// Parsed PowerPoint table inside a `<p:graphicFrame>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlideTable {
    pub object_id: ObjectId,
    pub name: String,
    pub geometry: Option<Geometry>,
    pub col_widths: Vec<i64>,
    pub rows: Vec<Vec<SlideTableCell>>,
}

/// Resolve a slide's `theme1.xml` color scheme + master `p:clrMap` into `slot -> 6-digit RGB hex`.
pub(super) fn read_theme_colors<Rd: Read + Seek>(
    pres: &mut Presentation<Rd>,
    master_part: &str,
) -> io::Result<BTreeMap<String, String>> {
    let mut base_palette = default_theme_palette();
    if let Some(theme_part) = one_rel(&pres.base, master_part, "theme")? {
        if let Ok(t) = pres.tree(&theme_part) {
            if let Some(scheme) = t.under(0, A, "clrScheme") {
                for &child in &t.nodes[scheme].children {
                    let slot = t.nodes[child].name.clone();
                    if let Some(srgb) = t.direct(child, A, "srgbClr") {
                        if let Some(val) = t.nodes[srgb].attr("val") {
                            base_palette.insert(slot, val.to_ascii_uppercase());
                        }
                    } else if let Some(sys) = t.direct(child, A, "sysClr") {
                        if let Some(val) = t.nodes[sys].attr("lastClr").or(t.nodes[sys].attr("val"))
                        {
                            if val.len() == 6 && val.bytes().all(|b| b.is_ascii_hexdigit()) {
                                base_palette.insert(slot, val.to_ascii_uppercase());
                            }
                        }
                    }
                }
            }
        }
    }
    // Apply slideMaster's `p:clrMap` aliases (e.g. bg1->lt1, tx1->dk1, bg2->lt2, tx2->dk2).
    let mut resolved = base_palette.clone();
    if let Ok(master_tree) = pres.tree(master_part) {
        if let Some(cmap) = master_tree.direct(0, P, "clrMap") {
            for alias in [
                "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5",
                "accent6", "hlink", "folHlink",
            ] {
                if let Some(target) = master_tree.nodes[cmap].attr(alias) {
                    if let Some(rgb) = base_palette.get(target) {
                        resolved.insert(alias.into(), rgb.clone());
                    }
                }
            }
        }
    }
    for (alias, target) in [
        ("bg1", "lt1"),
        ("tx1", "dk1"),
        ("bg2", "lt2"),
        ("tx2", "dk2"),
    ] {
        if !resolved.contains_key(alias) {
            if let Some(rgb) = resolved.get(target).cloned() {
                resolved.insert(alias.into(), rgb);
            }
        }
    }
    Ok(resolved)
}

fn default_theme_palette() -> BTreeMap<String, String> {
    [
        ("dk1", "0F172A"),
        ("lt1", "FFFFFF"),
        ("dk2", "475569"),
        ("lt2", "F1F5F9"),
        ("accent1", "234B7A"),
        ("accent2", "1E6146"),
        ("accent3", "B54A2E"),
        ("accent4", "593E8A"),
        ("accent5", "49535E"),
        ("accent6", "3B82F6"),
        ("hlink", "1D4ED8"),
        ("folHlink", "6D28D9"),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v.into()))
    .collect()
}

pub(super) fn resolve_color_ref(raw: &str, theme: &BTreeMap<String, String>) -> String {
    if let Some(slot) = raw.strip_prefix("scheme:") {
        theme.get(slot).cloned().unwrap_or_else(|| raw.to_owned())
    } else {
        raw.to_owned()
    }
}

pub(super) fn apply_theme_to_layer(layer: &mut Layer, theme: &BTreeMap<String, String>) {
    if let Some(bg) = &mut layer.background {
        *bg = resolve_color_ref(bg, theme);
    }
    for obj in &mut layer.objects {
        if let Some(f) = &mut obj.fill {
            *f = resolve_color_ref(f, theme);
        }
        if let Some(s) = &mut obj.stroke {
            *s = resolve_color_ref(s, theme);
        }
        for p in &mut obj.paragraphs {
            if let Some(c) = &mut p.default_style.color {
                *c = resolve_color_ref(c, theme);
            }
            for r in &mut p.runs {
                if let Some(c) = &mut r.style.color {
                    *c = resolve_color_ref(c, theme);
                }
            }
        }
    }
}

/// Extract structured `a:tbl` tables from a slide XML tree with theme colors resolved.
pub(super) fn read_slide_tables(
    t: &Tree,
    theme: &BTreeMap<String, String>,
) -> io::Result<Vec<SlideTable>> {
    let mut tables = Vec::new();
    let tree_id = sp_tree(t)?;
    for &child in &t.nodes[tree_id].children {
        if !t.nodes[child].is(P, "graphicFrame") {
            continue;
        }
        let Some(tbl) = t.under(child, A, "tbl") else {
            continue;
        };
        let cnv = t.under(child, P, "cNvPr");
        let object_id = cnv
            .and_then(|j| t.nodes[j].num::<u32>("id").ok())
            .map(ObjectId)
            .unwrap_or(ObjectId(0));
        let name = cnv
            .and_then(|j| t.nodes[j].attr("name"))
            .unwrap_or("Table")
            .to_owned();
        let geometry = t.direct(child, P, "xfrm").and_then(|x| {
            let o = t.direct(x, A, "off")?;
            let e = t.direct(x, A, "ext")?;
            Some(Geometry {
                x: t.nodes[o].num("x").ok()?,
                y: t.nodes[o].num("y").ok()?,
                cx: t.nodes[e].num("cx").ok()?,
                cy: t.nodes[e].num("cy").ok()?,
                rotation: t.nodes[x]
                    .attr("rot")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0),
            })
        });
        let col_widths = t
            .direct(tbl, A, "tblGrid")
            .into_iter()
            .flat_map(|g| t.all(g, A, "gridCol"))
            .filter_map(|c| t.nodes[c].num::<i64>("w").ok())
            .collect();
        let mut rows = Vec::new();
        for tr in t.all(tbl, A, "tr") {
            let mut cells = Vec::new();
            for tc in t.all(tr, A, "tc") {
                let n = &t.nodes[tc];
                let col_span = n
                    .attr("gridSpan")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .max(1);
                let row_span = n
                    .attr("rowSpan")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .max(1);
                let h_merge = matches!(n.attr("hMerge"), Some("1" | "true"));
                let v_merge = matches!(n.attr("vMerge"), Some("1" | "true"));
                let fill = t
                    .direct(tc, A, "tcPr")
                    .and_then(|pr| t.direct(pr, A, "solidFill"))
                    .and_then(|sf| graphics::parse_color_hex_from_parent(t, sf, theme));
                let mut paras = Vec::new();
                let mut runs = Vec::new();
                let mut align = None;
                let mut all_bold = true;
                let mut any_text = false;
                if let Some(tx_body) = t.direct(tc, A, "txBody") {
                    for p in t.all(tx_body, A, "p") {
                        if align.is_none() {
                            align = t
                                .direct(p, A, "pPr")
                                .and_then(|j| t.nodes[j].attr("algn"))
                                .map(str::to_owned);
                        }
                        let mut line = String::new();
                        for r in t.all(p, A, "r") {
                            if let Some(tn) = t.direct(r, A, "t") {
                                let txt = t.text(tn)?;
                                if !txt.is_empty() {
                                    any_text = true;
                                    let mut style = t
                                        .down(p, &[(A, "pPr"), (A, "defRPr")])
                                        .map(|id| graphics::parse_rich_text_style(t, id, theme))
                                        .unwrap_or_default();
                                    if let Some(rpr) = t.direct(r, A, "rPr") {
                                        style.cascade(&graphics::parse_rich_text_style(
                                            t, rpr, theme,
                                        ));
                                    }
                                    all_bold &= style.bold.unwrap_or(false);
                                    if line.is_empty() && !paras.is_empty() {
                                        runs.push(Run {
                                            text: "\n".into(),
                                            style: Default::default(),
                                        });
                                    }
                                    runs.push(Run {
                                        text: txt.clone(),
                                        style,
                                    });
                                    line.push_str(&txt);
                                }
                            }
                        }
                        if !line.is_empty() {
                            paras.push(line);
                        }
                    }
                }
                cells.push(SlideTableCell {
                    text: paras.join("\n"),
                    col_span,
                    row_span,
                    h_merge,
                    v_merge,
                    fill,
                    runs,
                    bold: any_text && all_bold,
                    align,
                });
            }
            rows.push(cells);
        }
        tables.push(SlideTable {
            object_id,
            name,
            geometry,
            col_widths,
            rows,
        });
    }
    Ok(tables)
}

/// Extract bullet / auto-number prefixes keyed by `(ObjectId, paragraph_index)`.
pub(super) fn read_paragraph_bullets(t: &Tree) -> io::Result<BTreeMap<(ObjectId, usize), String>> {
    let mut out = BTreeMap::new();
    let tree_id = sp_tree(t)?;
    for &child in &t.nodes[tree_id].children {
        if !t.nodes[child].is(P, "sp") {
            continue;
        }
        let Some(cnv) = t.under(child, P, "cNvPr") else {
            continue;
        };
        let Ok(oid) = t.nodes[cnv].num::<u32>("id").map(ObjectId) else {
            continue;
        };
        let Some(body) = t.direct(child, P, "txBody") else {
            continue;
        };
        let mut auto_counter: BTreeMap<u8, u32> = BTreeMap::new();
        for (p_idx, p) in t.all(body, A, "p").into_iter().enumerate() {
            let Some(ppr) = t.direct(p, A, "pPr") else {
                continue;
            };
            if t.direct(ppr, A, "buNone").is_some() {
                continue;
            }
            let lvl = t.nodes[ppr]
                .attr("lvl")
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(0);
            if let Some(bu) = t.direct(ppr, A, "buChar") {
                let raw = t.nodes[bu].attr("char").unwrap_or("•");
                let sym = if raw.is_empty()
                    || raw.chars().all(|c| c.is_control() || c as u32 >= 0xF000)
                {
                    "•"
                } else {
                    raw
                };
                out.insert((oid, p_idx), sym.to_owned());
            } else if let Some(bu_num) = t.direct(ppr, A, "buAutoNum") {
                let start = t.nodes[bu_num]
                    .attr("startAt")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1);
                let num = match auto_counter.get(&lvl) {
                    Some(&prev) => prev + 1,
                    None => start,
                };
                auto_counter.insert(lvl, num);
                out.insert((oid, p_idx), format!("{num}."));
            }
        }
    }
    Ok(out)
}

impl<Rd: Read + Seek> Presentation<Rd> {
    /// Resolve `theme1.xml` colors (`dk1/lt1/dk2/lt2/accent1..6/bg1/tx1/hlink/folHlink`) for `page`,
    /// including any layout/slide `p:clrMapOvr/a:overrideClrMapping`.
    pub fn theme_colors(&mut self, page: PageId) -> io::Result<BTreeMap<String, String>> {
        let info = self.slide(page)?.clone();
        let mut theme = read_theme_colors(self, &info.master)?;
        if let Ok(layout_tree) = self.tree(&info.layout) {
            graphics::apply_clr_map_override(&layout_tree, &mut theme);
        }
        if let Ok(slide_tree) = self.tree(&info.part) {
            graphics::apply_clr_map_override(&slide_tree, &mut theme);
        }
        Ok(theme)
    }

    /// Extract structured tables (`a:tbl`) on `page` with theme colors resolved.
    pub fn slide_tables(&mut self, page: PageId) -> io::Result<Vec<SlideTable>> {
        let info = self.slide(page)?.clone();
        let theme = self.theme_colors(page)?;
        let t = self.tree(&info.part)?;
        read_slide_tables(&t, &theme)
    }

    /// Extract paragraph bullet/auto-number prefixes keyed by `(ObjectId, paragraph_index)`.
    pub fn paragraph_bullets(
        &mut self,
        page: PageId,
    ) -> io::Result<BTreeMap<(ObjectId, usize), String>> {
        let part = self.slide(page)?.part.clone();
        let t = self.tree(&part)?;
        read_paragraph_bullets(&t)
    }

    /// Allocate the next unused `ObjectId` on a slide part.
    pub fn next_object_id(&mut self, part: &str) -> io::Result<ObjectId> {
        let t = self.tree(part)?;
        let tree = sp_tree(&t)?;
        let max_id = t
            .descendants(tree)
            .filter(|&i| t.nodes[i].is(P, "cNvPr"))
            .filter_map(|i| t.nodes[i].num::<u32>("id").ok())
            .max()
            .unwrap_or(1);
        Ok(ObjectId(max_id.saturating_add(1).max(2)))
    }

    /// Replace all paragraph text inside a shape cleanly (supports multi-line `\n` edits).
    pub fn set_shape_text(&mut self, part: &str, object: ObjectId, text: &str) -> io::Result<()> {
        let t = self.tree(part)?;
        let shape = object_node(&t, object)?;
        let body = tx(&t, shape)?;
        let paragraphs = t.all(body, A, "p");
        // Preserve first run's style when rebuilding paragraphs.
        let template_rpr = paragraphs
            .first()
            .and_then(|&p| t.down(p, &[(A, "r"), (A, "rPr")]))
            .map(|rpr| t.raw(rpr).to_owned());
        let template_ppr = paragraphs
            .first()
            .and_then(|&p| t.direct(p, A, "pPr"))
            .map(|ppr| t.raw(ppr).to_owned());
        let mut rebuilt = String::new();
        for line in text.split('\n') {
            rebuilt.push_str(&format!("<a:p xmlns:a=\"{A}\">"));
            if let Some(ppr) = &template_ppr {
                rebuilt.push_str(ppr);
            }
            rebuilt.push_str("<a:r>");
            if let Some(rpr) = &template_rpr {
                rebuilt.push_str(rpr);
            }
            rebuilt.push_str(&format!("<a:t>{}</a:t></a:r></a:p>", esc(line)));
        }
        let rebuilt = t.dialect(rebuilt);
        if let (Some(&first_p), Some(&last_p)) = (paragraphs.first(), paragraphs.last()) {
            let range = t.nodes[first_p].full.start..t.nodes[last_p].full.end;
            self.store(part, apply(t.xml, vec![(range, rebuilt)])?)
        } else {
            let at = t.nodes[body].inside.end;
            self.store(part, apply(t.xml, vec![(at..at, rebuilt)])?)
        }
    }

    /// Delete a shape or picture object from a slide part.
    pub fn delete_shape(&mut self, part: &str, object: ObjectId) -> io::Result<()> {
        let t = self.tree(part)?;
        let node = object_node(&t, object)?;
        let range = t.nodes[node].full.clone();
        self.store(part, apply(t.xml, vec![(range, String::new())])?)
    }

    /// Append a new editable slide (with title and body boxes) inheriting the deck's first layout.
    pub fn add_blank_slide(&mut self, title: &str, body: &str) -> io::Result<PageId> {
        if self.protected || self.base.is_signed() {
            return Err(invalid("protected presentation is read-only"));
        }
        let (layout, master) = match self.pages.first() {
            Some(first) => (first.layout.clone(), first.master.clone()),
            None => return Err(invalid("presentation has no layout to inherit")),
        };
        let next_id = PageId(
            self.pages
                .iter()
                .map(|s| s.id.0)
                .max()
                .unwrap_or(255)
                .saturating_add(1)
                .max(256),
        );
        let part = self.alloc_part("ppt/slides/wenlanSlide");
        let main = self.main.clone();
        let rid = self.alloc_rid(&main, "rIdWenLanSlide");
        let main_tree = self.tree(&main)?;
        let ns = main_tree.dialect(format!("xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\""));
        let rel_base = if ns.contains("purl.oclc.org") {
            "http://purl.oclc.org/ooxml/officeDocument/relationships"
        } else {
            R
        };
        let draft = SlideDraft::new(next_id, LayoutKind::Body, title, body, "");
        let slide_xml = format!(
            "<p:sld {ns}><p:cSld>{}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
            author::tree_xml(&draft.objects)?
        );
        self.insert_slide_entry(
            main_tree, &main, next_id, &rid, &part, &layout, &master, rel_base, slide_xml,
        )?;
        Ok(next_id)
    }

    /// Duplicate an existing slide (XML shapes and styling) right after the source slide.
    pub fn duplicate_slide(&mut self, page: PageId) -> io::Result<PageId> {
        if self.protected || self.base.is_signed() {
            return Err(invalid("protected presentation is read-only"));
        }
        let info = self.slide(page)?.clone();
        let src_xml = self.tree(&info.part)?.xml;
        let next_id = PageId(
            self.pages
                .iter()
                .map(|s| s.id.0)
                .max()
                .unwrap_or(255)
                .saturating_add(1)
                .max(256),
        );
        let part = self.alloc_part("ppt/slides/wenlanSlide");
        let main = self.main.clone();
        let rid = self.alloc_rid(&main, "rIdWenLanSlide");
        let main_tree = self.tree(&main)?;
        let ns = main_tree.dialect(format!("xmlns:p=\"{P}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\""));
        let rel_base = if ns.contains("purl.oclc.org") {
            "http://purl.oclc.org/ooxml/officeDocument/relationships"
        } else {
            R
        };
        // Copy image relationships belonging to the duplicated slide (both original and newly staged).
        let mut copied_rels: Vec<(String, String, String, String)> = Vec::new();
        for rel in self.base.relationships(&info.part) {
            if !rel.external && is_rel(&rel.kind, "image") {
                copied_rels.push((
                    part.clone(),
                    rel.id.clone(),
                    rel.kind.clone(),
                    rel.target.clone(),
                ));
            }
        }
        for (src, id, kind, target) in &self.new_rels {
            if src == &info.part && is_rel(kind, "image") {
                copied_rels.push((part.clone(), id.clone(), kind.clone(), target.clone()));
            }
        }
        for pic in &self.pictures {
            if pic.owner == info.part {
                copied_rels.push((
                    part.clone(),
                    pic.rid.clone(),
                    format!("{rel_base}/image"),
                    pic.target.clone(),
                ));
            }
        }
        self.new_rels.extend(copied_rels);
        self.insert_slide_entry(
            main_tree,
            &main,
            next_id,
            &rid,
            &part,
            &info.layout,
            &info.master,
            rel_base,
            src_xml,
        )?;
        // Move newly appended slide right after source slide.
        if let Some(src_idx) = self.pages.iter().position(|s| s.id == page) {
            let target = (src_idx + 1).min(self.pages.len().saturating_sub(1));
            self.move_slide(next_id, target)?;
        }
        Ok(next_id)
    }

    /// Remove a slide from the deck's presentation slide list (requires >= 2 slides).
    pub fn delete_slide(&mut self, page: PageId) -> io::Result<()> {
        if self.protected || self.base.is_signed() {
            return Err(invalid("protected presentation is read-only"));
        }
        if self.pages.len() <= 1 {
            return Err(invalid("presentation must retain at least one slide"));
        }
        let pos = self
            .pages
            .iter()
            .position(|s| s.id == page)
            .ok_or_else(|| invalid("unknown slide identity"))?;
        let main = self.main.clone();
        let t = self.tree(&main)?;
        let list = t
            .direct(0, P, "sldIdLst")
            .ok_or_else(|| invalid("missing slide list"))?;
        let nodes = t.all(list, P, "sldId");
        let target_node = *nodes
            .get(pos)
            .ok_or_else(|| invalid("slide list out of sync"))?;
        let range = t.nodes[target_node].full.clone();
        self.store(&main, apply(t.xml, vec![(range, String::new())])?)?;
        self.pages.remove(pos);
        Ok(())
    }

    /// Move `page` to zero-based `target_index` cleanly.
    pub fn move_slide(&mut self, page: PageId, target_index: usize) -> io::Result<()> {
        let mut order: Vec<PageId> = self.pages.iter().map(|s| s.id).collect();
        let Some(from) = order.iter().position(|&id| id == page) else {
            return Err(invalid("unknown slide identity"));
        };
        let to = target_index.min(order.len().saturating_sub(1));
        if from == to {
            return Ok(());
        }
        let moved = order.remove(from);
        order.insert(to, moved);
        self.reorder(&order)
    }

    /// Update a cell's plain text inside an existing `<p:graphicFrame><a:tbl>` table on `part`.
    pub fn set_table_cell_text(
        &mut self,
        part: &str,
        table_id: ObjectId,
        row: usize,
        col: usize,
        text: &str,
    ) -> io::Result<()> {
        let t = self.tree(part)?;
        let tree_id = sp_tree(&t)?;
        let frame = t.nodes[tree_id]
            .children
            .iter()
            .copied()
            .find(|&child| {
                t.nodes[child].is(P, "graphicFrame")
                    && t.under(child, P, "cNvPr")
                        .and_then(|j| t.nodes[j].num::<u32>("id").ok())
                        == Some(table_id.0)
            })
            .ok_or_else(|| invalid("unknown slide table object"))?;
        let tbl = t
            .under(frame, A, "tbl")
            .ok_or_else(|| invalid("graphic frame does not contain a table"))?;
        let tr = *t
            .all(tbl, A, "tr")
            .get(row)
            .ok_or_else(|| invalid("table row index out of range"))?;
        let tc = *t
            .all(tr, A, "tc")
            .get(col)
            .ok_or_else(|| invalid("table column index out of range"))?;
        let tx_body = t
            .direct(tc, A, "txBody")
            .ok_or_else(|| invalid("table cell missing txBody"))?;
        let paragraphs = t.all(tx_body, A, "p");
        let template_rpr = paragraphs
            .first()
            .and_then(|&p| t.down(p, &[(A, "r"), (A, "rPr")]))
            .map(|rpr| t.raw(rpr).to_owned());
        let template_ppr = paragraphs
            .first()
            .and_then(|&p| t.direct(p, A, "pPr"))
            .map(|ppr| t.raw(ppr).to_owned());
        let mut rebuilt = String::new();
        for line in text.split('\n') {
            rebuilt.push_str("<a:p>");
            if let Some(ppr) = &template_ppr {
                rebuilt.push_str(ppr);
            }
            rebuilt.push_str("<a:r>");
            if let Some(rpr) = &template_rpr {
                rebuilt.push_str(rpr);
            }
            rebuilt.push_str(&format!("<a:t>{}</a:t></a:r></a:p>", esc(line)));
        }
        let rebuilt = t.dialect(rebuilt);
        if let (Some(&first_p), Some(&last_p)) = (paragraphs.first(), paragraphs.last()) {
            let range = t.nodes[first_p].full.start..t.nodes[last_p].full.end;
            self.store(part, apply(t.xml, vec![(range, rebuilt)])?)
        } else {
            let at = t.nodes[tx_body].inside.end;
            self.store(part, apply(t.xml, vec![(at..at, rebuilt)])?)
        }
    }

    /// Place a new table in an unoccupied band. Use the page edges and the actual
    /// text frames, pictures, shapes and tables so insertion never covers existing content.
    pub fn add_default_table(
        &mut self,
        page: PageId,
        rows: &[Vec<String>],
    ) -> io::Result<ObjectId> {
        let part = self.slide(page)?.part.clone();
        let (width, height) = self.page_size();
        let mut occupied: Vec<_> = self.resolved_layer(page)?.objects.into_iter()
            .filter(|s| s.fill.is_some() || !matches!(s.kind, ObjectKind::Shape(ref k) if k == "rect" && s.stroke.is_none() && s.paragraphs.iter().all(|p| p.runs.iter().all(|r| r.text.is_empty()))))
            .filter_map(|s| s.geometry).collect();
        occupied.extend(self.slide_tables(page)?.iter().filter_map(|t| t.geometry));
        let gap = height / 50;
        let minimum =
            457_200.max(274_320_i64.saturating_mul(i64::try_from(rows.len()).unwrap_or(i64::MAX)));
        let desired = (height * 30 / 100).max(minimum);
        for (left, right) in [(7, 93), (7, 48), (52, 93)] {
            let (x, end_x) = (width * left / 100, width * right / 100);
            if end_x - x < 457_200 * rows.iter().map(Vec::len).max().unwrap_or(1) as i64 {
                continue;
            }
            let top = height / 25;
            let bottom = height - top;
            let mut taken: Vec<_> = occupied
                .iter()
                .filter(|g| g.x < end_x + gap && g.x.saturating_add(g.cx) > x - gap)
                .map(|g| {
                    (
                        g.y.saturating_sub(gap).clamp(top, bottom),
                        g.y.saturating_add(g.cy)
                            .saturating_add(gap)
                            .clamp(top, bottom),
                    )
                })
                .collect();
            taken.sort_unstable();
            taken.push((bottom, bottom));
            let mut cursor = top;
            let mut best = None;
            for (start, end) in taken {
                let available = desired.min(start - cursor);
                if available >= minimum {
                    let y = (height / 2).clamp(cursor, start - available);
                    let key = (available, -(y - height / 2).abs());
                    if best.is_none_or(|(score, _)| key > score) {
                        best = Some((
                            key,
                            Geometry {
                                x,
                                y,
                                cx: end_x - x,
                                cy: available,
                                rotation: 0,
                            },
                        ));
                    }
                }
                cursor = cursor.max(end);
            }
            if let Some((_, geometry)) = best {
                return self.add_table(&part, geometry, rows);
            }
        }
        Err(invalid(
            "本页没有足以容纳表格的空白区域，请先移动对象或新建幻灯片",
        ))
    }

    /// Insert a new structured `<p:graphicFrame><a:tbl>` table on `part` and return its `ObjectId`.
    pub fn add_table(
        &mut self,
        part: &str,
        geometry: Geometry,
        rows: &[Vec<String>],
    ) -> io::Result<ObjectId> {
        if rows.is_empty() {
            return Err(invalid("slide table requires at least one row"));
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let cx = geometry.cx.max(914_400);
        let cy = geometry.cy.max(457_200);
        let col_w = (cx / cols as i64).max(457_200);
        let row_h = (cy / rows.len() as i64).max(274_320);
        let id = self.next_object_id(part)?;
        let t = self.tree(part)?;
        let tree_id = sp_tree(&t)?;
        let mut tbl_grid = String::from("<a:tblGrid>");
        for _ in 0..cols {
            tbl_grid.push_str(&format!("<a:gridCol w=\"{col_w}\"/>"));
        }
        tbl_grid.push_str("</a:tblGrid>");
        let mut trs = String::new();
        for (r_idx, row) in rows.iter().enumerate() {
            trs.push_str(&format!("<a:tr h=\"{row_h}\">"));
            for c_idx in 0..cols {
                let text = row.get(c_idx).map(String::as_str).unwrap_or("");
                let (fill_xml, rpr_xml) = if r_idx == 0 {
                    (
                        "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>",
                        "<a:rPr lang=\"zh-CN\" sz=\"1300\" b=\"1\"><a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill></a:rPr>",
                    )
                } else if r_idx % 2 == 1 {
                    (
                        "<a:solidFill><a:schemeClr val=\"lt2\"/></a:solidFill>",
                        "<a:rPr lang=\"zh-CN\" sz=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill></a:rPr>",
                    )
                } else {
                    (
                        "<a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill>",
                        "<a:rPr lang=\"zh-CN\" sz=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill></a:rPr>",
                    )
                };
                trs.push_str(&format!(
                    "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r>{rpr_xml}<a:t>{}</a:t></a:r></a:p></a:txBody><a:tcPr>{fill_xml}</a:tcPr></a:tc>",
                    esc(text)
                ));
            }
            trs.push_str("</a:tr>");
        }
        let frame = format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{}\" name=\"Table {}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"/>{tbl_grid}{trs}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            id.0, id.0, geometry.x, geometry.y
        );
        let frame = t.dialect(frame);
        let at = t.nodes[tree_id].inside.end;
        self.store(part, apply(t.xml, vec![(at..at, frame)])?)?;
        Ok(id)
    }

    /// Apply a curated `ThemePalette` to the slide master's `theme1.xml` `<a:clrScheme>`.
    pub fn apply_theme_palette(&mut self, page: PageId, palette: &ThemePalette) -> io::Result<()> {
        let master = self.slide(page)?.master.clone();
        let theme_part = one_rel(&self.base, &master, "theme")?
            .ok_or_else(|| invalid("slide master has no theme part"))?;
        let t = self.tree(&theme_part)?;
        let scheme = t
            .under(0, A, "clrScheme")
            .ok_or_else(|| invalid("theme part missing clrScheme"))?;
        let scheme_xml = t.dialect(format!(
            "<a:clrScheme name=\"{}\">\
<a:dk1><a:srgbClr val=\"{}\"/></a:dk1>\
<a:lt1><a:srgbClr val=\"{}\"/></a:lt1>\
<a:dk2><a:srgbClr val=\"{}\"/></a:dk2>\
<a:lt2><a:srgbClr val=\"{}\"/></a:lt2>\
<a:accent1><a:srgbClr val=\"{}\"/></a:accent1>\
<a:accent2><a:srgbClr val=\"{}\"/></a:accent2>\
<a:accent3><a:srgbClr val=\"{}\"/></a:accent3>\
<a:accent4><a:srgbClr val=\"{}\"/></a:accent4>\
<a:accent5><a:srgbClr val=\"{}\"/></a:accent5>\
<a:accent6><a:srgbClr val=\"{}\"/></a:accent6>\
<a:hlink><a:srgbClr val=\"{}\"/></a:hlink>\
<a:folHlink><a:srgbClr val=\"{}\"/></a:folHlink>\
</a:clrScheme>",
            esc(palette.name),
            palette.dk1,
            palette.lt1,
            palette.dk2,
            palette.lt2,
            palette.accent1,
            palette.accent2,
            palette.accent3,
            palette.accent4,
            palette.accent5,
            palette.accent6,
            palette.accent1,
            palette.accent4,
        ));
        let range = t.nodes[scheme].full.clone();
        self.store(&theme_part, apply(t.xml, vec![(range, scheme_xml)])?)
    }

    /// Return the active slide master's 10 base theme colors in standard WPS/OOXML palette order:
    /// `[lt1, dk1, lt2, dk2, accent1, accent2, accent3, accent4, accent5, accent6]`.
    pub fn theme_palette_slots(&mut self, page: PageId) -> io::Result<[[u8; 3]; 10]> {
        let map = self.theme_colors(page)?;
        let slots = [
            ("lt1", [255, 255, 255]),
            ("dk1", [15, 23, 42]),
            ("lt2", [241, 245, 249]),
            ("dk2", [71, 85, 105]),
            ("accent1", [30, 64, 175]),
            ("accent2", [30, 97, 70]),
            ("accent3", [181, 74, 46]),
            ("accent4", [89, 62, 138]),
            ("accent5", [73, 83, 94]),
            ("accent6", [59, 130, 246]),
        ];
        let mut out = [[0u8; 3]; 10];
        for (idx, (key, fallback)) in slots.into_iter().enumerate() {
            out[idx] = map
                .get(key)
                .and_then(|hex| parse_hex6(hex))
                .unwrap_or(fallback);
        }
        Ok(out)
    }

    /// Update an existing shape's fill and/or outline stroke in place while keeping geometry, text,
    /// placeholders, and native extensions intact.
    pub fn set_shape_paint(
        &mut self,
        part: &str,
        object: ObjectId,
        fill: Option<SlidePaint>,
        stroke: Option<SlidePaint>,
    ) -> io::Result<()> {
        if let Some(fill_paint) = fill {
            let t = self.tree(part)?;
            let shape = object_node(&t, object)?;
            let sp = t
                .direct(shape, P, "spPr")
                .ok_or_else(|| invalid("shape properties unavailable"))?;
            let snippet = t.dialect(fill_paint.to_fill_xml());
            let existing = t.nodes[sp].children.iter().copied().find(|&c| {
                t.nodes[c].namespace == A
                    && matches!(
                        t.nodes[c].name.as_str(),
                        "noFill" | "solidFill" | "gradFill" | "blipFill" | "pattFill" | "grpFill"
                    )
            });
            let edit = if let Some(node) = existing {
                (t.nodes[node].full.clone(), snippet)
            } else {
                let insert_at = t.nodes[sp]
                    .children
                    .iter()
                    .copied()
                    .find(|&c| {
                        t.nodes[c].namespace == A
                            && matches!(
                                t.nodes[c].name.as_str(),
                                "ln" | "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"
                            )
                    })
                    .map(|c| t.nodes[c].full.start)
                    .unwrap_or(t.nodes[sp].inside.end);
                (insert_at..insert_at, snippet)
            };
            self.store(part, apply(t.xml, vec![edit])?)?;
        }
        if let Some(stroke_paint) = stroke {
            let t = self.tree(part)?;
            let shape = object_node(&t, object)?;
            let sp = t
                .direct(shape, P, "spPr")
                .ok_or_else(|| invalid("shape properties unavailable"))?;
            let existing_ln = t.direct(sp, A, "ln");
            let width_attr = existing_ln
                .and_then(|ln| t.nodes[ln].attr("w"))
                .map(|w| format!(" w=\"{}\"", esc(w)))
                .unwrap_or_else(|| " w=\"19050\"".into());
            let ln_xml = t.dialect(match stroke_paint {
                SlidePaint::None => "<a:ln><a:noFill/></a:ln>".into(),
                other => format!("<a:ln{width_attr}>{}</a:ln>", other.to_fill_xml()),
            });
            let edit = if let Some(ln) = existing_ln {
                (t.nodes[ln].full.clone(), ln_xml)
            } else {
                let insert_at = t.nodes[sp]
                    .children
                    .iter()
                    .copied()
                    .find(|&c| {
                        t.nodes[c].namespace == A
                            && matches!(
                                t.nodes[c].name.as_str(),
                                "effectLst" | "effectDag" | "scene3d" | "sp3d" | "extLst"
                            )
                    })
                    .map(|c| t.nodes[c].full.start)
                    .unwrap_or(t.nodes[sp].inside.end);
                (insert_at..insert_at, ln_xml)
            };
            self.store(part, apply(t.xml, vec![edit])?)?;
        }
        Ok(())
    }

    /// Change an existing shape's DrawingML preset geometry (`<a:prstGeom prst="..."/>`) in place.
    pub fn set_shape_preset(
        &mut self,
        part: &str,
        object: ObjectId,
        preset: &str,
    ) -> io::Result<()> {
        if preset.is_empty() || !preset.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(invalid("invalid DrawingML shape preset"));
        }
        let t = self.tree(part)?;
        let shape = object_node(&t, object)?;
        let sp = t
            .direct(shape, P, "spPr")
            .ok_or_else(|| invalid("shape properties unavailable"))?;
        if let Some(geom) = t.direct(sp, A, "prstGeom") {
            let edit = t.attr_edit(geom, "prst", preset)?;
            self.store(part, apply(t.xml, vec![edit])?)
        } else {
            let insert_at = t
                .direct(sp, A, "xfrm")
                .map(|x| t.nodes[x].full.end)
                .unwrap_or(t.nodes[sp].inside.start);
            let snippet = t.dialect(format!(
                "<a:prstGeom prst=\"{preset}\"><a:avLst/></a:prstGeom>"
            ));
            self.store(part, apply(t.xml, vec![(insert_at..insert_at, snippet)])?)
        }
    }

    /// Update a slide's `<p:bg>` using semantic `SlidePaint` (supports theme+tint, explicit RGB, or
    /// `SlidePaint::None` to restore master/layout inheritance).
    pub fn set_slide_background_paint(&mut self, part: &str, paint: SlidePaint) -> io::Result<()> {
        let t = self.tree(part)?;
        let common = t
            .direct(0, P, "cSld")
            .ok_or_else(|| invalid("missing common slide data"))?;
        let existing_bg = t.direct(common, P, "bg");
        match paint {
            SlidePaint::None => {
                if let Some(bg) = existing_bg {
                    let range = t.nodes[bg].full.clone();
                    self.store(part, apply(t.xml, vec![(range, String::new())])?)
                } else {
                    Ok(())
                }
            }
            other => {
                let snippet = t.dialect(format!(
                    "<p:bg xmlns:p=\"{P}\" xmlns:a=\"{A}\"><p:bgPr>{}<a:effectLst/></p:bgPr></p:bg>",
                    other.to_fill_xml()
                ));
                let range = existing_bg
                    .map(|bg| t.nodes[bg].full.clone())
                    .unwrap_or(t.nodes[common].inside.start..t.nodes[common].inside.start);
                self.store(part, apply(t.xml, vec![(range, snippet)])?)
            }
        }
    }

    /// Insert a native DrawingML embedded chart (`ppt/charts/chartN.xml` + `<p:graphicFrame><c:chart>`)
    /// onto `page`. Produces LibreOffice/PowerPoint-compatible XML with explicit `<c:ptCount>` and axes.
    pub fn add_chart(
        &mut self,
        page: PageId,
        kind: SlideChartKind,
        title: &str,
        categories: &[&str],
        series: &[(&str, &[f64])],
    ) -> io::Result<ObjectId> {
        if self.protected || self.base.is_signed() {
            return Err(invalid("protected presentation is read-only"));
        }
        if categories.is_empty() || series.is_empty() {
            return Err(invalid(
                "chart requires at least one category and one series",
            ));
        }
        let info = self.slide(page)?.clone();
        let id = self.next_object_id(&info.part)?;
        let chart_part = self.alloc_part("ppt/charts/chart");
        let rid = self.alloc_rid(&info.part, "rIdChart");
        let t = self.tree(&info.part)?;
        let tree_id = sp_tree(&t)?;
        let rel_base = if t.xml.contains("purl.oclc.org/ooxml") {
            "http://purl.oclc.org/ooxml/officeDocument/relationships"
        } else {
            R
        };
        let mut ser_xml = String::new();
        let cat_pts: String = categories
            .iter()
            .enumerate()
            .map(|(i, c)| format!("<c:pt idx=\"{i}\"><c:v>{}</c:v></c:pt>", esc(c)))
            .collect();
        let cat_count = categories.len();
        for (idx, (name, vals)) in series.iter().enumerate() {
            let val_pts: String = vals
                .iter()
                .enumerate()
                .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
                .collect();
            let val_count = vals.len();
            let accent = format!("accent{}", (idx % 6) + 1);
            let sp_pr = if kind == SlideChartKind::Line {
                format!(
                    "<c:spPr><a:ln w=\"28575\"><a:solidFill><a:schemeClr val=\"{accent}\"/></a:solidFill></a:ln></c:spPr>"
                )
            } else {
                format!(
                    "<c:spPr><a:solidFill><a:schemeClr val=\"{accent}\"/></a:solidFill></c:spPr>"
                )
            };
            ser_xml.push_str(&format!(
                "<c:ser><c:idx val=\"{idx}\"/><c:order val=\"{idx}\"/><c:tx><c:v>{}</c:v></c:tx>{sp_pr}\
<c:cat><c:strLit><c:ptCount val=\"{cat_count}\"/>{cat_pts}</c:strLit></c:cat>\
<c:val><c:numLit><c:formatCode>General</c:formatCode><c:ptCount val=\"{val_count}\"/>{val_pts}</c:numLit></c:val></c:ser>",
                esc(name)
            ));
        }
        let axes = "<c:catAx><c:axId val=\"1001\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"1002\"/><c:crosses val=\"autoZero\"/><c:auto val=\"1\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/></c:catAx>\
<c:valAx><c:axId val=\"1002\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:majorGridlines/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"1001\"/><c:crosses val=\"autoZero\"/><c:crossBetween val=\"between\"/></c:valAx>";
        let plot_inner = match kind {
            SlideChartKind::Column => format!(
                "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{ser_xml}<c:axId val=\"1001\"/><c:axId val=\"1002\"/></c:barChart>{axes}"
            ),
            SlideChartKind::Bar => format!(
                "<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{ser_xml}<c:axId val=\"1001\"/><c:axId val=\"1002\"/></c:barChart>{axes}"
            ),
            SlideChartKind::Line => format!(
                "<c:lineChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{ser_xml}<c:axId val=\"1001\"/><c:axId val=\"1002\"/></c:lineChart>{axes}"
            ),
            SlideChartKind::Area => format!(
                "<c:areaChart><c:grouping val=\"standard\"/><c:varyColors val=\"0\"/>{ser_xml}<c:axId val=\"1001\"/><c:axId val=\"1002\"/></c:areaChart>{axes}"
            ),
            SlideChartKind::Pie => {
                format!("<c:pieChart><c:varyColors val=\"1\"/>{ser_xml}</c:pieChart>")
            }
        };
        let chart_xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<c:chartSpace xmlns:c=\"{C}\" xmlns:a=\"{A}\" xmlns:r=\"{R}\">\
<c:date1904 val=\"0\"/><c:roundedCorners val=\"0\"/>\
<c:chart><c:title><c:tx><c:rich><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>\
<c:autoTitleDeleted val=\"0\"/><c:plotArea><c:layout/>{plot_inner}</c:plotArea>\
<c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>",
            esc(title)
        );
        let geom = Geometry::fractions(self.page_size(), 0.18, 0.32, 0.64, 0.58)?;
        let frame = t.dialect(format!(
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{}\" name=\"Chart {}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
<p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm>\
<a:graphic><a:graphicData uri=\"{C}\"><c:chart xmlns:c=\"{C}\" xmlns:r=\"{R}\" r:id=\"{rid}\"/></a:graphicData></a:graphic></p:graphicFrame>",
            id.0, id.0, geom.x, geom.y, geom.cx, geom.cy
        ));
        let at = t.nodes[tree_id].inside.end;
        let updated_slide = apply(t.xml, vec![(at..at, frame)])?;
        self.new_parts.insert(
            chart_part.clone(),
            "application/vnd.openxmlformats-officedocument.drawingml.chart+xml".into(),
        );
        self.dirty.insert(chart_part.clone(), chart_xml);
        self.new_rels.push((
            info.part.clone(),
            rid,
            format!("{rel_base}/chart"),
            chart_part,
        ));
        self.store(&info.part, updated_slide)?;
        Ok(id)
    }

    /// Move `object` to the front (`front == true`, painted last) or back (`front == false`)
    /// of its owning slide's `<p:spTree>`.
    pub fn set_object_z_order(
        &mut self,
        part: &str,
        object: ObjectId,
        front: bool,
    ) -> io::Result<()> {
        let t = self.tree(part)?;
        let mut ids: Vec<ObjectId> = read_layer(&t)?.objects.into_iter().map(|o| o.id).collect();
        let Some(pos) = ids.iter().position(|&id| id == object) else {
            return Err(invalid("unknown shape object for z-order change"));
        };
        let moved = ids.remove(pos);
        if front {
            ids.push(moved);
        } else {
            ids.insert(0, moved);
        }
        self.reorder_objects(part, &ids)
    }

    fn alloc_part(&self, stem: &str) -> String {
        for n in 1u64..1_000_000 {
            let p = format!("{stem}{n}.xml");
            if !self.new_parts.contains_key(&p)
                && !self.base.names().any(|s| s.eq_ignore_ascii_case(&p))
            {
                return p;
            }
        }
        format!("{stem}Overflow.xml")
    }

    fn alloc_rid(&self, src: &str, prefix: &str) -> String {
        for n in 1u64..1_000_000 {
            let id = format!("{prefix}{n}");
            if !self.base.relationships(src).iter().any(|r| r.id == id)
                && !self
                    .new_rels
                    .iter()
                    .any(|(s, i, _, _)| s == src && i == &id)
            {
                return id;
            }
        }
        format!("{prefix}Overflow")
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_slide_entry(
        &mut self,
        main_tree: Tree,
        main: &str,
        next_id: PageId,
        rid: &str,
        part: &str,
        layout: &str,
        master: &str,
        rel_base: &str,
        slide_xml: String,
    ) -> io::Result<()> {
        let entry = format!("<p:sldId id=\"{}\" r:id=\"{rid}\"/>", next_id.0);
        let updated_main = if let Some(list) = main_tree.direct(0, P, "sldIdLst") {
            let at = main_tree.nodes[list].inside.end;
            apply(main_tree.xml, vec![(at..at, entry)])?
        } else {
            let at = main_tree
                .direct(0, P, "sldSz")
                .map(|i| main_tree.nodes[i].full.start)
                .unwrap_or(main_tree.nodes[0].inside.end);
            let frag = main_tree.dialect(format!(
                "<p:sldIdLst xmlns:p=\"{P}\" xmlns:r=\"{R}\">{entry}</p:sldIdLst>"
            ));
            apply(main_tree.xml, vec![(at..at, frag)])?
        };
        self.new_parts.insert(
            part.into(),
            "application/vnd.openxmlformats-officedocument.presentationml.slide+xml".into(),
        );
        self.dirty.insert(part.into(), slide_xml);
        self.dirty.insert(main.into(), updated_main);
        self.new_rels.push((
            main.into(),
            rid.into(),
            format!("{rel_base}/slide"),
            part.into(),
        ));
        self.new_rels.push((
            part.into(),
            "rIdLayout".into(),
            format!("{rel_base}/slideLayout"),
            layout.into(),
        ));
        self.pages.push(SlideInfo {
            id: next_id,
            part: part.into(),
            layout: layout.into(),
            master: master.into(),
            notes: None,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn resolves_theme_colors_and_edits_slides_tables_and_bullets() -> io::Result<()> {
        let deck = DeckBuilder::default();
        let mut buf = Vec::new();
        deck.write(&mut buf)?;
        let mut pres = Presentation::open(Cursor::new(buf), Limits::default())?;
        let first = pres.slides()[0].id;
        let palette = pres.theme_colors(first)?;
        assert_eq!(palette.get("accent1").map(String::as_str), Some("1E40AF"));
        assert_eq!(palette.get("bg1").map(String::as_str), Some("FFFFFF"));

        let added = pres.add_blank_slide("第二页标题", "正文内容")?;
        assert_eq!(pres.slides().len(), 2);
        let added_part = pres.slide(added)?.part.clone();
        pres.set_shape_text(&added_part, ObjectId(2), "更新后的标题\n副标题")?;
        let layer = pres.resolved_layer(added)?;
        assert!(
            layer
                .objects
                .iter()
                .any(|o| o.text().contains("更新后的标题"))
        );

        let dup = pres.duplicate_slide(added)?;
        assert_eq!(pres.slides().len(), 3);
        pres.move_slide(dup, 0)?;
        assert_eq!(pres.slides()[0].id, dup);
        pres.delete_slide(dup)?;
        assert_eq!(pres.slides().len(), 2);

        let digest = pres.digest();
        let mut out = Vec::new();
        pres.write_copy(digest, &mut out)?;
        let reopened = Presentation::open(Cursor::new(out), Limits::default())?;
        assert_eq!(reopened.slides().len(), 2);
        Ok(())
    }

    #[test]
    fn shape_paint_presets_and_theme_slots_roundtrip_through_visual_pipeline() -> io::Result<()> {
        let mut buf = Vec::new();
        DeckBuilder::default().write(&mut buf)?;
        let mut pres = Presentation::open(Cursor::new(buf), Limits::default())?;
        let slide = pres.slides()[0].clone();

        // 10-slot palette extraction matches WPS/OOXML order `[lt1, dk1, lt2, dk2, accent1..6]`
        let slots = pres.theme_palette_slots(slide.id)?;
        assert_eq!(slots[0], [255, 255, 255]); // lt1
        assert_eq!(slots[4], [0x1E, 0x40, 0xAF]); // accent1

        // Insert a preset WPS shape and assign semantic theme+tint fill & stroke
        let id = pres.next_object_id(&slide.part)?;
        let preset = &WPS_SHAPE_PRESETS[1]; // roundRect
        let mut shape = Shape::text_box(
            id,
            preset.label,
            "主题色联动",
            Geometry::fractions(
                pres.page_size(),
                0.2,
                0.25,
                preset.default_w,
                preset.default_h,
            )?,
        );
        shape.kind = ObjectKind::Shape(preset.prst.into());
        pres.add_shape(&slide.part, &shape)?;
        pres.set_shape_paint(
            &slide.part,
            id,
            Some(SlidePaint::from_theme_slot(4, 600)), // accent1 +60% tint
            Some(SlidePaint::from_theme_slot(4, -250)), // accent1 -25% shade
        )?;
        pres.set_shape_preset(&slide.part, id, "star5")?;
        pres.set_slide_background_paint(&slide.part, SlidePaint::from_theme_slot(2, -100))?;

        // Reopen and verify full visual pipeline resolves tinted RGBA + star5 geometry
        let digest = pres.digest();
        let mut out = Vec::new();
        pres.write_copy(digest, &mut out)?;
        let mut reopened = Presentation::open(Cursor::new(out), Limits::default())?;
        let visual = reopened.resolved_visual_slide(slide.id)?;
        let found = visual
            .graphics
            .iter()
            .find(|g| g.id == id)
            .expect("inserted preset shape visible");
        assert!(matches!(
            &found.kind,
            SlideGraphicKind::Shape { preset, .. } if preset == "star5"
        ));
        let PaintFill::Solid(before_fill) = found.fill else {
            panic!("expected solid tinted fill, got {:?}", found.fill);
        };
        assert!(found.stroke.is_some());

        // Switching presentation ThemePalette dynamically re-colors theme-linked shape fill!
        let terracotta = &ThemePalette::presets()[2];
        reopened.apply_theme_palette(slide.id, terracotta)?;
        let slots_after = reopened.theme_palette_slots(slide.id)?;
        assert_eq!(slots_after[4], [0xB5, 0x4A, 0x2E]); // terracotta accent1
        let visual_after = reopened.resolved_visual_slide(slide.id)?;
        let found_after = visual_after
            .graphics
            .iter()
            .find(|g| g.id == id)
            .expect("shape still present");
        let PaintFill::Solid(after_fill) = found_after.fill else {
            panic!("expected solid fill after theme switch");
        };
        assert_ne!(
            before_fill, after_fill,
            "theme-linked shape fill must adapt automatically when deck theme switches"
        );
        // Verify PaintFill::None clears fill cleanly
        reopened.set_shape_paint(
            &slide.part,
            id,
            Some(SlidePaint::None),
            Some(SlidePaint::None),
        )?;
        let cleared = reopened.resolved_visual_slide(slide.id)?;
        let found_cleared = cleared.graphics.iter().find(|g| g.id == id).unwrap();
        assert_eq!(found_cleared.fill, PaintFill::None);
        assert!(found_cleared.stroke.is_none());
        Ok(())
    }

    #[test]
    fn embedded_chart_insert_and_z_order_roundtrip() -> io::Result<()> {
        let mut buf = Vec::new();
        DeckBuilder::default().write(&mut buf)?;
        let mut pres = Presentation::open(Cursor::new(buf), Limits::default())?;
        let slide = pres.slides()[0].clone();

        // Insert Column & Pie charts and verify in-memory visual projection immediately sees them
        let chart_id = pres.add_chart(
            slide.id,
            SlideChartKind::Column,
            "季度销售对比",
            &["Q1", "Q2", "Q3", "Q4"],
            &[
                ("实际", &[120.0, 165.0, 210.0, 280.0]),
                ("预算", &[110.0, 150.0, 200.0, 260.0]),
            ],
        )?;
        let visual_mem = pres.resolved_visual_slide(slide.id)?;
        assert!(visual_mem.graphics.iter().any(|g| {
            g.id == chart_id
                && matches!(
                    &g.kind,
                    SlideGraphicKind::Chart(c) if c.kind == SlideChartKind::Column && c.series.len() == 2
                )
        }));

        // Verify z-order bring-to-front / send-to-back on shapes
        pres.set_object_z_order(&slide.part, ObjectId(2), true)?;
        let after_front = pres.resolved_layer(slide.id)?;
        assert_eq!(after_front.objects.last().map(|o| o.id), Some(ObjectId(2)));
        pres.set_object_z_order(&slide.part, ObjectId(2), false)?;
        let after_back = pres.resolved_layer(slide.id)?;
        assert_eq!(after_back.objects.first().map(|o| o.id), Some(ObjectId(2)));

        // Persist and reopen: embedded chart XML + rels + content types survive round-trip cleanly
        let digest = pres.digest();
        let mut out = Vec::new();
        pres.write_copy(digest, &mut out)?;
        let mut reopened = Presentation::open(Cursor::new(out), Limits::default())?;
        let visual = reopened.resolved_visual_slide(slide.id)?;
        assert!(visual.graphics.iter().any(|g| {
            g.id == chart_id
                && matches!(
                    &g.kind,
                    SlideGraphicKind::Chart(c) if c.title == "季度销售对比" && c.series[0].values == [120.0, 165.0, 210.0, 280.0]
                )
        }));
        Ok(())
    }
}

fn parse_hex6(hex: &str) -> Option<[u8; 3]> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ])
}

#[cfg(test)]
mod table_ink_tests {
    use super::*;

    #[test]
    fn alternate_namespace_prefixes_preserve_inline_and_inherited_run_inks() -> io::Result<()> {
        let xml = format!(
            r#"<p:sld xmlns:p="{P}" xmlns:d="{A}"><p:cSld><p:spTree>
        <p:graphicFrame><d:graphic><d:graphicData><d:tbl><d:tr><d:tc><d:txBody>
          <d:p><d:pPr><d:defRPr><d:solidFill><d:schemeClr val="accent1"/></d:solidFill></d:defRPr></d:pPr>
            <d:r><d:rPr><d:solidFill><d:srgbClr val="FFFFFF"/></d:solidFill></d:rPr><d:t>显式白</d:t></d:r>
            <d:r><d:t>继承</d:t></d:r></d:p>
          <d:p><d:r><d:t>自动</d:t></d:r></d:p>
        </d:txBody></d:tc></d:tr></d:tbl></d:graphicData></d:graphic></p:graphicFrame>
        </p:spTree></p:cSld></p:sld>"#
        );
        let palette = BTreeMap::from([("accent1".into(), "1E6146".into())]);
        let tables = read_slide_tables(&Tree::parse(xml)?, &palette)?;
        let cell = &tables[0].rows[0][0];
        assert_eq!(cell.text, "显式白继承\n自动");
        assert_eq!(cell.runs[0].style.color.as_deref(), Some("FFFFFF"));
        assert_eq!(cell.runs[1].style.color.as_deref(), Some("1E6146"));
        assert!(cell.runs.last().unwrap().style.color.is_none());
        Ok(())
    }
}
