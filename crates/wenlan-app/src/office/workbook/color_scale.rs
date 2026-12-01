use super::*;

type Scales = BTreeMap<(SheetId, u32), Scale>;
pub(super) use wenlan_calc::color_scale::ColorScale as Scale;
pub(super) fn refresh(scales: &mut Scales, sheets: &[Worksheet]) {
    for ((id, priority), scale) in scales {
        if let Some(sheet) = sheets.iter().find(|s| s.id == *id)
            && let Some(rule) = sheet
                .conditions
                .iter()
                .find(|r| r.priority == *priority && r.kind == "colorScale")
        {
            scale.resolve(
                sheet
                    .cells
                    .iter()
                    .filter_map(|(&(r, c), cell)| match cell.value {
                        Scalar::Number(v) if rule.ranges.iter().any(|a| a.contains(r, c)) => {
                            Some(v)
                        }
                        _ => None,
                    }),
            );
        }
    }
}

pub(super) fn update(
    scales: &mut Scales,
    sheets: &[Worksheet],
    changes: BTreeMap<(SheetId, Pos), Option<f64>>,
) {
    for ((id, priority), scale) in scales {
        let Some(s) = sheets.iter().find(|s| s.id == *id) else {
            continue;
        };
        let Some(rule) = s
            .conditions
            .iter()
            .find(|r| r.priority == *priority && r.kind == "colorScale")
        else {
            continue;
        };
        let mut changed = false;
        for (&(_, pos), &before) in changes.range((*id, (0, 0))..=(*id, (u32::MAX, u32::MAX))) {
            if rule.ranges.iter().any(|a| a.contains(pos.0, pos.1)) {
                let after = s.cells.get(&pos).and_then(numeric);
                if before != after {
                    scale.update_values(before, after);
                    changed = true;
                }
            }
        }
        if changed {
            scale.refresh();
        }
    }
}
pub(super) fn numeric(cell: &Cell) -> Option<f64> {
    if let Scalar::Number(n) = cell.value {
        Some(n)
    } else {
        None
    }
}
