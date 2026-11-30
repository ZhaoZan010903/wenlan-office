//! Extended Excel-compatible formula function library (Lookup, Logical, Text,
//! Date/Time, Math/Trig, Statistical, and Information functions).
use super::eval::{Area, Arg, Criterion, Fault, Res, Runtime, compare, num, scalar};
use crate::{
    Rect,
    formula::{FormulaError as E, Scalar},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{SystemTime, UNIX_EPOCH},
};

impl Runtime<'_> {
    /// Read a scalar argument without converting `Scalar::Error` into `Err(Fault::Error)`.
    /// Dependency faults (`Need`) and `Cancel` still propagate normally.
    pub(super) fn raw_scalar(&self, arg: &Arg) -> Res<Scalar> {
        match arg {
            Arg::Scalar(v) => Ok(v.clone()),
            Arg::Ref(a, false) => self.read(a.sheet, a.rect.top, a.rect.left),
            Arg::Ref(_, true) => Ok(Scalar::Error(E::Value)),
        }
    }

    pub(super) fn call_extended(&self, name: &str, args: &[&Arg]) -> Res<Scalar> {
        match name {
            // --- Logical ---
            "TRUE" if args.is_empty() => Ok(Scalar::Boolean(true)),
            "FALSE" if args.is_empty() => Ok(Scalar::Boolean(false)),
            "NA" if args.is_empty() => Ok(Scalar::Error(E::Na)),
            "NOT" if args.len() == 1 => Ok(Scalar::Boolean(!self.truth(args[0])?)),
            "AND" | "OR" | "XOR" => self.logical_fold(name, args),
            "IFS" => self.fn_ifs(args),
            "SWITCH" => self.fn_switch(args),
            "CHOOSE" => self.fn_choose(args),

            // --- Information ---
            "ISBLANK" if args.len() == 1 => Ok(Scalar::Boolean(matches!(
                self.raw_scalar(args[0])?,
                Scalar::Blank
            ))),
            "ISNA" if args.len() == 1 => Ok(Scalar::Boolean(matches!(
                self.raw_scalar(args[0])?,
                Scalar::Error(E::Na)
            ))),
            "ISERROR" if args.len() == 1 => Ok(Scalar::Boolean(matches!(
                self.raw_scalar(args[0])?,
                Scalar::Error(_)
            ))),
            "ISERR" if args.len() == 1 => Ok(Scalar::Boolean(matches!(
                self.raw_scalar(args[0])?,
                Scalar::Error(e) if e != E::Na
            ))),
            "ISNUMBER" if args.len() == 1 => Ok(Scalar::Boolean(matches!(
                self.raw_scalar(args[0])?,
                Scalar::Number(_)
            ))),
            "ISTEXT" if args.len() == 1 => Ok(Scalar::Boolean(matches!(
                self.raw_scalar(args[0])?,
                Scalar::Text(_)
            ))),
            "ISNONTEXT" if args.len() == 1 => Ok(Scalar::Boolean(!matches!(
                self.raw_scalar(args[0])?,
                Scalar::Text(_)
            ))),
            "ISLOGICAL" if args.len() == 1 => Ok(Scalar::Boolean(matches!(
                self.raw_scalar(args[0])?,
                Scalar::Boolean(_)
            ))),
            "ISEVEN" if args.len() == 1 => {
                let n = num(self.scalar(args[0])?)?.trunc() as i64;
                Ok(Scalar::Boolean(n % 2 == 0))
            }
            "ISODD" if args.len() == 1 => {
                let n = num(self.scalar(args[0])?)?.trunc() as i64;
                Ok(Scalar::Boolean(n % 2 != 0))
            }
            "TYPE" if args.len() == 1 => {
                let code = match self.raw_scalar(args[0])? {
                    Scalar::Number(_) | Scalar::Blank => 1.,
                    Scalar::Text(_) => 2.,
                    Scalar::Boolean(_) => 4.,
                    Scalar::Error(_) => 16.,
                };
                Ok(Scalar::Number(code))
            }
            "N" if args.len() == 1 => match self.raw_scalar(args[0])? {
                Scalar::Number(n) => Ok(Scalar::Number(n)),
                Scalar::Boolean(b) => Ok(Scalar::Number(f64::from(b as u8))),
                Scalar::Error(e) => Err(e.into()),
                _ => Ok(Scalar::Number(0.)),
            },
            "T" if args.len() == 1 => match self.scalar(args[0])? {
                Scalar::Text(s) => Ok(Scalar::Text(s)),
                _ => Ok(Scalar::Text(String::new())),
            },

            // --- Lookup & Reference ---
            "INDEX" => self.fn_index(args),
            "MATCH" => self.fn_match(args),
            "XLOOKUP" => self.fn_xlookup(args),
            "HLOOKUP" => self.fn_hlookup(args),
            "LOOKUP" => self.fn_vector_lookup(args),
            "ROW" => self.fn_row_col(args, true),
            "COLUMN" => self.fn_row_col(args, false),
            "ROWS" if args.len() == 1 => {
                let a = self.area(args[0])?;
                Ok(Scalar::Number(f64::from(a.rect.bottom - a.rect.top + 1)))
            }
            "COLUMNS" if args.len() == 1 => {
                let a = self.area(args[0])?;
                Ok(Scalar::Number(f64::from(a.rect.right - a.rect.left + 1)))
            }

            // --- Text ---
            "LEN" if args.len() == 1 => {
                let s = self.text_of(args[0])?;
                Ok(Scalar::Number(s.chars().count() as f64))
            }
            "LEFT" => self.fn_left_right(args, true),
            "RIGHT" => self.fn_left_right(args, false),
            "MID" => self.fn_mid(args),
            "TRIM" if args.len() == 1 => {
                let s = self.text_of(args[0])?;
                Ok(Scalar::Text(excel_trim(&s)))
            }
            "CLEAN" if args.len() == 1 => {
                let s = self.text_of(args[0])?;
                Ok(Scalar::Text(
                    s.chars().filter(|&c| (c as u32) >= 32).collect(),
                ))
            }
            "LOWER" if args.len() == 1 => Ok(Scalar::Text(self.text_of(args[0])?.to_lowercase())),
            "UPPER" if args.len() == 1 => Ok(Scalar::Text(self.text_of(args[0])?.to_uppercase())),
            "PROPER" if args.len() == 1 => Ok(Scalar::Text(excel_proper(&self.text_of(args[0])?))),
            "FIND" => self.fn_find_search(args, true),
            "SEARCH" => self.fn_find_search(args, false),
            "SUBSTITUTE" => self.fn_substitute(args),
            "REPLACE" => self.fn_replace(args),
            "CONCAT" | "CONCATENATE" => self.fn_concat(args),
            "TEXTJOIN" => self.fn_textjoin(args),
            "VALUE" if args.len() == 1 => self.fn_value(args[0]),
            "TEXT" if args.len() == 2 => {
                let v = self.scalar(args[0])?;
                let fmt = self.text_of(args[1])?;
                Ok(Scalar::Text(format_excel_value(&v, &fmt)))
            }
            "REPT" if args.len() == 2 => {
                let s = self.text_of(args[0])?;
                let n = num(self.scalar(args[1])?)?.trunc();
                if n < 0. {
                    return Err(E::Value.into());
                }
                let times = n as usize;
                if s.len().saturating_mul(times) > 32_767 {
                    return Err(E::Value.into());
                }
                Ok(Scalar::Text(s.repeat(times)))
            }
            "EXACT" if args.len() == 2 => Ok(Scalar::Boolean(
                self.text_of(args[0])? == self.text_of(args[1])?,
            )),
            "CHAR" if args.len() == 1 => {
                let n = num(self.scalar(args[0])?)?.trunc() as i64;
                if !(1..=255).contains(&n) {
                    return Err(E::Value.into());
                }
                Ok(Scalar::Text(((n as u8) as char).to_string()))
            }
            "CODE" if args.len() == 1 => {
                let s = self.text_of(args[0])?;
                let ch = s.chars().next().ok_or(E::Value)?;
                Ok(Scalar::Number((ch as u32) as f64))
            }
            "FIXED" => self.fn_fixed(args),

            // --- Date & Time ---
            "TODAY" if args.is_empty() => Ok(Scalar::Number(today_serial() as f64)),
            "NOW" if args.is_empty() => Ok(Scalar::Number(now_serial())),
            "DATE" if args.len() == 3 => {
                let y = num(self.scalar(args[0])?)?.trunc() as i32;
                let m = num(self.scalar(args[1])?)?.trunc() as i32;
                let d = num(self.scalar(args[2])?)?.trunc() as i32;
                let y = if (0..1900).contains(&y) { y + 1900 } else { y };
                let s = ymd_to_excel_serial(y, m, d).ok_or(E::Num)?;
                Ok(Scalar::Number(s as f64))
            }
            "TIME" if args.len() == 3 => {
                let h = num(self.scalar(args[0])?)?.trunc();
                let m = num(self.scalar(args[1])?)?.trunc();
                let s = num(self.scalar(args[2])?)?.trunc();
                let total = h * 3600. + m * 60. + s;
                if total < 0. {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number((total % 86_400.) / 86_400.))
            }
            "YEAR" if args.len() == 1 => {
                let s = num(self.scalar(args[0])?)?;
                let (y, _, _) = excel_serial_to_ymd(s).ok_or(E::Num)?;
                Ok(Scalar::Number(f64::from(y)))
            }
            "MONTH" if args.len() == 1 => {
                let s = num(self.scalar(args[0])?)?;
                let (_, m, _) = excel_serial_to_ymd(s).ok_or(E::Num)?;
                Ok(Scalar::Number(f64::from(m)))
            }
            "DAY" if args.len() == 1 => {
                let s = num(self.scalar(args[0])?)?;
                let (_, _, d) = excel_serial_to_ymd(s).ok_or(E::Num)?;
                Ok(Scalar::Number(f64::from(d)))
            }
            "HOUR" if args.len() == 1 => {
                let s = num(self.scalar(args[0])?)?;
                if s < 0. {
                    return Err(E::Num.into());
                }
                let secs = ((s.fract() * 86_400.).round() as u32) % 86_400;
                Ok(Scalar::Number(f64::from(secs / 3600)))
            }
            "MINUTE" if args.len() == 1 => {
                let s = num(self.scalar(args[0])?)?;
                if s < 0. {
                    return Err(E::Num.into());
                }
                let secs = ((s.fract() * 86_400.).round() as u32) % 86_400;
                Ok(Scalar::Number(f64::from((secs % 3600) / 60)))
            }
            "SECOND" if args.len() == 1 => {
                let s = num(self.scalar(args[0])?)?;
                if s < 0. {
                    return Err(E::Num.into());
                }
                let secs = ((s.fract() * 86_400.).round() as u32) % 86_400;
                Ok(Scalar::Number(f64::from(secs % 60)))
            }
            "DAYS" if args.len() == 2 => {
                let end = num(self.scalar(args[0])?)?.trunc();
                let start = num(self.scalar(args[1])?)?.trunc();
                Ok(Scalar::number(end - start))
            }
            "WEEKDAY" => self.fn_weekday(args),
            "WEEKNUM" => self.fn_weeknum(args),
            "DATEDIF" if args.len() == 3 => self.fn_datedif(args),
            "EDATE" if args.len() == 2 => self.fn_edate(args, false),
            "EOMONTH" if args.len() == 2 => self.fn_edate(args, true),
            "NETWORKDAYS" => self.fn_networkdays(args),
            "WORKDAY" => self.fn_workday(args),

            // --- Math & Trig ---
            "PI" if args.is_empty() => Ok(Scalar::Number(std::f64::consts::PI)),
            "INT" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.floor())),
            "TRUNC" if (1..=2).contains(&args.len()) => {
                let x = num(self.scalar(args[0])?)?;
                let digits = if args.len() == 2 {
                    num(self.scalar(args[1])?)?.trunc() as i32
                } else {
                    0
                };
                let scale = 10f64.powi(digits.clamp(-308, 308));
                Ok(Scalar::number((x * scale).trunc() / scale))
            }
            "ROUNDUP" | "ROUNDDOWN" if args.len() == 2 => {
                let x = num(self.scalar(args[0])?)?;
                let d = num(self.scalar(args[1])?)?.trunc().clamp(-308., 308.) as i32;
                let scale = 10f64.powi(d);
                let scaled = x * scale;
                let rounded = if name == "ROUNDUP" {
                    if scaled >= 0. {
                        scaled.ceil()
                    } else {
                        scaled.floor()
                    }
                } else {
                    scaled.trunc()
                };
                Ok(Scalar::number(rounded / scale))
            }
            "MOD" if args.len() == 2 => {
                let n = num(self.scalar(args[0])?)?;
                let d = num(self.scalar(args[1])?)?;
                if d == 0. {
                    return Err(E::Div0.into());
                }
                Ok(Scalar::number(n - d * (n / d).floor()))
            }
            "POWER" if args.len() == 2 => {
                let x = num(self.scalar(args[0])?)?;
                let y = num(self.scalar(args[1])?)?;
                let r = x.powf(y);
                if !r.is_finite() {
                    return Err(E::Num.into());
                }
                Ok(Scalar::Number(r))
            }
            "SQRT" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                if x < 0. {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number(x.sqrt()))
            }
            "SIGN" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                Ok(Scalar::Number(if x > 0. {
                    1.
                } else if x < 0. {
                    -1.
                } else {
                    0.
                }))
            }
            "EXP" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.exp())),
            "LN" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                if x <= 0. {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number(x.ln()))
            }
            "LOG10" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                if x <= 0. {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number(x.log10()))
            }
            "LOG" if (1..=2).contains(&args.len()) => {
                let x = num(self.scalar(args[0])?)?;
                let base = if args.len() == 2 {
                    num(self.scalar(args[1])?)?
                } else {
                    10.
                };
                if x <= 0. || base <= 0. || (base - 1.).abs() < f64::EPSILON {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number(x.log(base)))
            }
            "FLOOR" | "FLOOR.MATH" if (1..=2).contains(&args.len()) => {
                let x = num(self.scalar(args[0])?)?;
                let sig = if args.len() == 2 {
                    num(self.scalar(args[1])?)?
                } else {
                    1.
                };
                if sig == 0. {
                    return Ok(Scalar::Number(0.));
                }
                if name == "FLOOR" && x > 0. && sig < 0. {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number((x / sig).floor() * sig))
            }
            "CEILING" | "CEILING.MATH" if (1..=2).contains(&args.len()) => {
                let x = num(self.scalar(args[0])?)?;
                let sig = if args.len() == 2 {
                    num(self.scalar(args[1])?)?
                } else {
                    1.
                };
                if sig == 0. {
                    return Ok(Scalar::Number(0.));
                }
                if name == "CEILING" && x > 0. && sig < 0. {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number((x / sig).ceil() * sig))
            }
            "MROUND" if args.len() == 2 => {
                let x = num(self.scalar(args[0])?)?;
                let m = num(self.scalar(args[1])?)?;
                if m == 0. {
                    return Ok(Scalar::Number(0.));
                }
                if (x > 0. && m < 0.) || (x < 0. && m > 0.) {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number((x / m).round() * m))
            }
            "EVEN" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                let s = if x < 0. { -1. } else { 1. };
                let v = (x.abs() / 2.).ceil() * 2.;
                Ok(Scalar::number(s * v))
            }
            "ODD" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                let s = if x < 0. { -1. } else { 1. };
                let a = x.abs().ceil();
                let v = if a == 0. {
                    1.
                } else if (a as i64) % 2 == 0 {
                    a + 1.
                } else {
                    a
                };
                Ok(Scalar::number(s * v))
            }
            "QUOTIENT" if args.len() == 2 => {
                let n = num(self.scalar(args[0])?)?;
                let d = num(self.scalar(args[1])?)?;
                if d == 0. {
                    return Err(E::Div0.into());
                }
                Ok(Scalar::number((n / d).trunc()))
            }
            "FACT" if args.len() == 1 => {
                let n = num(self.scalar(args[0])?)?.trunc();
                if !(0.0..=170.0).contains(&n) {
                    return Err(E::Num.into());
                }
                let mut acc = 1.0f64;
                for i in 2..=(n as u32) {
                    acc *= f64::from(i);
                }
                Ok(Scalar::number(acc))
            }
            "COMBIN" if args.len() == 2 => {
                let n = num(self.scalar(args[0])?)?.trunc();
                let k = num(self.scalar(args[1])?)?.trunc();
                if n < 0. || k < 0. || k > n || n > 1024. {
                    return Err(E::Num.into());
                }
                let n = n as u64;
                let k = (k as u64).min(n - (k as u64));
                let mut r = 1.0f64;
                for i in 1..=k {
                    r = r * ((n - k + i) as f64) / (i as f64);
                }
                Ok(Scalar::number(r.round()))
            }
            "GCD" => self.fn_gcd_lcm(args, true),
            "LCM" => self.fn_gcd_lcm(args, false),
            "SIN" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.sin())),
            "COS" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.cos())),
            "TAN" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.tan())),
            "RADIANS" if args.len() == 1 => {
                Ok(Scalar::number(num(self.scalar(args[0])?)?.to_radians()))
            }
            "DEGREES" if args.len() == 1 => {
                Ok(Scalar::number(num(self.scalar(args[0])?)?.to_degrees()))
            }
            "PRODUCT" => self.fn_product(args),
            "SUMSQ" => self.fn_sumsq(args),
            "SUMPRODUCT" => self.fn_sumproduct(args),
            "SUBTOTAL" => self.fn_subtotal(args),

            // --- Statistical ---
            "AVERAGEIF" => self.fn_averageif(args),
            "AVERAGEIFS" => self.fn_conditional_stat(args, StatOp::Average),
            "MAXIFS" => self.fn_conditional_stat(args, StatOp::Max),
            "MINIFS" => self.fn_conditional_stat(args, StatOp::Min),
            "MEDIAN" => self.fn_median(args),
            "MODE" | "MODE.SNGL" => self.fn_mode(args),
            "LARGE" => self.fn_kth(args, true),
            "SMALL" => self.fn_kth(args, false),
            "RANK" | "RANK.EQ" => self.fn_rank(args),
            "COUNTBLANK" if args.len() == 1 => self.fn_countblank(args[0]),
            "STDEV" | "STDEV.S" => self.fn_variance(args, true, true),
            "STDEVP" | "STDEV.P" => self.fn_variance(args, false, true),
            "VAR" | "VAR.S" => self.fn_variance(args, true, false),
            "VARP" | "VAR.P" => self.fn_variance(args, false, false),
            "PERCENTILE" | "PERCENTILE.INC" if args.len() == 2 => self.fn_percentile(args),
            "QUARTILE" | "QUARTILE.INC" if args.len() == 2 => self.fn_quartile(args),

            // Wrong arity on known functions returns #VALUE!
            "TRUE" | "FALSE" | "NA" | "NOT" | "ISBLANK" | "ISNA" | "ISERROR" | "ISERR"
            | "ISNUMBER" | "ISTEXT" | "ISNONTEXT" | "ISLOGICAL" | "ISEVEN" | "ISODD" | "TYPE"
            | "N" | "T" | "ROWS" | "COLUMNS" | "LEN" | "TRIM" | "CLEAN" | "LOWER" | "UPPER"
            | "PROPER" | "VALUE" | "TEXT" | "REPT" | "EXACT" | "CHAR" | "CODE" | "TODAY"
            | "NOW" | "DATE" | "TIME" | "YEAR" | "MONTH" | "DAY" | "HOUR" | "MINUTE" | "SECOND"
            | "DAYS" | "DATEDIF" | "EDATE" | "EOMONTH" | "PI" | "INT" | "TRUNC" | "ROUNDUP"
            | "ROUNDDOWN" | "MOD" | "POWER" | "SQRT" | "SIGN" | "EXP" | "LN" | "LOG10" | "LOG"
            | "FLOOR" | "FLOOR.MATH" | "CEILING" | "CEILING.MATH" | "MROUND" | "EVEN" | "ODD"
            | "QUOTIENT" | "FACT" | "COMBIN" | "SIN" | "COS" | "TAN" | "RADIANS" | "DEGREES"
            | "COUNTBLANK" | "PERCENTILE" | "PERCENTILE.INC" | "QUARTILE" | "QUARTILE.INC" => {
                Err(E::Value.into())
            }
            _ => self.call_wave3(name, args),
        }
    }

    pub(super) fn text_of(&self, arg: &Arg) -> Res<String> {
        Ok(match self.scalar(arg)? {
            Scalar::Blank => String::new(),
            v => v.to_string(),
        })
    }

    pub(super) fn collect_numbers(&self, args: &[&Arg]) -> Res<Vec<f64>> {
        let mut out = Vec::new();
        for a in args {
            match a {
                Arg::Ref(area, _) => {
                    self.book.for_cells(area.sheet, area.rect, |r, c, _| {
                        self.check()?;
                        if let Scalar::Number(n) = scalar(self.read(area.sheet, r, c)?)? {
                            out.push(n);
                        }
                        Ok::<(), Fault>(())
                    })?;
                }
                _ => match self.scalar(a)? {
                    Scalar::Number(n) => out.push(n),
                    Scalar::Boolean(b) => out.push(f64::from(b as u8)),
                    Scalar::Text(s) => {
                        if let Ok(n) = s.trim().parse::<f64>() {
                            if n.is_finite() {
                                out.push(n);
                            }
                        } else {
                            return Err(E::Value.into());
                        }
                    }
                    Scalar::Blank => {}
                    Scalar::Error(e) => return Err(e.into()),
                },
            }
        }
        Ok(out)
    }

    fn logical_fold(&self, name: &str, args: &[&Arg]) -> Res<Scalar> {
        if args.is_empty() {
            return Err(E::Value.into());
        }
        let mut count = 0usize;
        let mut true_count = 0usize;
        let mut push = |v: Scalar, from_ref: bool| -> Res<()> {
            match scalar(v)? {
                Scalar::Boolean(b) => {
                    count += 1;
                    if b {
                        true_count += 1;
                    }
                }
                Scalar::Number(n) => {
                    count += 1;
                    if n != 0. {
                        true_count += 1;
                    }
                }
                Scalar::Blank | Scalar::Text(_) if from_ref => {}
                Scalar::Blank => {
                    count += 1;
                }
                Scalar::Text(_) => return Err(E::Value.into()),
                Scalar::Error(e) => return Err(e.into()),
            }
            Ok(())
        };
        for a in args {
            match a {
                Arg::Ref(area, _) => {
                    self.book.for_cells(area.sheet, area.rect, |r, c, _| {
                        self.check()?;
                        push(self.read(area.sheet, r, c)?, true)
                    })?;
                }
                _ => push(self.scalar(a)?, false)?,
            }
        }
        if count == 0 {
            return Err(E::Value.into());
        }
        let res = match name {
            "AND" => true_count == count,
            "OR" => true_count > 0,
            _ => true_count % 2 == 1,
        };
        Ok(Scalar::Boolean(res))
    }

    fn fn_ifs(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.len() < 2 || !args.len().is_multiple_of(2) {
            return Err(E::Value.into());
        }
        for pair in args.chunks_exact(2) {
            if self.truth(pair[0])? {
                return Ok(self.scalar(pair[1])?.zero_if_blank());
            }
        }
        Err(E::Na.into())
    }

    fn fn_switch(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.len() < 3 {
            return Err(E::Value.into());
        }
        let target = self.scalar(args[0])?;
        let rest = &args[1..];
        let pairs = rest.len() / 2;
        for i in 0..pairs {
            let candidate = self.scalar(rest[i * 2])?;
            if compare(&target, &candidate).is_eq() {
                return Ok(self.scalar(rest[i * 2 + 1])?.zero_if_blank());
            }
        }
        if rest.len() % 2 == 1 {
            return Ok(self.scalar(rest[rest.len() - 1])?.zero_if_blank());
        }
        Err(E::Na.into())
    }

    fn fn_choose(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.len() < 2 {
            return Err(E::Value.into());
        }
        let idx = num(self.scalar(args[0])?)?.trunc() as i64;
        if idx < 1 || (idx as usize) >= args.len() {
            return Err(E::Value.into());
        }
        Ok(self.scalar(args[idx as usize])?.zero_if_blank())
    }

    fn fn_index(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let area = self.area(args[0])?;
        let rows = area.rect.bottom - area.rect.top + 1;
        let cols = area.rect.right - area.rect.left + 1;
        let r_arg = num(self.scalar(args[1])?)?.trunc() as i64;
        let c_arg = if args.len() == 3 {
            num(self.scalar(args[2])?)?.trunc() as i64
        } else if rows == 1 && cols > 1 {
            // 1D horizontal vector: INDEX(A1:E1, 3) selects column 3.
            let c = r_arg;
            if c < 1 || c > i64::from(cols) {
                return Err(E::Ref.into());
            }
            let v = scalar(self.at(area, 0, (c - 1) as u32)?)?;
            return Ok(v.zero_if_blank());
        } else {
            1
        };
        if r_arg < 1 || r_arg > i64::from(rows) || c_arg < 1 || c_arg > i64::from(cols) {
            return Err(E::Ref.into());
        }
        let v = scalar(self.at(area, (r_arg - 1) as u32, (c_arg - 1) as u32)?)?;
        Ok(v.zero_if_blank())
    }

    fn vector_cells(&self, area: Area) -> Res<(u32, bool, Vec<(u32, Scalar)>)> {
        let rows = area.rect.bottom - area.rect.top + 1;
        let cols = area.rect.right - area.rect.left + 1;
        if rows > 1 && cols > 1 {
            return Err(E::Na.into());
        }
        let horizontal = rows == 1 && cols > 1;
        let len = if horizontal { cols } else { rows };
        let mut occupied = Vec::new();
        for (r, c) in self.book.input_positions(area.sheet, area.rect) {
            self.check()?;
            let idx = if horizontal {
                c - area.rect.left
            } else {
                r - area.rect.top
            };
            occupied.push((idx, self.read(area.sheet, r, c)?));
        }
        occupied.sort_by_key(|(i, _)| *i);
        Ok((len, horizontal, occupied))
    }

    fn fn_match(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let needle = self.scalar(args[0])?;
        let area = self.area(args[1])?;
        let match_type = if args.len() == 3 {
            num(self.scalar(args[2])?)?.trunc() as i32
        } else {
            1
        };
        let (len, _, occupied) = self.vector_cells(area)?;
        let wild = if match_type == 0
            && matches!(&needle, Scalar::Text(s) if s.contains(['~', '?', '*']))
        {
            Some(Criterion::new(Scalar::Text(format!("={needle}"))))
        } else {
            None
        };

        if match_type == 0 {
            let mut next = 0u32;
            for (idx, val) in &occupied {
                if next < *idx && matches!(needle, Scalar::Blank) {
                    return Ok(Scalar::Number(f64::from(next + 1)));
                }
                let hit = if let Some(w) = &wild {
                    !matches!(val, Scalar::Error(_)) && w.matches(val)?
                } else {
                    !matches!(val, Scalar::Error(_))
                        && std::mem::discriminant(val) == std::mem::discriminant(&needle)
                        && compare(val, &needle).is_eq()
                };
                if hit {
                    return Ok(Scalar::Number(f64::from(*idx + 1)));
                }
                next = *idx + 1;
            }
            if next < len && matches!(needle, Scalar::Blank) {
                return Ok(Scalar::Number(f64::from(next + 1)));
            }
            return Err(E::Na.into());
        }

        // match_type > 0 (ascending: largest <= needle) or < 0 (descending: smallest >= needle)
        let mut best = None;
        for (idx, val) in &occupied {
            if matches!(val, Scalar::Blank | Scalar::Error(_))
                || std::mem::discriminant(val) != std::mem::discriminant(&needle)
            {
                continue;
            }
            let ord = compare(val, &needle);
            if match_type > 0 {
                if ord.is_gt() {
                    break;
                }
                best = Some(*idx);
            } else {
                if ord.is_lt() {
                    break;
                }
                best = Some(*idx);
            }
        }
        best.map(|i| Scalar::Number(f64::from(i + 1)))
            .ok_or_else(|| E::Na.into())
    }

    fn fn_xlookup(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(3..=6).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let needle = self.scalar(args[0])?;
        let lookup_area = self.area(args[1])?;
        let return_area = self.area(args[2])?;
        let match_mode = if args.len() >= 5 {
            num(self.scalar(args[4])?)?.trunc() as i32
        } else {
            0
        };
        let search_mode = if args.len() == 6 {
            num(self.scalar(args[5])?)?.trunc() as i32
        } else {
            1
        };
        let (l_len, _, occupied) = self.vector_cells(lookup_area)?;
        let (r_len, r_horiz, _) = self.vector_cells(return_area)?;
        if l_len != r_len {
            return Err(E::Value.into());
        }
        let wild = if match_mode == 2 {
            Some(Criterion::new(Scalar::Text(format!("={needle}"))))
        } else {
            None
        };
        let mut ordered = occupied;
        if search_mode == -1 {
            ordered.reverse();
        }

        let mut found: Option<u32> = None;
        let mut best_approx: Option<(u32, Scalar)> = None;
        for (idx, val) in ordered {
            if matches!(val, Scalar::Error(_)) {
                continue;
            }
            if let Some(w) = &wild {
                if w.matches(&val)? {
                    found = Some(idx);
                    break;
                }
                continue;
            }
            if std::mem::discriminant(&val) == std::mem::discriminant(&needle)
                && compare(&val, &needle).is_eq()
            {
                found = Some(idx);
                break;
            }
            if match_mode == -1
                && std::mem::discriminant(&val) == std::mem::discriminant(&needle)
                && compare(&val, &needle).is_lt()
            {
                if best_approx
                    .as_ref()
                    .is_none_or(|(_, b)| compare(&val, b).is_gt())
                {
                    best_approx = Some((idx, val));
                }
            } else if match_mode == 1
                && std::mem::discriminant(&val) == std::mem::discriminant(&needle)
                && compare(&val, &needle).is_gt()
            {
                if best_approx
                    .as_ref()
                    .is_none_or(|(_, b)| compare(&val, b).is_lt())
                {
                    best_approx = Some((idx, val));
                }
            }
        }
        let hit = found.or_else(|| best_approx.map(|(i, _)| i));
        match hit {
            Some(idx) => {
                let v = if r_horiz {
                    scalar(self.at(return_area, 0, idx)?)?
                } else {
                    scalar(self.at(return_area, idx, 0)?)?
                };
                Ok(v.zero_if_blank())
            }
            None => {
                if args.len() >= 4 && !matches!(self.raw_scalar(args[3])?, Scalar::Blank) {
                    Ok(self.scalar(args[3])?.zero_if_blank())
                } else {
                    Err(E::Na.into())
                }
            }
        }
    }

    fn fn_hlookup(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(3..=4).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let needle = self.scalar(args[0])?;
        let area = self.area(args[1])?;
        let row_idx = num(self.scalar(args[2])?)?.trunc();
        if row_idx < 1. {
            return Err(E::Value.into());
        }
        if row_idx > f64::from(area.rect.bottom - area.rect.top + 1) {
            return Err(E::Ref.into());
        }
        let approx = args.len() == 3 || num(self.scalar(args[3])?)? != 0.;
        let top_row = Rect {
            bottom: area.rect.top,
            ..area.rect
        };
        let wild = if !approx && matches!(&needle, Scalar::Text(s) if s.contains(['~', '?', '*'])) {
            Some(Criterion::new(Scalar::Text(format!("={needle}"))))
        } else {
            None
        };
        let mut result = None;
        let mut cols: Vec<u32> = self
            .book
            .input_positions(area.sheet, top_row)
            .into_iter()
            .map(|(_, c)| c)
            .collect();
        cols.sort_unstable();
        for c in cols {
            self.check()?;
            let val = scalar(self.read(area.sheet, top_row.top, c)?)?;
            if approx {
                if std::mem::discriminant(&val) == std::mem::discriminant(&needle)
                    && !matches!(val, Scalar::Blank)
                {
                    if compare(&val, &needle).is_gt() {
                        break;
                    }
                    result = Some(c);
                }
            } else if wild
                .as_ref()
                .map_or_else(|| Ok(compare(&val, &needle).is_eq()), |w| w.matches(&val))?
            {
                result = Some(c);
                break;
            }
        }
        let col = result.ok_or(E::Na)?;
        let v = scalar(self.read(area.sheet, area.rect.top + (row_idx as u32 - 1), col)?)?;
        Ok(v.zero_if_blank())
    }

    fn fn_vector_lookup(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let needle = self.scalar(args[0])?;
        let lookup = self.area(args[1])?;
        let result_area = if args.len() == 3 {
            self.area(args[2])?
        } else {
            lookup
        };
        let (_, _, occupied) = self.vector_cells(lookup)?;
        let (_, r_horiz, _) = self.vector_cells(result_area)?;
        let mut best = None;
        for (idx, val) in occupied {
            if matches!(val, Scalar::Blank | Scalar::Error(_))
                || std::mem::discriminant(&val) != std::mem::discriminant(&needle)
            {
                continue;
            }
            if compare(&val, &needle).is_gt() {
                break;
            }
            best = Some(idx);
        }
        let idx = best.ok_or(E::Na)?;
        let v = if r_horiz {
            scalar(self.at(result_area, 0, idx)?)?
        } else {
            scalar(self.at(result_area, idx, 0)?)?
        };
        Ok(v.zero_if_blank())
    }

    fn fn_row_col(&self, args: &[&Arg], is_row: bool) -> Res<Scalar> {
        if args.len() != 1 {
            return Err(E::Value.into());
        }
        let a = self.area(args[0])?;
        Ok(Scalar::Number(f64::from(if is_row {
            a.rect.top + 1
        } else {
            a.rect.left + 1
        })))
    }

    fn fn_left_right(&self, args: &[&Arg], left: bool) -> Res<Scalar> {
        if !(1..=2).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let s = self.text_of(args[0])?;
        let n = if args.len() == 2 {
            num(self.scalar(args[1])?)?.trunc()
        } else {
            1.
        };
        if n < 0. {
            return Err(E::Value.into());
        }
        let n = n as usize;
        let out: String = if left {
            s.chars().take(n).collect()
        } else {
            let total = s.chars().count();
            s.chars().skip(total.saturating_sub(n)).collect()
        };
        Ok(Scalar::Text(out))
    }

    fn fn_mid(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.len() != 3 {
            return Err(E::Value.into());
        }
        let s = self.text_of(args[0])?;
        let start = num(self.scalar(args[1])?)?.trunc();
        let count = num(self.scalar(args[2])?)?.trunc();
        if start < 1. || count < 0. {
            return Err(E::Value.into());
        }
        let out: String = s
            .chars()
            .skip((start as usize).saturating_sub(1))
            .take(count as usize)
            .collect();
        Ok(Scalar::Text(out))
    }

    fn fn_find_search(&self, args: &[&Arg], case_sensitive: bool) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let needle = self.text_of(args[0])?;
        let haystack = self.text_of(args[1])?;
        let start = if args.len() == 3 {
            num(self.scalar(args[2])?)?.trunc()
        } else {
            1.
        };
        let hay_chars: Vec<char> = haystack.chars().collect();
        if start < 1. || (start as usize) > hay_chars.len() + 1 {
            return Err(E::Value.into());
        }
        let from = (start as usize) - 1;
        if needle.is_empty() {
            return Ok(Scalar::Number((from + 1) as f64));
        }
        if case_sensitive {
            let n_chars: Vec<char> = needle.chars().collect();
            for i in from..=hay_chars.len().saturating_sub(n_chars.len()) {
                if hay_chars[i..i + n_chars.len()] == n_chars[..] {
                    return Ok(Scalar::Number((i + 1) as f64));
                }
            }
            return Err(E::Value.into());
        }
        let hay_lower: Vec<char> = hay_chars
            .iter()
            .map(|c| c.to_lowercase().next().unwrap_or(*c))
            .collect();
        if needle.contains(['*', '?', '~']) {
            for i in from..=hay_lower.len() {
                if wildcard_match_prefix(&needle.to_lowercase(), &hay_lower[i..]) {
                    return Ok(Scalar::Number((i + 1) as f64));
                }
            }
            return Err(E::Value.into());
        }
        let n_lower: Vec<char> = needle.to_lowercase().chars().collect();
        for i in from..=hay_lower.len().saturating_sub(n_lower.len()) {
            if hay_lower[i..i + n_lower.len()] == n_lower[..] {
                return Ok(Scalar::Number((i + 1) as f64));
            }
        }
        Err(E::Value.into())
    }

    fn fn_substitute(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(3..=4).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let text = self.text_of(args[0])?;
        let old = self.text_of(args[1])?;
        let new = self.text_of(args[2])?;
        if old.is_empty() {
            return Ok(Scalar::Text(text));
        }
        if args.len() == 3 {
            return Ok(Scalar::Text(text.replace(&old, &new)));
        }
        let nth = num(self.scalar(args[3])?)?.trunc();
        if nth < 1. {
            return Err(E::Value.into());
        }
        let target = nth as usize;
        let mut count = 0usize;
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(pos) = rest.find(&old) {
            count += 1;
            out.push_str(&rest[..pos]);
            if count == target {
                out.push_str(&new);
                out.push_str(&rest[pos + old.len()..]);
                return Ok(Scalar::Text(out));
            }
            out.push_str(&old);
            rest = &rest[pos + old.len()..];
        }
        out.push_str(rest);
        Ok(Scalar::Text(out))
    }

    fn fn_replace(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.len() != 4 {
            return Err(E::Value.into());
        }
        let old = self.text_of(args[0])?;
        let start = num(self.scalar(args[1])?)?.trunc();
        let count = num(self.scalar(args[2])?)?.trunc();
        let new = self.text_of(args[3])?;
        if start < 1. || count < 0. {
            return Err(E::Value.into());
        }
        let chars: Vec<char> = old.chars().collect();
        let s = ((start as usize) - 1).min(chars.len());
        let e = (s + count as usize).min(chars.len());
        let mut out: String = chars[..s].iter().collect();
        out.push_str(&new);
        out.extend(&chars[e..]);
        Ok(Scalar::Text(out))
    }

    fn fn_concat(&self, args: &[&Arg]) -> Res<Scalar> {
        let mut out = String::new();
        for a in args {
            match a {
                Arg::Ref(area, _) => {
                    self.book.for_cells(area.sheet, area.rect, |r, c, _| {
                        self.check()?;
                        let v = scalar(self.read(area.sheet, r, c)?)?;
                        if !matches!(v, Scalar::Blank) {
                            out.push_str(&v.to_string());
                        }
                        Ok::<(), Fault>(())
                    })?;
                }
                _ => out.push_str(&self.text_of(a)?),
            }
        }
        Ok(Scalar::Text(out))
    }

    fn fn_textjoin(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.len() < 3 {
            return Err(E::Value.into());
        }
        let delim = self.text_of(args[0])?;
        let ignore_empty = self.truth(args[1])?;
        let mut parts = Vec::new();
        for a in &args[2..] {
            match a {
                Arg::Ref(area, _) => {
                    let rows = area.rect.bottom - area.rect.top + 1;
                    let cols = area.rect.right - area.rect.left + 1;
                    if ignore_empty {
                        self.book.for_cells(area.sheet, area.rect, |r, c, _| {
                            self.check()?;
                            let v = scalar(self.read(area.sheet, r, c)?)?;
                            let s = match v {
                                Scalar::Blank => String::new(),
                                other => other.to_string(),
                            };
                            if !s.is_empty() {
                                parts.push(s);
                            }
                            Ok::<(), Fault>(())
                        })?;
                    } else if u64::from(rows) * u64::from(cols) <= 65_536 {
                        for r in area.rect.top..=area.rect.bottom {
                            for c in area.rect.left..=area.rect.right {
                                self.check()?;
                                let v = scalar(self.read(area.sheet, r, c)?)?;
                                parts.push(match v {
                                    Scalar::Blank => String::new(),
                                    other => other.to_string(),
                                });
                            }
                        }
                    } else {
                        return Err(E::Limit.into());
                    }
                }
                _ => {
                    let s = self.text_of(a)?;
                    if !ignore_empty || !s.is_empty() {
                        parts.push(s);
                    }
                }
            }
        }
        Ok(Scalar::Text(parts.join(&delim)))
    }

    fn fn_value(&self, arg: &Arg) -> Res<Scalar> {
        match self.scalar(arg)? {
            Scalar::Number(n) => Ok(Scalar::Number(n)),
            Scalar::Text(s) => {
                let mut t = s.trim().replace(',', "");
                let pct = t.ends_with('%');
                if pct {
                    t.pop();
                }
                let t = t.trim_start_matches(['¥', '$', '€', '£', '￥']).trim();
                let n = t
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or(E::Value)?;
                Ok(Scalar::number(if pct { n / 100. } else { n }))
            }
            _ => Err(E::Value.into()),
        }
    }

    fn fn_fixed(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(1..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let x = num(self.scalar(args[0])?)?;
        let dec = if args.len() >= 2 {
            num(self.scalar(args[1])?)?.trunc() as i32
        } else {
            2
        };
        let no_commas = args.len() == 3 && self.truth(args[2])?;
        Ok(Scalar::Text(format_number_fixed(x, dec, !no_commas)))
    }

    fn fn_weekday(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(1..=2).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let serial = num(self.scalar(args[0])?)?.floor() as i64;
        if serial < 0 {
            return Err(E::Num.into());
        }
        let kind = if args.len() == 2 {
            num(self.scalar(args[1])?)?.trunc() as i32
        } else {
            1
        };
        // Serial 1 (1900-01-01) is Sunday in Excel 1900 serial convention (0 = Sat, 1 = Sun, 2 = Mon...)
        let sun0 = (serial.rem_euclid(7) + 6) % 7; // 0=Sun, 1=Mon, ..., 6=Sat
        let out = match kind {
            1 | 17 => sun0 + 1,
            2 | 11 => (sun0 + 6) % 7 + 1,
            3 => (sun0 + 6) % 7,
            12 => (sun0 + 5) % 7 + 1,
            13 => (sun0 + 4) % 7 + 1,
            14 => (sun0 + 3) % 7 + 1,
            15 => (sun0 + 2) % 7 + 1,
            16 => (sun0 + 1) % 7 + 1,
            _ => return Err(E::Num.into()),
        };
        Ok(Scalar::Number(out as f64))
    }

    fn fn_weeknum(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(1..=2).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let s = num(self.scalar(args[0])?)?;
        let (y, _, _) = excel_serial_to_ymd(s).ok_or(E::Num)?;
        let jan1 = ymd_to_excel_serial(y, 1, 1).ok_or(E::Num)?;
        let return_type = if args.len() == 2 {
            num(self.scalar(args[1])?)?.trunc() as i32
        } else {
            1
        };
        let jan1_sun0 = (jan1.rem_euclid(7) + 6) % 7;
        let offset = match return_type {
            1 | 17 => jan1_sun0,
            2 | 11 | 21 => (jan1_sun0 + 6) % 7,
            _ => return Err(E::Num.into()),
        };
        let day_of_year = s.floor() as i64 - jan1;
        Ok(Scalar::Number(((day_of_year + offset) / 7 + 1) as f64))
    }

    fn fn_datedif(&self, args: &[&Arg]) -> Res<Scalar> {
        let s1 = num(self.scalar(args[0])?)?.floor();
        let s2 = num(self.scalar(args[1])?)?.floor();
        if s1 > s2 {
            return Err(E::Num.into());
        }
        let (y1, m1, d1) = excel_serial_to_ymd(s1).ok_or(E::Num)?;
        let (y2, m2, d2) = excel_serial_to_ymd(s2).ok_or(E::Num)?;
        let unit = self.text_of(args[2])?.to_ascii_uppercase();
        let res = match unit.as_str() {
            "D" => (s2 - s1) as i64,
            "Y" => {
                let mut y = y2 - y1;
                if (m2, d2) < (m1, d1) {
                    y -= 1;
                }
                i64::from(y)
            }
            "M" => {
                let mut m = (y2 - y1) * 12 + (m2 - m1);
                if d2 < d1 {
                    m -= 1;
                }
                i64::from(m)
            }
            "YM" => {
                let mut m = m2 - m1;
                if d2 < d1 {
                    m -= 1;
                }
                i64::from(m.rem_euclid(12))
            }
            "MD" => {
                if d2 >= d1 {
                    i64::from(d2 - d1)
                } else {
                    let prev_m = if m2 == 1 { 12 } else { m2 - 1 };
                    let prev_y = if m2 == 1 { y2 - 1 } else { y2 };
                    i64::from(days_in_month(prev_y, prev_m) - d1 + d2)
                }
            }
            "YD" => {
                let anniv_y = if (m2, d2) >= (m1, d1) { y2 } else { y2 - 1 };
                let anniv = ymd_to_excel_serial(anniv_y, m1, d1.min(days_in_month(anniv_y, m1)))
                    .ok_or(E::Num)?;
                s2 as i64 - anniv
            }
            _ => return Err(E::Num.into()),
        };
        Ok(Scalar::Number(res as f64))
    }

    fn fn_edate(&self, args: &[&Arg], eomonth: bool) -> Res<Scalar> {
        let s = num(self.scalar(args[0])?)?;
        let months = num(self.scalar(args[1])?)?.trunc() as i32;
        let (y, m, d) = excel_serial_to_ymd(s).ok_or(E::Num)?;
        let total = (y * 12 + (m - 1)) + months;
        let ny = total.div_euclid(12);
        let nm = total.rem_euclid(12) + 1;
        let max_d = days_in_month(ny, nm);
        let nd = if eomonth { max_d } else { d.min(max_d) };
        let out = ymd_to_excel_serial(ny, nm, nd).ok_or(E::Num)?;
        Ok(Scalar::Number(out as f64))
    }

    fn collect_holidays(&self, arg: Option<&Arg>) -> Res<BTreeSet<i64>> {
        let mut set = BTreeSet::new();
        if let Some(a) = arg {
            for n in self.collect_numbers(&[a])? {
                set.insert(n.floor() as i64);
            }
        }
        Ok(set)
    }

    fn fn_networkdays(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let s1 = num(self.scalar(args[0])?)?.floor() as i64;
        let s2 = num(self.scalar(args[1])?)?.floor() as i64;
        let holidays = self.collect_holidays(args.get(2).copied())?;
        let sign = if s2 >= s1 { 1 } else { -1 };
        let (lo, hi) = if s1 <= s2 { (s1, s2) } else { (s2, s1) };
        if hi - lo > 400_000 {
            return Err(E::Limit.into());
        }
        let mut count = 0i64;
        for d in lo..=hi {
            let sun0 = (d.rem_euclid(7) + 6) % 7;
            if sun0 != 0 && sun0 != 6 && !holidays.contains(&d) {
                count += 1;
            }
        }
        Ok(Scalar::Number((count * sign) as f64))
    }

    fn fn_workday(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let mut cur = num(self.scalar(args[0])?)?.floor() as i64;
        let delta = num(self.scalar(args[1])?)?.trunc() as i64;
        let holidays = self.collect_holidays(args.get(2).copied())?;
        if delta.abs() > 400_000 {
            return Err(E::Limit.into());
        }
        let step = if delta >= 0 { 1 } else { -1 };
        let mut rem = delta.abs();
        while rem > 0 {
            cur += step;
            let sun0 = (cur.rem_euclid(7) + 6) % 7;
            if sun0 != 0 && sun0 != 6 && !holidays.contains(&cur) {
                rem -= 1;
            }
        }
        Ok(Scalar::Number(cur as f64))
    }

    fn fn_gcd_lcm(&self, args: &[&Arg], is_gcd: bool) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        if nums.is_empty() {
            return Err(E::Value.into());
        }
        let mut acc: Option<u64> = None;
        for x in nums {
            if x < 0. || x > 9_007_199_254_740_991. {
                return Err(E::Num.into());
            }
            let v = x.trunc() as u64;
            acc = Some(match acc {
                None => v,
                Some(a) if is_gcd => gcd_u64(a, v),
                Some(a) => {
                    if a == 0 || v == 0 {
                        0
                    } else {
                        let g = gcd_u64(a, v);
                        (a / g).checked_mul(v).ok_or(E::Num)?
                    }
                }
            });
        }
        Ok(Scalar::Number(acc.unwrap_or(0) as f64))
    }

    fn fn_product(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        if nums.is_empty() {
            return Ok(Scalar::Number(0.));
        }
        Ok(Scalar::number(nums.into_iter().product()))
    }

    fn fn_sumsq(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        Ok(Scalar::number(nums.into_iter().map(|x| x * x).sum()))
    }

    fn fn_sumproduct(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.is_empty() {
            return Err(E::Value.into());
        }
        let mut arrays = Vec::with_capacity(args.len());
        let mut expected_len = None;
        for a in args {
            let (len, map) = self.flat_values(a)?;
            if let Some(exp) = expected_len {
                if exp != len {
                    return Err(E::Value.into());
                }
            } else {
                expected_len = Some(len);
            }
            arrays.push(map);
        }
        // Only offsets present in the FIRST array can contribute a non-zero product.
        let mut sum = 0.0f64;
        for (&off, first_val) in &arrays[0] {
            let Scalar::Number(mut prod) = *first_val else {
                continue;
            };
            let mut valid = true;
            for arr in &arrays[1..] {
                match arr.get(&off) {
                    Some(Scalar::Number(n)) => prod *= *n,
                    _ => {
                        valid = false;
                        break;
                    }
                }
            }
            if valid {
                sum += prod;
            }
        }
        Ok(Scalar::number(sum))
    }

    fn fn_subtotal(&self, args: &[&Arg]) -> Res<Scalar> {
        if args.len() < 2 {
            return Err(E::Value.into());
        }
        let code = num(self.scalar(args[0])?)?.trunc() as i32;
        let op = if code > 100 { code - 100 } else { code };
        let rest = &args[1..];
        match op {
            1 => self.aggregate("AVERAGE", rest),
            2 => self.aggregate("COUNT", rest),
            3 => self.aggregate("COUNTA", rest),
            4 => self.aggregate("MAX", rest),
            5 => self.aggregate("MIN", rest),
            6 => self.fn_product(rest),
            7 => self.fn_variance(rest, true, true),
            8 => self.fn_variance(rest, false, true),
            9 => self.aggregate("SUM", rest),
            10 => self.fn_variance(rest, true, false),
            11 => self.fn_variance(rest, false, false),
            _ => Err(E::Value.into()),
        }
    }

    fn fn_averageif(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let (count, samples) = self.flat_values(args[0])?;
        let criterion = self.criterion(args[1], false)?;
        let amounts = if args.len() == 3 {
            Some(self.flat_values(args[2])?)
        } else {
            None
        };
        if amounts.as_ref().is_some_and(|(n, _)| *n != count) {
            return Err(E::Value.into());
        }
        let mut sum = 0.0f64;
        let mut hits = 0u64;
        for (off, val) in amounts.as_ref().map(|(_, m)| m).unwrap_or(&samples) {
            if let Scalar::Number(n) = val {
                if criterion.matches(samples.get(off).unwrap_or(&Scalar::Blank))? {
                    sum += *n;
                    hits += 1;
                }
            }
        }
        if hits == 0 {
            return Err(E::Div0.into());
        }
        Ok(Scalar::number(sum / hits as f64))
    }

    fn fn_conditional_stat(&self, args: &[&Arg], op: StatOp) -> Res<Scalar> {
        if args.len() < 3 || !(args.len() - 1).is_multiple_of(2) || args.len() > 255 {
            return Err(E::Value.into());
        }
        let target = self.area(args[0])?;
        let dims = (
            target.rect.bottom - target.rect.top + 1,
            target.rect.right - target.rect.left + 1,
        );
        let mut criteria = Vec::new();
        for pair in args[1..].chunks_exact(2) {
            let area = self.area(pair[0])?;
            let adims = (
                area.rect.bottom - area.rect.top + 1,
                area.rect.right - area.rect.left + 1,
            );
            if adims != dims {
                return Err(E::Value.into());
            }
            criteria.push((area, self.criterion(pair[1], false)?));
        }
        let mut offsets = BTreeSet::new();
        for area in std::iter::once(target).chain(criteria.iter().map(|(a, _)| *a)) {
            self.book.for_cells(area.sheet, area.rect, |r, c, _| {
                self.check()?;
                offsets.insert((r - area.rect.top, c - area.rect.left));
                Ok::<(), Fault>(())
            })?;
        }
        let mut sum = 0.0f64;
        let mut hits = 0u64;
        let mut best = match op {
            StatOp::Max => f64::NEG_INFINITY,
            StatOp::Min => f64::INFINITY,
            StatOp::Average => 0.0,
        };
        for (r, c) in offsets {
            self.check()?;
            let mut ok = true;
            for (area, crit) in &criteria {
                if !crit.matches(&self.at(*area, r, c)?)? {
                    ok = false;
                    break;
                }
            }
            if ok {
                if let Scalar::Number(n) = scalar(self.at(target, r, c)?)? {
                    hits += 1;
                    match op {
                        StatOp::Average => sum += n,
                        StatOp::Max => best = best.max(n),
                        StatOp::Min => best = best.min(n),
                    }
                }
            }
        }
        match op {
            StatOp::Average if hits == 0 => Err(E::Div0.into()),
            StatOp::Average => Ok(Scalar::number(sum / hits as f64)),
            StatOp::Max | StatOp::Min => Ok(Scalar::number(if hits > 0 { best } else { 0. })),
        }
    }

    fn fn_median(&self, args: &[&Arg]) -> Res<Scalar> {
        let mut nums = self.collect_numbers(args)?;
        if nums.is_empty() {
            return Err(E::Num.into());
        }
        nums.sort_by(|a, b| a.total_cmp(b));
        let mid = nums.len() / 2;
        let m = if nums.len() % 2 == 1 {
            nums[mid]
        } else {
            (nums[mid - 1] + nums[mid]) / 2.0
        };
        Ok(Scalar::number(m))
    }

    fn fn_mode(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        let mut freq: BTreeMap<u64, (usize, usize, f64)> = BTreeMap::new();
        for (idx, n) in nums.into_iter().enumerate() {
            let key = if n == 0. {
                0.0f64.to_bits()
            } else {
                n.to_bits()
            };
            let entry = freq.entry(key).or_insert((0, idx, n));
            entry.0 += 1;
        }
        freq.into_values()
            .filter(|(count, _, _)| *count >= 2)
            .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)))
            .map(|(_, _, val)| Scalar::Number(val))
            .ok_or_else(|| E::Na.into())
    }

    fn fn_kth(&self, args: &[&Arg], largest: bool) -> Res<Scalar> {
        if args.len() != 2 {
            return Err(E::Value.into());
        }
        let mut nums = self.collect_numbers(&[args[0]])?;
        let k = num(self.scalar(args[1])?)?.trunc() as i64;
        if k < 1 || (k as usize) > nums.len() {
            return Err(E::Num.into());
        }
        if largest {
            nums.sort_by(|a, b| b.total_cmp(a));
        } else {
            nums.sort_by(|a, b| a.total_cmp(b));
        }
        Ok(Scalar::Number(nums[(k - 1) as usize]))
    }

    fn fn_rank(&self, args: &[&Arg]) -> Res<Scalar> {
        if !(2..=3).contains(&args.len()) {
            return Err(E::Value.into());
        }
        let target = num(self.scalar(args[0])?)?;
        let nums = self.collect_numbers(&[args[1]])?;
        let asc = args.len() == 3 && num(self.scalar(args[2])?)? != 0.;
        let mut found = false;
        let mut ahead = 0u64;
        for n in nums {
            if (n - target).abs() <= f64::EPSILON * target.abs().max(1.) {
                found = true;
            } else if (asc && n < target) || (!asc && n > target) {
                ahead += 1;
            }
        }
        if !found {
            return Err(E::Na.into());
        }
        Ok(Scalar::Number((ahead + 1) as f64))
    }

    fn fn_countblank(&self, arg: &Arg) -> Res<Scalar> {
        let area = self.area(arg)?;
        let total = u64::from(area.rect.bottom - area.rect.top + 1)
            * u64::from(area.rect.right - area.rect.left + 1);
        let mut nonblank = 0u64;
        self.book.for_cells(area.sheet, area.rect, |r, c, _| {
            self.check()?;
            let v = self.read(area.sheet, r, c)?;
            if !matches!(v, Scalar::Blank) && !matches!(&v, Scalar::Text(s) if s.is_empty()) {
                nonblank += 1;
            }
            Ok::<(), Fault>(())
        })?;
        Ok(Scalar::Number(total.saturating_sub(nonblank) as f64))
    }

    fn fn_variance(&self, args: &[&Arg], sample: bool, sqrt: bool) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        let min_n = if sample { 2 } else { 1 };
        if nums.len() < min_n {
            return Err(E::Div0.into());
        }
        let mean = nums.iter().sum::<f64>() / nums.len() as f64;
        let sq = nums.iter().map(|x| (x - mean).powi(2)).sum::<f64>();
        let denom = if sample {
            (nums.len() - 1) as f64
        } else {
            nums.len() as f64
        };
        let var = sq / denom;
        Ok(Scalar::number(if sqrt { var.sqrt() } else { var }))
    }

    fn fn_percentile(&self, args: &[&Arg]) -> Res<Scalar> {
        let mut nums = self.collect_numbers(&[args[0]])?;
        let k = num(self.scalar(args[1])?)?;
        if nums.is_empty() || !(0.0..=1.0).contains(&k) {
            return Err(E::Num.into());
        }
        nums.sort_by(|a, b| a.total_cmp(b));
        let pos = k * (nums.len() - 1) as f64;
        let lo = pos.floor() as usize;
        let hi = pos.ceil() as usize;
        let frac = pos - lo as f64;
        Ok(Scalar::number(nums[lo] + frac * (nums[hi] - nums[lo])))
    }

    fn fn_quartile(&self, args: &[&Arg]) -> Res<Scalar> {
        let q = num(self.scalar(args[1])?)?.trunc();
        if !(0.0..=4.0).contains(&q) {
            return Err(E::Num.into());
        }
        let k_arg = Arg::Scalar(Scalar::Number(q / 4.0));
        self.fn_percentile(&[args[0], &k_arg])
    }
}

