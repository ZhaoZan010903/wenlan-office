//! Full DrawingML visual graphics pipeline for PresentationML:
//! - Complete color transform engine (`srgbClr`, `schemeClr`, `sysClr`, `prstClr`, `lumMod`, `lumOff`,
//!   `tint`, `shade`, `satMod`, `satOff`, `alpha`, `p:clrMapOvr`)
//! - Rich fills (`Solid`, `LinearGradient`, `Picture` / `a:blipFill`) and `<p:style>` references
//! - Recursive `p:grpSp` group expansion with exact EMU affine coordinate mapping (`chOff`/`chExt`)
//! - Connectors (`p:cxnSp`) with dash styles and arrowheads (`headEnd`/`tailEnd`)
//! - Custom vector paths (`a:custGeom`) and preset geometry adjustments (`a:avLst`)
//! - Embedded PowerPoint charts (`c:chart` -> `ppt/charts/chartN.xml`)
use super::*;

const MAX_GROUP_DEPTH: usize = 16;

/// Resolved DrawingML fill paint (with RGBA alpha and gradients).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum PaintFill {
    #[default]
    None,
    Solid([u8; 4]),
    LinearGradient {
        /// DrawingML angle in degrees clockwise from +X (0 = left->right, 90 = top->bottom).
        angle_deg: f64,
        /// Sorted `(position 0.0..=1.0, [r, g, b, a])` gradient stops.
        stops: Vec<(f64, [u8; 4])>,
    },
    Picture {
        relationship: String,
        owner_part: String,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DashStyle {
    #[default]
    Solid,
    Dash,
    Dot,
    DashDot,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    pub color: [u8; 4],
    pub width_pt: f64,
    pub dash: DashStyle,
    pub head_arrow: bool,
    pub tail_arrow: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextAnchorV {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInsets {
    pub left_pt: f64,
    pub top_pt: f64,
    pub right_pt: f64,
    pub bottom_pt: f64,
}

impl Default for TextInsets {
    fn default() -> Self {
        Self {
            left_pt: 7.2,
            top_pt: 3.6,
            right_pt: 7.2,
            bottom_pt: 3.6,
        }
    }
}

/// Custom vector path command inside `<a:custGeom><a:pathLst><a:path>`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CustomPathCmd {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    QuadTo(f64, f64, f64, f64),
    CubicTo(f64, f64, f64, f64, f64, f64),
    Close,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomGeometry {
    pub width: f64,
    pub height: f64,
    pub commands: Vec<CustomPathCmd>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlideChartKind {
    Column,
    Bar,
    Line,
    Pie,
    Area,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SlideChartSeries {
    pub name: String,
    pub color: Option<[u8; 4]>,
    pub categories: Vec<String>,
    pub values: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SlideChart {
    pub title: String,
    pub kind: SlideChartKind,
    pub series: Vec<SlideChartSeries>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SlideGraphicKind {
    Shape {
        preset: String,
        /// Primary `adj` guide in normalized 0..=1 range when present (e.g. roundRect corner factor).
        adjust: Option<f64>,
        custom: Option<CustomGeometry>,
    },
    Connector {
        preset: String,
    },
    Picture {
        relationship: String,
    },
    Chart(SlideChart),
}

/// Flattened, z-ordered visual object in final slide EMU coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideGraphic {
    pub id: ObjectId,
    pub owner_part: String,
    pub name: String,
    pub kind: SlideGraphicKind,
    pub geometry: Geometry,
    pub flip_h: bool,
    pub flip_v: bool,
    pub fill: PaintFill,
    pub stroke: Option<StrokeStyle>,
    pub paragraphs: Vec<Paragraph>,
    pub text_anchor: TextAnchorV,
    pub text_insets: TextInsets,
    pub bullets: BTreeMap<usize, String>,
    pub default_text_color: Option<[u8; 4]>,
}

/// Fully resolved visual projection of a slide ready for GPU, software, or PDF rendering.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResolvedVisualSlide {
    pub background: PaintFill,
    pub graphics: Vec<SlideGraphic>,
}

#[derive(Clone, Copy, Debug)]
struct GroupAffine {
    /// Maps child coordinate `(x, y)` to world slide EMU:
    /// `wx = origin_x + (x - ch_x) * scale_x` (with optional flip).
    origin_x: f64,
    origin_y: f64,
    width: f64,
    height: f64,
    ch_x: f64,
    ch_y: f64,
    scale_x: f64,
    scale_y: f64,
    flip_h: bool,
    flip_v: bool,
    rot_deg: f64,
}

impl GroupAffine {
    fn map_geometry(
        &self,
        child: Geometry,
        child_flip_h: bool,
        child_flip_v: bool,
    ) -> (Geometry, bool, bool) {
        let mut local_x = (child.x as f64 - self.ch_x) * self.scale_x;
        let mut local_y = (child.y as f64 - self.ch_y) * self.scale_y;
        let w = (child.cx as f64 * self.scale_x).abs();
        let h = (child.cy as f64 * self.scale_y).abs();
        if self.flip_h {
            local_x = self.width - local_x - w;
        }
        if self.flip_v {
            local_y = self.height - local_y - h;
        }
        let rot = ((f64::from(child.rotation) / 60_000.0 + self.rot_deg).rem_euclid(360.0)
            * 60_000.0)
            .round() as i32;
        (
            Geometry {
                x: (self.origin_x + local_x).round() as i64,
                y: (self.origin_y + local_y).round() as i64,
                cx: w.round() as i64,
                cy: h.round() as i64,
                rotation: rot,
            },
            self.flip_h ^ child_flip_h,
            self.flip_v ^ child_flip_v,
        )
    }
}

#[derive(Clone)]
struct PlaceholderInfo {
    geometry: Option<Geometry>,
    fill: PaintFill,
    stroke: Option<StrokeStyle>,
    list_defaults: BTreeMap<u8, (Option<String>, TextStyle)>,
    para_defaults: BTreeMap<u8, (Option<String>, TextStyle)>,
    text_anchor: Option<TextAnchorV>,
    text_insets: Option<TextInsets>,
}

struct WalkCtx<'a> {
    part: &'a str,
    theme: &'a BTreeMap<String, String>,
    master_styles: &'a BTreeMap<(String, u8), (Option<String>, TextStyle)>,
    placeholders: &'a BTreeMap<(String, u32), PlaceholderInfo>,
    include_placeholders: bool,
    table_ids: &'a BTreeSet<ObjectId>,
    charts: &'a BTreeMap<String, SlideChart>,
}

impl<Rd: Read + Seek> Presentation<Rd> {
    /// Build a complete visual slide projection resolving theme color transforms, `p:clrMapOvr`,
    /// `<p:style>` references, gradients, image fills, recursive `p:grpSp` groups, connectors,
    /// custom geometries, and embedded charts.
    pub fn resolved_visual_slide(&mut self, page: PageId) -> io::Result<ResolvedVisualSlide> {
        let info = self.slide(page)?.clone();
        let mut theme = theme::read_theme_colors(self, &info.master)?;

        let master_tree = self.tree(&info.master)?;
        let layout_tree = self.tree(&info.layout)?;
        let slide_tree = self.tree(&info.part)?;

        // Apply layout-level and slide-level `p:clrMapOvr/a:overrideClrMapping` when present.
        apply_clr_map_override(&layout_tree, &mut theme);
        apply_clr_map_override(&slide_tree, &mut theme);

        // Collect master text styles (`titleStyle`/`bodyStyle`/`otherStyle`).
        let master_styles = read_master_tx_styles(&master_tree, &theme);

        // Collect placeholder geometry/style templates from master -> layout.
        let mut placeholders = BTreeMap::new();
        collect_placeholders(&master_tree, &info.master, &theme, &mut placeholders);
        collect_placeholders(&layout_tree, &info.layout, &theme, &mut placeholders);

        // Resolve background: slide -> layout -> master -> opaque white fallback.
        let background = read_slide_background(&slide_tree, &info.part, &theme)
            .or_else(|| read_slide_background(&layout_tree, &info.layout, &theme))
            .or_else(|| read_slide_background(&master_tree, &info.master, &theme))
            .unwrap_or(PaintFill::Solid([255, 255, 255, 255]));

        // Pre-load embedded charts referenced by slide/layout/master (including staged new_rels).
        let mut charts_by_part_rid: BTreeMap<String, SlideChart> = BTreeMap::new();
        for owner in [&info.master, &info.layout, &info.part] {
            let mut chart_rels: Vec<(String, String)> = self
                .base
                .relationships(owner)
                .iter()
                .filter(|r| !r.external && is_rel(&r.kind, "chart"))
                .map(|r| (r.id.clone(), r.target.clone()))
                .collect();
            for (src, rid, kind, target) in &self.new_rels {
                if src == owner && is_rel(kind, "chart") {
                    chart_rels.push((rid.clone(), target.clone()));
                }
            }
            for (rid, target) in chart_rels {
                if let Ok(chart_tree) = self.tree(&target)
                    && let Some(chart) = parse_chart_tree(&chart_tree, &theme)
                {
                    charts_by_part_rid.insert(format!("{owner}#{rid}"), chart);
                }
            }
        }

        // Identify table ObjectIds on the slide so `slides.rs` does not double-render tables.
        let table_ids: BTreeSet<ObjectId> = theme::read_slide_tables(&slide_tree, &theme)?
            .into_iter()
            .map(|t| t.object_id)
            .collect();

        let slide_show_master = slide_tree.nodes[0].attr("showMasterSp").is_none_or(is_on);
        let layout_show_master = layout_tree.nodes[0].attr("showMasterSp").is_none_or(is_on);

        let mut graphics = Vec::new();
        let empty_tables = BTreeSet::new();

        if slide_show_master {
            if layout_show_master && let Ok(tree_id) = sp_tree(&master_tree) {
                let ctx = WalkCtx {
                    part: &info.master,
                    theme: &theme,
                    master_styles: &master_styles,
                    placeholders: &placeholders,
                    include_placeholders: false,
                    table_ids: &empty_tables,
                    charts: &charts_by_part_rid,
                };
                walk_shape_container(&master_tree, tree_id, None, None, 0, &ctx, &mut graphics)?;
            }
            if let Ok(tree_id) = sp_tree(&layout_tree) {
                let ctx = WalkCtx {
                    part: &info.layout,
                    theme: &theme,
                    master_styles: &master_styles,
                    placeholders: &placeholders,
                    include_placeholders: false,
                    table_ids: &empty_tables,
                    charts: &charts_by_part_rid,
                };
                walk_shape_container(&layout_tree, tree_id, None, None, 0, &ctx, &mut graphics)?;
            }
        }

        if let Ok(tree_id) = sp_tree(&slide_tree) {
            let ctx = WalkCtx {
                part: &info.part,
                theme: &theme,
                master_styles: &master_styles,
                placeholders: &placeholders,
                include_placeholders: true,
                table_ids: &table_ids,
                charts: &charts_by_part_rid,
            };
            walk_shape_container(&slide_tree, tree_id, None, None, 0, &ctx, &mut graphics)?;
        }

        Ok(ResolvedVisualSlide {
            background,
            graphics,
        })
    }
}

fn is_on(v: &str) -> bool {
    matches!(v, "1" | "true" | "on")
}

pub(super) fn apply_clr_map_override(slide_tree: &Tree, theme: &mut BTreeMap<String, String>) {
    let Some(ovr) = slide_tree.down(0, &[(P, "clrMapOvr"), (A, "overrideClrMapping")]) else {
        return;
    };
    let snapshot = theme.clone();
    for alias in [
        "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ] {
        if let Some(target) = slide_tree.nodes[ovr].attr(alias)
            && let Some(rgb) = snapshot.get(target)
        {
            theme.insert(alias.to_owned(), rgb.clone());
        }
    }
}

fn read_slide_background(
    t: &Tree,
    part: &str,
    theme: &BTreeMap<String, String>,
) -> Option<PaintFill> {
    let bg = t.down(0, &[(P, "cSld"), (P, "bg")])?;
    if let Some(bg_pr) = t.direct(bg, P, "bgPr") {
        let fill = parse_fill_in_container(t, bg_pr, part, theme, None);
        if !matches!(fill, PaintFill::None) {
            return Some(fill);
        }
    }
    if let Some(bg_ref) = t.direct(bg, P, "bgRef")
        && let Some(rgba) = parse_color_from_parent(t, bg_ref, theme)
    {
        return Some(PaintFill::Solid(rgba));
    }
    None
}

fn read_master_tx_styles(
    t: &Tree,
    theme: &BTreeMap<String, String>,
) -> BTreeMap<(String, u8), (Option<String>, TextStyle)> {
    let mut out = BTreeMap::new();
    let Some(styles) = t.direct(0, P, "txStyles") else {
        return out;
    };
    for &base in &t.nodes[styles].children {
        let cat = t.nodes[base].name.clone();
        for (lvl, entry) in parse_level_styles(t, base, theme) {
            out.insert((cat.clone(), lvl), entry);
        }
    }
    out
}

fn parse_level_styles(
    t: &Tree,
    base: usize,
    theme: &BTreeMap<String, String>,
) -> BTreeMap<u8, (Option<String>, TextStyle)> {
    let mut out = BTreeMap::new();
    for lvl in 0u8..9 {
        let p = t
            .direct(base, A, &format!("lvl{}pPr", lvl + 1))
            .or_else(|| t.direct(base, A, "defPPr"));
        if let Some(p_id) = p {
            let align = t.nodes[p_id].attr("algn").map(str::to_owned);
            let st = t
                .direct(p_id, A, "defRPr")
                .map(|rpr| parse_rich_text_style(t, rpr, theme))
                .unwrap_or_default();
            if align.is_some() || st != TextStyle::default() {
                out.insert(lvl, (align, st));
            }
        }
    }
    out
}

fn collect_placeholders(
    t: &Tree,
    part: &str,
    theme: &BTreeMap<String, String>,
    out: &mut BTreeMap<(String, u32), PlaceholderInfo>,
) {
    let Ok(tree_id) = sp_tree(t) else {
        return;
    };
    for &child in &t.nodes[tree_id].children {
        if !t.nodes[child].is(P, "sp") {
            continue;
        }
        let Some(ph) = t.under(child, P, "ph") else {
            continue;
        };
        let ph_type = t.nodes[ph].attr("type").unwrap_or("obj").to_owned();
        let ph_idx = t.nodes[ph]
            .attr("idx")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let sp = t.direct(child, P, "spPr");
        let geom = sp.and_then(|s| parse_xfrm(t, s).map(|(g, _, _)| g));
        let fill = sp
            .map(|s| parse_fill_in_container(t, s, part, theme, None))
            .unwrap_or(PaintFill::None);
        let stroke = sp.and_then(|s| parse_stroke(t, s, theme, None));
        let mut list_defaults = BTreeMap::new();
        let mut para_defaults = BTreeMap::new();
        let mut text_anchor = None;
        let mut text_insets = None;
        if let Some(body) = t.direct(child, P, "txBody") {
            if let Some(bpr) = t.direct(body, A, "bodyPr") {
                text_anchor = parse_text_anchor(t, bpr);
                text_insets = Some(parse_text_insets(t, bpr));
            }
            if let Some(lst) = t.direct(body, A, "lstStyle") {
                list_defaults = parse_level_styles(t, lst, theme);
            }
            for p in t.all(body, A, "p") {
                let ppr = t.direct(p, A, "pPr");
                let lvl = ppr
                    .and_then(|j| t.nodes[j].attr("lvl"))
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or(0);
                let align = ppr.and_then(|j| t.nodes[j].attr("algn")).map(str::to_owned);
                let def = ppr
                    .and_then(|j| t.direct(j, A, "defRPr"))
                    .map(|j| parse_rich_text_style(t, j, theme))
                    .unwrap_or_default();
                para_defaults.entry(lvl).or_insert((align, def));
            }
        }
        let key = (ph_type, ph_idx);
        let merged = if let Some(prev) = out.get(&key) {
            let mut m = prev.clone();
            if geom.is_some() {
                m.geometry = geom;
            }
            if !matches!(fill, PaintFill::None) {
                m.fill = fill;
            }
            if stroke.is_some() {
                m.stroke = stroke;
            }
            for (k, (al, v)) in list_defaults {
                let entry = m
                    .list_defaults
                    .entry(k)
                    .or_insert((None, TextStyle::default()));
                if al.is_some() {
                    entry.0 = al;
                }
                entry.1.cascade(&v);
            }
            for (k, (al, st)) in para_defaults {
                let entry = m
                    .para_defaults
                    .entry(k)
                    .or_insert((None, TextStyle::default()));
                if al.is_some() {
                    entry.0 = al;
                }
                entry.1.cascade(&st);
            }
            if text_anchor.is_some() {
                m.text_anchor = text_anchor;
            }
            if text_insets.is_some() {
                m.text_insets = text_insets;
            }
            m
        } else {
            PlaceholderInfo {
                geometry: geom,
                fill,
                stroke,
                list_defaults,
                para_defaults,
                text_anchor,
                text_insets,
            }
        };
        out.insert(key, merged);
    }
}

fn find_placeholder<'a>(
    placeholders: &'a BTreeMap<(String, u32), PlaceholderInfo>,
    ph_type: &str,
    ph_idx: u32,
) -> Option<&'a PlaceholderInfo> {
    let fallback_type = match ph_type {
        "ctrTitle" => Some("title"),
        "obj" | "subTitle" => Some("body"),
        _ => None,
    };
    placeholders
        .get(&(ph_type.to_owned(), ph_idx))
        .or_else(|| {
            placeholders
                .iter()
                .find(|((k, _), _)| k == ph_type)
                .map(|(_, v)| v)
        })
        .or_else(|| {
            fallback_type.and_then(|ft| {
                placeholders
                    .iter()
                    .find(|((k, _), _)| k == ft)
                    .map(|(_, v)| v)
            })
        })
        .or_else(|| {
            if ph_idx != 0 {
                placeholders
                    .iter()
                    .find(|((_, idx), _)| *idx == ph_idx)
                    .map(|(_, v)| v)
            } else {
                None
            }
        })
}

fn walk_shape_container(
    t: &Tree,
    container: usize,
    group_xfrm: Option<&GroupAffine>,
    group_fill: Option<&PaintFill>,
    depth: usize,
    ctx: &WalkCtx<'_>,
    out: &mut Vec<SlideGraphic>,
) -> io::Result<()> {
    if depth > MAX_GROUP_DEPTH {
        return Ok(());
    }
    for &node_id in &t.nodes[container].children {
        let n = &t.nodes[node_id];
        if n.namespace != P {
            continue;
        }
        match n.name.as_str() {
            "grpSp" => {
                let grp_pr = t.direct(node_id, P, "grpSpPr");
                let child_fill = grp_pr
                    .map(|pr| parse_fill_in_container(t, pr, ctx.part, ctx.theme, group_fill))
                    .filter(|f| !matches!(f, PaintFill::None));
                let next_fill = child_fill.as_ref().or(group_fill);
                let next_affine = grp_pr.and_then(|pr| compose_group_affine(t, pr, group_xfrm));
                walk_shape_container(
                    t,
                    node_id,
                    next_affine.as_ref().or(group_xfrm),
                    next_fill,
                    depth + 1,
                    ctx,
                    out,
                )?;
            }
            "sp" | "cxnSp" => {
                let ph = t.under(node_id, P, "ph").map(|j| {
                    (
                        t.nodes[j].attr("type").unwrap_or("obj").to_owned(),
                        t.nodes[j]
                            .attr("idx")
                            .and_then(|s| s.parse::<u32>().ok())
                            .unwrap_or(0),
                    )
                });
                if !ctx.include_placeholders && ph.is_some() {
                    continue;
                }
                let ph_template = ph
                    .as_ref()
                    .and_then(|(ty, idx)| find_placeholder(ctx.placeholders, ty, *idx));
                let id = object_id_of(t, node_id);
                let name = object_name_of(t, node_id);
                let sp_pr = t.direct(node_id, P, "spPr");
                let raw_xfrm = sp_pr.and_then(|s| parse_xfrm(t, s));
                let Some((raw_geom, raw_fh, raw_fv)) = raw_xfrm.or_else(|| {
                    ph_template
                        .and_then(|p| p.geometry)
                        .map(|g| (g, false, false))
                }) else {
                    continue;
                };
                let (geom, flip_h, flip_v) = match group_xfrm {
                    Some(xf) => xf.map_geometry(raw_geom, raw_fh, raw_fv),
                    None => (raw_geom, raw_fh, raw_fv),
                };
                let (preset, adjust, custom) = parse_shape_geometry(t, sp_pr);
                let is_line_preset = matches!(
                    preset.as_str(),
                    "line"
                        | "straightConnector1"
                        | "bentConnector2"
                        | "bentConnector3"
                        | "curvedConnector3"
                );
                let is_connector = n.name == "cxnSp" || is_line_preset;
                if !is_connector && (geom.cx <= 0 || geom.cy <= 0) {
                    continue;
                }
                if is_connector && geom.cx == 0 && geom.cy == 0 {
                    continue;
                }

                // Resolve fill: explicit spPr -> <p:style><a:fillRef> -> placeholder fill.
                let explicit_no_fill = sp_pr.is_some_and(|s| t.direct(s, A, "noFill").is_some());
                let mut fill = sp_pr
                    .map(|s| parse_fill_in_container(t, s, ctx.part, ctx.theme, group_fill))
                    .unwrap_or(PaintFill::None);
                let style_node = t.direct(node_id, P, "style");
                if matches!(fill, PaintFill::None) && !explicit_no_fill {
                    if let Some(st) = style_node
                        && let Some(fref) = t.direct(st, A, "fillRef")
                        && t.nodes[fref].attr("idx").unwrap_or("0") != "0"
                        && let Some(rgba) = parse_color_from_parent(t, fref, ctx.theme)
                    {
                        fill = PaintFill::Solid(rgba);
                    } else if let Some(tmpl) = ph_template {
                        fill = tmpl.fill.clone();
                    }
                }

                // Resolve stroke: explicit a:ln (with <p:style><a:lnRef> color fallback) -> <p:style><a:lnRef> -> placeholder stroke.
                let explicit_no_line = sp_pr
                    .and_then(|s| t.direct(s, A, "ln"))
                    .is_some_and(|ln| t.direct(ln, A, "noFill").is_some());
                let style_line_color = style_node
                    .and_then(|st| t.direct(st, A, "lnRef"))
                    .filter(|&lref| t.nodes[lref].attr("idx").unwrap_or("0") != "0")
                    .and_then(|lref| parse_color_from_parent(t, lref, ctx.theme));
                let connector_fallback = if is_connector {
                    style_line_color.or_else(|| {
                        ctx.theme
                            .get("tx1")
                            .and_then(|h| parse_hex_rgb(h))
                            .map(|[r, g, b]| [r, g, b, 255])
                            .or(Some([15, 23, 42, 255]))
                    })
                } else {
                    style_line_color
                };
                let mut stroke =
                    sp_pr.and_then(|s| parse_stroke(t, s, ctx.theme, connector_fallback));
                if stroke.is_none() && !explicit_no_line {
                    if let Some(rgba) = style_line_color {
                        stroke = Some(StrokeStyle {
                            color: rgba,
                            width_pt: 1.0,
                            dash: DashStyle::Solid,
                            head_arrow: false,
                            tail_arrow: false,
                        });
                    } else if let Some(tmpl) = ph_template {
                        stroke = tmpl.stroke;
                    }
                }

                // Default text color from `<p:style><a:fontRef>` when present.
                let default_text_color = style_node
                    .and_then(|st| t.direct(st, A, "fontRef"))
                    .and_then(|fr| parse_color_from_parent(t, fr, ctx.theme));

                let kind = if is_connector {
                    SlideGraphicKind::Connector {
                        preset: if preset.is_empty() {
                            "straightConnector1".to_owned()
                        } else {
                            preset
                        },
                    }
                } else {
                    SlideGraphicKind::Shape {
                        preset,
                        adjust,
                        custom,
                    }
                };

                let (paragraphs, bullets, text_anchor, text_insets) = parse_text_body(
                    t,
                    node_id,
                    ph.as_ref().map(|(ty, _)| ty.as_str()),
                    ph_template,
                    ctx.master_styles,
                    ctx.theme,
                    default_text_color,
                )?;

                out.push(SlideGraphic {
                    id,
                    owner_part: ctx.part.to_owned(),
                    name,
                    kind,
                    geometry: geom,
                    flip_h,
                    flip_v,
                    fill,
                    stroke,
                    paragraphs,
                    text_anchor,
                    text_insets,
                    bullets,
                    default_text_color,
                });
            }
            "pic" => {
                let id = object_id_of(t, node_id);
                let name = object_name_of(t, node_id);
                let sp_pr = t.direct(node_id, P, "spPr");
                let Some((raw_geom, raw_fh, raw_fv)) = sp_pr.and_then(|s| parse_xfrm(t, s)) else {
                    continue;
                };
                let (geom, flip_h, flip_v) = match group_xfrm {
                    Some(xf) => xf.map_geometry(raw_geom, raw_fh, raw_fv),
                    None => (raw_geom, raw_fh, raw_fv),
                };
                if geom.cx <= 0 || geom.cy <= 0 {
                    continue;
                }
                let rel = t
                    .under(node_id, A, "blip")
                    .and_then(|b| t.nodes[b].attr("r:embed").or(t.nodes[b].attr("r:link")))
                    .unwrap_or("")
                    .to_owned();
                if rel.is_empty() {
                    continue;
                }
                let stroke = sp_pr.and_then(|s| parse_stroke(t, s, ctx.theme, None));
                out.push(SlideGraphic {
                    id,
                    owner_part: ctx.part.to_owned(),
                    name,
                    kind: SlideGraphicKind::Picture { relationship: rel },
                    geometry: geom,
                    flip_h,
                    flip_v,
                    fill: PaintFill::None,
                    stroke,
                    paragraphs: Vec::new(),
                    text_anchor: TextAnchorV::Top,
                    text_insets: TextInsets::default(),
                    bullets: BTreeMap::new(),
                    default_text_color: None,
                });
            }
            "graphicFrame" => {
                let id = object_id_of(t, node_id);
                if ctx.table_ids.contains(&id) {
                    continue;
                }
                let Some(chart_ref) = t.under(node_id, C, "chart") else {
                    continue;
                };
                let Some(rid) = t.nodes[chart_ref].attr("r:id") else {
                    continue;
                };
                let key = format!("{}#{rid}", ctx.part);
                let Some(chart) = ctx.charts.get(&key) else {
                    continue;
                };
                let Some((raw_geom, raw_fh, raw_fv)) = t
                    .direct(node_id, P, "xfrm")
                    .and_then(|x| parse_xfrm_node(t, x))
                else {
                    continue;
                };
                let (geom, flip_h, flip_v) = match group_xfrm {
                    Some(xf) => xf.map_geometry(raw_geom, raw_fh, raw_fv),
                    None => (raw_geom, raw_fh, raw_fv),
                };
                if geom.cx <= 0 || geom.cy <= 0 {
                    continue;
                }
                out.push(SlideGraphic {
                    id,
                    owner_part: ctx.part.to_owned(),
                    name: object_name_of(t, node_id),
                    kind: SlideGraphicKind::Chart(chart.clone()),
                    geometry: geom,
                    flip_h,
                    flip_v,
                    fill: PaintFill::None,
                    stroke: None,
                    paragraphs: Vec::new(),
                    text_anchor: TextAnchorV::Top,
                    text_insets: TextInsets::default(),
                    bullets: BTreeMap::new(),
                    default_text_color: None,
                });
            }
            _ => {}
        }
    }
    Ok(())
}

fn object_id_of(t: &Tree, node: usize) -> ObjectId {
    t.under(node, P, "cNvPr")
        .and_then(|j| t.nodes[j].num::<u32>("id").ok())
        .map(ObjectId)
        .unwrap_or(ObjectId(0))
}

fn object_name_of(t: &Tree, node: usize) -> String {
    t.under(node, P, "cNvPr")
        .and_then(|j| t.nodes[j].attr("name"))
        .unwrap_or("")
        .to_owned()
}

fn parse_xfrm(t: &Tree, container: usize) -> Option<(Geometry, bool, bool)> {
    let x = t.direct(container, A, "xfrm")?;
    parse_xfrm_node(t, x)
}

fn parse_xfrm_node(t: &Tree, x: usize) -> Option<(Geometry, bool, bool)> {
    let off = t.direct(x, A, "off")?;
    let ext = t.direct(x, A, "ext")?;
    let g = Geometry {
        x: t.nodes[off].num("x").ok()?,
        y: t.nodes[off].num("y").ok()?,
        cx: t.nodes[ext].num("cx").ok()?,
        cy: t.nodes[ext].num("cy").ok()?,
        rotation: t.nodes[x]
            .attr("rot")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
    };
    let fh = t.nodes[x].attr("flipH").is_some_and(is_on);
    let fv = t.nodes[x].attr("flipV").is_some_and(is_on);
    Some((g, fh, fv))
}

fn compose_group_affine(
    t: &Tree,
    grp_pr: usize,
    parent: Option<&GroupAffine>,
) -> Option<GroupAffine> {
    let x = t.direct(grp_pr, A, "xfrm")?;
    let (raw_box, fh, fv) = parse_xfrm_node(t, x)?;
    let (world_box, world_fh, world_fv) = match parent {
        Some(p) => p.map_geometry(raw_box, fh, fv),
        None => (raw_box, fh, fv),
    };
    let ch_off = t.direct(x, A, "chOff");
    let ch_ext = t.direct(x, A, "chExt");
    let ch_x = ch_off
        .and_then(|o| t.nodes[o].num::<i64>("x").ok())
        .unwrap_or(raw_box.x) as f64;
    let ch_y = ch_off
        .and_then(|o| t.nodes[o].num::<i64>("y").ok())
        .unwrap_or(raw_box.y) as f64;
    let ch_cx = ch_ext
        .and_then(|e| t.nodes[e].num::<i64>("cx").ok())
        .filter(|&v| v > 0)
        .unwrap_or(raw_box.cx.max(1)) as f64;
    let ch_cy = ch_ext
        .and_then(|e| t.nodes[e].num::<i64>("cy").ok())
        .filter(|&v| v > 0)
        .unwrap_or(raw_box.cy.max(1)) as f64;

    Some(GroupAffine {
        origin_x: world_box.x as f64,
        origin_y: world_box.y as f64,
        width: world_box.cx as f64,
        height: world_box.cy as f64,
        ch_x,
        ch_y,
        scale_x: world_box.cx as f64 / ch_cx,
        scale_y: world_box.cy as f64 / ch_cy,
        flip_h: world_fh,
        flip_v: world_fv,
        rot_deg: f64::from(world_box.rotation) / 60_000.0,
    })
}

fn parse_shape_geometry(
    t: &Tree,
    sp_pr: Option<usize>,
) -> (String, Option<f64>, Option<CustomGeometry>) {
    let Some(sp) = sp_pr else {
        return (String::new(), None, None);
    };
    if let Some(cust) = t.direct(sp, A, "custGeom")
        && let Some(parsed) = parse_custom_geometry(t, cust)
    {
        return ("custom".to_owned(), None, Some(parsed));
    }
    if let Some(prst_node) = t.direct(sp, A, "prstGeom") {
        let preset = t.nodes[prst_node].attr("prst").unwrap_or("rect").to_owned();
        let adjust = t
            .direct(prst_node, A, "avLst")
            .and_then(|lst| t.all(lst, A, "gd").into_iter().next())
            .and_then(|gd| t.nodes[gd].attr("fmla"))
            .and_then(|f| f.strip_prefix("val ").or(Some(f)))
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map(|v| (v / 100_000.0).clamp(0.0, 1.0));
        return (preset, adjust, None);
    }
    (String::new(), None, None)
}

fn parse_custom_geometry(t: &Tree, cust: usize) -> Option<CustomGeometry> {
    let path_lst = t.direct(cust, A, "pathLst")?;
    let mut commands = Vec::new();
    let mut max_w = 0.0f64;
    let mut max_h = 0.0f64;
    for path_node in t.all(path_lst, A, "path") {
        let pw = t.nodes[path_node]
            .attr("w")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|&v| v > 0.0);
        let ph = t.nodes[path_node]
            .attr("h")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|&v| v > 0.0);
        if let Some(w) = pw {
            max_w = max_w.max(w);
        }
        if let Some(h) = ph {
            max_h = max_h.max(h);
        }
        let mut pt_of = |pt_id: usize| -> Option<(f64, f64)> {
            let x = t.nodes[pt_id].attr("x")?.parse::<f64>().ok()?;
            let y = t.nodes[pt_id].attr("y")?.parse::<f64>().ok()?;
            max_w = max_w.max(x);
            max_h = max_h.max(y);
            Some((x, y))
        };
        for &cmd_id in &t.nodes[path_node].children {
            let cn = &t.nodes[cmd_id];
            if cn.namespace != A {
                continue;
            }
            match cn.name.as_str() {
                "moveTo" => {
                    if let Some(pt) = t.direct(cmd_id, A, "pt").and_then(&mut pt_of) {
                        commands.push(CustomPathCmd::MoveTo(pt.0, pt.1));
                    }
                }
                "lnTo" => {
                    if let Some(pt) = t.direct(cmd_id, A, "pt").and_then(&mut pt_of) {
                        commands.push(CustomPathCmd::LineTo(pt.0, pt.1));
                    }
                }
                "quadBezTo" => {
                    let pts: Vec<(f64, f64)> = t
                        .all(cmd_id, A, "pt")
                        .into_iter()
                        .filter_map(&mut pt_of)
                        .collect();
                    if pts.len() >= 2 {
                        commands.push(CustomPathCmd::QuadTo(
                            pts[0].0, pts[0].1, pts[1].0, pts[1].1,
                        ));
                    }
                }
                "cubicBezTo" => {
                    let pts: Vec<(f64, f64)> = t
                        .all(cmd_id, A, "pt")
                        .into_iter()
                        .filter_map(&mut pt_of)
                        .collect();
                    if pts.len() >= 3 {
                        commands.push(CustomPathCmd::CubicTo(
                            pts[0].0, pts[0].1, pts[1].0, pts[1].1, pts[2].0, pts[2].1,
                        ));
                    }
                }
                "close" => commands.push(CustomPathCmd::Close),
                _ => {}
            }
        }
    }
    if commands.is_empty() || max_w <= 0.0 || max_h <= 0.0 {
        return None;
    }
    Some(CustomGeometry {
        width: max_w,
        height: max_h,
        commands,
    })
}

