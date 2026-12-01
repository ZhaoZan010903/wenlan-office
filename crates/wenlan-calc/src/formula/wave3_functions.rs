//! Wave 3 extended Excel-compatible function library:
//! Financial, Modern Text, Statistical/Regression, Advanced Math/Trig, and Info.
use super::eval::{Arg, Fault, Res, Runtime, num, scalar};
use crate::formula::{FormulaError as E, Scalar};

/// Complete list of supported Excel worksheet function names in `wenlan-calc`.
pub const SUPPORTED_FUNCTIONS: &[&str] = &[
    "SEQUENCE",
    "FILTER",
    "SORT",
    "SORTBY",
    "UNIQUE",
    "RAND",
    "RANDBETWEEN",
    // Core (eval.rs) — 16
    "SUM",
    "AVERAGE",
    "COUNT",
    "COUNTA",
    "MIN",
    "MAX",
    "COUNTIF",
    "SUMIF",
    "COUNTIFS",
    "SUMIFS",
    "VLOOKUP",
    "ABS",
    "ROUND",
    "IF",
    "IFERROR",
    "IFNA",
    // Logical (functions.rs) — 10
    "TRUE",
    "FALSE",
    "NA",
    "NOT",
    "AND",
    "OR",
    "XOR",
    "IFS",
    "SWITCH",
    "CHOOSE",
    // Information (functions.rs + wave3) — 15
    "ISBLANK",
    "ISNA",
    "ISERROR",
    "ISERR",
    "ISNUMBER",
    "ISTEXT",
    "ISNONTEXT",
    "ISLOGICAL",
    "ISEVEN",
    "ISODD",
    "TYPE",
    "N",
    "T",
    "ERROR.TYPE",
    "ISFORMULA",
    // Lookup & Reference — 9
    "INDEX",
    "MATCH",
    "XLOOKUP",
    "HLOOKUP",
    "LOOKUP",
    "ROW",
    "COLUMN",
    "ROWS",
    "COLUMNS",
    // Text (functions.rs + wave3) — 34
    "LEN",
    "LEFT",
    "RIGHT",
    "MID",
    "TRIM",
    "CLEAN",
    "LOWER",
    "UPPER",
    "PROPER",
    "FIND",
    "SEARCH",
    "SUBSTITUTE",
    "REPLACE",
    "CONCAT",
    "CONCATENATE",
    "TEXTJOIN",
    "VALUE",
    "TEXT",
    "REPT",
    "EXACT",
    "CHAR",
    "CODE",
    "FIXED",
    "TEXTBEFORE",
    "TEXTAFTER",
    "TEXTSPLIT",
    "VALUETOTEXT",
    "ARRAYTOTEXT",
    "NUMBERVALUE",
    "UNICHAR",
    "UNICODE",
    "DOLLAR",
    "BASE",
    "DECIMAL",
    // Date & Time — 18
    "TODAY",
    "NOW",
    "DATE",
    "TIME",
    "YEAR",
    "MONTH",
    "DAY",
    "HOUR",
    "MINUTE",
    "SECOND",
    "DAYS",
    "WEEKDAY",
    "WEEKNUM",
    "DATEDIF",
    "EDATE",
    "EOMONTH",
    "NETWORKDAYS",
    "WORKDAY",
    // Math & Trig (functions.rs + wave3) — 46
    "PI",
    "INT",
    "TRUNC",
    "ROUNDUP",
    "ROUNDDOWN",
    "MOD",
    "POWER",
    "SQRT",
    "SIGN",
    "EXP",
    "LN",
    "LOG10",
    "LOG",
    "FLOOR",
    "FLOOR.MATH",
    "CEILING",
    "CEILING.MATH",
    "MROUND",
    "EVEN",
    "ODD",
    "QUOTIENT",
    "FACT",
    "COMBIN",
    "GCD",
    "LCM",
    "SIN",
    "COS",
    "TAN",
    "RADIANS",
    "DEGREES",
    "PRODUCT",
    "SUMSQ",
    "SUMPRODUCT",
    "SUBTOTAL",
    "ASIN",
    "ACOS",
    "ATAN",
    "ATAN2",
    "SINH",
    "COSH",
    "TANH",
    "SQRTPI",
    "PERMUT",
    "SUMX2MY2",
    "SUMX2PY2",
    "SUMXMY2",
    // Statistical (functions.rs + wave3) — 44
    "AVERAGEIF",
    "AVERAGEIFS",
    "MAXIFS",
    "MINIFS",
    "MEDIAN",
    "MODE",
    "MODE.SNGL",
    "LARGE",
    "SMALL",
    "RANK",
    "RANK.EQ",
    "RANK.AVG",
    "COUNTBLANK",
    "STDEV",
    "STDEV.S",
    "STDEVP",
    "STDEV.P",
    "STDEVA",
    "STDEVPA",
    "VAR",
    "VAR.S",
    "VARP",
    "VAR.P",
    "VARA",
    "VARPA",
    "PERCENTILE",
    "PERCENTILE.INC",
    "QUARTILE",
    "QUARTILE.INC",
    "CORREL",
    "PEARSON",
    "SLOPE",
    "INTERCEPT",
    "RSQ",
    "FORECAST",
    "FORECAST.LINEAR",
    "COVAR",
    "COVARIANCE.P",
    "COVARIANCE.S",
    "GEOMEAN",
    "HARMEAN",
    "TRIMMEAN",
    "DEVSQ",
    "AVEDEV",
    "AVERAGEA",
    // Financial (wave3) — 16
    "PMT",
    "FV",
    "PV",
    "NPER",
    "RATE",
    "NPV",
    "IRR",
    "MIRR",
    "IPMT",
    "PPMT",
    "SLN",
    "SYD",
    "DB",
    "DDB",
    "EFFECT",
    "NOMINAL",
];