#[derive(Clone, Copy)]
enum StatOp {
    Average,
    Max,
    Min,
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

fn excel_trim(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        if ch == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn excel_proper(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut new_word = true;
    for ch in s.chars() {
        if ch.is_alphabetic() {
            if new_word {
                for up in ch.to_uppercase() {
                    out.push(up);
                }
            } else {
                for lo in ch.to_lowercase() {
                    out.push(lo);
                }
            }
            new_word = false;
        } else {
            out.push(ch);
            new_word = true;
        }
    }
    out
}

fn wildcard_match_prefix(pattern: &str, text: &[char]) -> bool {
    let mut pat_elems = Vec::new();
    let mut it = pattern.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '*' => pat_elems.push(None),
            '?' => pat_elems.push(Some('\0')),
            '~' if it.peek().is_some_and(|p| matches!(p, '~' | '?' | '*')) => {
                pat_elems.push(Some(it.next().unwrap_or(c)));
            }
            _ => pat_elems.push(Some(c)),
        }
    }
    fn rec(pat: &[Option<char>], txt: &[char]) -> bool {
        if pat.is_empty() {
            return true;
        }
        match pat[0] {
            None => {
                for k in 0..=txt.len() {
                    if rec(&pat[1..], &txt[k..]) {
                        return true;
                    }
                }
                false
            }
            Some('\0') => !txt.is_empty() && rec(&pat[1..], &txt[1..]),
            Some(c) => txt.first() == Some(&c) && rec(&pat[1..], &txt[1..]),
        }
    }
    rec(&pat_elems, text)
}

