use super::styles::Palette;
use super::*;
use wenlan_calc::color_scale::{ColorScale, Threshold};
pub(super) fn parse(node: &Node, palette: &Palette) -> Option<ColorScale> {
    let stops = node
        .all("cfvo")
        .map(|n| {
            let v = || n.a("val")?.parse::<f64>().ok().filter(|v| v.is_finite());
            Some(match n.a("type")? {
                "min" | "autoMin" => Threshold::Minimum,
                "max" | "autoMax" => Threshold::Maximum,
                "num" => Threshold::Number(v()?),
                "percent" => Threshold::Percent(v()?),
                "percentile" => Threshold::Percentile(v()?),
                _ => return None,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let colors = node
        .all("color")
        .map(|n| palette.resolve(n))
        .collect::<Option<Vec<_>>>()?;
    if stops.len() != colors.len() || !(2..=3).contains(&stops.len()) {
        return None;
    }
    Some(ColorScale {
        distribution: Default::default(),
        stops: stops.into_iter().zip(colors).collect(),
        resolved: vec![],
    })
}

pub(super) fn write(w: &mut dyn Write, scale: &ColorScale) -> io::Result<()> {
    if !(2..=3).contains(&scale.stops.len()) {
        return Err(bad("color scale requires two or three stops"));
    }
    write!(w, "<colorScale>")?;
    for (threshold, _) in &scale.stops {
        let (kind, value) = match threshold {
            Threshold::Minimum => ("min", None),
            Threshold::Maximum => ("max", None),
            Threshold::Number(n) => ("num", Some(n)),
            Threshold::Percent(n) => ("percent", Some(n)),
            Threshold::Percentile(n) => ("percentile", Some(n)),
        };
        if let Some(v) = value {
            if !v.is_finite() {
                return Err(bad("invalid color scale threshold"));
            }
            write!(w, r#"<cfvo type="{kind}" val="{v}"/>"#)?;
        } else {
            write!(w, r#"<cfvo type="{kind}"/>"#)?
        }
    }
    for (_, [r, g, b]) in &scale.stops {
        write!(w, r#"<color rgb="FF{r:02X}{g:02X}{b:02X}"/>"#)?;
    }
    write!(w, "</colorScale>")
}
