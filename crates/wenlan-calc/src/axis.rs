//! Sparse axis geometry and structural edits. Ranks include hidden identities;
//! pixel offsets and visible counts omit them. All coordinates are zero based.
mod tree;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tree::Tree;
use wenlan_model::{
    ModelError,
    id::AxisRunId,
    sheet::{Axis, AxisEdit, AxisRun, AxisSegment, AxisSlice, AxisSpan, AxisSplice, MAX_ROWS},
};

static SERIAL: AtomicU64 = AtomicU64::new(1);
fn serial() -> u64 {
    SERIAL.fetch_add(1, Ordering::Relaxed)
}
fn err(message: &str) -> ModelError {
    ModelError::new(message)
}
type Result<T> = std::result::Result<T, ModelError>;
#[derive(Clone, Debug)]
pub struct AxisIndex {
    tree: Tree,
    runs: Vec<AxisRun>,
    allocated: BTreeSet<AxisRunId>,
    state: u64,
}
#[derive(Clone, Debug)]
pub struct AxisChange {
    pub removed: Vec<AxisSlice>,
    pub added: Vec<AxisSlice>,
    pub edit: Arc<AxisEdit>,
    original: Arc<AxisEdit>,
    before: u64,
    after: u64,
}
pub(super) fn push_span(out: &mut Vec<AxisSpan>, span: AxisSpan) {
    if let Some(last) = out.last_mut()
        && last.hidden == span.hidden
        && last.pixels == span.pixels
        && last.slice.run == span.slice.run
        && last.slice.end() == Some(span.slice.first_offset)
    {
        last.slice.count += span.slice.count;
        return;
    }
    out.push(span);
}
fn spans_len(spans: &[AxisSpan]) -> u32 {
    spans.iter().map(|s| s.slice.count).sum()
}
fn resize_range(axis: &AxisIndex, at: u32, count: u32) -> Result<()> {
    if count == 0 || at.checked_add(count).is_none_or(|end| end > axis.len()) {
        Err(err("empty or out-of-bounds axis interval"))
    } else {
        Ok(())
    }
}
impl AxisIndex {
    pub fn from_model(axis: &Axis, default_px: u32) -> Result<Self> {
        let spans = axis
            .segments
            .iter()
            .map(|s| AxisSpan {
                slice: AxisSlice {
                    run: s.run,
                    first_offset: s.first,
                    count: s.length,
                },
                hidden: s.hidden,
                pixels: None,
            })
            .collect::<Vec<_>>();
        Self::from_spans(&axis.runs, &spans, default_px)
    }
    /// Open persisted geometry without expanding any run into individual identities.
    pub fn from_spans(runs: &[AxisRun], spans: &[AxisSpan], default_px: u32) -> Result<Self> {
        if default_px == 0 || spans.iter().any(|s| s.pixels == Some(0)) {
            return Err(err("axis dimension must be positive"));
        }
        let len = spans
            .iter()
            .try_fold(0u32, |n, s| n.checked_add(s.slice.count))
            .filter(|n| *n > 0 && *n <= MAX_ROWS)
            .ok_or_else(|| err("invalid logical axis extent"))?;
        let axis = Axis {
            runs: runs.to_vec(),
            segments: spans
                .iter()
                .map(|s| AxisSegment {
                    run: s.slice.run,
                    first: s.slice.first_offset,
                    length: s.slice.count,
                    hidden: s.hidden,
                })
                .collect(),
        };
        axis.validate_length(len)?;
        let mut tree = Tree::new(default_px);
        tree.replace(0, 0, spans);
        Ok(Self {
            tree,
            runs: runs.to_vec(),
            allocated: runs.iter().map(|r| r.id).collect(),
            state: serial(),
        })
    }
    pub fn len(&self) -> u32 {
        self.tree.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn visible_len(&self) -> u32 {
        self.tree.visible_len()
    }
    pub fn segment_count(&self) -> usize {
        self.tree.segment_count()
    }
    /// Number of AVL levels, exposed for sparse-grid performance measurements.
    pub fn tree_height(&self) -> u8 {
        self.tree.depth()
    }
    pub fn pixel_at(&self, rank: u32) -> Option<u64> {
        self.tree.pixel_at(rank)
    }
    pub fn rank_at_pixel(&self, pixel: u64) -> Option<u32> {
        self.tree.rank_at_pixel(pixel)
    }
    pub fn rank(&self, run: AxisRunId, offset: u32) -> Option<u32> {
        self.tree.rank(run, offset)
    }
    pub fn id_at(&self, rank: u32) -> Option<(AxisRunId, u32)> {
        self.tree
            .lookup(rank)
            .map(|(span, off, _)| (span.slice.run, span.slice.first_offset + off))
    }
    pub fn spans(&self) -> Vec<AxisSpan> {
        self.tree.spans(0, self.len())
    }
    pub fn slices(&self, start: u32, count: u32) -> Result<Vec<AxisSlice>> {
        if start.checked_add(count).is_none_or(|end| end > self.len()) {
            return Err(err("axis range outside logical extent"));
        }
        Ok(self
            .tree
            .spans(start, count)
            .into_iter()
            .map(|s| s.slice)
            .collect())
    }
    pub fn to_model(&self) -> Axis {
        let mut spans = Vec::new();
        for s in self.spans() {
            push_span(&mut spans, AxisSpan { pixels: None, ..s });
        }
        Axis {
            runs: self.runs.clone(),
            segments: spans
                .into_iter()
                .map(|s| AxisSegment {
                    run: s.slice.run,
                    first: s.slice.first_offset,
                    length: s.slice.count,
                    hidden: s.hidden,
                })
                .collect(),
        }
    }
    fn change(
        &mut self,
        edit: AxisEdit,
        removed: Vec<AxisSlice>,
        added: Vec<AxisSlice>,
    ) -> AxisChange {
        let before = self.state;
        let after = serial();
        for s in &edit.splices {
            self.tree.replace(s.at, spans_len(&s.before), &s.after);
        }
        if let Some(r) = &edit.allocated {
            self.allocated.insert(r.id);
            self.runs.push(r.clone());
        }
        self.state = after;
        let edit = Arc::new(edit);
        AxisChange {
            original: edit.clone(),
            edit,
            removed,
            added,
            before,
            after,
        }
    }
    fn shift(&mut self, at: u32, count: u32, fresh: AxisRunId, insert: bool) -> Result<AxisChange> {
        resize_range(self, at, count)?;
        if self.allocated.contains(&fresh) {
            return Err(err("axis run identity was already issued"));
        }
        let (del, add) = if insert {
            (self.len() - count, at)
        } else {
            (at, self.len() - count)
        };
        let old = self.tree.spans(del, count);
        let added = AxisSlice {
            run: fresh,
            first_offset: 0,
            count,
        };
        let removed = old.iter().map(|s| s.slice).collect();
        let splices = vec![
            AxisSplice {
                at: del,
                before: old,
                after: vec![],
            },
            AxisSplice {
                at: add,
                before: vec![],
                after: vec![AxisSpan {
                    slice: added,
                    hidden: false,
                    pixels: None,
                }],
            },
        ];
        Ok(self.change(
            AxisEdit {
                splices,
                allocated: Some(AxisRun {
                    id: fresh,
                    length: count,
                }),
                protect_tail: insert,
            },
            removed,
            vec![added],
        ))
    }
    pub fn insert(&mut self, at: u32, count: u32, fresh: AxisRunId) -> Result<AxisChange> {
        self.shift(at, count, fresh, true)
    }
    pub fn delete(&mut self, at: u32, count: u32, fresh: AxisRunId) -> Result<AxisChange> {
        self.shift(at, count, fresh, false)
    }
    fn restyle(&mut self, at: u32, count: u32, f: impl Fn(&mut AxisSpan)) -> Result<AxisChange> {
        resize_range(self, at, count)?;
        let before = self.tree.spans(at, count);
        let mut after = Vec::new();
        for mut s in before.iter().copied() {
            f(&mut s);
            push_span(&mut after, s);
        }
        Ok(self.change(
            AxisEdit {
                splices: vec![AxisSplice { at, before, after }],
                allocated: None,
                protect_tail: false,
            },
            vec![],
            vec![],
        ))
    }
    pub fn set_hidden(&mut self, at: u32, count: u32, hidden: bool) -> Result<AxisChange> {
        self.restyle(at, count, |s| s.hidden = hidden)
    }
    pub fn resize(&mut self, at: u32, count: u32, pixels: u32) -> Result<AxisChange> {
        if pixels == 0 {
            return Err(err("hide the interval to obtain a zero pixel extent"));
        }
        self.restyle(at, count, |s| s.pixels = Some(pixels))
    }
    pub fn reorder_ranks(&mut self, start: u32, source_ranks: &[u32]) -> Result<AxisChange> {
        let mut slices = Vec::<AxisSlice>::new();
        for &rank in source_ranks {
            let (run, first_offset) = self
                .id_at(rank)
                .ok_or_else(|| err("sort source rank outside sheet"))?;
            if let Some(prev) = slices.last_mut()
                && prev.run == run
                && prev.end() == Some(first_offset)
            {
                prev.count += 1;
            } else {
                slices.push(AxisSlice {
                    run,
                    first_offset,
                    count: 1,
                });
            }
        }
        self.reorder(start, &slices)
    }
    /// The source must cover the selected interval exactly once. Read each
    /// identity through the inverse index so fragmented runs retain their metrics.
    pub fn reorder(&mut self, start: u32, source: &[AxisSlice]) -> Result<AxisChange> {
        let count = source
            .iter()
            .try_fold(0u32, |n, s| n.checked_add(s.count))
            .ok_or_else(|| err("sort extent overflow"))?;
        resize_range(self, start, count)?;
        let end = start + count;
        let mut covered = BTreeMap::new();
        let mut after = Vec::new();
        for &slice in source {
            let stop = slice.end().ok_or_else(|| err("invalid sort interval"))?;
            let mut off = slice.first_offset;
            while off < stop {
                let rank = self
                    .rank(slice.run, off)
                    .ok_or_else(|| err("sort source identity is detached"))?;
                let (span, local, _) = self
                    .tree
                    .lookup(rank)
                    .ok_or_else(|| err("sort source missing"))?;
                let count = (span.slice.count - local).min(stop - off);
                let next = rank + count;
                if rank < start
                    || next > end
                    || covered
                        .range(..next)
                        .next_back()
                        .is_some_and(|(_, e)| *e > rank)
                {
                    return Err(err("sort ranges are not an exact permutation"));
                }
                covered.insert(rank, next);
                push_span(&mut after, span.part(local, count));
                off += count;
            }
        }
        let before = self.tree.spans(start, count);
        Ok(self.change(
            AxisEdit {
                splices: vec![AxisSplice {
                    at: start,
                    before,
                    after,
                }],
                allocated: None,
                protect_tail: false,
            },
            vec![],
            vec![],
        ))
    }
    pub fn undo(&mut self, c: &AxisChange) -> Result<()> {
        if self.state != c.after {
            return Err(err("axis change is not at the undo head"));
        }
        for s in c.original.splices.iter().rev() {
            self.tree.replace(s.at, spans_len(&s.after), &s.before);
        }
        if let Some(r) = &c.original.allocated {
            self.runs.retain(|x| x.id != r.id);
        }
        self.state = c.before;
        Ok(())
    }
    pub fn redo(&mut self, c: &AxisChange) -> Result<()> {
        if self.state != c.before {
            return Err(err("axis change is not at the redo head"));
        }
        for s in &c.original.splices {
            self.tree.replace(s.at, spans_len(&s.before), &s.after);
        }
        if let Some(r) = &c.original.allocated {
            self.runs.push(r.clone());
        }
        self.state = c.after;
        Ok(())
    }
}
