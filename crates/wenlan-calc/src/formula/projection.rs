use super::*;
use std::io::{Cursor, Read};
use wenlan_model::{
    id::AxisRunId,
    sheet::{AxisPin, AxisSlice, PinRole},
};

pub use wenlan_model::sheet::FormulaProjection;
fn invalid() -> ModelError {
    ModelError::new("invalid worksheet formula binding payload")
}
fn take<const N: usize>(r: &mut Cursor<&[u8]>) -> Result<[u8; N], ModelError> {
    let mut buf = [0; N];
    r.read_exact(&mut buf).map_err(|_| invalid())?;
    Ok(buf)
}
fn tag(r: &mut Cursor<&[u8]>) -> Result<bool, ModelError> {
    match take::<1>(r)?[0] {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid()),
    }
}
fn append_id(out: &mut Vec<u8>, id: Option<[u8; 16]>) {
    out.push(u8::from(id.is_some()));
    if let Some(id) = id {
        out.extend(id);
    }
}
fn pin(
    ends: (Option<syntax::Coord>, Option<syntax::Coord>),
    axis: &AxisIndex,
    range: bool,
    pins: &mut Vec<AxisPin>,
) -> Result<(), ModelError> {
    let (Some(start), Some(end)) = ends else {
        return Ok(());
    };
    let role = if range {
        PinRole::Range
    } else {
        PinRole::Formula
    };
    if let Some((a, b)) = start
        .id
        .and_then(|(i, o)| axis.rank(i, o))
        .zip(end.id.and_then(|(i, o)| axis.rank(i, o)))
    {
        for slice in axis.slices(a.min(b), a.abs_diff(b) + 1)? {
            pins.push(AxisPin { role, slice });
        }
    } else {
        for (run, first_offset) in [start.id, end.id].into_iter().flatten() {
            pins.push(AxisPin {
                role,
                slice: AxisSlice {
                    run,
                    first_offset,
                    count: 1,
                },
            });
        }
    }
    Ok(())
}
impl FormulaBook {
    /// Permanently represent detached targets as #REF! once undo history no
    /// longer requires their identities. The caller journals this projection
    /// and its reduced pin set in the same revision as the retirement decision.
    pub fn release_detached_targets(
        &mut self,
        sheet: SheetId,
        row: u32,
        col: u32,
    ) -> Result<bool, ModelError> {
        let key = self.key(sheet, row, col).ok_or_else(invalid)?;
        let Some(Entry::Formula(f)) = self.entries.get(&key) else {
            return Ok(false);
        };
        let detached: Vec<_> = f
            .refs
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.sheet.is_some()
                    && self.area(r).is_none()
                    && std::iter::once(r.start)
                        .chain(r.end)
                        .flat_map(|e| [e.row, e.col])
                        .flatten()
                        .any(|c| c.id.is_some())
            })
            .map(|(i, _)| i)
            .collect();
        if detached.is_empty() {
            return Ok(false);
        }
        let Some(Entry::Formula(f)) = self.entries.get_mut(&key) else {
            return Err(invalid());
        };
        for i in detached {
            let r = &mut f.refs[i];
            for end in std::iter::once(&mut r.start).chain(r.end.iter_mut()) {
                for c in [&mut end.row, &mut end.col].into_iter().flatten() {
                    c.id = None;
                }
            }
        }
        self.advance();
        Ok(true)
    }
    fn pins_for(&self, f: &Formula) -> Result<Vec<AxisPin>, ModelError> {
        let mut pins = vec![];
        for r in &f.refs {
            let Some(sheet) = r.sheet.and_then(|id| self.sheets.get(&id)) else {
                continue;
            };
            let end = r.end.unwrap_or(r.start);
            pin(
                (r.start.row, end.row),
                &sheet.rows,
                r.end.is_some(),
                &mut pins,
            )?;
            pin(
                (r.start.col, end.col),
                &sheet.cols,
                r.end.is_some(),
                &mut pins,
            )?;
        }
        pins.sort_by_key(|p| (p.role, p.slice));
        pins.dedup();
        Ok(pins)
    }
    pub fn formula_pins(
        &self,
        sheet: SheetId,
        row: u32,
        col: u32,
    ) -> Result<Vec<AxisPin>, ModelError> {
        let key = self.key(sheet, row, col).ok_or_else(invalid)?;
        match self.entries.get(&key) {
            Some(Entry::Formula(f)) => self.pins_for(f),
            _ => Ok(vec![]),
        }
    }
    pub fn formula_projection(
        &self,
        sheet: SheetId,
        row: u32,
        col: u32,
    ) -> Result<Option<FormulaProjection>, ModelError> {
        let key = self.key(sheet, row, col).ok_or_else(invalid)?;
        let Some(Entry::Formula(f)) = self.entries.get(&key) else {
            return Ok(None);
        };
        let mut out = vec![];
        for r in &f.refs {
            append_id(&mut out, r.sheet.map(|id| id.to_bytes()));
            let name = r.original_name.as_deref().unwrap_or("");
            out.extend(
                u32::try_from(name.len())
                    .map_err(|_| invalid())?
                    .to_le_bytes(),
            );
            out.extend(name.as_bytes());
            for end in std::iter::once(r.start).chain(r.end) {
                for c in [end.row, end.col].into_iter().flatten() {
                    append_id(&mut out, c.id.map(|p| p.0.to_bytes()));
                    if let Some((_, offset)) = c.id {
                        out.extend(offset.to_le_bytes());
                    }
                }
            }
        }
        Ok(Some(FormulaProjection {
            source: f.source.clone(),
            current_source: self.render(f, (0, 0)),
            syntax_version: 1,
            bindings: out,
            pins: self.pins_for(f)?,
        }))
    }
    pub fn restore_formula(
        &mut self,
        sheet: SheetId,
        row: u32,
        col: u32,
        p: &FormulaProjection,
    ) -> Result<(), ModelError> {
        if p.syntax_version != 1 {
            return Err(invalid());
        }
        let input = CellInput::Formula(p.source.clone());
        input.validate()?;
        let key = self.key(sheet, row, col).ok_or_else(invalid)?;
        let mut f = Formula::parse(p.source.clone());
        let mut data = Cursor::new(p.bindings.as_slice());
        for r in &mut f.refs {
            r.sheet = if tag(&mut data)? {
                Some(SheetId::from_bytes(take(&mut data)?)?)
            } else {
                None
            };
            let n = u32::from_le_bytes(take(&mut data)?) as usize;
            let from = data.position() as usize;
            let end = from.checked_add(n).ok_or_else(invalid)?;
            let name = std::str::from_utf8(p.bindings.get(from..end).ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            if name.encode_utf16().count() > 31 || (r.sheet.is_some() != !name.is_empty()) {
                return Err(invalid());
            }
            r.original_name = (!name.is_empty()).then(|| name.into());
            data.set_position(end as u64);
            for e in std::iter::once(&mut r.start).chain(r.end.iter_mut()) {
                for (c, dimension) in [(&mut e.row, AxisKind::Row), (&mut e.col, AxisKind::Column)]
                {
                    if let Some(c) = c {
                        c.id = if tag(&mut data)? {
                            let run = AxisRunId::from_bytes(take(&mut data)?)?;
                            let offset = u32::from_le_bytes(take(&mut data)?);
                            let id = r.sheet.ok_or_else(invalid)?;
                            if let Some(s) = self.sheets.get(&id) {
                                let axis = match dimension {
                                    AxisKind::Row => &s.rows,
                                    AxisKind::Column => &s.cols,
                                };
                                // Detached intervals may remain valid owners of undo/tombstone pins.
                                if axis.rank(run, offset).is_none()
                                    && !axis
                                        .to_model()
                                        .runs
                                        .iter()
                                        .any(|r| r.id == run && offset < r.length)
                                {
                                    return Err(invalid());
                                }
                            }
                            Some((run, offset))
                        } else {
                            None
                        };
                    }
                }
            }
        }
        if data.position() != p.bindings.len() as u64 || self.render(&f, (0, 0)) != p.current_source
        {
            return Err(invalid());
        }
        // A restored formula can have the same source text but different stable targets.
        self.replace_entry(key, row, col, Some(Entry::Formula(f)));
        self.invalidate(VecDeque::from([key]));
        Ok(())
    }
}