fn parse_text_anchor(t: &Tree, bpr: usize) -> Option<TextAnchorV> {
    match t.nodes[bpr].attr("anchor") {
        Some("ctr") => Some(TextAnchorV::Middle),
        Some("b") => Some(TextAnchorV::Bottom),
        Some("t") => Some(TextAnchorV::Top),
        _ => None,
    }
}

fn parse_text_insets(t: &Tree, bpr: usize) -> TextInsets {
    let emu_pt = |attr: &str, def: f64| -> f64 {
        t.nodes[bpr]
            .attr(attr)
            .and_then(|s| s.parse::<f64>().ok())
            .map(|v| (v / 12_700.0).max(0.0))
            .unwrap_or(def)
    };
    TextInsets {
        left_pt: emu_pt("lIns", 7.2),
        top_pt: emu_pt("tIns", 3.6),
        right_pt: emu_pt("rIns", 7.2),
        bottom_pt: emu_pt("bIns", 3.6),
    }
}

#[allow(clippy::type_complexity)]
fn parse_text_body(
    t: &Tree,
    shape_node: usize,
    ph_type: Option<&str>,
    ph_template: Option<&PlaceholderInfo>,
    master_styles: &BTreeMap<(String, u8), (Option<String>, TextStyle)>,
    theme: &BTreeMap<String, String>,
    default_text_color: Option<[u8; 4]>,
) -> io::Result<(
    Vec<Paragraph>,
    BTreeMap<usize, String>,
    TextAnchorV,
    TextInsets,
)> {
    let Some(body) = t.direct(shape_node, P, "txBody") else {
        return Ok((
            Vec::new(),
            BTreeMap::new(),
            TextAnchorV::Top,
            TextInsets::default(),
        ));
    };
    let bpr = t.direct(body, A, "bodyPr");
    let text_anchor = bpr
        .and_then(|j| parse_text_anchor(t, j))
        .or_else(|| ph_template.and_then(|p| p.text_anchor))
        .unwrap_or(TextAnchorV::Top);
    let text_insets = bpr
        .map(|j| parse_text_insets(t, j))
        .or_else(|| ph_template.and_then(|p| p.text_insets))
        .unwrap_or_default();
    let local_list = t
        .direct(body, A, "lstStyle")
        .map(|lst| parse_level_styles(t, lst, theme))
        .unwrap_or_default();
    let category = match ph_type {
        Some("title" | "ctrTitle") => "titleStyle",
        Some("body" | "obj" | "subTitle") => "bodyStyle",
        _ => "otherStyle",
    };

    let mut paragraphs = Vec::new();
    let mut bullets = BTreeMap::new();
    let mut auto_counter: BTreeMap<u8, u32> = BTreeMap::new();

    for (p_idx, p) in t.all(body, A, "p").into_iter().enumerate() {
        let ppr = t.direct(p, A, "pPr");
        let level = ppr
            .and_then(|j| t.nodes[j].attr("lvl"))
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        let mut align = ppr.and_then(|j| t.nodes[j].attr("algn")).map(str::to_owned);

        // Extract bullet / numbering marker.
        if let Some(ppr_id) = ppr
            && t.direct(ppr_id, A, "buNone").is_none()
        {
            if let Some(bu) = t.direct(ppr_id, A, "buChar") {
                let raw = t.nodes[bu].attr("char").unwrap_or("•");
                let sym = if raw.is_empty()
                    || raw.chars().all(|c| c.is_control() || c as u32 >= 0xF000)
                {
                    "•"
                } else {
                    raw
                };
                bullets.insert(p_idx, sym.to_owned());
            } else if let Some(bu_num) = t.direct(ppr_id, A, "buAutoNum") {
                let start = t.nodes[bu_num]
                    .attr("startAt")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1);
                let num = match auto_counter.get(&level) {
                    Some(&prev) => prev + 1,
                    None => start,
                };
                auto_counter.insert(level, num);
                bullets.insert(p_idx, format!("{num}."));
            }
        }

        // Cascade style: master -> placeholder -> local lstStyle -> pPr/defRPr -> run rPr.
        let mut defaults = TextStyle::default();
        let mut inherited_align = None;
        if let Some((al, st)) = master_styles.get(&(category.to_owned(), level)) {
            defaults = st.clone();
            if al.is_some() {
                inherited_align = al.clone();
            }
        }
        if let Some(rgba) = default_text_color
            && defaults.color.is_none()
        {
            defaults.color = Some(format!("{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]));
        }
        if let Some(tmpl) = ph_template {
            if let Some((al, st)) = tmpl.list_defaults.get(&level) {
                defaults.cascade(st);
                if al.is_some() {
                    inherited_align = al.clone();
                }
            }
            if let Some((tmpl_align, tmpl_st)) = tmpl.para_defaults.get(&level) {
                defaults.cascade(tmpl_st);
                if tmpl_align.is_some() {
                    inherited_align = tmpl_align.clone();
                }
            }
        }
        if let Some((al, st)) = local_list.get(&level) {
            defaults.cascade(st);
            if al.is_some() {
                inherited_align = al.clone();
            }
        }
        if align.is_none() {
            align = inherited_align;
        }
        let local_def = ppr
            .and_then(|j| t.direct(j, A, "defRPr"))
            .map(|j| parse_rich_text_style(t, j, theme))
            .unwrap_or_default();
        defaults.cascade(&local_def);

        let mut runs = Vec::new();
        for &child in &t.nodes[p].children {
            let cn = &t.nodes[child];
            if cn.is(A, "br") {
                runs.push(Run {
                    text: "\n".into(),
                    style: defaults.clone(),
                });
                continue;
            }
            if !cn.is(A, "r") && !cn.is(A, "fld") {
                continue;
            }
            if let Some(t_node) = t.direct(child, A, "t") {
                let mut st = defaults.clone();
                if let Some(rpr) = t.direct(child, A, "rPr") {
                    st.cascade(&parse_rich_text_style(t, rpr, theme));
                }
                runs.push(Run {
                    text: t.text(t_node)?,
                    style: st,
                });
            }
        }
        paragraphs.push(Paragraph {
            runs,
            align,
            level,
            default_style: defaults,
        });
    }

    Ok((paragraphs, bullets, text_anchor, text_insets))
}

pub(super) fn parse_rich_text_style(
    t: &Tree,
    rpr: usize,
    theme: &BTreeMap<String, String>,
) -> TextStyle {
    let n = &t.nodes[rpr];
    let font = |tag| {
        t.direct(rpr, A, tag)
            .and_then(|x| t.nodes[x].attr("typeface"))
            .map(str::to_owned)
    };
    let color = t
        .direct(rpr, A, "solidFill")
        .and_then(|sf| parse_color_from_parent(t, sf, theme))
        .map(|rgba| format!("{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]));
    TextStyle {
        latin: font("latin"),
        east_asian: font("ea"),
        size_hundredths: n.attr("sz").and_then(|s| s.parse().ok()),
        bold: n.attr("b").map(is_on),
        italic: n.attr("i").map(is_on),
        underline: n.attr("u").map(str::to_owned),
        color,
    }
}

/// Resolve fill paint inside `container` (`p:spPr`, `p:bgPr`, `p:grpSpPr`, `c:spPr`).
pub(super) fn parse_fill_in_container(
    t: &Tree,
    container: usize,
    part: &str,
    theme: &BTreeMap<String, String>,
    group_fill: Option<&PaintFill>,
) -> PaintFill {
    if t.direct(container, A, "noFill").is_some() {
        return PaintFill::None;
    }
    if t.direct(container, A, "grpFill").is_some() {
        return group_fill.cloned().unwrap_or(PaintFill::None);
    }
    if let Some(sf) = t.direct(container, A, "solidFill")
        && let Some(rgba) = parse_color_from_parent(t, sf, theme)
    {
        return PaintFill::Solid(rgba);
    }
    if let Some(gf) = t.direct(container, A, "gradFill") {
        let angle_deg = t
            .direct(gf, A, "lin")
            .and_then(|lin| t.nodes[lin].attr("ang"))
            .and_then(|v| v.parse::<f64>().ok())
            .map(|a| (a / 60_000.0).rem_euclid(360.0))
            .unwrap_or(0.0);
        let mut stops = Vec::new();
        if let Some(gs_lst) = t.direct(gf, A, "gsLst") {
            for gs in t.all(gs_lst, A, "gs") {
                let pos = t.nodes[gs]
                    .attr("pos")
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|p| (p / 100_000.0).clamp(0.0, 1.0))
                    .unwrap_or(0.0);
                if let Some(rgba) = parse_color_from_parent(t, gs, theme) {
                    stops.push((pos, rgba));
                }
            }
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.len() >= 2 {
            return PaintFill::LinearGradient { angle_deg, stops };
        }
        if let Some((_, c)) = stops.first() {
            return PaintFill::Solid(*c);
        }
    }
    if let Some(bf) = t.direct(container, A, "blipFill")
        && let Some(blip) = t.direct(bf, A, "blip")
        && let Some(rid) = t.nodes[blip]
            .attr("r:embed")
            .or(t.nodes[blip].attr("r:link"))
        && !rid.is_empty()
    {
        return PaintFill::Picture {
            relationship: rid.to_owned(),
            owner_part: part.to_owned(),
        };
    }
    PaintFill::None
}

fn parse_stroke(
    t: &Tree,
    sp_pr: usize,
    theme: &BTreeMap<String, String>,
    fallback_color: Option<[u8; 4]>,
) -> Option<StrokeStyle> {
    let ln = t.direct(sp_pr, A, "ln")?;
    if t.direct(ln, A, "noFill").is_some() {
        return None;
    }
    let color = t
        .direct(ln, A, "solidFill")
        .and_then(|sf| parse_color_from_parent(t, sf, theme))
        .or(fallback_color)?;
    let width_pt = t.nodes[ln]
        .attr("w")
        .and_then(|v| v.parse::<f64>().ok())
        .map(|w| (w / 12_700.0).clamp(0.25, 24.0))
        .unwrap_or(1.0);
    let dash = t
        .direct(ln, A, "prstDash")
        .and_then(|d| t.nodes[d].attr("val"))
        .map(|v| match v {
            "dot" | "sysDot" => DashStyle::Dot,
            "dash" | "lgDash" | "sysDash" => DashStyle::Dash,
            "dashDot" | "lgDashDot" | "lgDashDotDot" | "sysDashDot" => DashStyle::DashDot,
            _ => DashStyle::Solid,
        })
        .unwrap_or(DashStyle::Solid);
    let has_arrow = |tag: &str| {
        t.direct(ln, A, tag)
            .and_then(|e| t.nodes[e].attr("type"))
            .is_some_and(|ty| ty != "none")
    };
    Some(StrokeStyle {
        color,
        width_pt,
        dash,
        head_arrow: has_arrow("headEnd"),
        tail_arrow: has_arrow("tailEnd"),
    })
}

/// Resolve any DrawingML color child into uppercase 6-digit RGB hex string (e.g. for tables).
pub(super) fn parse_color_hex_from_parent(
    t: &Tree,
    parent: usize,
    theme: &BTreeMap<String, String>,
) -> Option<String> {
    parse_color_from_parent(t, parent, theme)
        .map(|rgba| format!("{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]))
}

/// Resolve any DrawingML color child (`srgbClr`, `schemeClr`, `sysClr`, `prstClr`) + color transforms.
pub(super) fn parse_color_from_parent(
    t: &Tree,
    parent: usize,
    theme: &BTreeMap<String, String>,
) -> Option<[u8; 4]> {
    for &child in &t.nodes[parent].children {
        let n = &t.nodes[child];
        if n.namespace != A {
            continue;
        }
        let base_rgb = match n.name.as_str() {
            "srgbClr" => n.attr("val").and_then(parse_hex_rgb),
            "schemeClr" => n
                .attr("val")
                .and_then(|slot| theme.get(slot))
                .and_then(|hex| parse_hex_rgb(hex)),
            "sysClr" => n
                .attr("lastClr")
                .or_else(|| n.attr("val"))
                .and_then(parse_hex_rgb),
            "prstClr" => n.attr("val").and_then(preset_color_rgb),
            _ => None,
        };
        if let Some(rgb) = base_rgb {
            return Some(apply_color_transforms(t, child, rgb));
        }
    }
    None
}

fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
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

/// Apply ECMA-376 DrawingML color transform modifiers (`lumMod`, `lumOff`, `tint`, `shade`, `satMod`, `alpha`, etc.).
pub(super) fn apply_color_transforms(t: &Tree, color_node: usize, base: [u8; 3]) -> [u8; 4] {
    let mut r = f64::from(base[0]) / 255.0;
    let mut g = f64::from(base[1]) / 255.0;
    let mut b = f64::from(base[2]) / 255.0;
    let mut a = 1.0f64;

    for &m in &t.nodes[color_node].children {
        let n = &t.nodes[m];
        if n.namespace != A {
            continue;
        }
        let frac = n
            .attr("val")
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| v / 100_000.0);
        match n.name.as_str() {
            "tint" => {
                if let Some(f) = frac {
                    r = (r * f + (1.0 - f)).clamp(0.0, 1.0);
                    g = (g * f + (1.0 - f)).clamp(0.0, 1.0);
                    b = (b * f + (1.0 - f)).clamp(0.0, 1.0);
                }
            }
            "shade" => {
                if let Some(f) = frac {
                    r = (r * f).clamp(0.0, 1.0);
                    g = (g * f).clamp(0.0, 1.0);
                    b = (b * f).clamp(0.0, 1.0);
                }
            }
            "lumMod" => {
                if let Some(f) = frac {
                    let (h, s, l) = rgb_to_hsl(r, g, b);
                    (r, g, b) = hsl_to_rgb(h, s, (l * f).clamp(0.0, 1.0));
                }
            }
            "lumOff" => {
                if let Some(f) = frac {
                    let (h, s, l) = rgb_to_hsl(r, g, b);
                    (r, g, b) = hsl_to_rgb(h, s, (l + f).clamp(0.0, 1.0));
                }
            }
            "satMod" => {
                if let Some(f) = frac {
                    let (h, s, l) = rgb_to_hsl(r, g, b);
                    (r, g, b) = hsl_to_rgb(h, (s * f).clamp(0.0, 1.0), l);
                }
            }
            "satOff" => {
                if let Some(f) = frac {
                    let (h, s, l) = rgb_to_hsl(r, g, b);
                    (r, g, b) = hsl_to_rgb(h, (s + f).clamp(0.0, 1.0), l);
                }
            }
            "inv" => {
                r = 1.0 - r;
                g = 1.0 - g;
                b = 1.0 - b;
            }
            "comp" => {
                let (h, s, l) = rgb_to_hsl(r, g, b);
                (r, g, b) = hsl_to_rgb((h + 0.5).rem_euclid(1.0), s, l);
            }
            "alpha" => {
                if let Some(f) = frac {
                    a = f.clamp(0.0, 1.0);
                }
            }
            "alphaMod" => {
                if let Some(f) = frac {
                    a = (a * f).clamp(0.0, 1.0);
                }
            }
            "alphaOff" => {
                if let Some(f) = frac {
                    a = (a + f).clamp(0.0, 1.0);
                }
            }
            _ => {}
        }
    }
    [
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
        (a * 255.0).round() as u8,
    ]
}

fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-9 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-9 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-9 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    if s < 1e-9 {
        return (l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue = |mut t: f64| -> f64 {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (hue(h + 1.0 / 3.0), hue(h), hue(h - 1.0 / 3.0))
}

fn preset_color_rgb(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "black" => [0, 0, 0],
        "white" => [255, 255, 255],
        "red" => [255, 0, 0],
        "green" => [0, 128, 0],
        "lime" => [0, 255, 0],
        "blue" => [0, 0, 255],
        "yellow" => [255, 255, 0],
        "cyan" | "aqua" => [0, 255, 255],
        "magenta" | "fuchsia" => [255, 0, 255],
        "silver" => [192, 192, 192],
        "gray" | "grey" => [128, 128, 128],
        "ltGray" | "lightGray" => [211, 211, 211],
        "dkGray" | "darkGray" => [169, 169, 169],
        "maroon" => [128, 0, 0],
        "olive" => [128, 128, 0],
        "purple" => [128, 0, 128],
        "teal" => [0, 128, 128],
        "navy" => [0, 0, 128],
        "orange" => [255, 165, 0],
        "dkOrange" | "darkOrange" => [255, 140, 0],
        "gold" => [255, 215, 0],
        "crimson" => [220, 20, 60],
        "coral" => [255, 127, 80],
        "tomato" => [255, 99, 71],
        "pink" => [255, 192, 203],
        "indigo" => [75, 0, 130],
        "violet" => [238, 130, 238],
        "skyBlue" => [135, 206, 235],
        "steelBlue" => [70, 130, 180],
        "royalBlue" => [65, 105, 225],
        "cornflowerBlue" => [100, 149, 237],
        "slateGray" | "slateGrey" => [112, 128, 144],
        "dkBlue" | "darkBlue" => [0, 0, 139],
        "dkGreen" | "darkGreen" => [0, 100, 0],
        "dkRed" | "darkRed" => [139, 0, 0],
        "beige" => [245, 245, 220],
        "ivory" => [255, 255, 240],
        "linen" => [250, 240, 230],
        "wheat" => [245, 222, 179],
        "tan" => [210, 180, 140],
        "brown" => [165, 42, 42],
        _ => return None,
    })
}

/// Parse an embedded `ppt/charts/chartN.xml` into a render-ready `SlideChart`.
fn parse_chart_tree(t: &Tree, theme: &BTreeMap<String, String>) -> Option<SlideChart> {
    let chart_node = t.under(0, C, "chart")?;
    let plot_area = t.direct(chart_node, C, "plotArea")?;

    let title = t
        .direct(chart_node, C, "title")
        .map(|tn| {
            let mut s = String::new();
            for d in t.descendants(tn) {
                if (t.nodes[d].is(A, "t") || t.nodes[d].is(C, "v"))
                    && let Ok(txt) = t.text(d)
                {
                    s.push_str(&txt);
                }
            }
            s.trim().to_owned()
        })
        .unwrap_or_default();

    let (kind, kind_node) = if let Some(n) = t.direct(plot_area, C, "barChart") {
        let is_bar = t
            .direct(n, C, "barDir")
            .and_then(|d| t.nodes[d].attr("val"))
            == Some("bar");
        (
            if is_bar {
                SlideChartKind::Bar
            } else {
                SlideChartKind::Column
            },
            n,
        )
    } else if let Some(n) = t.direct(plot_area, C, "lineChart") {
        (SlideChartKind::Line, n)
    } else if let Some(n) = t
        .direct(plot_area, C, "pieChart")
        .or_else(|| t.direct(plot_area, C, "doughnutChart"))
    {
        (SlideChartKind::Pie, n)
    } else if let Some(n) = t.direct(plot_area, C, "areaChart") {
        (SlideChartKind::Area, n)
    } else {
        return None;
    };

    let accent_slots = [
        "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    ];
    let mut series = Vec::new();
    for (idx, ser) in t.all(kind_node, C, "ser").into_iter().enumerate() {
        let name = t
            .direct(ser, C, "tx")
            .and_then(|tx| {
                t.under(tx, C, "v")
                    .and_then(|v| t.text(v).ok())
                    .map(|s| s.trim().to_owned())
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("系列 {}", idx + 1));

        let color = t
            .direct(ser, C, "spPr")
            .and_then(|sp| {
                t.direct(sp, A, "solidFill")
                    .and_then(|sf| parse_color_from_parent(t, sf, theme))
                    .or_else(|| {
                        t.direct(sp, A, "ln")
                            .and_then(|ln| t.direct(ln, A, "solidFill"))
                            .and_then(|sf| parse_color_from_parent(t, sf, theme))
                    })
            })
            .or_else(|| {
                let slot = accent_slots[idx % accent_slots.len()];
                theme
                    .get(slot)
                    .and_then(|hex| parse_hex_rgb(hex))
                    .map(|[r, g, b]| [r, g, b, 255])
            });

        let mut categories = Vec::new();
        if let Some(cat) = t.direct(ser, C, "cat")
            && let Some(cache) = t
                .under(cat, C, "strCache")
                .or_else(|| t.under(cat, C, "strLit"))
                .or_else(|| t.under(cat, C, "numCache"))
                .or_else(|| t.under(cat, C, "numLit"))
        {
            for pt in t.all(cache, C, "pt") {
                let v = t
                    .direct(pt, C, "v")
                    .and_then(|v| t.text(v).ok())
                    .unwrap_or_default();
                categories.push(v);
            }
        }

        let mut values = Vec::new();
        if let Some(val_node) = t.direct(ser, C, "val")
            && let Some(cache) = t
                .under(val_node, C, "numCache")
                .or_else(|| t.under(val_node, C, "numLit"))
        {
            for pt in t.all(cache, C, "pt") {
                let v = t
                    .direct(pt, C, "v")
                    .and_then(|v| t.text(v).ok())
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .unwrap_or(0.0);
                values.push(v);
            }
        }
        if !values.is_empty() {
            series.push(SlideChartSeries {
                name,
                color,
                categories,
                values,
            });
        }
    }
    if series.is_empty() {
        return None;
    }
    Some(SlideChart {
        title,
        kind,
        series,
    })
}
