//! Resolve authored color stops when the worksheet values change.
use super::*;
use wenlan_ooxml::docx::Element;
type Scales = BTreeMap<(SheetId, u32), Scale>;

#[derive(Clone)]
enum Threshold {
    Minimum,
    Maximum,
    Number(f64),
    Percent(f64),
    Percentile(f64),
}
#[derive(Clone)]
pub(super) struct Scale {
    stops: Vec<(Threshold, [u8; 3])>,
    resolved: Vec<(f64, [u8; 3])>,
}
impl Scale {
    fn parse(node: &Element) -> Option<Self> {
        let thresholds = node
            .elements()
            .filter(|e| e.local() == "cfvo")
            .map(|v| {
                let n = || v.attr("val")?.parse::<f64>().ok().filter(|v| v.is_finite());
                Some(match v.attr("type")? {
                    "min" | "autoMin" => Threshold::Minimum,
                    "max" | "autoMax" => Threshold::Maximum,
                    "num" => Threshold::Number(n()?),
                    "percent" => Threshold::Percent(n()?),
                    "percentile" => Threshold::Percentile(n()?),
                    _ => return None,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let colors = node
            .elements()
            .filter(|e| e.local() == "color")
            .map(|e| {
                let rgba = e.attr("rgb")?;
                if !matches!(rgba.len(), 6 | 8) || !rgba.is_ascii() {
                    return None;
                }
                let rgb = u32::from_str_radix(&rgba[rgba.len() - 6..], 16)
                    .ok()?
                    .to_be_bytes();
                Some([rgb[1], rgb[2], rgb[3]])
            })
            .collect::<Option<Vec<_>>>()?;
        if thresholds.len() != colors.len() || !(2..=3).contains(&colors.len()) {
            return None;
        }
        Some(Self {
            stops: thresholds.into_iter().zip(colors).collect(),
            resolved: vec![],
        })
    }
    fn resolve(&mut self, sheet: &Worksheet, areas: &[Area]) {
        self.resolved.clear();
        let mut values: Vec<_> = sheet
            .cells
            .iter()
            .filter_map(|(&(r, c), cell)| {
                if let Scalar::Number(n) = cell.value
                    && n.is_finite()
                    && areas.iter().any(|a| a.contains(r, c))
                {
                    Some(n)
                } else {
                    None
                }
            })
            .collect();
        if values.is_empty() {
            return;
        }
        if self
            .stops
            .iter()
            .any(|(v, _)| matches!(v, Threshold::Percentile(_)))
        {
            values.sort_unstable_by(f64::total_cmp);
        }
        let (min, max) = values
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
                (lo.min(v), hi.max(v))
            });
        for (stop, color) in &self.stops {
            let value = match *stop {
                Threshold::Minimum => min,
                Threshold::Maximum => max,
                Threshold::Number(v) => v,
                Threshold::Percent(p) => min + (max - min) * p.clamp(0., 100.) / 100.,
                Threshold::Percentile(p) => {
                    let index = (values.len() - 1) as f64 * p.clamp(0., 100.) / 100.;
                    let a = values[index.floor() as usize];
                    a + (values[index.ceil() as usize] - a) * index.fract()
                }
            };
            self.resolved.push((value, *color));
        }
    }
    pub(super) fn color(&self, v: f64) -> Option<[u8; 3]> {
        let &(first, color) = self.resolved.first()?;
        if v <= first {
            return Some(color);
        }
        for w in self.resolved.windows(2) {
            let ((low, a), (high, b)) = (w[0], w[1]);
            if v <= high && high > low {
                let ratio = (v - low) / (high - low);
                return Some(std::array::from_fn(|i| {
                    (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * ratio).round() as u8
                }));
            }
        }
        self.resolved.last().map(|p| p.1)
    }
}
pub(super) fn read<R: Read + std::io::Seek>(
    pkg: &mut Package<R>,
    sheets: &[Worksheet],
) -> io::Result<Scales> {
    let mut scales = Scales::new();
    for sheet in sheets
        .iter()
        .filter(|s| s.conditions.iter().any(|r| r.kind == "colorScale"))
    {
        // Use the OOXML reader's document budget for this optional projection.
        const MAX_XML: u64 = 64 << 20;
        let mut bytes = Vec::new();
        pkg.xml_part(&sheet.part)?
            .take(MAX_XML + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_XML {
            continue;
        }
        let Some(root) = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|xml| Element::from_xml(xml).ok())
        else {
            continue;
        };
        for group in root
            .elements()
            .filter(|e| e.local() == "conditionalFormatting")
        {
            for rule in group.elements().filter(|e| e.local() == "cfRule") {
                if let Some(p) = rule.attr("priority").and_then(|s| s.parse().ok())
                    && let Some(scale) = rule
                        .elements()
                        .find(|e| e.local() == "colorScale")
                        .and_then(Scale::parse)
                {
                    scales.insert((sheet.id, p), scale);
                }
            }
        }
    }
    refresh(&mut scales, sheets);
    Ok(scales)
}
pub(super) fn refresh(scales: &mut Scales, sheets: &[Worksheet]) {
    for ((id, priority), scale) in scales {
        if let Some(sheet) = sheets.iter().find(|s| s.id == *id)
            && let Some(rule) = sheet
                .conditions
                .iter()
                .find(|r| r.priority == *priority && r.kind == "colorScale")
        {
            scale.resolve(sheet, &rule.ranges);
        }
    }
}