fn format_number_fixed(x: f64, decimals: i32, commas: bool) -> String {
    let rounded = if decimals < 0 {
        let scale = 10f64.powi((-decimals).min(308));
        (x / scale).round() * scale
    } else {
        x
    };
    let prec = decimals.max(0).min(15) as usize;
    let raw = format!("{rounded:.prec$}");
    if !commas {
        return raw;
    }
    let (sign, rest) = if let Some(r) = raw.strip_prefix('-') {
        ("-", r)
    } else {
        ("", raw.as_str())
    };
    let (int_part, frac_part) = rest.split_once('.').unwrap_or((rest, ""));
    let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3);
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    if frac_part.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{frac_part}")
    }
}

fn format_excel_value(val: &Scalar, fmt: &str) -> String {
    let Scalar::Number(n) = *val else {
        return val.to_string();
    };
    let lower = fmt.to_ascii_lowercase();
    if lower.contains("yyyy") || lower.contains("yy") || lower.contains("hh") {
        if let Some((y, m, d)) = excel_serial_to_ymd(n) {
            let secs = ((n.max(0.).fract() * 86_400.).round() as u32) % 86_400;
            let hh = secs / 3600;
            let mm = (secs % 3600) / 60;
            let ss = secs % 60;
            return fmt
                .replace(":MM", &format!(":{mm:02}"))
                .replace(":mm", &format!(":{mm:02}"))
                .replace("YYYY", &format!("{y:04}"))
                .replace("yyyy", &format!("{y:04}"))
                .replace("YY", &format!("{:02}", y % 100))
                .replace("yy", &format!("{:02}", y % 100))
                .replace("HH", &format!("{hh:02}"))
                .replace("hh", &format!("{hh:02}"))
                .replace("SS", &format!("{ss:02}"))
                .replace("ss", &format!("{ss:02}"))
                .replace("MM", &format!("{m:02}"))
                .replace("mm", &format!("{m:02}"))
                .replace("DD", &format!("{d:02}"))
                .replace("dd", &format!("{d:02}"))
                .replace('M', &m.to_string())
                .replace('m', &m.to_string())
                .replace('D', &d.to_string())
                .replace('d', &d.to_string());
        }
    }
    let is_pct = fmt.contains('%');
    let num_val = if is_pct { n * 100. } else { n };
    let commas = fmt.contains(',');
    let decimals = fmt
        .split_once('.')
        .map(|(_, frac)| frac.chars().take_while(|&c| c == '0' || c == '#').count() as i32)
        .unwrap_or(0);
    let prefix: String = fmt
        .chars()
        .take_while(|&c| !matches!(c, '0' | '#' | ',' | '.' | '%'))
        .collect();
    let formatted = format_number_fixed(num_val, decimals, commas);
    if is_pct {
        format!("{prefix}{formatted}%")
    } else {
        format!("{prefix}{formatted}")
    }
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Howard Hinnant civil-from-days algorithm (days since 1970-01-01).
fn civil_from_unix_days(z: i64) -> (i32, i32, i32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    (y as i32, m as i32, d as i32)
}

fn unix_days_from_civil(y: i32, m: i32, d: i32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

// Excel 1900 serial date offset: 1970-01-01 == serial 25569.
const EXCEL_UNIX_EPOCH: i64 = 25_569;

fn ymd_to_excel_serial(year: i32, month: i32, day: i32) -> Option<i64> {
    let total_months = i64::from(year) * 12 + i64::from(month - 1);
    let ny = total_months.div_euclid(12) as i32;
    let nm = (total_months.rem_euclid(12) + 1) as i32;
    if !(1900..=9999).contains(&ny) {
        return None;
    }
    let first = unix_days_from_civil(ny, nm, 1);
    let days = first + i64::from(day - 1);
    let mut serial = days + EXCEL_UNIX_EPOCH;
    // Account for Excel's fictional 1900-02-29 (serial 60).
    if serial <= 60 {
        serial -= 1;
    }
    (serial >= 0).then_some(serial)
}

fn excel_serial_to_ymd(serial: f64) -> Option<(i32, i32, i32)> {
    if !serial.is_finite() || serial < 0. || serial > 2_958_465. {
        return None;
    }
    let s = serial.floor() as i64;
    if s == 0 {
        return Some((1900, 1, 0));
    }
    if s == 60 {
        return Some((1900, 2, 29));
    }
    let adjusted = if s < 60 { s + 1 } else { s };
    Some(civil_from_unix_days(adjusted - EXCEL_UNIX_EPOCH))
}

fn now_serial() -> f64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    EXCEL_UNIX_EPOCH as f64 + secs / 86_400.0
}

fn today_serial() -> i64 {
    now_serial().floor() as i64
}

#[cfg(test)]
mod tests {
    use crate::{
        GridRead,
        formula::{FormulaBook, FormulaError as E, Scalar},
    };
    use wenlan_model::{
        id::{AxisRunId, SheetId},
        sheet::{CellInput, Sheet, Workbook},
    };

    fn eval_sheet(setup: &[(&str, CellInput)], formula: &str) -> Scalar {
        let sid = SheetId::from_u128(1).unwrap();
        let sheet = Sheet::new(
            sid,
            "Sheet1",
            AxisRunId::from_u128(2).unwrap(),
            AxisRunId::from_u128(3).unwrap(),
        )
        .unwrap();
        let wb = Workbook::new(sheet);
        let mut fb = FormulaBook::from_excel_model(&wb).unwrap();
        let mut edits = Vec::new();
        for (addr, val) in setup {
            let a: wenlan_model::sheet::Address = addr.parse().unwrap();
            edits.push((a.row(), a.column(), Some(val.clone())));
        }
        edits.push((99, 0, Some(CellInput::Formula(formula.into()))));
        fb.set_cells_atomic(sid, edits).unwrap();
        fb.recalculate();
        fb.cell(sid, 99, 0)
    }

    fn num_eq(s: Scalar, expected: f64) {
        match s {
            Scalar::Number(v) => {
                assert!((v - expected).abs() < 1e-6, "expected {expected}, got {v}")
            }
            other => panic!("expected number {expected}, got {other:?}"),
        }
    }

    #[test]
    fn extended_lookup_logical_text_date_math_stat_info_functions() {
        let data = [
            ("A1", CellInput::Text("苹果".into())),
            ("B1", CellInput::Number(10.)),
            ("C1", CellInput::Number(2.)),
            ("A2", CellInput::Text("香蕉".into())),
            ("B2", CellInput::Number(20.)),
            ("C2", CellInput::Number(3.)),
            ("A3", CellInput::Text("苹果".into())),
            ("B3", CellInput::Number(30.)),
            ("C3", CellInput::Number(4.)),
            ("A4", CellInput::Text("橙子".into())),
            ("B4", CellInput::Number(40.)),
            ("C4", CellInput::Number(5.)),
        ];

        // Lookup & Reference
        num_eq(
            eval_sheet(&data, "=INDEX(B1:B4, MATCH(\"香蕉\", A1:A4, 0))"),
            20.,
        );
        num_eq(
            eval_sheet(&data, "=XLOOKUP(\"橙子\", A1:A4, B1:B4, -1)"),
            40.,
        );
        num_eq(
            eval_sheet(&data, "=XLOOKUP(\"不存在\", A1:A4, B1:B4, -1)"),
            -1.,
        );
        num_eq(
            eval_sheet(&data, "=XLOOKUP(\"苹果\", A1:A4, B1:B4, 0, 0, -1)"),
            30.,
        );
        num_eq(eval_sheet(&data, "=HLOOKUP(10, B1:C4, 2, 0)"), 20.);
        num_eq(eval_sheet(&data, "=HLOOKUP(2, B1:C4, 3, 0)"), 4.);
        num_eq(eval_sheet(&data, "=ROWS(A1:C4)"), 4.);
        num_eq(eval_sheet(&data, "=COLUMNS(A1:C4)"), 3.);
        num_eq(eval_sheet(&data, "=ROW(B3)"), 3.);
        num_eq(eval_sheet(&data, "=COLUMN(C2)"), 3.);

        // Logical & Branching
        assert_eq!(
            eval_sheet(&data, "=AND(B1<B2, B2<B3)"),
            Scalar::Boolean(true)
        );
        assert_eq!(
            eval_sheet(&data, "=OR(B1>100, B4=40)"),
            Scalar::Boolean(true)
        );
        assert_eq!(eval_sheet(&data, "=NOT(FALSE())"), Scalar::Boolean(true));
        assert_eq!(
            eval_sheet(&data, "=XOR(TRUE(), FALSE())"),
            Scalar::Boolean(true)
        );
        assert_eq!(
            eval_sheet(&data, "=IFS(B1>50, \"高\", B1>5, \"中\", TRUE(), \"低\")"),
            Scalar::Text("中".into())
        );
        assert_eq!(
            eval_sheet(&data, "=SWITCH(A2, \"苹果\", 1, \"香蕉\", 2, 0)"),
            Scalar::Number(2.)
        );
        assert_eq!(
            eval_sheet(&data, "=CHOOSE(2, \"甲\", \"乙\", \"丙\")"),
            Scalar::Text("乙".into())
        );
        assert_eq!(
            eval_sheet(&data, "=IFNA(VLOOKUP(\"无\", A1:B4, 2, 0), \"缺省\")"),
            Scalar::Text("缺省".into())
        );
        // IFNA must NOT swallow #DIV/0!
        assert_eq!(eval_sheet(&data, "=IFNA(1/0, 99)"), Scalar::Error(E::Div0));

        // Text (including Chinese UTF-8 char indexing)
        assert_eq!(
            eval_sheet(&data, "=LEFT(\"文澜办公套件\", 2)"),
            Scalar::Text("文澜".into())
        );
        assert_eq!(
            eval_sheet(&data, "=RIGHT(\"文澜办公套件\", 2)"),
            Scalar::Text("套件".into())
        );
        assert_eq!(
            eval_sheet(&data, "=MID(\"文澜办公套件\", 3, 2)"),
            Scalar::Text("办公".into())
        );
        num_eq(eval_sheet(&data, "=LEN(\"文澜办公\")"), 4.);
        assert_eq!(
            eval_sheet(&data, "=TRIM(\"  hello   world  \")"),
            Scalar::Text("hello world".into())
        );
        assert_eq!(
            eval_sheet(&data, "=PROPER(\"wenlan office\")"),
            Scalar::Text("Wenlan Office".into())
        );
        num_eq(eval_sheet(&data, "=FIND(\"办公\", \"文澜办公套件\")"), 3.);
        num_eq(eval_sheet(&data, "=SEARCH(\"o*e\", \"WenLan Office\")"), 8.);
        assert_eq!(
            eval_sheet(&data, "=SUBSTITUTE(\"a-b-a\", \"a\", \"x\", 2)"),
            Scalar::Text("a-b-x".into())
        );
        assert_eq!(
            eval_sheet(&data, "=TEXTJOIN(\"、\", TRUE(), A1:A4)"),
            Scalar::Text("苹果、香蕉、苹果、橙子".into())
        );
        num_eq(eval_sheet(&data, "=VALUE(\"¥1,234.50\")"), 1234.5);
        num_eq(eval_sheet(&data, "=VALUE(\"25%\")"), 0.25);
        assert_eq!(
            eval_sheet(&data, "=TEXT(1234.5, \"#,##0.00\")"),
            Scalar::Text("1,234.50".into())
        );
        assert_eq!(
            eval_sheet(&data, "=EXACT(\"Ab\", \"ab\")"),
            Scalar::Boolean(false)
        );

        // Date & Time (Excel 1900 serial accuracy)
        num_eq(eval_sheet(&data, "=DATE(2025, 1, 1)"), 45658.);
        num_eq(eval_sheet(&data, "=YEAR(DATE(2026, 11, 29))"), 2026.);
        num_eq(eval_sheet(&data, "=MONTH(DATE(2026, 11, 29))"), 11.);
        num_eq(eval_sheet(&data, "=DAY(DATE(2026, 11, 29))"), 29.);
        num_eq(
            eval_sheet(
                &data,
                "=DATEDIF(DATE(2020, 3, 15), DATE(2026, 11, 29), \"Y\")",
            ),
            6.,
        );
        num_eq(
            eval_sheet(&data, "=DAY(EOMONTH(DATE(2024, 2, 10), 0))"),
            29.,
        );
        num_eq(
            eval_sheet(
                &data,
                "=NETWORKDAYS(DATE(2026, 11, 23), DATE(2026, 11, 29))",
            ),
            5.,
        );
        assert_eq!(
            eval_sheet(&data, "=TEXT(DATE(2026, 11, 29), \"yyyy-mm-dd\")"),
            Scalar::Text("2026-11-29".into())
        );

        // Math & Trig
        num_eq(eval_sheet(&data, "=INT(-3.2)"), -4.);
        num_eq(eval_sheet(&data, "=TRUNC(-3.9)"), -3.);
        num_eq(eval_sheet(&data, "=MOD(-10, 3)"), 2.);
        num_eq(eval_sheet(&data, "=ROUNDUP(3.141, 2)"), 3.15);
        num_eq(eval_sheet(&data, "=ROUNDDOWN(3.149, 2)"), 3.14);
        num_eq(eval_sheet(&data, "=POWER(2, 10)"), 1024.);
        num_eq(eval_sheet(&data, "=SQRT(81)"), 9.);
        num_eq(eval_sheet(&data, "=SUMPRODUCT(B1:B4, C1:C4)"), 400.);
        num_eq(eval_sheet(&data, "=SUBTOTAL(9, B1:B4)"), 100.);
        num_eq(eval_sheet(&data, "=GCD(24, 36, 60)"), 12.);
        num_eq(eval_sheet(&data, "=LCM(4, 6)"), 12.);
        num_eq(eval_sheet(&data, "=COMBIN(5, 2)"), 10.);

        // Statistical
        num_eq(eval_sheet(&data, "=AVERAGEIF(A1:A4, \"苹果\", B1:B4)"), 20.);
        num_eq(eval_sheet(&data, "=MAXIFS(B1:B4, A1:A4, \"苹果\")"), 30.);
        num_eq(eval_sheet(&data, "=MINIFS(B1:B4, A1:A4, \"苹果\")"), 10.);
        num_eq(eval_sheet(&data, "=MEDIAN(B1:B4)"), 25.);
        num_eq(eval_sheet(&data, "=LARGE(B1:B4, 2)"), 30.);
        num_eq(eval_sheet(&data, "=SMALL(B1:B4, 2)"), 20.);
        num_eq(eval_sheet(&data, "=RANK(30, B1:B4)"), 2.);
        num_eq(eval_sheet(&data, "=COUNTBLANK(D1:D5)"), 5.);
        num_eq(eval_sheet(&data, "=STDEVP(B1:B4)"), 11.180339887498949);

        // Information
        assert_eq!(eval_sheet(&data, "=ISBLANK(D1)"), Scalar::Boolean(true));
        assert_eq!(eval_sheet(&data, "=ISERROR(1/0)"), Scalar::Boolean(true));
        assert_eq!(eval_sheet(&data, "=ISNA(NA())"), Scalar::Boolean(true));
        assert_eq!(eval_sheet(&data, "=ISERR(NA())"), Scalar::Boolean(false));
        assert_eq!(eval_sheet(&data, "=ISERR(1/0)"), Scalar::Boolean(true));
        assert_eq!(eval_sheet(&data, "=ISNUMBER(B1)"), Scalar::Boolean(true));
        assert_eq!(eval_sheet(&data, "=ISTEXT(A1)"), Scalar::Boolean(true));
        assert_eq!(eval_sheet(&data, "=ISEVEN(4)"), Scalar::Boolean(true));
        assert_eq!(eval_sheet(&data, "=ISODD(7)"), Scalar::Boolean(true));
        num_eq(eval_sheet(&data, "=TYPE(A1)"), 2.);
    }
}
