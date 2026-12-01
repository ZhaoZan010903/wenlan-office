use super::{
    Cell, FormulaBook, FormulaError as E, Scalar,
    syntax::{Expr, Formula},
};
use crate::Rect;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering as AtomicOrdering},
};
use wenlan_model::id::SheetId;

#[derive(Clone, Copy)]
pub(super) struct Area {
    pub sheet: SheetId,
    pub rect: Rect,
}
#[derive(Clone)]
pub(super) enum Arg {
    Scalar(Scalar),
    Ref(Area, bool),
    Matrix(std::sync::Arc<super::arrays::Matrix>),
}
pub(super) enum Fault {
    Need(Cell),
    Error(E),
    Cancel,
}
pub(super) type Res<T> = Result<T, Fault>;
impl From<E> for Fault {
    fn from(e: E) -> Self {
        Self::Error(e)
    }
}
pub(super) fn rand_state(k: Cell, rev: u64) -> std::cell::Cell<u64> {
    use std::hash::{Hash, Hasher};
    use std::sync::OnceLock;
    static SEED: OnceLock<u128> = OnceLock::new();
    let wall = SEED.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    });
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (wall, k, rev).hash(&mut h);
    std::cell::Cell::new(h.finish() | 1)
}
pub(super) struct Runtime<'a> {
    pub book: &'a FormulaBook,
    pub rng: std::cell::Cell<u64>,
    pub dirty: &'a BTreeSet<Cell>,
    pub spills: &'a super::arrays::Spills,
    pub staged: &'a BTreeMap<Cell, Scalar>,
    pub visiting: &'a BTreeSet<Cell>,
    pub cancel: &'a AtomicBool,
    pub active: &'a std::cell::RefCell<BTreeSet<usize>>,
}
pub(super) fn scalar(v: Scalar) -> Res<Scalar> {
    if let Scalar::Error(e) = v {
        Err(e.into())
    } else {
        Ok(v)
    }
}
pub(super) fn num(v: Scalar) -> Res<f64> {
    Ok(match v {
        Scalar::Number(n) => n,
        Scalar::Blank => 0.,
        Scalar::Boolean(b) => f64::from(b as u8),
        Scalar::Text(s) if s.is_empty() => 0.,
        Scalar::Text(s) => s
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or(E::Value)?,
        Scalar::Error(e) => return Err(e.into()),
    })
}
pub(super) fn compare(a: &Scalar, b: &Scalar) -> Ordering {
    use Scalar::*;
    match (a, b) {
        (Blank, Blank) => Ordering::Equal,
        (Blank, Text(s)) => "".cmp(&s.to_lowercase()),
        (Text(_), Blank) => compare(b, a).reverse(),
        (Blank, b) => compare(&Number(0.), b),
        (a, Blank) => compare(a, &Number(0.)),
        (Number(x), Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Text(x), Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        (Boolean(x), Boolean(y)) => x.cmp(y),
        _ => {
            let rank = |v: &Scalar| match v {
                Number(_) => 0,
                Text(_) => 1,
                Boolean(_) => 2,
                _ => 3,
            };
            rank(a).cmp(&rank(b))
        }
    }
}
pub(super) fn relation(cmp: Ordering, op: &str) -> bool {
    match op {
        "=" => cmp.is_eq(),
        "<>" => cmp.is_ne(),
        "<" => cmp.is_lt(),
        "<=" => cmp.is_le(),
        ">" => cmp.is_gt(),
        ">=" => cmp.is_ge(),
        _ => false,
    }
}
#[derive(Clone, Copy)]
enum Pattern {
    Many,
    One,
    Literal(char),
}
pub(super) struct Criterion {
    op: String,
    value: Scalar,
    pattern: Option<Vec<Pattern>>,
}
impl Criterion {
    pub(super) fn new(v: Scalar) -> Self {
        let text = v.to_string();
        let op = ["<>", "<=", ">=", "<", ">", "="]
            .into_iter()
            .find(|op| text.starts_with(op))
            .unwrap_or("");
        let raw = &text[op.len()..];
        let value = raw
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(Scalar::Number)
            .unwrap_or_else(|| Scalar::Text(raw.into()));
        let pattern = if matches!(op, "" | "=" | "<>") && raw.contains(['~', '*', '?']) {
            let lower = raw.to_lowercase();
            let mut chars = lower.chars().peekable();
            let mut out = vec![];
            while let Some(c) = chars.next() {
                out.push(match c {
                    '*' => Pattern::Many,
                    '?' => Pattern::One,
                    '~' if chars.peek().is_some_and(|p| matches!(p, '~' | '?' | '*')) => {
                        Pattern::Literal(chars.next().unwrap_or(c))
                    }
                    _ => Pattern::Literal(c),
                })
            }
            Some(out)
        } else {
            None
        };
        Self {
            op: if op.is_empty() { "=".into() } else { op.into() },
            value,
            pattern,
        }
    }
    fn count_matches(&self, v: &Scalar, excel: bool) -> Res<bool> {
        if excel && let Scalar::Number(n) = &self.value {
            match v {
                Scalar::Blank => return Ok(self.op == "<>"),
                Scalar::Text(s) if self.op == "=" => {
                    return Ok(s.trim().parse::<f64>().ok() == Some(*n));
                }
                _ => {}
            }
        }
        self.matches(v)
    }
    pub(super) fn matches(&self, v: &Scalar) -> Res<bool> {
        if let Scalar::Error(e) = v {
            return Err((*e).into());
        }
        if let Some(pattern) = &self.pattern {
            let Scalar::Text(s) = v else {
                return Ok(self.op == "<>");
            };
            let s: Vec<char> = s.to_lowercase().chars().collect();
            let (mut i, mut j, mut star) = (0, 0, None);
            while i < s.len() {
                match pattern.get(j) {
                    Some(Pattern::One) => {
                        i += 1;
                        j += 1
                    }
                    Some(Pattern::Literal(c)) if *c == s[i] => {
                        i += 1;
                        j += 1
                    }
                    Some(Pattern::Many) => {
                        star = Some((j, i));
                        j += 1
                    }
                    _ => {
                        let Some((p, k)) = star else {
                            return Ok(self.op == "<>");
                        };
                        star = Some((p, k + 1));
                        i = k + 1;
                        j = p + 1;
                    }
                }
            }
            while matches!(pattern.get(j), Some(Pattern::Many)) {
                j += 1
            }
            return Ok((j == pattern.len()) == (self.op == "="));
        }
        if matches!(self.value, Scalar::Number(_))
            && !matches!(v, Scalar::Number(_) | Scalar::Blank)
        {
            return Ok(self.op == "<>");
        }
        Ok(relation(compare(v, &self.value), &self.op))
    }
}
impl Runtime<'_> {
    pub(super) fn check(&self) -> Res<()> {
        if self.cancel.load(AtomicOrdering::Relaxed) {
            Err(Fault::Cancel)
        } else {
            Ok(())
        }
    }
    pub(super) fn read(&self, sheet: SheetId, r: u32, c: u32) -> Res<Scalar> {
        let Some(cell) = self.book.key(sheet, r, c) else {
            return Err(E::Ref.into());
        };
        if let Some(value) = self.staged.get(&cell) {
            return Ok(value.clone());
        }
        if let Some((_, v)) = self.spills.values.get(&(sheet, r, c)) {
            return Ok(v.clone());
        }
        if self.dirty.contains(&cell) {
            if self.visiting.contains(&cell) {
                return Ok(Scalar::Error(E::Cycle));
            }
            return Err(Fault::Need(cell));
        }
        Ok(self.book.authored_value(cell))
    }
    pub(super) fn for_values<X>(
        &self,
        sheet: SheetId,
        rect: Rect,
        mut visit: impl FnMut(u32, u32, Cell) -> Result<(), X>,
    ) -> Result<(), X> {
        self.book.for_cells(sheet, rect, &mut visit)?;
        for (&(_, r, c), _) in self
            .spills
            .values
            .range((sheet, rect.top, rect.left)..=(sheet, rect.bottom, rect.right))
        {
            if c >= rect.left
                && c <= rect.right
                && let Some(k) = self.book.key(sheet, r, c)
            {
                visit(r, c, k)?;
            }
        }
        Ok(())
    }
    pub(super) fn scalar(&self, arg: &Arg) -> Res<Scalar> {
        match arg {
            Arg::Scalar(v) => scalar(v.clone()),
            Arg::Matrix(m) => scalar(m.values[0].clone()),
            Arg::Ref(a, false) => scalar(self.read(a.sheet, a.rect.top, a.rect.left)?),
            Arg::Ref(_, true) => Err(E::Value.into()),
        }
    }
    pub(super) fn at(&self, a: Area, r: u32, c: u32) -> Res<Scalar> {
        self.read(a.sheet, a.rect.top + r, a.rect.left + c)
    }
    pub(super) fn area(&self, arg: &Arg) -> Res<Area> {
        match arg {
            Arg::Ref(a, _) => Ok(*a),
            _ => Err(E::Value.into()),
        }
    }
    pub(super) fn truth(&self, arg: &Arg) -> Res<bool> {
        match self.scalar(arg)? {
            Scalar::Blank => Ok(false),
            Scalar::Boolean(b) => Ok(b),
            Scalar::Number(n) => Ok(n != 0.),
            _ => Err(E::Value.into()),
        }
    }
    pub(super) fn binary(&self, op: &str, a: &Arg, b: &Arg) -> Res<Scalar> {
        let a = self.scalar(a)?;
        let b = self.scalar(b)?;
        match op {
            "&" => Ok(Scalar::Text(format!("{a}{b}"))),
            "=" | "<>" | "<" | "<=" | ">" | ">=" => {
                Ok(Scalar::Boolean(relation(compare(&a, &b), op)))
            }
            _ => {
                let a = num(a)?;
                let b = num(b)?;
                Ok(Scalar::number(match op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" if b == 0. => return Err(E::Div0.into()),
                    "/" => a / b,
                    "^" => a.powf(b),
                    _ => return Err(E::Value.into()),
                }))
            }
        }
    }
    pub(super) fn aggregate(&self, name: &str, args: &[&Arg]) -> Res<Scalar> {
        let (mut sum, mut count, mut nonblank, mut min, mut max) =
            (0., 0u64, 0u64, f64::INFINITY, f64::NEG_INFINITY);
        let mut add = |v: Scalar| -> Res<()> {
            if !matches!(v, Scalar::Blank) {
                nonblank += 1
            }
            if let Scalar::Number(n) = scalar(v)? {
                count += 1;
                sum += n;
                min = min.min(n);
                max = max.max(n);
            }
            Ok(())
        };
        for a in args {
            match a {
                Arg::Ref(area, _) => {
                    self.for_values(area.sheet, area.rect, |r, c, _| {
                        self.check()?;
                        add(self.read(area.sheet, r, c)?)
                    })?;
                }
                Arg::Matrix(m) => {
                    for v in &m.values {
                        add(v.clone())?;
                    }
                }
                _ => add(self.scalar(a)?)?,
            }
        }
        Ok(Scalar::number(match name {
            "SUM" => sum,
            "COUNT" => count as f64,
            "COUNTA" => nonblank as f64,
            "AVERAGE" if count == 0 => return Err(E::Div0.into()),
            "AVERAGE" => sum / count as f64,
            "MIN" if count > 0 => min,
            "MAX" if count > 0 => max,
            _ => 0.,
        }))
    }
    /// Single-criterion functions accept scalars and compare two flattened areas
    /// by row-major offset. Logical holes never enter the sparse value map.
    pub(super) fn flat_values(&self, arg: &Arg) -> Res<(u64, BTreeMap<u64, Scalar>)> {
        if let Arg::Matrix(m) = arg {
            return Ok((
                m.values.len() as u64,
                m.values
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (i as u64, v.clone()))
                    .collect(),
            ));
        }
        let Arg::Ref(area, _) = arg else {
            return Ok((1, BTreeMap::from([(0, self.scalar(arg)?)])));
        };
        let width = u64::from(area.rect.right - area.rect.left + 1);
        let len = width * u64::from(area.rect.bottom - area.rect.top + 1);
        let mut values = BTreeMap::new();
        self.for_values(area.sheet, area.rect, |r, c, _| {
            self.check()?;
            let offset = u64::from(r - area.rect.top) * width + u64::from(c - area.rect.left);
            values.insert(offset, scalar(self.read(area.sheet, r, c)?)?);
            Ok::<(), Fault>(())
        })?;
        Ok((len, values))
    }
    pub(super) fn criterion(&self, arg: &Arg, count: bool) -> Res<Criterion> {
        let value = self.scalar(arg)?;
        if count
            && self.book.excel_count_criteria
            && matches!(arg, Arg::Ref(..))
            && value == Scalar::Blank
        {
            return Ok(Criterion::new(Scalar::Number(0.)));
        }
        Ok(Criterion::new(value))
    }
    fn single_conditional(&self, name: &str, args: &[&Arg]) -> Res<Scalar> {
        let sum = name == "SUMIF";
        if !(args.len() == 2 || sum && args.len() == 3) {
            return Err(E::Value.into());
        }
        let (count, samples) = self.flat_values(args[0])?;
        let criterion = self.criterion(args[1], !sum)?;
        if sum {
            let amounts = if args.len() == 3 {
                Some(self.flat_values(args[2])?)
            } else {
                None
            };
            if amounts.as_ref().is_some_and(|(n, _)| *n != count) {
                return Err(E::Value.into());
            }
            let mut result = 0.;
            for (offset, value) in amounts.as_ref().map(|(_, v)| v).unwrap_or(&samples) {
                if let Scalar::Number(n) = value
                    && criterion.matches(samples.get(offset).unwrap_or(&Scalar::Blank))?
                {
                    result += n
                }
            }
            Ok(Scalar::number(result))
        } else {
            let mut matched =
                if criterion.count_matches(&Scalar::Blank, self.book.excel_count_criteria)? {
                    count - samples.len() as u64
                } else {
                    0
                };
            for value in samples.values() {
                matched +=
                    u64::from(criterion.count_matches(value, self.book.excel_count_criteria)?);
            }
            Ok(Scalar::Number(matched as f64))
        }
    }
    fn conditional(&self, name: &str, args: &[&Arg]) -> Res<Scalar> {
        let sum = name.starts_with("SUM");
        let offset = usize::from(sum);
        if args.len() < offset + 2
            || !(args.len() - offset).is_multiple_of(2)
            || args.len() > offset + 254
        {
            return Err(E::Value.into());
        }
        let basis = self.area(args[0])?;
        let size = |a: Area| {
            (
                a.rect.bottom - a.rect.top + 1,
                a.rect.right - a.rect.left + 1,
            )
        };
        let dims = size(basis);
        let amounts = sum.then_some(basis);
        let mut criteria = vec![];
        for pair in args[offset..].chunks_exact(2) {
            let area = self.area(pair[0])?;
            if size(area) != dims {
                return Err(E::Value.into());
            }
            criteria.push((area, self.criterion(pair[1], !sum)?));
        }
        // All unoccupied offsets have the same truth value. Inspect every
        // populated criterion coordinate as it may hold a spreadsheet error.
        let mut offsets = BTreeSet::new();
        for area in amounts.into_iter().chain(criteria.iter().map(|p| p.0)) {
            self.for_values(area.sheet, area.rect, |r, c, _| {
                self.check()?;
                offsets.insert((r - area.rect.top, c - area.rect.left));
                Ok::<(), Fault>(())
            })?;
        }
        let blank_match = criteria.iter().all(|(_, c)| {
            c.count_matches(&Scalar::Blank, !sum && self.book.excel_count_criteria)
                .unwrap_or(false)
        });
        let mut total = if !sum && blank_match {
            (u64::from(dims.0) * u64::from(dims.1) - offsets.len() as u64) as f64
        } else {
            0.
        };
        for (r, c) in offsets {
            self.check()?;
            let mut ok = true;
            for (area, test) in &criteria {
                if !test.count_matches(
                    &self.at(*area, r, c)?,
                    !sum && self.book.excel_count_criteria,
                )? {
                    ok = false;
                    break;
                }
            }
            if ok {
                if let Some(area) = amounts {
                    if let Scalar::Number(n) = scalar(self.at(area, r, c)?)? {
                        total += n
                    }
                } else {
                    total += 1.
                }
            }
        }
        Ok(Scalar::number(total))
    }
    fn lookup(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(3..=4).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let needle = self.scalar(args[0])?;
        let area = self.area(args[1])?;
        let n = num(self.scalar(args[2])?)?.trunc();
        if n < 1. {
            return Err(E::Value.into());
        }
        if n > f64::from(area.rect.right - area.rect.left + 1) {
            return Err(E::Ref.into());
        }
        let approx = args.len() == 3 || num(self.scalar(args[3])?)? != 0.;
        let wild = if !approx && matches!(&needle,Scalar::Text(s) if s.contains(['~','?','*'])) {
            Some(Criterion::new(Scalar::Text(format!("={needle}"))))
        } else {
            None
        };
        let matches = |v: &Scalar| -> Res<bool> {
            if let Some(w) = &wild {
                w.matches(v)
            } else {
                Ok(compare(v, &needle).is_eq())
            }
        };
        let column = Rect {
            right: area.rect.left,
            ..area.rect
        };
        let mut result = None;
        let mut next = area.rect.top;
        // Materialize occupied keys in the lookup column only. Blank gaps are
        // considered without scanning the worksheet's million logical rows.
        for (r, _) in self.book.input_positions(area.sheet, column) {
            self.check()?;
            if !approx && next < r && matches(&Scalar::Blank)? {
                result = Some(next);
                break;
            }
            let value = scalar(self.read(area.sheet, r, column.left)?)?;
            if approx {
                if std::mem::discriminant(&value) == std::mem::discriminant(&needle)
                    && !matches!(value, Scalar::Blank)
                {
                    if compare(&value, &needle).is_gt() {
                        break;
                    }
                    result = Some(r);
                }
            } else if matches(&value)? {
                result = Some(r);
                break;
            }
            next = r + 1;
        }
        if result.is_none() && !approx && next <= area.rect.bottom && matches(&Scalar::Blank)? {
            result = Some(next)
        }
        let row = result.ok_or(E::Na)?;
        let v = scalar(self.read(area.sheet, row, area.rect.left + (n as u32 - 1))?)?;
        Ok(v.zero_if_blank())
    }
    pub(super) fn call(&self, name: &str, args: &[&Arg]) -> Res<Scalar> {
        match name {
            "SUM" | "AVERAGE" | "COUNT" | "COUNTA" | "MIN" | "MAX" => self.aggregate(name, args),
            "COUNTIF" | "SUMIF" => self.single_conditional(name, args),
            "COUNTIFS" | "SUMIFS" => self.conditional(name, args),
            "VLOOKUP" => self.lookup(args),
            "ABS" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.abs())),
            "ROUND" if args.len() == 2 => {
                let x = num(self.scalar(args[0])?)?;
                let digits = num(self.scalar(args[1])?)?.trunc();
                let v = if digits > 308. {
                    x
                } else if digits < -308. {
                    0.
                } else {
                    let scale = 10f64.powi(digits as i32);
                    let scaled = x * scale;
                    if scaled.is_infinite() {
                        x
                    } else {
                        scaled.round() / scale
                    }
                };
                Ok(Scalar::number(v))
            }
            "ABS" | "ROUND" => Err(E::Value.into()),
            _ => self.call_extended(name, args),
        }
    }
    pub fn evaluate(&self, f: &Formula) -> Res<Arg> {
        enum Work {
            Visit(usize),
            Finish(usize),
            Branch(usize),
            Selected(usize, usize),
        }
        let mut work = vec![Work::Visit(f.root)];
        let mut values = vec![Arg::Scalar(Scalar::Blank); f.expr.len()];
        while let Some(step) = work.pop() {
            self.check()?;
            let (id, result) = match step {
                Work::Visit(i) => match &f.expr[i] {
                    Expr::Name(..) => (i, Err(E::Name.into())),
                    Expr::Value(v) => (i, Ok(Arg::Scalar(v.clone()))),
                    Expr::Ref(r) => {
                        self.active.borrow_mut().insert(*r);
                        (
                            i,
                            self.book
                                .area(&f.refs[*r])
                                .map(|a| {
                                    let range = f.refs[*r].end.is_some();
                                    Arg::Ref(a, range)
                                })
                                .ok_or(Fault::Error(E::Ref)),
                        )
                    }
                    Expr::Unary(_, a) => {
                        work.extend([Work::Finish(i), Work::Visit(*a)]);
                        continue;
                    }
                    Expr::Binary(_, a, b) => {
                        work.extend([Work::Finish(i), Work::Visit(*b), Work::Visit(*a)]);
                        continue;
                    }
                    Expr::Call(n, args) if n == "IF" || n == "IFERROR" || n == "IFNA" => {
                        if (n == "IF" && !(2..=3).contains(&args.len()))
                            || ((n == "IFERROR" || n == "IFNA") && args.len() != 2)
                        {
                            (i, Err(Fault::Error(E::Value)))
                        } else {
                            work.extend([Work::Branch(i), Work::Visit(args[0])]);
                            continue;
                        }
                    }
                    Expr::Call(_, args) => {
                        work.push(Work::Finish(i));
                        work.extend(args.iter().rev().map(|i| Work::Visit(*i)));
                        continue;
                    }
                },
                Work::Branch(i) => {
                    let Expr::Call(name, args) = &f.expr[i] else {
                        return Err(E::Value.into());
                    };
                    if name == "IFERROR" || name == "IFNA" {
                        match self.scalar(&values[args[0]]) {
                            Err(Fault::Error(e))
                                if !matches!(e, E::Cycle | E::Limit)
                                    && (name == "IFERROR" || e == E::Na) =>
                            {
                                work.extend([Work::Selected(i, args[1]), Work::Visit(args[1])]);
                                continue;
                            }
                            result => (i, result.map(Arg::Scalar)),
                        }
                    } else {
                        match self.truth(&values[args[0]]) {
                            Err(e) => (i, Err(e)),
                            Ok(false) if args.len() == 2 => {
                                (i, Ok(Arg::Scalar(Scalar::Boolean(false))))
                            }
                            Ok(b) => {
                                let chosen = args[if b { 1 } else { 2 }];
                                work.extend([Work::Selected(i, chosen), Work::Visit(chosen)]);
                                continue;
                            }
                        }
                    }
                }
                Work::Selected(i, c) => (i, Ok(values[c].clone())),
                Work::Finish(i) => {
                    let result = match &f.expr[i] {
                        Expr::Unary(op, a) => self
                            .scalar(&values[*a])
                            .and_then(num)
                            .map(|v| Arg::Scalar(Scalar::number(if *op == '-' { -v } else { v }))),
                        Expr::Binary(op, a, b) => self.array_binary(op, &values[*a], &values[*b]),
                        Expr::Call(n, args) => {
                            self.dispatch(n, &args.iter().map(|i| &values[*i]).collect::<Vec<_>>())
                        }
                        _ => Err(E::Value.into()),
                    };
                    (i, result)
                }
            };
            values[id] = match result {
                Ok(arg) => arg,
                Err(Fault::Error(e)) => Arg::Scalar(Scalar::Error(e)),
                Err(other) => return Err(other),
            };
        }
        match &values[f.root] {
            Arg::Matrix(m) => Ok(Arg::Matrix(m.clone())),
            a => self.scalar(a).map(|v| Arg::Scalar(v.zero_if_blank())),
        }
    }
}