impl Runtime<'_> {
    pub(super) fn call_wave3(&self, name: &str, args: &[&Arg]) -> Res<Scalar> {
        match name {
            // --- Financial ---
            "PMT" if (3..=5).contains(&args.len()) => self.fn_pmt(args),
            "FV" if (3..=5).contains(&args.len()) => self.fn_fv(args),
            "PV" if (3..=5).contains(&args.len()) => self.fn_pv(args),
            "NPER" if (3..=5).contains(&args.len()) => self.fn_nper(args),
            "RATE" if (3..=6).contains(&args.len()) => self.fn_rate(args),
            "NPV" if args.len() >= 2 => self.fn_npv(args),
            "IRR" if (1..=2).contains(&args.len()) => self.fn_irr(args),
            "MIRR" if args.len() == 3 => self.fn_mirr(args),
            "IPMT" if (4..=6).contains(&args.len()) => self.fn_ipmt_ppmt(args, true),
            "PPMT" if (4..=6).contains(&args.len()) => self.fn_ipmt_ppmt(args, false),
            "SLN" if args.len() == 3 => self.fn_sln(args),
            "SYD" if args.len() == 4 => self.fn_syd(args),
            "DB" if (4..=5).contains(&args.len()) => self.fn_db(args),
            "DDB" if (4..=5).contains(&args.len()) => self.fn_ddb(args),
            "EFFECT" if args.len() == 2 => self.fn_effect(args),
            "NOMINAL" if args.len() == 2 => self.fn_nominal(args),

            // --- Modern Text & Conversion ---
            "TEXTBEFORE" if (2..=6).contains(&args.len()) => self.fn_text_before_after(args, true),
            "TEXTAFTER" if (2..=6).contains(&args.len()) => self.fn_text_before_after(args, false),
            "TEXTSPLIT" if (2..=4).contains(&args.len()) => self.fn_textsplit(args),
            "VALUETOTEXT" if (1..=2).contains(&args.len()) => self.fn_valuetotext(args),
            "ARRAYTOTEXT" if (1..=2).contains(&args.len()) => self.fn_arraytotext(args),
            "NUMBERVALUE" if (1..=3).contains(&args.len()) => self.fn_numbervalue(args),
            "UNICHAR" if args.len() == 1 => self.fn_unichar(args[0]),
            "UNICODE" if args.len() == 1 => self.fn_unicode(args[0]),
            "DOLLAR" if (1..=2).contains(&args.len()) => self.fn_dollar(args),
            "BASE" if (2..=3).contains(&args.len()) => self.fn_base(args),
            "DECIMAL" if args.len() == 2 => self.fn_decimal(args),

            // --- Statistical & Regression ---
            "CORREL" | "PEARSON" if args.len() == 2 => self.fn_correl(args, false),
            "RSQ" if args.len() == 2 => self.fn_correl(args, true),
            "SLOPE" if args.len() == 2 => self.fn_slope_intercept(args, true),
            "INTERCEPT" if args.len() == 2 => self.fn_slope_intercept(args, false),
            "FORECAST" | "FORECAST.LINEAR" if args.len() == 3 => self.fn_forecast(args),
            "COVAR" | "COVARIANCE.P" if args.len() == 2 => self.fn_covariance(args, false),
            "COVARIANCE.S" if args.len() == 2 => self.fn_covariance(args, true),
            "STDEVA" => self.fn_variance_a(args, true, true),
            "STDEVPA" => self.fn_variance_a(args, false, true),
            "VARA" => self.fn_variance_a(args, true, false),
            "VARPA" => self.fn_variance_a(args, false, false),
            "AVERAGEA" => self.fn_average_a(args),
            "RANK.AVG" if (2..=3).contains(&args.len()) => self.fn_rank_avg(args),
            "GEOMEAN" if !args.is_empty() => self.fn_geomean(args),
            "HARMEAN" if !args.is_empty() => self.fn_harmean(args),
            "TRIMMEAN" if args.len() == 2 => self.fn_trimmean(args),
            "DEVSQ" if !args.is_empty() => self.fn_devsq(args),
            "AVEDEV" if !args.is_empty() => self.fn_avedev(args),

            // --- Math & Trig ---
            "ASIN" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                if !(-1.0..=1.0).contains(&x) {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number(x.asin()))
            }
            "ACOS" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                if !(-1.0..=1.0).contains(&x) {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number(x.acos()))
            }
            "ATAN" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.atan())),
            "ATAN2" if args.len() == 2 => {
                let x = num(self.scalar(args[0])?)?;
                let y = num(self.scalar(args[1])?)?;
                if x == 0.0 && y == 0.0 {
                    return Err(E::Div0.into());
                }
                Ok(Scalar::number(y.atan2(x)))
            }
            "SINH" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.sinh())),
            "COSH" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.cosh())),
            "TANH" if args.len() == 1 => Ok(Scalar::number(num(self.scalar(args[0])?)?.tanh())),
            "SQRTPI" if args.len() == 1 => {
                let x = num(self.scalar(args[0])?)?;
                if x < 0.0 {
                    return Err(E::Num.into());
                }
                Ok(Scalar::number((x * std::f64::consts::PI).sqrt()))
            }
            "PERMUT" if args.len() == 2 => self.fn_permut(args),
            "SUMX2MY2" if args.len() == 2 => self.fn_sum_xy(args, SumXyKind::X2MinusY2),
            "SUMX2PY2" if args.len() == 2 => self.fn_sum_xy(args, SumXyKind::X2PlusY2),
            "SUMXMY2" if args.len() == 2 => self.fn_sum_xy(args, SumXyKind::XMinusYSq),

            // --- Information ---
            "ERROR.TYPE" if args.len() == 1 => match self.raw_scalar(args[0])? {
                Scalar::Error(E::Null) => Ok(Scalar::Number(1.0)),
                Scalar::Error(E::Div0) => Ok(Scalar::Number(2.0)),
                Scalar::Error(E::Value) => Ok(Scalar::Number(3.0)),
                Scalar::Error(E::Ref) => Ok(Scalar::Number(4.0)),
                Scalar::Error(E::Name) => Ok(Scalar::Number(5.0)),
                Scalar::Error(E::Num) => Ok(Scalar::Number(6.0)),
                Scalar::Error(E::Na) => Ok(Scalar::Number(7.0)),
                _ => Err(E::Na.into()),
            },
            "ISFORMULA" if args.len() == 1 => match args[0] {
                Arg::Ref(area, _) => Ok(Scalar::Boolean(self.book.is_formula_cell(
                    area.sheet,
                    area.rect.top,
                    area.rect.left,
                ))),
                _ => Err(E::Value.into()),
            },

            // Wrong arity on known Wave 3 functions returns #VALUE!
            "PMT" | "FV" | "PV" | "NPER" | "RATE" | "NPV" | "IRR" | "MIRR" | "IPMT" | "PPMT"
            | "SLN" | "SYD" | "DB" | "DDB" | "EFFECT" | "NOMINAL" | "TEXTBEFORE" | "TEXTAFTER"
            | "TEXTSPLIT" | "VALUETOTEXT" | "ARRAYTOTEXT" | "NUMBERVALUE" | "UNICHAR"
            | "UNICODE" | "DOLLAR" | "BASE" | "DECIMAL" | "CORREL" | "PEARSON" | "RSQ"
            | "SLOPE" | "INTERCEPT" | "FORECAST" | "FORECAST.LINEAR" | "COVAR" | "COVARIANCE.P"
            | "COVARIANCE.S" | "RANK.AVG" | "GEOMEAN" | "HARMEAN" | "TRIMMEAN" | "DEVSQ"
            | "AVEDEV" | "ASIN" | "ACOS" | "ATAN" | "ATAN2" | "SINH" | "COSH" | "TANH"
            | "SQRTPI" | "PERMUT" | "SUMX2MY2" | "SUMX2PY2" | "SUMXMY2" | "ERROR.TYPE"
            | "ISFORMULA" => Err(E::Value.into()),

            _ => Err(E::Name.into()),
        }
    }

    // ==================== Financial ====================

    fn opt_num(&self, args: &[&Arg], index: usize, default: f64) -> Res<f64> {
        if let Some(arg) = args.get(index) {
            if matches!(arg, Arg::Scalar(Scalar::Blank)) {
                Ok(default)
            } else {
                num(self.scalar(arg)?)
            }
        } else {
            Ok(default)
        }
    }

    fn fn_pmt(&self, args: &[&Arg]) -> Res<Scalar> {
        let rate = num(self.scalar(args[0])?)?;
        let nper = num(self.scalar(args[1])?)?;
        let pv = num(self.scalar(args[2])?)?;
        let fv = self.opt_num(args, 3, 0.0)?;
        let kind = if self.opt_num(args, 4, 0.0)? != 0.0 {
            1.0
        } else {
            0.0
        };
        Ok(Scalar::number(calc_pmt(rate, nper, pv, fv, kind)?))
    }

    fn fn_fv(&self, args: &[&Arg]) -> Res<Scalar> {
        let rate = num(self.scalar(args[0])?)?;
        let nper = num(self.scalar(args[1])?)?;
        let pmt = num(self.scalar(args[2])?)?;
        let pv = self.opt_num(args, 3, 0.0)?;
        let kind = if self.opt_num(args, 4, 0.0)? != 0.0 {
            1.0
        } else {
            0.0
        };
        Ok(Scalar::number(calc_fv(rate, nper, pmt, pv, kind)?))
    }

    fn fn_pv(&self, args: &[&Arg]) -> Res<Scalar> {
        let rate = num(self.scalar(args[0])?)?;
        let nper = num(self.scalar(args[1])?)?;
        let pmt = num(self.scalar(args[2])?)?;
        let fv = self.opt_num(args, 3, 0.0)?;
        let kind = if self.opt_num(args, 4, 0.0)? != 0.0 {
            1.0
        } else {
            0.0
        };
        if rate == 0.0 {
            return Ok(Scalar::number(-(fv + pmt * nper)));
        }
        let pvif = (1.0 + rate).powf(nper);
        if !pvif.is_finite() || pvif == 0.0 {
            return Err(E::Num.into());
        }
        let pv = -(fv + pmt * (1.0 + rate * kind) * (pvif - 1.0) / rate) / pvif;
        Ok(Scalar::number(pv))
    }

    fn fn_nper(&self, args: &[&Arg]) -> Res<Scalar> {
        let rate = num(self.scalar(args[0])?)?;
        let pmt = num(self.scalar(args[1])?)?;
        let pv = num(self.scalar(args[2])?)?;
        let fv = self.opt_num(args, 3, 0.0)?;
        let kind = if self.opt_num(args, 4, 0.0)? != 0.0 {
            1.0
        } else {
            0.0
        };
        if rate == 0.0 {
            if pmt == 0.0 {
                return Err(E::Div0.into());
            }
            return Ok(Scalar::number(-(pv + fv) / pmt));
        }
        if 1.0 + rate <= 0.0 {
            return Err(E::Num.into());
        }
        let z = pmt * (1.0 + rate * kind) / rate;
        let ratio = (z - fv) / (pv + z);
        if !ratio.is_finite() || ratio <= 0.0 {
            return Err(E::Num.into());
        }
        Ok(Scalar::number(ratio.ln() / (1.0 + rate).ln()))
    }

    fn fn_rate(&self, args: &[&Arg]) -> Res<Scalar> {
        let nper = num(self.scalar(args[0])?)?;
        let pmt = num(self.scalar(args[1])?)?;
        let pv = num(self.scalar(args[2])?)?;
        let fv = self.opt_num(args, 3, 0.0)?;
        let kind = if self.opt_num(args, 4, 0.0)? != 0.0 {
            1.0
        } else {
            0.0
        };
        let guess = self.opt_num(args, 5, 0.1)?;
        if nper <= 0.0 {
            return Err(E::Num.into());
        }
        let eval_f = |r: f64| -> f64 {
            if r.abs() < 1e-12 {
                pv + pmt * nper + fv
            } else {
                let pvif = (1.0 + r).powf(nper);
                pv * pvif + pmt * (1.0 + r * kind) * (pvif - 1.0) / r + fv
            }
        };
        let mut r = guess;
        for _ in 0..200 {
            let y = eval_f(r);
            if !y.is_finite() {
                return Err(E::Num.into());
            }
            if y.abs() < 1e-10 {
                return Ok(Scalar::number(r));
            }
            let dr = (r.abs() * 1e-6).max(1e-7);
            let dy = (eval_f(r + dr) - eval_f(r - dr)) / (2.0 * dr);
            if !dy.is_finite() || dy.abs() < 1e-14 {
                return Err(E::Num.into());
            }
            let next = r - y / dy;
            if !next.is_finite() || next <= -1.0 {
                r = (r - 0.99) * 0.5;
                continue;
            }
            if (next - r).abs() < 1e-11 && eval_f(next).abs() < 1e-8 {
                return Ok(Scalar::number(next));
            }
            r = next;
        }
        if eval_f(r).abs() < 1e-7 {
            Ok(Scalar::number(r))
        } else {
            Err(E::Num.into())
        }
    }

    fn fn_npv(&self, args: &[&Arg]) -> Res<Scalar> {
        let rate = num(self.scalar(args[0])?)?;
        if (1.0 + rate).abs() < f64::EPSILON {
            return Err(E::Div0.into());
        }
        let values = self.collect_numbers(&args[1..])?;
        let mut total = 0.0;
        for (i, v) in values.into_iter().enumerate() {
            total += v / (1.0 + rate).powi((i + 1) as i32);
        }
        Ok(Scalar::number(total))
    }

    fn fn_irr(&self, args: &[&Arg]) -> Res<Scalar> {
        let values = self.collect_numbers(&[args[0]])?;
        let guess = self.opt_num(args, 1, 0.1)?;
        let has_pos = values.iter().any(|&v| v > 0.0);
        let has_neg = values.iter().any(|&v| v < 0.0);
        if values.len() < 2 || !has_pos || !has_neg {
            return Err(E::Num.into());
        }
        let npv = |r: f64| -> (f64, f64) {
            let mut f = 0.0;
            let mut df = 0.0;
            let base = 1.0 + r;
            for (t, &cf) in values.iter().enumerate() {
                let tf = t as f64;
                let denom = base.powf(tf);
                f += cf / denom;
                if t > 0 {
                    df -= tf * cf / (denom * base);
                }
            }
            (f, df)
        };
        for start in [guess, 0.1, 0.0, 0.25, -0.25, 0.5] {
            let mut r = start;
            for _ in 0..200 {
                if r <= -1.0 {
                    break;
                }
                let (f, df) = npv(r);
                if !f.is_finite() || !df.is_finite() {
                    break;
                }
                if f.abs() < 1e-10 {
                    return Ok(Scalar::number(r));
                }
                if df.abs() < 1e-14 {
                    break;
                }
                let next = r - f / df;
                if !next.is_finite() || next <= -1.0 {
                    break;
                }
                if (next - r).abs() < 1e-11 && npv(next).0.abs() < 1e-7 {
                    return Ok(Scalar::number(next));
                }
                r = next;
            }
        }
        Err(E::Num.into())
    }

    fn fn_mirr(&self, args: &[&Arg]) -> Res<Scalar> {
        let values = self.collect_numbers(&[args[0]])?;
        let fr = num(self.scalar(args[1])?)?;
        let rr = num(self.scalar(args[2])?)?;
        let n = values.len();
        if n < 2 {
            return Err(E::Div0.into());
        }
        if (1.0 + fr) == 0.0 || (1.0 + rr) == 0.0 {
            return Err(E::Div0.into());
        }
        let mut npv_pos = 0.0;
        let mut npv_neg = 0.0;
        for (t, &cf) in values.iter().enumerate() {
            if cf > 0.0 {
                npv_pos += cf * (1.0 + rr).powi((n - 1 - t) as i32);
            } else if cf < 0.0 {
                npv_neg += cf / (1.0 + fr).powi(t as i32);
            }
        }
        if npv_pos == 0.0 || npv_neg == 0.0 {
            return Err(E::Div0.into());
        }
        let ratio = -npv_pos / npv_neg;
        if ratio <= 0.0 {
            return Err(E::Num.into());
        }
        Ok(Scalar::number(ratio.powf(1.0 / (n - 1) as f64) - 1.0))
    }

    fn fn_ipmt_ppmt(&self, args: &[&Arg], interest_only: bool) -> Res<Scalar> {
        let rate = num(self.scalar(args[0])?)?;
        let per = num(self.scalar(args[1])?)?;
        let nper = num(self.scalar(args[2])?)?;
        let pv = num(self.scalar(args[3])?)?;
        let fv = self.opt_num(args, 4, 0.0)?;
        let kind = if self.opt_num(args, 5, 0.0)? != 0.0 {
            1.0
        } else {
            0.0
        };
        if per < 1.0 || per > nper {
            return Err(E::Num.into());
        }
        let pmt = calc_pmt(rate, nper, pv, fv, kind)?;
        let ipmt = if kind != 0.0 && (per - 1.0).abs() < f64::EPSILON {
            0.0
        } else if rate == 0.0 {
            0.0
        } else {
            let bal = calc_fv(rate, per - 1.0, pmt, pv, kind)?;
            if kind != 0.0 {
                bal * rate / (1.0 + rate)
            } else {
                bal * rate
            }
        };
        Ok(Scalar::number(if interest_only {
            ipmt
        } else {
            pmt - ipmt
        }))
    }

    fn fn_sln(&self, args: &[&Arg]) -> Res<Scalar> {
        let cost = num(self.scalar(args[0])?)?;
        let salvage = num(self.scalar(args[1])?)?;
        let life = num(self.scalar(args[2])?)?;
        if life == 0.0 {
            return Err(E::Div0.into());
        }
        Ok(Scalar::number((cost - salvage) / life))
    }

    fn fn_syd(&self, args: &[&Arg]) -> Res<Scalar> {
        let cost = num(self.scalar(args[0])?)?;
        let salvage = num(self.scalar(args[1])?)?;
        let life = num(self.scalar(args[2])?)?;
        let per = num(self.scalar(args[3])?)?;
        if life <= 0.0 || per <= 0.0 || per > life {
            return Err(E::Num.into());
        }
        Ok(Scalar::number(
            (cost - salvage) * (life - per + 1.0) * 2.0 / (life * (life + 1.0)),
        ))
    }

    fn fn_db(&self, args: &[&Arg]) -> Res<Scalar> {
        let cost = num(self.scalar(args[0])?)?;
        let salvage = num(self.scalar(args[1])?)?;
        let life = num(self.scalar(args[2])?)?.trunc();
        let period = num(self.scalar(args[3])?)?.trunc();
        let month = self.opt_num(args, 4, 12.0)?.trunc();
        if cost < 0.0
            || salvage < 0.0
            || life <= 0.0
            || period <= 0.0
            || !(1.0..=12.0).contains(&month)
        {
            return Err(E::Num.into());
        }
        let max_period = if month < 12.0 { life + 1.0 } else { life };
        if period > max_period {
            return Err(E::Num.into());
        }
        if cost == 0.0 {
            return Ok(Scalar::Number(0.0));
        }
        let raw_rate = 1.0 - (salvage / cost).powf(1.0 / life);
        let rate = (raw_rate * 1000.0).round() / 1000.0;
        let mut total = cost * rate * month / 12.0;
        if period == 1.0 {
            return Ok(Scalar::number(total));
        }
        let target = period as usize;
        let life_u = life as usize;
        for p in 2..=target {
            let depr = if p <= life_u {
                (cost - total) * rate
            } else {
                (cost - total) * rate * (12.0 - month) / 12.0
            };
            if p == target {
                return Ok(Scalar::number(depr));
            }
            total += depr;
        }
        Ok(Scalar::Number(0.0))
    }

    fn fn_ddb(&self, args: &[&Arg]) -> Res<Scalar> {
        let cost = num(self.scalar(args[0])?)?;
        let salvage = num(self.scalar(args[1])?)?;
        let life = num(self.scalar(args[2])?)?;
        let period = num(self.scalar(args[3])?)?;
        let factor = self.opt_num(args, 4, 2.0)?;
        if cost < 0.0
            || salvage < 0.0
            || life <= 0.0
            || period <= 0.0
            || period > life
            || factor <= 0.0
        {
            return Err(E::Num.into());
        }
        let rate = (factor / life).min(1.0);
        let mut book = cost;
        let full = period.floor() as usize;
        let mut depr = 0.0;
        for _ in 1..=full {
            depr = (book * rate).min((book - salvage).max(0.0));
            book -= depr;
        }
        let frac = period - period.floor();
        if frac > 0.0 {
            depr = (book * rate * frac).min((book - salvage).max(0.0));
        }
        Ok(Scalar::number(depr))
    }

    fn fn_effect(&self, args: &[&Arg]) -> Res<Scalar> {
        let nominal = num(self.scalar(args[0])?)?;
        let npery = num(self.scalar(args[1])?)?.trunc();
        if nominal <= 0.0 || npery < 1.0 {
            return Err(E::Num.into());
        }
        Ok(Scalar::number((1.0 + nominal / npery).powf(npery) - 1.0))
    }

    fn fn_nominal(&self, args: &[&Arg]) -> Res<Scalar> {
        let effect = num(self.scalar(args[0])?)?;
        let npery = num(self.scalar(args[1])?)?.trunc();
        if effect <= 0.0 || npery < 1.0 {
            return Err(E::Num.into());
        }
        Ok(Scalar::number(
            npery * ((1.0 + effect).powf(1.0 / npery) - 1.0),
        ))
    }

    // ==================== Modern Text & Conversion ====================

    fn fn_text_before_after(&self, args: &[&Arg], before: bool) -> Res<Scalar> {
        let text = self.text_of(args[0])?;
        let delim = self.text_of(args[1])?;
        let instance = self.opt_num(args, 2, 1.0)?.trunc() as i64;
        if instance == 0 {
            return Err(E::Value.into());
        }
        let match_mode = self.opt_num(args, 3, 0.0)?.trunc() as i64;
        let match_end = self.opt_num(args, 4, 0.0)?.trunc() != 0.0;
        if match_mode != 0 && match_mode != 1 {
            return Err(E::Value.into());
        }
        if delim.is_empty() {
            return Ok(Scalar::Text(match (before, instance > 0) {
                (true, true) | (false, false) => String::new(),
                (true, false) | (false, true) => text,
            }));
        }
        let hay_chars: Vec<char> = text.chars().collect();
        let needle_chars: Vec<char> = delim.chars().collect();
        let hay_cmp: Vec<char> = if match_mode == 1 {
            text.to_lowercase().chars().collect()
        } else {
            hay_chars.clone()
        };
        let needle_cmp: Vec<char> = if match_mode == 1 {
            delim.to_lowercase().chars().collect()
        } else {
            needle_chars.clone()
        };
        let mut matches = Vec::new();
        if needle_cmp.len() <= hay_cmp.len() {
            let mut i = 0;
            while i + needle_cmp.len() <= hay_cmp.len() {
                if hay_cmp[i..i + needle_cmp.len()] == needle_cmp[..] {
                    matches.push(i);
                    i += needle_cmp.len();
                } else {
                    i += 1;
                }
            }
        }
        let chosen = if instance > 0 {
            let idx = (instance - 1) as usize;
            matches.get(idx).copied()
        } else {
            let from_end = (-instance) as usize;
            if from_end <= matches.len() {
                Some(matches[matches.len() - from_end])
            } else {
                None
            }
        };
        if let Some(pos) = chosen {
            let slice = if before {
                &hay_chars[..pos]
            } else {
                &hay_chars[pos + needle_chars.len()..]
            };
            return Ok(Scalar::Text(slice.iter().collect()));
        }
        if match_end && matches.len() + 1 == instance.unsigned_abs() as usize {
            return Ok(Scalar::Text(match (before, instance > 0) {
                (true, true) | (false, false) => text,
                (true, false) | (false, true) => String::new(),
            }));
        }
        if let Some(fallback) = args.get(5) {
            self.scalar(fallback)
        } else {
            Err(E::Na.into())
        }
    }

    fn fn_textsplit(&self, args: &[&Arg]) -> Res<Scalar> {
        let text = self.text_of(args[0])?;
        let col_delim = self.text_of(args[1])?;
        let row_delim = if let Some(a) = args.get(2) {
            if matches!(a, Arg::Scalar(Scalar::Blank)) {
                String::new()
            } else {
                self.text_of(a)?
            }
        } else {
            String::new()
        };
        let ignore_empty = if let Some(a) = args.get(3) {
            if matches!(a, Arg::Scalar(Scalar::Blank)) {
                false
            } else {
                self.truth(a)?
            }
        } else {
            false
        };
        let rows: Vec<&str> = if row_delim.is_empty() {
            vec![text.as_str()]
        } else {
            text.split(&row_delim).collect()
        };
        for row in rows {
            let cols: Vec<&str> = if col_delim.is_empty() {
                vec![row]
            } else {
                row.split(&col_delim).collect()
            };
            for token in cols {
                if !ignore_empty || !token.is_empty() {
                    return Ok(Scalar::Text(token.to_owned()));
                }
            }
        }
        Ok(Scalar::Text(String::new()))
    }

    fn fn_valuetotext(&self, args: &[&Arg]) -> Res<Scalar> {
        let v = self.raw_scalar(args[0])?;
        let strict = self.opt_num(args, 1, 0.0)?.trunc() as i64;
        if strict != 0 && strict != 1 {
            return Err(E::Value.into());
        }
        Ok(Scalar::Text(format_value_to_text(&v, strict == 1)))
    }

    fn fn_arraytotext(&self, args: &[&Arg]) -> Res<Scalar> {
        let strict = self.opt_num(args, 1, 0.0)?.trunc() as i64;
        if strict != 0 && strict != 1 {
            return Err(E::Value.into());
        }
        match args[0] {
            Arg::Ref(area, _) => {
                let mut rows = Vec::new();
                for r in area.rect.top..=area.rect.bottom {
                    let mut cols = Vec::new();
                    for c in area.rect.left..=area.rect.right {
                        self.check()?;
                        let v = self.read(area.sheet, r, c)?;
                        cols.push(format_value_to_text(&v, strict == 1));
                    }
                    rows.push(cols.join(if strict == 1 { "," } else { ", " }));
                }
                if strict == 1 {
                    Ok(Scalar::Text(format!("{{{}}}", rows.join(";"))))
                } else {
                    Ok(Scalar::Text(rows.join(", ")))
                }
            }
            _ => {
                let s = format_value_to_text(&self.raw_scalar(args[0])?, strict == 1);
                Ok(Scalar::Text(if strict == 1 {
                    format!("{{{s}}}")
                } else {
                    s
                }))
            }
        }
    }

    fn fn_numbervalue(&self, args: &[&Arg]) -> Res<Scalar> {
        let raw = self.text_of(args[0])?;
        let dec = if let Some(a) = args.get(1) {
            if matches!(a, Arg::Scalar(Scalar::Blank)) {
                '.'
            } else {
                self.text_of(a)?.chars().next().ok_or(E::Value)?
            }
        } else {
            '.'
        };
        let grp = if let Some(a) = args.get(2) {
            if matches!(a, Arg::Scalar(Scalar::Blank)) {
                ','
            } else {
                self.text_of(a)?.chars().next().ok_or(E::Value)?
            }
        } else {
            ','
        };
        if dec == grp {
            return Err(E::Value.into());
        }
        let cleaned: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        if cleaned.is_empty() {
            return Ok(Scalar::Number(0.0));
        }
        let mut pct_count = 0u32;
        let mut body = cleaned.as_str();
        while let Some(stripped) = body.strip_suffix('%') {
            pct_count += 1;
            body = stripped;
        }
        let mut normalized = String::with_capacity(body.len());
        let mut seen_dec = false;
        for ch in body.chars() {
            if ch == dec {
                if seen_dec {
                    return Err(E::Value.into());
                }
                seen_dec = true;
                normalized.push('.');
            } else if ch == grp {
                if seen_dec {
                    return Err(E::Value.into());
                }
            } else {
                normalized.push(ch);
            }
        }
        let parsed: f64 = normalized.parse().map_err(|_| E::Value)?;
        if !parsed.is_finite() {
            return Err(E::Value.into());
        }
        let scaled = if pct_count > 0 {
            parsed / 100f64.powi(pct_count as i32)
        } else {
            parsed
        };
        Ok(Scalar::number(scaled))
    }

    fn fn_unichar(&self, arg: &Arg) -> Res<Scalar> {
        let code = num(self.scalar(arg)?)?.trunc();
        if !(1.0..=1_114_111.0).contains(&code) {
            return Err(E::Value.into());
        }
        let ch = char::from_u32(code as u32).ok_or(E::Na)?;
        Ok(Scalar::Text(ch.to_string()))
    }

    fn fn_unicode(&self, arg: &Arg) -> Res<Scalar> {
        let s = self.text_of(arg)?;
        let ch = s.chars().next().ok_or(E::Value)?;
        Ok(Scalar::Number(f64::from(ch as u32)))
    }

    fn fn_dollar(&self, args: &[&Arg]) -> Res<Scalar> {
        let n = num(self.scalar(args[0])?)?;
        let decimals = self.opt_num(args, 1, 2.0)?.trunc() as i32;
        let scale = 10f64.powi(decimals.clamp(-15, 15));
        let rounded = (n * scale).round() / scale;
        let neg = rounded < 0.0;
        let abs = rounded.abs();
        let d = decimals.max(0) as usize;
        let raw = format!("{abs:.d$}");
        let (int_part, frac_part) = match raw.split_once('.') {
            Some((a, b)) => (a, Some(b)),
            None => (raw.as_str(), None),
        };
        let mut grouped = String::new();
        for (i, ch) in int_part.chars().rev().enumerate() {
            if i > 0 && i % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(ch);
        }
        let int_str: String = grouped.chars().rev().collect();
        let core = match frac_part {
            Some(f) => format!("${int_str}.{f}"),
            None => format!("${int_str}"),
        };
        Ok(Scalar::Text(if neg { format!("({core})") } else { core }))
    }

    fn fn_base(&self, args: &[&Arg]) -> Res<Scalar> {
        let n = num(self.scalar(args[0])?)?.trunc();
        let radix = num(self.scalar(args[1])?)?.trunc() as u32;
        let min_len = self.opt_num(args, 2, 0.0)?.trunc();
        if n < 0.0 || n > 9_007_199_254_740_991.0 || !(2..=36).contains(&radix) || min_len < 0.0 {
            return Err(E::Num.into());
        }
        const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let mut val = n as u64;
        let mut buf = Vec::new();
        if val == 0 {
            buf.push(b'0');
        } else {
            while val > 0 {
                buf.push(DIGITS[(val % u64::from(radix)) as usize]);
                val /= u64::from(radix);
            }
            buf.reverse();
        }
        let mut out = String::from_utf8(buf).map_err(|_| E::Value)?;
        let min_u = min_len as usize;
        if out.len() < min_u {
            out = format!("{}{}", "0".repeat(min_u - out.len()), out);
        }
        Ok(Scalar::Text(out))
    }

    fn fn_decimal(&self, args: &[&Arg]) -> Res<Scalar> {
        let text = self.text_of(args[0])?;
        let radix = num(self.scalar(args[1])?)?.trunc() as u32;
        if !(2..=36).contains(&radix) {
            return Err(E::Num.into());
        }
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.len() > 255 {
            return Err(E::Num.into());
        }
        let mut acc = 0.0f64;
        for ch in trimmed.chars() {
            let d = ch.to_digit(radix).ok_or(E::Num)?;
            acc = acc * f64::from(radix) + f64::from(d);
        }
        Ok(Scalar::number(acc))
    }

    // ==================== Statistical & Regression ====================

    fn collect_paired_numbers(&self, a1: &Arg, a2: &Arg) -> Res<Vec<(f64, f64)>> {
        let (len1, map1) = self.flat_values(a1)?;
        let (len2, map2) = self.flat_values(a2)?;
        if len1 != len2 {
            return Err(E::Na.into());
        }
        let mut pairs = Vec::new();
        for (offset, v1) in &map1 {
            if let Scalar::Number(x) = v1
                && let Some(Scalar::Number(y)) = map2.get(offset)
            {
                pairs.push((*x, *y));
            }
        }
        Ok(pairs)
    }

    fn collect_numbers_a(&self, args: &[&Arg]) -> Res<Vec<f64>> {
        let mut out = Vec::new();
        for a in args {
            match a {
                Arg::Ref(area, _) => {
                    self.for_values(area.sheet, area.rect, |r, c, _| {
                        self.check()?;
                        match scalar(self.read(area.sheet, r, c)?)? {
                            Scalar::Number(n) => out.push(n),
                            Scalar::Boolean(b) => out.push(f64::from(b as u8)),
                            Scalar::Text(_) => out.push(0.0),
                            Scalar::Blank => {}
                            Scalar::Error(e) => return Err(e.into()),
                        }
                        Ok::<(), Fault>(())
                    })?;
                }
                _ => match self.scalar(a)? {
                    Scalar::Number(n) => out.push(n),
                    Scalar::Boolean(b) => out.push(f64::from(b as u8)),
                    Scalar::Text(s) => {
                        if let Ok(n) = s.trim().parse::<f64>()
                            && n.is_finite()
                        {
                            out.push(n);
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

    fn fn_correl(&self, args: &[&Arg], squared: bool) -> Res<Scalar> {
        let pairs = self.collect_paired_numbers(args[0], args[1])?;
        if pairs.len() < 2 {
            return Err(E::Div0.into());
        }
        let n = pairs.len() as f64;
        let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
        let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
        let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
        for (x, y) in pairs {
            let dx = x - mx;
            let dy = y - my;
            sxy += dx * dy;
            sxx += dx * dx;
            syy += dy * dy;
        }
        let denom = (sxx * syy).sqrt();
        if denom == 0.0 {
            return Err(E::Div0.into());
        }
        let r = sxy / denom;
        Ok(Scalar::number(if squared { r * r } else { r }))
    }

    fn linear_regression(&self, ys_arg: &Arg, xs_arg: &Arg) -> Res<(f64, f64)> {
        let pairs = self.collect_paired_numbers(ys_arg, xs_arg)?;
        if pairs.len() < 2 {
            return Err(E::Div0.into());
        }
        let n = pairs.len() as f64;
        let my = pairs.iter().map(|p| p.0).sum::<f64>() / n;
        let mx = pairs.iter().map(|p| p.1).sum::<f64>() / n;
        let (mut sxy, mut sxx) = (0.0, 0.0);
        for (y, x) in pairs {
            let dx = x - mx;
            sxy += dx * (y - my);
            sxx += dx * dx;
        }
        if sxx == 0.0 {
            return Err(E::Div0.into());
        }
        let slope = sxy / sxx;
        let intercept = my - slope * mx;
        Ok((slope, intercept))
    }

    fn fn_slope_intercept(&self, args: &[&Arg], want_slope: bool) -> Res<Scalar> {
        let (slope, intercept) = self.linear_regression(args[0], args[1])?;
        Ok(Scalar::number(if want_slope { slope } else { intercept }))
    }

    fn fn_forecast(&self, args: &[&Arg]) -> Res<Scalar> {
        let x = num(self.scalar(args[0])?)?;
        let (slope, intercept) = self.linear_regression(args[1], args[2])?;
        Ok(Scalar::number(intercept + slope * x))
    }

    fn fn_covariance(&self, args: &[&Arg], sample: bool) -> Res<Scalar> {
        let pairs = self.collect_paired_numbers(args[0], args[1])?;
        let min_n = if sample { 2 } else { 1 };
        if pairs.len() < min_n {
            return Err(E::Div0.into());
        }
        let n = pairs.len() as f64;
        let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n;
        let my = pairs.iter().map(|p| p.1).sum::<f64>() / n;
        let sxy: f64 = pairs.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
        let denom = if sample { n - 1.0 } else { n };
        Ok(Scalar::number(sxy / denom))
    }

    fn fn_variance_a(&self, args: &[&Arg], sample: bool, sqrt: bool) -> Res<Scalar> {
        let nums = self.collect_numbers_a(args)?;
        let min_n = if sample { 2 } else { 1 };
        if nums.len() < min_n {
            return Err(E::Div0.into());
        }
        let n = nums.len() as f64;
        let mean = nums.iter().sum::<f64>() / n;
        let sq: f64 = nums.iter().map(|x| (x - mean).powi(2)).sum();
        let var = sq / if sample { n - 1.0 } else { n };
        Ok(Scalar::number(if sqrt { var.sqrt() } else { var }))
    }

    fn fn_average_a(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers_a(args)?;
        if nums.is_empty() {
            return Err(E::Div0.into());
        }
        Ok(Scalar::number(nums.iter().sum::<f64>() / nums.len() as f64))
    }

    fn fn_rank_avg(&self, args: &[&Arg]) -> Res<Scalar> {
        let target = num(self.scalar(args[0])?)?;
        let nums = self.collect_numbers(&[args[1]])?;
        let asc = args.len() == 3 && num(self.scalar(args[2])?)? != 0.0;
        let mut ahead = 0u64;
        let mut tied = 0u64;
        for n in nums {
            if (n - target).abs() <= f64::EPSILON * target.abs().max(1.0) {
                tied += 1;
            } else if (asc && n < target) || (!asc && n > target) {
                ahead += 1;
            }
        }
        if tied == 0 {
            return Err(E::Na.into());
        }
        Ok(Scalar::number((ahead + 1) as f64 + (tied - 1) as f64 * 0.5))
    }

    fn fn_geomean(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        if nums.is_empty() || nums.iter().any(|&v| v <= 0.0) {
            return Err(E::Num.into());
        }
        let log_sum: f64 = nums.iter().map(|&v| v.ln()).sum();
        Ok(Scalar::number((log_sum / nums.len() as f64).exp()))
    }

    fn fn_harmean(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        if nums.is_empty() || nums.iter().any(|&v| v <= 0.0) {
            return Err(E::Num.into());
        }
        let recip_sum: f64 = nums.iter().map(|&v| 1.0 / v).sum();
        Ok(Scalar::number(nums.len() as f64 / recip_sum))
    }

    fn fn_trimmean(&self, args: &[&Arg]) -> Res<Scalar> {
        let mut nums = self.collect_numbers(&[args[0]])?;
        let pct = num(self.scalar(args[1])?)?;
        if nums.is_empty() || !(0.0..1.0).contains(&pct) {
            return Err(E::Num.into());
        }
        nums.sort_by(|a, b| a.total_cmp(b));
        let drop_each = ((nums.len() as f64 * pct).floor() / 2.0).floor() as usize;
        let slice = &nums[drop_each..nums.len() - drop_each];
        if slice.is_empty() {
            return Err(E::Num.into());
        }
        Ok(Scalar::number(
            slice.iter().sum::<f64>() / slice.len() as f64,
        ))
    }

    fn fn_devsq(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        if nums.is_empty() {
            return Err(E::Num.into());
        }
        let mean = nums.iter().sum::<f64>() / nums.len() as f64;
        Ok(Scalar::number(
            nums.iter().map(|&v| (v - mean).powi(2)).sum(),
        ))
    }

    fn fn_avedev(&self, args: &[&Arg]) -> Res<Scalar> {
        let nums = self.collect_numbers(args)?;
        if nums.is_empty() {
            return Err(E::Num.into());
        }
        let mean = nums.iter().sum::<f64>() / nums.len() as f64;
        let sum: f64 = nums.iter().map(|&v| (v - mean).abs()).sum();
        Ok(Scalar::number(sum / nums.len() as f64))
    }

    // ==================== Math Helpers ====================

    fn fn_permut(&self, args: &[&Arg]) -> Res<Scalar> {
        let n = num(self.scalar(args[0])?)?.trunc();
        let k = num(self.scalar(args[1])?)?.trunc();
        if n < 0.0 || k < 0.0 || k > n || n > 170.0 {
            return Err(E::Num.into());
        }
        let mut r = 1.0f64;
        let nu = n as u64;
        let ku = k as u64;
        for i in (nu - ku + 1)..=nu {
            r *= i as f64;
        }
        Ok(Scalar::number(r))
    }

    fn fn_sum_xy(&self, args: &[&Arg], kind: SumXyKind) -> Res<Scalar> {
        let pairs = self.collect_paired_numbers(args[0], args[1])?;
        let mut total = 0.0;
        for (x, y) in pairs {
            total += match kind {
                SumXyKind::X2MinusY2 => x * x - y * y,
                SumXyKind::X2PlusY2 => x * x + y * y,
                SumXyKind::XMinusYSq => (x - y) * (x - y),
            };
        }
        Ok(Scalar::number(total))
    }
}

#[derive(Clone, Copy)]
enum SumXyKind {
    X2MinusY2,
    X2PlusY2,
    XMinusYSq,
}

fn calc_pmt(rate: f64, nper: f64, pv: f64, fv: f64, kind: f64) -> Res<f64> {
    if nper == 0.0 {
        return Err(E::Num.into());
    }
    if rate == 0.0 {
        return Ok(-(pv + fv) / nper);
    }
    let pvif = (1.0 + rate).powf(nper);
    if !pvif.is_finite() || (pvif - 1.0) == 0.0 {
        return Err(E::Num.into());
    }
    Ok(-rate * (pv * pvif + fv) / ((1.0 + rate * kind) * (pvif - 1.0)))
}

fn calc_fv(rate: f64, nper: f64, pmt: f64, pv: f64, kind: f64) -> Res<f64> {
    if rate == 0.0 {
        return Ok(-(pv + pmt * nper));
    }
    let pvif = (1.0 + rate).powf(nper);
    if !pvif.is_finite() {
        return Err(E::Num.into());
    }
    Ok(-(pv * pvif + pmt * (1.0 + rate * kind) * (pvif - 1.0) / rate))
}

fn format_value_to_text(v: &Scalar, strict: bool) -> String {
    match v {
        Scalar::Blank => String::new(),
        Scalar::Number(n) => format!("{n}"),
        Scalar::Boolean(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        Scalar::Error(e) => e.label().to_owned(),
        Scalar::Text(s) => {
            if strict {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.clone()
            }
        }
    }
}
