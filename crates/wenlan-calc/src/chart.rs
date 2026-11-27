//! Numeric series read formula results from the same snapshot as labels. Empty and error cells form gaps.
use crate::{GridRead, Rect, Scalar, rules::BoundRect, sort::display};
use wenlan_model::{
    ModelError,
    sheet::{Address, AxisPin, ColId, PinRole, Sheet},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Scatter,
}
#[derive(Clone, Debug)]
pub struct Chart {
    pub kind: Kind,
    pub area: BoundRect,
    pub label: ColId,
    pub series: Vec<(ColId, [u8; 3])>,
    pub title: String,
    /// The native two-cell drawing anchor is independent of the referenced data range.
    /// Older version-one payloads receive the historical C2–K17 placement when first opened.
    pub placement: Option<Placement>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub cells: BoundRect,
    /// X and Y offsets from the corresponding cell edge, in English Metric Units.
    pub from_offset_emu: (u32, u32),
    pub to_offset_emu: (u32, u32),
}
impl Placement {
    pub fn new(
        sheet: &Sheet,
        cells: Rect,
        from_offset_emu: (u32, u32),
        to_offset_emu: (u32, u32),
    ) -> Result<Self, ModelError> {
        if cells.right == cells.left && from_offset_emu.0 >= to_offset_emu.0
            || cells.bottom == cells.top && from_offset_emu.1 >= to_offset_emu.1
        {
            return Err(ModelError::new("chart placement has no extent"));
        }
        Ok(Self {
            cells: BoundRect::bind(sheet, cells)?,
            from_offset_emu,
            to_offset_emu,
        })
    }
    pub fn resolve(self, sheet: &Sheet) -> Result<Rect, ModelError> {
        if self.cells.sheet != sheet.id {
            return Err(ModelError::new("chart placement sheet mismatch"));
        }
        let a = sheet
            .address_of(self.cells.first.0, self.cells.first.1)
            .ok_or_else(|| ModelError::new("detached first chart anchor"))?;
        let b = sheet
            .address_of(self.cells.last.0, self.cells.last.1)
            .ok_or_else(|| ModelError::new("detached last chart anchor"))?;
        Rect::new(a.row(), a.column(), b.row(), b.column())
    }
}
impl Chart {
    pub fn new(sheet: &Sheet, area: Rect, kind: Kind) -> Result<Self, ModelError> {
        Self::with_theme(
            sheet,
            area,
            kind,
            &wenlan_model::drawing::Theme::corporate_clean_light(),
        )
    }
    pub fn with_theme(
        sheet: &Sheet,
        area: Rect,
        kind: Kind,
        theme: &wenlan_model::drawing::Theme,
    ) -> Result<Self, ModelError> {
        use wenlan_model::drawing::ColorToken;
        let bounds = BoundRect::bind(sheet, area)?;
        if area.top == area.bottom || area.left == area.right {
            return Err(ModelError::new("chart requires headers, labels and values"));
        }
        let palette = [
            ColorToken::Primary,
            ColorToken::WorkspaceSheet,
            ColorToken::WorkspaceDeck,
            ColorToken::WorkspaceBase,
            ColorToken::Whiteboard,
            ColorToken::Warning,
        ]
        .map(|role| {
            let c = theme.color(role);
            [c.r, c.g, c.b]
        });
        let (_, label) = sheet
            .ids_at(Address::new(area.top, area.left)?)
            .ok_or_else(|| ModelError::new("missing chart label column"))?;
        let mut series = vec![];
        for col in area.left + 1..=area.right {
            let (_, id) = sheet
                .ids_at(Address::new(area.top, col)?)
                .ok_or_else(|| ModelError::new("missing chart series column"))?;
            series.push((id, palette[series.len() % palette.len()]));
        }
        Ok(Self {
            kind,
            area: bounds,
            label,
            series,
            title: String::new(),
            placement: Some(Self::legacy_placement(sheet)?),
        })
    }
    fn legacy_placement(sheet: &Sheet) -> Result<Placement, ModelError> {
        Placement::new(sheet, Rect::new(1, 2, 16, 10)?, (0, 0), (0, 0))
    }
    pub fn place(
        &mut self,
        sheet: &Sheet,
        cells: Rect,
        from_offset_emu: (u32, u32),
        to_offset_emu: (u32, u32),
    ) -> Result<(), ModelError> {
        self.placement = Some(Placement::new(
            sheet,
            cells,
            from_offset_emu,
            to_offset_emu,
        )?);
        Ok(())
    }
    pub fn placement_on(&self, sheet: &Sheet) -> Result<Placement, ModelError> {
        match self.placement {
            Some(p) if p.cells.sheet == sheet.id => Ok(p),
            None if self.area.sheet == sheet.id => Self::legacy_placement(sheet),
            _ => Err(ModelError::new("chart is not placed on this sheet")),
        }
    }
    pub fn pins(&self, sheet: &Sheet) -> Result<Vec<AxisPin>, ModelError> {
        let mut pins = Vec::new();
        if self.area.sheet == sheet.id {
            pins = self.area.pins(sheet, PinRole::Chart)?;
            for col in std::iter::once(self.label).chain(self.series.iter().map(|v| v.0)) {
                crate::rules::protect_column(&mut pins, col, PinRole::Chart);
            }
        }
        if let Ok(placement) = self.placement_on(sheet) {
            for (row, col) in [placement.cells.first, placement.cells.last] {
                pins.push(AxisPin {
                    role: PinRole::Anchor,
                    slice: wenlan_model::sheet::AxisSlice {
                        run: row.run,
                        first_offset: row.offset,
                        count: 1,
                    },
                });
                crate::rules::protect_column(&mut pins, col, PinRole::Anchor);
            }
        }
        if pins.is_empty() {
            return Err(ModelError::new(
                "sheet is neither the chart source nor its placement",
            ));
        }
        Ok(pins)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub title: String,
    pub color: [u8; 3],
    /// Zero-based category index -> numeric value. Missing entries are gaps.
    pub values: std::collections::BTreeMap<u32, f64>,
}
#[derive(Clone, Debug, Default)]
pub struct ChartCache {
    pub labels: std::collections::BTreeMap<u32, String>,
    pub category_count: u32,
    pub series: Vec<Series>,
    pub revision: Option<u64>,
    geometry: Option<(Rect, u32, Vec<(u32, [u8; 3])>, wenlan_model::id::SheetId)>,
}
impl ChartCache {
    /// Changed rectangles are the dirty inputs and recalculated outputs since the cached revision.
    /// A missing change set means full refresh. Supply geometry_changed after axis permutation.
    pub fn refresh(
        &mut self,
        chart: &Chart,
        sheet: &Sheet,
        grid: &impl GridRead,
        revision: u64,
        changes: Option<&[Rect]>,
        geometry_changed: bool,
    ) -> Result<usize, ModelError> {
        if self.revision.is_some_and(|v| v > revision) {
            return Err(ModelError::new("stale chart refresh"));
        }
        let area = chart
            .area
            .resolve(sheet)
            .ok_or_else(|| ModelError::new("detached chart range"))?;
        let col = |id| {
            sheet
                .address_of(chart.area.first.0, id)
                .map(|a| a.column())
                .ok_or_else(|| ModelError::new("detached chart series"))
        };
        let label = col(chart.label)?;
        let series = chart
            .series
            .iter()
            .map(|(c, color)| Ok((col(*c)?, *color)))
            .collect::<Result<Vec<_>, ModelError>>()?;
        let geom = (area, label, series, sheet.id);
        let full = geometry_changed || self.geometry.as_ref() != Some(&geom) || changes.is_none();
        let names = geom
            .2
            .iter()
            .map(|(c, _)| {
                Ok(Address::new(0, *c)?
                    .to_string()
                    .trim_end_matches('1')
                    .to_owned()
                    + " 列")
            })
            .collect::<Result<Vec<_>, ModelError>>()?;
        let index = geom
            .2
            .iter()
            .enumerate()
            .map(|(i, (c, _))| (*c, i))
            .collect::<std::collections::BTreeMap<_, _>>();
        if index.len() != geom.2.len() {
            return Err(ModelError::new("duplicate chart series column"));
        }
        self.category_count = area.bottom - area.top;
        if full {
            self.labels.clear();
            self.series = geom
                .2
                .iter()
                .enumerate()
                .map(|(i, (_, color))| Series {
                    title: names[i].clone(),
                    color: *color,
                    values: Default::default(),
                })
                .collect();
        }
        let all = [area];
        let dirty = if full {
            &all[..]
        } else {
            changes.unwrap_or_default()
        };
        let mut reads = 0;
        // Empty values need no storage. For a changed region, remove its previous materialized values
        // first so deletes and formula results becoming blank invalidate the cache as well.
        for r in dirty {
            if !area.intersects(*r) {
                continue;
            }
            let section = Rect {
                top: area.top.max(r.top),
                bottom: area.bottom.min(r.bottom),
                left: area.left.max(r.left),
                right: area.right.min(r.right),
            };
            let start = section.top.saturating_sub(area.top + 1);
            let end = section.bottom.saturating_sub(area.top + 1);
            if !full {
                if section.bottom > area.top && (section.left..=section.right).contains(&label) {
                    clear_span(&mut self.labels, start, end);
                }
                for (_, i) in index.range(section.left..=section.right) {
                    if section.bottom > area.top {
                        clear_span(&mut self.series[*i].values, start, end);
                    }
                    if section.top == area.top {
                        self.series[*i].title = names[*i].clone();
                    }
                }
            }
            grid.visit(sheet.id, section, &mut |row, c, v| {
                if row > area.top && c == label {
                    let text = display(&v);
                    if !text.is_empty() {
                        self.labels.insert(row - area.top - 1, text);
                    }
                    reads += 1;
                }
                if let Some(&i) = index.get(&c) {
                    reads += 1;
                    if row == area.top {
                        let name = display(&v);
                        if !name.is_empty() {
                            self.series[i].title = name;
                        }
                    } else if let Scalar::Number(n) = v {
                        if n.is_finite() {
                            self.series[i].values.insert(row - area.top - 1, n);
                        }
                    }
                }
            });
        }
        self.geometry = Some(geom);
        self.revision = Some(revision);
        Ok(reads)
    }
}
fn clear_span<T>(map: &mut std::collections::BTreeMap<u32, T>, start: u32, end: u32) {
    let keys = map.range(start..=end).map(|(&k, _)| k).collect::<Vec<_>>();
    for k in keys {
        map.remove(&k);
    }
}
