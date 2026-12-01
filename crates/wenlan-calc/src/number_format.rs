//! Excel custom number displays. Formatting never changes the stored cell value.
use crate::Scalar;
use crate::formula::excel_serial_to_ymd;
#[derive(Clone, Debug, PartialEq)]
pub struct Formatted {
    pub text: String,
    pub ink: Option<[u8; 3]>,
}

pub fn builtin(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 6 => "¥#,##0",
        7 | 8 => "¥#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 | 48 => "0.00E+00",
        14 => "m/d/yy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "m/d/yy h:mm",
        27 | 31 | 36 | 50 | 54 | 57 | 58 => "yyyy年m月d日",
        28 | 30 | 51 | 53 => "yyyy/m/d",
        29 | 52 => "m月d日",
        32 | 55 => "h时mm分",
        33 | 56 => "h时mm分ss秒",
        34 => "yyyy年m月",
        35 => "m月d日",
        37 | 38 => "#,##0;[Red](#,##0)",
        39 | 40 => "#,##0.00;[Red](#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        49 => "@",
        _ => return None,
    })
}
#[derive(Clone, Debug)]
enum Part {
    Literal(String),
    Tag(String),
    Ch(char),
    Elapsed(char),
    Meridian,
}
fn sections(code: &str) -> Vec<Vec<Part>> {
    let mut out = vec![vec![]];
    let mut it = code.chars().peekable();
    while let Some(c) = it.next() {
        let can_split = out.len() < 4;
        let dst = out.last_mut().unwrap();
        match c {
            ';' if can_split => {
                out.push(vec![]);
            }
            '"' => {
                let s = it.by_ref().take_while(|c| *c != '"').collect();
                dst.push(Part::Literal(s));
            }
            '\\' | '_' | '*' => {
                if let Some(x) = it.next() {
                    if c == '\\' {
                        dst.push(Part::Literal(x.to_string()))
                    } else if c == '_' {
                        dst.push(Part::Literal(" ".into()))
                    }
                }
            }
            '[' => {
                let s: String = it.by_ref().take_while(|c| *c != ']').collect();
                if matches!(
                    s.to_ascii_lowercase().as_str(),
                    "h" | "hh" | "m" | "mm" | "s" | "ss"
                ) {
                    dst.push(Part::Elapsed(
                        s.to_ascii_lowercase().chars().next().unwrap(),
                    ))
                } else if let Some(v) = s.strip_prefix('$') {
                    dst.push(Part::Literal(v.split('-').next().unwrap_or("").into()))
                } else {
                    dst.push(Part::Tag(s))
                }
            }
            'A' | 'a'
                if it
                    .clone()
                    .take(4)
                    .collect::<String>()
                    .eq_ignore_ascii_case("M/PM") =>
            {
                for _ in 0..4 {
                    it.next();
                }
                dst.push(Part::Meridian)
            }
            _ => dst.push(Part::Ch(c)),
        }
    }
    out
}
const PALETTE: [u32; 56] = [
    0, 0xffffff, 0xff0000, 0x00ff00, 0x0000ff, 0xffff00, 0xff00ff, 0x00ffff, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xc0c0c0, 0x808080, 0x9999ff, 0x993366, 0xffffcc,
    0xccffff, 0x660066, 0xff8080, 0x0066cc, 0xccccff, 0x000080, 0xff00ff, 0xffff00, 0x00ffff,
    0x800080, 0x800000, 0x008080, 0x0000ff, 0x00ccff, 0xccffff, 0xccffcc, 0xffff99, 0x99ccff,
    0xff99cc, 0xcc99ff, 0xffcc99, 0x3366ff, 0x33cccc, 0x99cc00, 0xffcc00, 0xff9900, 0xff6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];
