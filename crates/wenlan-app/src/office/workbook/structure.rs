//! Structural edits use the calculation engine to rebind formulas across all sheets.
use super::*;

#[derive(Clone, Copy)]
struct AxisEdit {
    column: bool,
    insert: bool,
    at: u32,
    limit: u32,
}
impl AxisEdit {
    fn rank(&self, n: u32) -> Option<u32> {
        if n < self.at {
            Some(n)
        } else if self.insert {
            (n + 1 < self.limit).then_some(n + 1)
        } else if n == self.at {
            None
        } else {
            Some(n - 1)
        }
    }
    fn span(&self, a: u32, b: u32) -> Option<(u32, u32)> {
        if !self.insert && a == b && a == self.at {
            return None;
        }
        let start = self.rank(a).unwrap_or(self.at);
        let end = self.rank(b).unwrap_or_else(|| {
            if self.insert {
                self.limit - 1
            } else {
                b.saturating_sub(1)
            }
        });
        (start <= end).then_some((start, end))
    }
    fn rect(&self, mut a: Area) -> Option<Area> {
        if self.column {
            (a.left, a.right) = self.span(a.left, a.right)?;
        } else {
            (a.top, a.bottom) = self.span(a.top, a.bottom)?;
        }
        Some(a)
    }
    fn translate<T>(&self, items: &mut BTreeMap<Pos, T>) -> io::Result<()> {
        let mut next = BTreeMap::new();
        for ((r, c), v) in std::mem::take(items) {
            let n = if self.column { c } else { r };
            if let Some(k) = self.rank(n) {
                next.insert(if self.column { (r, k) } else { (k, c) }, v);
            } else if self.insert {
                return Err(invalid("插入会使数据超出工作表边界"));
            }
        }
        *items = next;
        Ok(())
    }
    fn ranges(&self, list: &mut Vec<Area>) {
        list.retain_mut(|a| {
            self.rect(*a).is_some_and(|n| {
                *a = n;
                true
            })
        });
    }
    fn layout(&self, s: &mut Worksheet) -> io::Result<()> {
        self.translate(&mut s.cells)?;
        self.translate(&mut s.notes)?;
        self.ranges(&mut s.merges);
        self.ranges(&mut s.print.areas);
        for r in &mut s.validations {
            self.ranges(&mut r.ranges);
        }
        for r in &mut s.conditions {
            self.ranges(&mut r.ranges);
        }
        s.validations.retain(|v| !v.ranges.is_empty());
        s.conditions.retain(|v| !v.ranges.is_empty());
        if let Some(f) = &mut s.filter {
            if let Some(area) = self.rect(f.area) {
                if self.column {
                    let old = f.area.left;
                    f.values = std::mem::take(&mut f.values)
                        .into_iter()
                        .filter_map(|(k, v)| Some((self.rank(old + k)?.checked_sub(area.left)?, v)))
                        .collect();
                    f.blanks = std::mem::take(&mut f.blanks)
                        .into_iter()
                        .filter_map(|k| self.rank(old + k)?.checked_sub(area.left))
                        .collect();
                }
                f.area = area;
            } else {
                s.filter = None;
            }
        }
        let (repeat, breaks) = if self.column {
            s.columns.retain_mut(|c| {
                self.span(c.first, c.last).is_some_and(|(a, b)| {
                    c.first = a;
                    c.last = b;
                    true
                })
            });
            (&mut s.print.repeat_columns, &mut s.print.column_breaks)
        } else {
            s.rows = std::mem::take(&mut s.rows)
                .into_iter()
                .filter_map(|(r, v)| Some((self.rank(r)?, v)))
                .collect();
            (&mut s.print.repeat_rows, &mut s.print.row_breaks)
        };
        *repeat = repeat.and_then(|(a, b)| self.span(a, b));
        breaks.retain_mut(|v| {
            self.rank(*v).is_some_and(|n| {
                *v = n;
                true
            })
        });
        if let Some(p) = &mut s.pane {
            let frozen = if self.column {
                &mut p.columns
            } else {
                &mut p.rows
            };
            if self.at < *frozen {
                *frozen = if self.insert {
                    *frozen + 1
                } else {
                    *frozen - 1
                };
            }
            p.top_left = Some(address((p.rows, p.columns)));
        }
        Ok(())
    }
}
#[derive(Clone)]
pub(super) struct AxisHistory {
    pub(super) sheet: usize,
    edit: AxisEdit,
    engine: wenlan_calc::formula::StructureUndo,
    layout: Box<Worksheet>,
    removed: Vec<(Pos, Cell)>,
}
impl AxisHistory {
    pub(super) fn swap(&mut self, data: &mut Data, redo: bool) -> io::Result<()> {
        let calc = Arc::make_mut(&mut data.calc);
        if redo {
            calc.redo_structure(&mut self.engine)
        } else {
            calc.undo_structure(&mut self.engine)
        }
        .map_err(invalid)?;
        let sheet = &mut data.book.sheets[self.sheet];
        let old = Book::capture_layout(sheet, None);
        let edit = AxisEdit {
            insert: if redo {
                self.edit.insert
            } else {
                !self.edit.insert
            },
            ..self.edit
        };
        // Dropped cells on a deletion are the only cell payload in the command.
        edit.translate(&mut sheet.cells)?;
        if !redo && !self.edit.insert {
            sheet.cells.extend(self.removed.iter().cloned());
        }
        Book::restore_layout(sheet, std::mem::replace(&mut self.layout, old), None);
        Book::sync_structure(data);
        Ok(())
    }
}
impl Book {
    pub(super) fn edit_axis(&mut self, column: bool, insert: bool) -> io::Result<bool> {
        use wenlan_model::id::AxisRunId;
        let id = self.sheet().id;
        // Embedded objects and formula-based rules have additional source/anchor references outside the cell grid.
        let affected = self.data.book.objects.charts.iter().any(|c| {
            c.sheet == id
                || c.series.iter().any(|s| {
                    [&s.category_ref, &s.value_ref]
                        .iter()
                        .any(|f| f.contains(&self.sheet().name))
                })
        }) || self
            .data
            .book
            .objects
            .pivots
            .iter()
            .any(|p| p.sheet == id || p.definition.source_sheet == id);
        if affected {
            return Err(invalid("此行列操作涉及图表或透视表的数据源"));
        }
        let edit = AxisEdit {
            column,
            insert,
            at: if column { self.focus.1 } else { self.focus.0 },
            limit: if column { MAX_COLUMNS } else { MAX_ROWS },
        };
        let fresh = AxisRunId::from_bytes(*uuid::Uuid::now_v7().as_bytes()).map_err(invalid)?;
        let i = self.active;
        let d = Arc::make_mut(&mut self.data);
        let sheet = &mut d.book.sheets[i];
        let edge = |&(r, c): &Pos| if column { c } else { r };
        if insert
            && (sheet
                .cells
                .keys()
                .chain(sheet.notes.keys())
                .any(|p| edge(p) == edit.limit - 1)
                || sheet.merges.iter().any(|r| {
                    if column {
                        r.right == edit.limit - 1
                    } else {
                        r.bottom == edit.limit - 1
                    }
                }))
        {
            return Err(invalid("插入将挤出末行或末列的对象"));
        }
        let removed = if insert {
            vec![]
        } else {
            sheet
                .cells
                .iter()
                .filter(|(p, _)| edge(p) == edit.at)
                .map(|(&p, c)| (p, c.clone()))
                .collect()
        };
        let layout = Self::capture_layout(sheet, None);
        let calc = Arc::make_mut(&mut d.calc);
        let engine = match (column, insert) {
            (false, true) => calc.insert_rows(id, edit.at, 1, fresh),
            (true, true) => calc.insert_cols(id, edit.at, 1, fresh),
            (false, false) => calc.delete_rows(id, edit.at, 1, fresh),
            (true, false) => calc.delete_cols(id, edit.at, 1, fresh),
        }
        .map_err(invalid)?;
        edit.layout(sheet)?;
        Self::sync_structure(d);
        self.remember(History::Axis(AxisHistory {
            sheet: i,
            edit,
            engine,
            layout,
            removed,
        }));
        Ok(true)
    }
}
