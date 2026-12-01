use super::*;
#[derive(Clone)]
pub(in crate::office) struct Checklist {
    pub col: u32,
    pub area: Area,
    pub items: Vec<FilterChecklistItem>,
    pub search: String,
}
impl Book {
    pub(super) fn data_area(&self) -> Area {
        let a = self.area();
        if a.top != a.bottom || a.left != a.right {
            return a;
        }
        let mut r = a;
        for &(y, x) in self.sheet().cells.keys() {
            r.top = r.top.min(y);
            r.left = r.left.min(x);
            r.bottom = r.bottom.max(y);
            r.right = r.right.max(x);
        }
        r
    }
    pub(super) fn toggle_filter(&mut self) -> io::Result<bool> {
        let a = self.data_area();
        self.change_layout(None, |d, i| {
            let s = &mut d.book.sheets[i];
            let next = if s.filter.is_none() {
                Some(SheetFilter {
                    area: a,
                    values: BTreeMap::new(),
                    blanks: BTreeSet::new(),
                })
            } else {
                None
            };
            set_filter(s, next);
            Ok(())
        })
    }
    pub(super) fn open_filter(&mut self, col: u32) -> io::Result<bool> {
        let s = self.sheet();
        let area = s
            .filter
            .as_ref()
            .map(|f| f.area)
            .unwrap_or_else(|| self.data_area());
        if col < area.left || col > area.right {
            return Err(invalid("请选择筛选区域内的列"));
        }
        let k = col - area.left;
        let mut counts = BTreeMap::new();
        let mut filled = 0usize;
        if area.top < area.bottom {
            for (&(_, c), cell) in s
                .cells
                .range((area.top + 1, 0)..=(area.bottom, MAX_COLUMNS - 1))
            {
                if c == col {
                    let label = cell.value.to_string();
                    if !label.is_empty() {
                        *counts.entry(label).or_insert(0) += 1;
                        filled += 1;
                    }
                }
            }
        }
        let blank = (area.bottom - area.top) as usize - filled;
        if blank > 0 {
            counts.insert(String::new(), blank);
        }
        let old = s.filter.as_ref().and_then(|f| f.values.get(&k));
        let items = counts
            .into_iter()
            .map(|(label, count)| {
                let checked = old.is_none_or(|v| {
                    v.contains(&label)
                        || label.is_empty()
                            && s.filter.as_ref().is_some_and(|f| f.blanks.contains(&k))
                });
                FilterChecklistItem {
                    label,
                    count,
                    checked,
                }
            })
            .collect();
        self.workspace.form = None;
        self.workspace.filter = Some(Checklist {
            col,
            area,
            items,
            search: String::new(),
        });
        Ok(false)
    }
    pub(super) fn finish_filter(&mut self, e: SheetEvent) -> io::Result<bool> {
        self.check_unlocked()?;
        let f = self
            .workspace
            .filter
            .as_ref()
            .ok_or_else(|| invalid("请选择筛选列"))?
            .clone();
        if let SheetEvent::FilterSort(up) = e {
            let result = self.sort_keys(f.area, f.col, up, None, Some(true))?;
            self.workspace.filter = None;
            return Ok(result);
        }
        let k = f.col - f.area.left;
        let clear = matches!(e, SheetEvent::FilterClear) || f.items.iter().all(|it| it.checked);
        let changed = self.change_layout(None, |d, i| {
            let s = &mut d.book.sheets[i];
            let mut next = s.filter.clone().unwrap_or(SheetFilter {
                area: f.area,
                values: BTreeMap::new(),
                blanks: BTreeSet::new(),
            });
            next.blanks.remove(&k);
            next.values.remove(&k);
            if !clear {
                let values = f
                    .items
                    .iter()
                    .filter(|it| it.checked)
                    .map(|it| it.label.clone())
                    .collect::<Vec<_>>();
                if values.iter().any(String::is_empty) {
                    next.blanks.insert(k);
                }
                next.values
                    .insert(k, values.into_iter().filter(|v| !v.is_empty()).collect());
            }
            set_filter(s, Some(next));
            Ok(())
        })?;
        self.workspace.filter = None;
        Ok(changed)
    }
}
pub(in crate::office::workbook) fn rejected(s: &Worksheet, f: &SheetFilter, row: u32) -> bool {
    row > f.area.top
        && row <= f.area.bottom
        && f.values.iter().any(|(k, v)| {
            let value = s
                .cells
                .get(&(row, f.area.left + *k))
                .map(|c| c.value.to_string())
                .unwrap_or_default();
            if value.is_empty() {
                !f.blanks.contains(k) && !v.contains(&value)
            } else {
                !v.contains(&value)
            }
        })
}
fn set_filter(s: &mut Worksheet, next: Option<SheetFilter>) {
    let old = s.filter.take();
    let old_rows = old.as_ref().map(|f| f.area);
    let new_rows = next.as_ref().map(|f| f.area);
    let mut ranges = [old_rows, new_rows].into_iter().flatten();
    if let Some(first) = ranges.next() {
        let (mut lo, mut hi) = (first.top, first.bottom);
        for area in ranges {
            lo = lo.min(area.top);
            hi = hi.max(area.bottom);
        }
        for row in lo..=hi {
            let was = old.as_ref().is_some_and(|f| rejected(s, f, row));
            let now = next.as_ref().is_some_and(|f| rejected(s, f, row));
            if now {
                if !was && s.rows.get(&row).is_some_and(|r| r.hidden) {
                    s.filter_manual_rows.insert(row);
                }
                s.rows.entry(row).or_default().hidden = true;
            } else if was && let Some(v) = s.rows.get_mut(&row) {
                v.hidden = s.filter_manual_rows.remove(&row);
                if *v == Default::default() {
                    s.rows.remove(&row);
                }
            }
        }
    }
    s.filter = next;
}