fn ink(s: &str) -> Option<[u8; 3]> {
    let s = s.trim_matches(['[', ']']).to_ascii_lowercase();
    let n = match s.as_str() {
        "red" => 0xff0000,
        "blue" => 0x0000ff,
        "green" => 0x008000,
        "black" => 0,
        "white" => 0xffffff,
        "yellow" => 0xffff00,
        "magenta" => 0xff00ff,
        "cyan" => 0x00ffff,
        _ => *PALETTE.get(
            s.strip_prefix("color")?
                .trim()
                .parse::<usize>()
                .ok()?
                .checked_sub(1)?,
        )?,
    };
    let [_, r, g, b] = n.to_be_bytes();
    Some([r, g, b])
}
fn date(parts: &[Part], serial: f64, epoch: bool) -> Option<String> {
    if !(0.0..=2_958_465.).contains(&serial) {
        return None;
    }
    let precision = parts
        .iter()
        .enumerate()
        .filter(|(_, p)| matches!(p, Part::Ch('.')))
        .map(|(i, _)| {
            parts[i + 1..]
                .iter()
                .take_while(|p| matches!(p, Part::Ch('0')))
                .count()
        })
        .max()
        .unwrap_or(0)
        .min(9);
    let units = 10i64.pow(precision as u32);
    let units_today = (serial.fract() * (86400 * units) as f64).round() as i64;
    let excel_day =
        serial.floor() as i64 + if epoch { 1462 } else { 0 } + units_today / (86400 * units);
    let (y, m, d) = excel_serial_to_ymd(excel_day as f64)?;
    let seconds = units_today / units % 86400;
    let hh = seconds / 3600;
    let mm = seconds / 60 % 60;
    let ss = seconds % 60;
    let mer = parts.iter().any(|p| matches!(p, Part::Meridian));
    let mut out = String::new();
    let mut i = 0;
    let mut prev = ' ';
    while i < parts.len() {
        match &parts[i] {
            Part::Literal(s) => out += s,
            Part::Tag(_) => {}
            Part::Meridian => out += if hh < 12 { "AM" } else { "PM" },
            Part::Elapsed(c) => {
                let k = match c {
                    'h' => 24.,
                    'm' => 1440.,
                    _ => 86400.,
                };
                out += &(serial * k).floor().to_string();
                prev = *c
            }
            Part::Ch(c) => {
                let c = c.to_ascii_lowercase();
                if "ymdhs".contains(c) {
                    let mut count = 1;
                    while matches!(parts.get(i+count),Some(Part::Ch(k)) if k.to_ascii_lowercase()==c)
                    {
                        count += 1
                    }
                    let next = parts[i + count..].iter().find_map(|p| {
                        if let Part::Ch(k) = p {
                            if "ymdhs".contains(k.to_ascii_lowercase()) {
                                Some(k.to_ascii_lowercase())
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    });
                    let n = match c {
                        'y' if count <= 2 => y % 100,
                        'y' => y,
                        'm' if prev == 'h' || next == Some('s') => mm as i32,
                        'm' if count >= 3 => {
                            let months = [
                                "January",
                                "February",
                                "March",
                                "April",
                                "May",
                                "June",
                                "July",
                                "August",
                                "September",
                                "October",
                                "November",
                                "December",
                            ];
                            let mon = months.get((m - 1) as usize)?;
                            out += if count == 3 { &mon[..3] } else { mon };
                            i += count;
                            prev = c;
                            continue;
                        }
                        'm' => m,
                        'd' if count >= 3 => {
                            let day = [
                                "Sunday",
                                "Monday",
                                "Tuesday",
                                "Wednesday",
                                "Thursday",
                                "Friday",
                                "Saturday",
                            ][(excel_day - 1).rem_euclid(7) as usize];
                            out += if count == 3 { &day[..3] } else { day };
                            i += count;
                            prev = c;
                            continue;
                        }
                        'd' => d,
                        'h' if mer => ((hh + 11) % 12 + 1) as i32,
                        'h' => hh as i32,
                        _ => ss as i32,
                    };
                    out += &format!(
                        "{n:0width$}",
                        width = if c == 'y' { count.min(4) } else { count.min(2) }
                    );
                    i += count;
                    prev = c;
                    continue;
                }
                if c == '0' && i > 0 && matches!(parts[i - 1], Part::Ch('.')) {
                    let places = parts[i..]
                        .iter()
                        .take_while(|p| matches!(p, Part::Ch('0')))
                        .count();
                    let digits = format!("{:0precision$}", units_today % units);
                    out.push_str(&digits[..places.min(precision)]);
                    for _ in precision..places {
                        out.push('0');
                    }
                    i += places;
                    continue;
                } else {
                    out.push(c)
                }
            }
        }
        i += 1;
    }
    Some(out)
}
fn render(p: &[Part], text: &str) -> String {
    p.iter()
        .map(|q| match q {
            Part::Literal(s) => s.clone(),
            Part::Ch('@') => text.into(),
            Part::Ch(c) => c.to_string(),
            _ => String::new(),
        })
        .collect()
}
pub fn format_cell(v: &Scalar, id: u32, code: Option<&str>, epoch: bool) -> Formatted {
    let plain = || Formatted {
        text: v.to_string(),
        ink: None,
    };
    let Some(code) = code.or_else(|| builtin(id)) else {
        return plain();
    };
    if code.eq_ignore_ascii_case("general") {
        return plain();
    }
    let all = sections(code);
    let idx = match v {
        Scalar::Number(n) if *n < 0. && all.len() > 1 => 1,
        Scalar::Number(n) if *n == 0. && all.len() > 2 => 2,
        Scalar::Number(_) => 0,
        Scalar::Text(_) if all.len() == 4 => 3,
        _ => return plain(),
    };
    let mut p = all[idx].clone();
    let mut color = None;
    p.retain(|tok| {
        if let Part::Tag(s) = tok {
            if let Some(k) = ink(s) {
                color = Some(k);
            }
            false
        } else {
            true
        }
    });
    let n = match v {
        Scalar::Number(n) => *n,
        _ => {
            return Formatted {
                text: render(&p, &v.to_string()),
                ink: color,
            };
        }
    };
    if p.iter().any(|q| {
        matches!(q, Part::Elapsed(_) | Part::Meridian)
            || matches!(q,Part::Ch(c) if "ymdhs".contains(c.to_ascii_lowercase()))
    }) {
        return Formatted {
            text: date(&p, n, epoch).unwrap_or_else(|| "#####".into()),
            ink: color,
        };
    }
    let digit = |q: &Part| matches!(q, Part::Ch('0' | '#' | '?'));
    let Some(from) = p.iter().position(digit) else {
        return Formatted {
            text: render(&p, ""),
            ink: color,
        };
    };
    let end = p.iter().rposition(digit).unwrap() + 1;
    let pat = render(&p[from..end], "");
    let n = n.abs() * 100f64.powi(p.iter().filter(|p| matches!(p, Part::Ch('%'))).count() as i32);
    let frac = pat
        .split(['E', 'e'])
        .next()
        .unwrap()
        .split_once('.')
        .map_or("", |(_, d)| d);
    let precision = frac.chars().filter(|c| "0#?".contains(*c)).count().min(20);
    let mut number = if let Some((_, exp)) = pat.split_once(['E', 'e']) {
        let raw = format!("{n:.precision$E}");
        let (a, b) = raw.split_once('E').unwrap();
        let e = b.parse::<i32>().unwrap_or_default();
        format!(
            "{a}E{}{:0width$}",
            if e < 0 {
                "-"
            } else if exp.contains('+') {
                "+"
            } else {
                ""
            },
            e.abs(),
            width = exp.matches('0').count()
        )
    } else {
        let raw = format!("{n:.precision$}");
        let (int, decimal) = raw.split_once('.').unwrap_or((&raw, ""));
        let min = pat.split('.').next().unwrap_or("").matches('0').count();
        let mut whole = format!("{int:0>min$}");
        if pat.split('.').next().unwrap().contains(',') {
            let mut grouped = String::new();
            for (i, c) in whole.chars().enumerate() {
                if i > 0 && (whole.len() - i) % 3 == 0 {
                    grouped.push(',')
                }
                grouped.push(c)
            }
            whole = grouped
        }
        let minfrac = frac.matches('0').count();
        let keep = decimal
            .trim_end_matches('0')
            .len()
            .max(minfrac)
            .min(decimal.len());
        if keep > 0 {
            whole.push('.');
            whole.push_str(&decimal[..keep])
        }
        whole
    };
    number = render(&p[..from], "") + &number + &render(&p[end..], "");
    if idx == 0 && matches!(v,Scalar::Number(x) if *x<0.) {
        number.insert(0, '-')
    }
    Formatted {
        text: number,
        ink: color,
    }
}
