//! Rectangular dynamic results live in the calculation cache. Spill children
//! have no independent input and are never serialized as authored constants.
use super::eval::{Arg, Res, Runtime, compare, num};
use super::{Cell, FormulaBook, FormulaError as E, MAX_COLUMNS, MAX_ROWS, Rect, Scalar, SheetId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const MAX_OUTPUT: usize = 1_048_576;
#[derive(Clone)]
pub(super) struct Matrix {
    pub width: usize,
    pub values: Vec<Scalar>,
}
impl Matrix {
    fn new(rows: usize, cols: usize, mut f: impl FnMut(usize, usize) -> Res<Scalar>) -> Res<Self> {
        let count = rows
            .checked_mul(cols)
            .filter(|n| *n > 0 && *n <= MAX_OUTPUT)
            .ok_or(E::Limit)?;
        let mut values = Vec::with_capacity(count);
        for r in 0..rows {
            for c in 0..cols {
                values.push(f(r, c)?);
            }
        }
        Ok(Self {
            width: cols,
            values,
        })
    }
    fn height(&self) -> usize {
        self.values.len() / self.width
    }
    fn at(&self, r: usize, c: usize) -> &Scalar {
        &self.values[r * self.width + c]
    }
}
fn split_text<'a>(
    text: &'a str,
    delimiter: &str,
    ignore_case: bool,
    skip: bool,
) -> Res<Vec<&'a str>> {
    if delimiter.is_empty() {
        return Ok(vec![text]);
    }
    let mut out = Vec::new();
    let mut push = |s: &'a str| -> Res<()> {
        if !skip || !s.is_empty() {
            if out.len() == MAX_OUTPUT {
                return Err(E::Limit.into());
            }
            out.push(s);
        }
        Ok(())
    };
    if !ignore_case {
        for token in text.split(delimiter) {
            push(token)?;
        }
    } else {
        let mut folded = String::new();
        let mut positions = BTreeMap::new();
        for (i, c) in text.char_indices() {
            positions.insert(folded.len(), i);
            folded.extend(c.to_lowercase());
        }
        positions.insert(folded.len(), text.len());
        let needle = delimiter.to_lowercase();
        let mut from = 0;
        for (i, matched) in folded.match_indices(&needle) {
            if let (Some(&a), Some(&b)) = (positions.get(&i), positions.get(&(i + matched.len()))) {
                push(&text[from..a])?;
                from = b;
            }
        }
        push(&text[from..])?;
    }
    Ok(out)
}
type Pos = (SheetId, u32, u32);
#[derive(Clone, Default)]
pub(super) struct Spills {
    pub values: BTreeMap<Pos, (Cell, Scalar)>,
    pub area: BTreeMap<Cell, Rect>,
}
impl Spills {
    pub fn update(
        &mut self,
        book: &FormulaBook,
        owner: Cell,
        value: Option<&Matrix>,
        changed: &mut BTreeSet<Cell>,
    ) -> Scalar {
        let Some((row, col)) = book.address_of(owner.0, owner.1, owner.2) else {
            return Scalar::Error(E::Ref);
        };
        let mut previous = BTreeMap::new();
        if let Some(old) = self.area.remove(&owner) {
            for r in old.top..=old.bottom {
                let keys = self
                    .values
                    .range((owner.0, r, old.left)..=(owner.0, r, old.right))
                    .filter(|(_, v)| v.0 == owner)
                    .map(|(p, _)| *p)
                    .collect::<Vec<_>>();
                for p in keys {
                    if let Some((_, v)) = self.values.remove(&p) {
                        previous.insert(p, v);
                    }
                }
            }
        }
        let mut result = Scalar::Blank;
        if let Some(m) = value {
            let bottom = row as usize + m.height() - 1;
            let right = col as usize + m.width - 1;
            if bottom >= MAX_ROWS as usize || right >= MAX_COLUMNS as usize {
                result = Scalar::Error(E::Spill);
            } else {
                let rect = Rect {
                    top: row,
                    left: col,
                    bottom: bottom as u32,
                    right: right as u32,
                };
                self.area.insert(owner, rect);
                let blocked = (0..m.values.len()).any(|i| {
                    let p = (
                        owner.0,
                        row + (i / m.width) as u32,
                        col + (i % m.width) as u32,
                    );
                    i != 0
                        && (book
                            .key(p.0, p.1, p.2)
                            .is_some_and(|k| book.entries.contains_key(&k))
                            || self.values.contains_key(&p))
                });
                if blocked {
                    result = Scalar::Error(E::Spill)
                } else {
                    result = m.values[0].clone();
                    for (i, v) in m.values.iter().enumerate().skip(1) {
                        let p = (
                            owner.0,
                            row + (i / m.width) as u32,
                            col + (i % m.width) as u32,
                        );
                        if previous.remove(&p).as_ref() != Some(v)
                            && let Some(k) = book.key(p.0, p.1, p.2)
                        {
                            changed.insert(k);
                        }
                        self.values.insert(p, (owner, v.clone()));
                    }
                }
            }
        }
        for (s, r, c) in previous.into_keys() {
            if let Some(k) = book.key(s, r, c) {
                changed.insert(k);
            }
        }
        result
    }
}
impl Runtime<'_> {
    pub(super) fn matrix(&self, a: &Arg) -> Res<Arc<Matrix>> {
        match a {
            Arg::Matrix(m) => Ok(m.clone()),
            Arg::Scalar(v) => Ok(Arc::new(Matrix {
                width: 1,
                values: vec![v.clone()],
            })),
            Arg::Ref(area, _) => Ok(Arc::new(Matrix::new(
                (area.rect.bottom - area.rect.top + 1) as usize,
                (area.rect.right - area.rect.left + 1) as usize,
                |r, c| {
                    self.check()?;
                    self.at(*area, r as u32, c as u32)
                },
            )?)),
        }
    }
    pub(super) fn array_binary(&self, op: &str, a: &Arg, b: &Arg) -> Res<Arg> {
        if !matches!(a, Arg::Matrix(_) | Arg::Ref(_, true))
            && !matches!(b, Arg::Matrix(_) | Arg::Ref(_, true))
        {
            return self.binary(op, a, b).map(Arg::Scalar);
        }
        let (a, b) = (self.matrix(a)?, self.matrix(b)?);
        let (rows, cols) = (a.height().max(b.height()), a.width.max(b.width));
        if [a.height(), b.height()]
            .iter()
            .any(|&n| n != 1 && n != rows)
            || [a.width, b.width].iter().any(|&n| n != 1 && n != cols)
        {
            return Err(E::Value.into());
        }
        Ok(Arg::Matrix(Arc::new(Matrix::new(rows, cols, |r, c| {
            self.check()?;
            self.binary(
                op,
                &Arg::Scalar(a.at(r % a.height(), c % a.width).clone()),
                &Arg::Scalar(b.at(r % b.height(), c % b.width).clone()),
            )
        })?)))
    }
    pub(super) fn dispatch(&self, name: &str, args: &[&Arg]) -> Res<Arg> {
        let integer = |i: usize, default: i64| -> Res<i64> {
            args.get(i).map_or(Ok(default), |a| {
                if matches!(a, Arg::Scalar(Scalar::Blank)) {
                    Ok(default)
                } else {
                    num(self.scalar(a)?).map(|n| n.trunc() as i64)
                }
            })
        };
        if (name == "RAND" && args.is_empty()) || (name == "RANDBETWEEN" && args.len() == 2) {
            let mut x = self.rng.get();
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.rng.set(x);
            let u = (x.wrapping_mul(0x2545f4914f6cdd1d) >> 11) as f64 / (1u64 << 53) as f64;
            let v = if name == "RAND" {
                u
            } else {
                let a = num(self.scalar(args[0])?)?.ceil();
                let b = num(self.scalar(args[1])?)?.floor();
                if b < a {
                    return Err(E::Num.into());
                }
                a + (u * (b - a + 1.)).floor()
            };
            return Ok(Arg::Scalar(Scalar::number(v)));
        }
        let matrix = match name {
            "SEQUENCE" if (1..=4).contains(&args.len()) => {
                let rows = usize::try_from(integer(0, 1)?).map_err(|_| E::Value)?;
                let cols = usize::try_from(integer(1, 1)?).map_err(|_| E::Value)?;
                let number = |i: usize| {
                    args.get(i).map_or(Ok(1.), |a| {
                        if matches!(a, Arg::Scalar(Scalar::Blank)) {
                            Ok(1.)
                        } else {
                            num(self.scalar(a)?)
                        }
                    })
                };
                let (start, step) = (number(2)?, number(3)?);
                Matrix::new(rows, cols, |r, c| {
                    self.check()?;
                    Ok(Scalar::number(start + (r * cols + c) as f64 * step))
                })?
            }
            "FILTER" if (2..=3).contains(&args.len()) => {
                let (a, mask) = (self.matrix(args[0])?, self.matrix(args[1])?);
                let vertical = mask.width == 1 && mask.height() == a.height();
                if !vertical && (mask.height() != 1 || mask.width != a.width) {
                    return Err(E::Value.into());
                }
                let mut selected = Vec::new();
                for (i, v) in mask.values.iter().enumerate() {
                    if self.truth(&Arg::Scalar(v.clone()))? {
                        selected.push(i);
                    }
                }
                if selected.is_empty() {
                    return args.get(2).map(|v| (*v).clone()).ok_or(E::Calc.into());
                }
                if vertical {
                    Matrix::new(selected.len(), a.width, |r, c| {
                        Ok(a.at(selected[r], c).clone())
                    })?
                } else {
                    Matrix::new(a.height(), selected.len(), |r, c| {
                        Ok(a.at(r, selected[c]).clone())
                    })?
                }
            }
            "SORT" | "SORTBY" | "UNIQUE" if !args.is_empty() => {
                let a = self.matrix(args[0])?;
                let horizontal = match name {
                    "UNIQUE" if args.len() <= 3 => integer(1, 0)? != 0,
                    "SORT" if args.len() <= 4 => integer(3, 0)? != 0,
                    "SORTBY" if args.len() >= 2 => {
                        let key = self.matrix(args[1])?;
                        key.height() == 1 && key.width > 1
                    }
                    _ => return Err(E::Value.into()),
                };
                let count = if horizontal { a.width } else { a.height() };
                let mut ids: Vec<_> = (0..count).collect();
                if name == "UNIQUE" {
                    let once = integer(2, 0)? != 0;
                    let mut counts = BTreeMap::new();
                    let mut keys = Vec::with_capacity(count);
                    for &i in &ids {
                        let key: Vec<_> = (0..if horizontal { a.height() } else { a.width })
                            .map(|j| {
                                let v = if horizontal { a.at(j, i) } else { a.at(i, j) };
                                match v {
                                    Scalar::Number(n) => (
                                        0,
                                        if *n == 0. {
                                            String::from("0")
                                        } else {
                                            n.to_string()
                                        },
                                    ),
                                    Scalar::Text(s) => (1, s.to_lowercase()),
                                    Scalar::Blank => (2, String::new()),
                                    Scalar::Boolean(b) => (3, b.to_string()),
                                    Scalar::Error(e) => (4, e.to_string()),
                                }
                            })
                            .collect();
                        *counts.entry(key.clone()).or_insert(0usize) += 1;
                        keys.push(key);
                    }
                    let mut seen = BTreeSet::new();
                    ids.retain(|&i| {
                        if once {
                            counts[&keys[i]] == 1
                        } else {
                            seen.insert(&keys[i])
                        }
                    });
                } else {
                    let mut keys = vec![];
                    if name == "SORT" {
                        let ix = usize::try_from(integer(1, 1)? - 1).map_err(|_| E::Value)?;
                        if ix >= if horizontal { a.height() } else { a.width } {
                            return Err(E::Value.into());
                        }
                        keys.push((
                            (0..count)
                                .map(|i| {
                                    if horizontal {
                                        a.at(ix, i).clone()
                                    } else {
                                        a.at(i, ix).clone()
                                    }
                                })
                                .collect::<Vec<_>>(),
                            integer(2, 1)?,
                        ));
                    } else {
                        for (pair, chunk) in args[1..].chunks(2).enumerate() {
                            let k = self.matrix(chunk[0])?;
                            if (horizontal && (k.width != count || k.height() != 1))
                                || (!horizontal && (k.width != 1 || k.height() != count))
                            {
                                return Err(E::Value.into());
                            }
                            keys.push((k.values.clone(), integer(2 + pair * 2, 1)?));
                        }
                    }
                    if keys.iter().any(|(_, n)| !matches!(n, -1 | 1)) {
                        return Err(E::Value.into());
                    }
                    ids.sort_by(|a, b| {
                        keys.iter()
                            .map(|(v, n)| {
                                let cmp = compare(&v[*a], &v[*b]);
                                if *n == 1 { cmp } else { cmp.reverse() }
                            })
                            .find(|c| !c.is_eq())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                }
                if ids.is_empty() {
                    return Err(E::Calc.into());
                }
                if horizontal {
                    Matrix::new(a.height(), ids.len(), |r, c| Ok(a.at(r, ids[c]).clone()))?
                } else {
                    Matrix::new(ids.len(), a.width, |r, c| Ok(a.at(ids[r], c).clone()))?
                }
            }
            "TEXTSPLIT" if (2..=6).contains(&args.len()) => {
                let text = self.scalar(args[0])?.to_string();
                let col = self.scalar(args[1])?.to_string();
                let row = args
                    .get(2)
                    .map(|a| self.scalar(a))
                    .transpose()?
                    .unwrap_or(Scalar::Blank)
                    .to_string();
                if col.is_empty() && row.is_empty() {
                    return Err(E::Value.into());
                }
                let skip = integer(3, 0)? != 0;
                let pad = args
                    .get(5)
                    .map(|a| self.scalar(a))
                    .transpose()?
                    .unwrap_or(Scalar::Error(E::Na));
                let ignore_case = match integer(4, 0)? {
                    0 => false,
                    1 => true,
                    _ => return Err(E::Value.into()),
                };
                let lines = split_text(&text, &row, ignore_case, skip)?;
                let mut rows = Vec::with_capacity(lines.len());
                let mut total = 0usize;
                for line in lines {
                    let cells = split_text(line, &col, ignore_case, skip)?;
                    total = total
                        .checked_add(cells.len())
                        .filter(|n| *n <= MAX_OUTPUT)
                        .ok_or(E::Limit)?;
                    rows.push(cells);
                }
                if total == 0 {
                    return Err(E::Calc.into());
                }
                Matrix::new(
                    rows.len(),
                    rows.iter().map(Vec::len).max().unwrap_or(0),
                    |r, c| {
                        Ok(rows[r]
                            .get(c)
                            .map_or_else(|| pad.clone(), |s| Scalar::Text((*s).into())))
                    },
                )?
            }
            "XLOOKUP" => return self.lookup_result(args),
            "SEQUENCE" | "FILTER" | "SORT" | "SORTBY" | "UNIQUE" | "RAND" | "RANDBETWEEN" => {
                return Err(E::Value.into());
            }
            _ => return self.call(name, args).map(Arg::Scalar),
        };
        Ok(Arg::Matrix(Arc::new(matrix)))
    }
}
