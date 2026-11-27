//! An implicit order-statistic AVL tree. Arena indices are stable through rotations;
//! an interval index plus parent links gives inverse identity lookup.
use std::collections::BTreeMap;
use wenlan_model::{id::AxisRunId, sheet::AxisSpan};

type Link = Option<usize>;
#[derive(Clone, Debug)]
struct Node {
    span: AxisSpan,
    height: u8,
    left: Link,
    right: Link,
    parent: Link,
    rows: u32,
    visible: u32,
    pixels: u64,
}
#[derive(Clone, Debug)]
pub(super) struct Tree {
    nodes: Vec<Option<Node>>,
    free: Vec<usize>,
    by_id: BTreeMap<(AxisRunId, u32), usize>,
    root: Link,
    default_px: u32,
}
impl Tree {
    pub fn new(default_px: u32) -> Self {
        Self {
            nodes: vec![],
            free: vec![],
            by_id: BTreeMap::new(),
            root: None,
            default_px,
        }
    }
    fn height(&self, l: Link) -> u8 {
        l.map_or(0, |i| self.n(i).height)
    }
    pub fn depth(&self) -> u8 {
        self.height(self.root)
    }
    fn n(&self, i: usize) -> &Node {
        self.nodes[i].as_ref().expect("active axis node")
    }
    fn m(&mut self, i: usize) -> &mut Node {
        self.nodes[i].as_mut().expect("active axis node")
    }
    fn rows(&self, l: Link) -> u32 {
        l.map_or(0, |i| self.n(i).rows)
    }
    fn pixels(&self, l: Link) -> u64 {
        l.map_or(0, |i| self.n(i).pixels)
    }
    fn visible(&self, l: Link) -> u32 {
        l.map_or(0, |i| self.n(i).visible)
    }
    fn stride(&self, s: AxisSpan) -> u32 {
        if s.hidden {
            0
        } else {
            s.pixels.unwrap_or(self.default_px)
        }
    }
    fn pull(&mut self, i: usize) {
        let n = self.n(i);
        let (l, r, s) = (n.left, n.right, n.span);
        let count = s.slice.count;
        let rows = self.rows(l) + count + self.rows(r);
        let visible = self.visible(l) + if s.hidden { 0 } else { count } + self.visible(r);
        let pixels = self.pixels(l) + u64::from(count) * u64::from(self.stride(s)) + self.pixels(r);
        let height = 1 + self.height(l).max(self.height(r));
        let n = self.m(i);
        n.rows = rows;
        n.visible = visible;
        n.pixels = pixels;
        n.parent = None;
        n.height = height;
        for child in [l, r].into_iter().flatten() {
            self.m(child).parent = Some(i);
        }
    }
    fn allocate(&mut self, span: AxisSpan) -> usize {
        let n = Node {
            span,
            height: 1,
            left: None,
            right: None,
            parent: None,
            rows: 0,
            visible: 0,
            pixels: 0,
        };
        let i = if let Some(i) = self.free.pop() {
            self.nodes[i] = Some(n);
            i
        } else {
            self.nodes.push(Some(n));
            self.nodes.len() - 1
        };
        self.by_id
            .insert((span.slice.run, span.slice.first_offset), i);
        self.pull(i);
        i
    }
    fn release(&mut self, i: usize) {
        let n = self.nodes[i].take().expect("active axis node");
        self.by_id
            .remove(&(n.span.slice.run, n.span.slice.first_offset));
        self.free.push(i);
    }
    fn detach(&mut self, t: Link) -> Link {
        if let Some(i) = t {
            self.m(i).parent = None;
        }
        t
    }
    fn left_rotation(&mut self, i: usize) -> usize {
        let j = self.n(i).right.expect("right subtree for left rotation");
        self.m(i).right = self.n(j).left;
        self.pull(i);
        self.m(j).left = Some(i);
        self.pull(j);
        j
    }
    fn right_rotation(&mut self, i: usize) -> usize {
        let j = self.n(i).left.expect("left subtree for right rotation");
        self.m(i).left = self.n(j).right;
        self.pull(i);
        self.m(j).right = Some(i);
        self.pull(j);
        j
    }
    fn balance(&mut self, i: usize) -> usize {
        let (l, r) = (self.n(i).left, self.n(i).right);
        if self.height(l) > self.height(r) + 1 {
            let j = l.expect("taller left subtree");
            if self.height(self.n(j).right) > self.height(self.n(j).left) {
                let child = self.left_rotation(j);
                self.m(i).left = Some(child);
            }
            self.right_rotation(i)
        } else if self.height(r) > self.height(l) + 1 {
            let j = r.expect("taller right subtree");
            if self.height(self.n(j).left) > self.height(self.n(j).right) {
                let child = self.right_rotation(j);
                self.m(i).right = Some(child);
            }
            self.left_rotation(i)
        } else {
            self.pull(i);
            i
        }
    }
    /// Insert a pivot between arbitrary-height AVL trees by walking only the
    /// taller spine. Split reuses this join and preserves the AVL height bound.
    fn join(&mut self, l: Link, p: usize, r: Link) -> usize {
        if self.height(l) > self.height(r) + 1 {
            let i = l.expect("nonempty left spine");
            let j = self.join(self.n(i).right, p, r);
            self.m(i).right = Some(j);
            self.balance(i)
        } else if self.height(r) > self.height(l) + 1 {
            let i = r.expect("nonempty right spine");
            let j = self.join(l, p, self.n(i).left);
            self.m(i).left = Some(j);
            self.balance(i)
        } else {
            self.m(p).left = l;
            self.m(p).right = r;
            self.pull(p);
            p
        }
    }
    fn take_first(&mut self, i: usize) -> (usize, Link) {
        if let Some(l) = self.n(i).left {
            let (first, sub) = self.take_first(l);
            self.m(i).left = sub;
            (first, Some(self.balance(i)))
        } else {
            let r = self.n(i).right;
            self.m(i).right = None;
            self.pull(i);
            (i, self.detach(r))
        }
    }
    fn merge(&mut self, l: Link, r: Link) -> Link {
        let (Some(_), Some(i)) = (l, r) else {
            return self.detach(l.or(r));
        };
        let (p, rest) = self.take_first(i);
        Some(self.join(l, p, rest))
    }
    fn split(&mut self, t: Link, at: u32) -> (Link, Link) {
        let Some(i) = t else { return (None, None) };
        let n = self.n(i);
        let (l, r, s) = (n.left, n.right, n.span);
        let left = self.rows(l);
        if at <= left {
            let (a, b) = self.split(l, at);
            (a, Some(self.join(b, i, r)))
        } else if at >= left + s.slice.count {
            let (a, b) = self.split(r, at - left - s.slice.count);
            (Some(self.join(l, i, a)), b)
        } else {
            let pos = at - left;
            self.release(i);
            let a = self.allocate(s.part(0, pos));
            let b = self.allocate(s.part(pos, s.slice.count - pos));
            (Some(self.join(l, a, None)), Some(self.join(None, b, r)))
        }
    }
    fn discard(&mut self, t: Link) {
        if let Some(i) = t {
            let (l, r) = (self.n(i).left, self.n(i).right);
            self.release(i);
            self.discard(l);
            self.discard(r);
        }
    }
    pub fn replace(&mut self, at: u32, count: u32, spans: &[AxisSpan]) {
        // Fold the two boundary fragments into the replacement. Otherwise
        // repeatedly setting a default property could materialize a million
        // identical single-row nodes on an otherwise empty sheet.
        let mut replacement = Vec::with_capacity(spans.len() + 2);
        let prefix = at
            .checked_sub(1)
            .and_then(|p| self.lookup(p))
            .map_or(0, |(s, off, _)| {
                let n = off + 1;
                super::push_span(&mut replacement, s.part(0, n));
                n
            });
        for &s in spans {
            super::push_span(&mut replacement, s);
        }
        let suffix = self.lookup(at + count).map_or(0, |(s, off, _)| {
            let n = s.slice.count - off;
            super::push_span(&mut replacement, s.part(off, n));
            n
        });
        let (left, tail) = self.split(self.root, at - prefix);
        let (old, right) = self.split(tail, count + prefix + suffix);
        self.discard(old);
        let mut mid = None;
        for s in replacement {
            let i = self.allocate(s);
            mid = self.merge(mid, Some(i));
        }
        let head = self.merge(left, mid);
        self.root = self.merge(head, right);
    }
    pub fn len(&self) -> u32 {
        self.rows(self.root)
    }
    pub fn visible_len(&self) -> u32 {
        self.visible(self.root)
    }
    pub fn segment_count(&self) -> usize {
        self.by_id.len()
    }
    pub fn lookup(&self, mut rank: u32) -> Option<(AxisSpan, u32, u64)> {
        let mut cursor = self.root;
        let mut px = 0;
        while let Some(i) = cursor {
            let n = self.n(i);
            let left = self.rows(n.left);
            if rank < left {
                cursor = n.left;
                continue;
            }
            rank -= left;
            px += self.pixels(n.left);
            if rank < n.span.slice.count {
                return Some((
                    n.span,
                    rank,
                    px + u64::from(rank) * u64::from(self.stride(n.span)),
                ));
            }
            rank -= n.span.slice.count;
            px += u64::from(n.span.slice.count) * u64::from(self.stride(n.span));
            cursor = n.right;
        }
        None
    }
    pub fn pixel_at(&self, rank: u32) -> Option<u64> {
        if rank == self.len() {
            Some(self.pixels(self.root))
        } else {
            self.lookup(rank).map(|v| v.2)
        }
    }
    pub fn rank_at_pixel(&self, mut px: u64) -> Option<u32> {
        let mut cursor = self.root;
        let mut rank = 0;
        while let Some(i) = cursor {
            let n = self.n(i);
            let left = self.pixels(n.left);
            if px < left {
                cursor = n.left;
                continue;
            }
            px -= left;
            rank += self.rows(n.left);
            let stride = u64::from(self.stride(n.span));
            let size = u64::from(n.span.slice.count) * stride;
            if px < size {
                return Some(rank + (px / stride) as u32);
            }
            px -= size;
            rank += n.span.slice.count;
            cursor = n.right;
        }
        None
    }
    pub fn rank(&self, run: AxisRunId, off: u32) -> Option<u32> {
        let (&(_, start), &i) = self.by_id.range((run, 0)..=(run, off)).next_back()?;
        if off - start >= self.n(i).span.slice.count {
            return None;
        }
        let mut rank = off - start + self.rows(self.n(i).left);
        let mut child = i;
        while let Some(parent) = self.n(child).parent {
            if self.n(parent).right == Some(child) {
                rank += self.rows(self.n(parent).left) + self.n(parent).span.slice.count;
            }
            child = parent;
        }
        Some(rank)
    }
    fn collect(&self, t: Link, origin: u32, start: u32, end: u32, out: &mut Vec<AxisSpan>) {
        let Some(i) = t else { return };
        let n = self.n(i);
        let first = origin + self.rows(n.left);
        let last = first + n.span.slice.count;
        if start < first {
            self.collect(n.left, origin, start, end, out);
        }
        let a = first.max(start);
        let b = last.min(end);
        if a < b {
            super::push_span(out, n.span.part(a - first, b - a));
        }
        if last < end {
            self.collect(n.right, last, start, end, out);
        }
    }
    pub fn spans(&self, start: u32, count: u32) -> Vec<AxisSpan> {
        let mut out = Vec::new();
        if count != 0 {
            self.collect(self.root, 0, start, start + count, &mut out);
        }
        out
    }
}
