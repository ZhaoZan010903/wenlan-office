use super::{Expr, error};
use std::io;
pub(super) fn parse(source: &str) -> io::Result<Expr> {
    if source.len() > 1024 * 1024 {
        return Err(error("formula exceeds 1 MiB"));
    }
    let mut p = Parser {
        rest: source,
        depth: 0,
    };
    let result = p.sequence(&[])?;
    if !p.rest.is_empty() {
        return Err(error("unexpected formula terminator"));
    }
    Ok(result)
}
struct Parser<'a> {
    rest: &'a str,
    depth: u32,
}
impl Parser<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start();
    }
    fn take(&mut self, s: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(s) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn one(&mut self) -> io::Result<char> {
        let c = self
            .rest
            .chars()
            .next()
            .ok_or_else(|| error("expected math argument"))?;
        self.rest = &self.rest[c.len_utf8()..];
        Ok(c)
    }
    fn sequence(&mut self, stops: &[&str]) -> io::Result<Expr> {
        let mut seq = Vec::new();
        loop {
            self.skip();
            if self.rest.is_empty() || stops.iter().any(|s| self.rest.starts_with(s)) {
                break;
            }
            let base = self.atom()?;
            self.skip();
            let limits = self.take("\\limits")
                || matches!(&base,Expr::Text(s) if matches!(s.as_str(),"∑"|"∏"|"lim"));
            let mut upper = None;
            let mut lower = None;
            loop {
                self.skip();
                let slot = if self.take("^") {
                    &mut upper
                } else if self.take("_") {
                    &mut lower
                } else {
                    break;
                };
                if slot.is_some() {
                    return Err(error("duplicate script"));
                }
                *slot = Some(Box::new(self.atom()?));
            }
            seq.push(if upper.is_some() || lower.is_some() {
                Expr::Scripts {
                    base: Box::new(base),
                    lower,
                    upper,
                    limits,
                }
            } else {
                base
            });
        }
        Ok(Expr::Row(seq))
    }
    fn delimiter(&mut self) -> io::Result<String> {
        self.skip();
        if self.take("\\") {
            if self.take("langle") {
                return Ok("⟨".into());
            }
            if self.take("rangle") {
                return Ok("⟩".into());
            }
        }
        let c = self.one()?;
        Ok(if c == '.' {
            String::new()
        } else {
            c.to_string()
        })
    }
    fn atom(&mut self) -> io::Result<Expr> {
        self.depth += 1;
        if self.depth > 64 {
            return Err(error("math nesting exceeds 64"));
        }
        self.skip();
        let out = match self.one()? {
            '{' => {
                let r = self.sequence(&["}"])?;
                if !self.take("}") {
                    return Err(error("unclosed math group"));
                }
                r
            }
            '\\' => {
                let n = self
                    .rest
                    .bytes()
                    .take_while(u8::is_ascii_alphabetic)
                    .count();
                let cmd = &self.rest[..n];
                self.rest = &self.rest[n..];
                match cmd {
                    "" => Expr::Text(self.one()?.to_string()),
                    "frac" | "dfrac" | "tfrac" => {
                        Expr::Fraction(Box::new(self.atom()?), Box::new(self.atom()?))
                    }
                    "sqrt" => {
                        let index = if self.take("[") {
                            let i = self.sequence(&["]"])?;
                            if !self.take("]") {
                                return Err(error("unclosed radical degree"));
                            }
                            Some(Box::new(i))
                        } else {
                            None
                        };
                        Expr::Root(Box::new(self.atom()?), index)
                    }
                    "left" => {
                        let l = self.delimiter()?;
                        let inner = self.sequence(&["\\right"])?;
                        if !self.take("\\right") {
                            return Err(error("missing right delimiter"));
                        }
                        Expr::Delimited(l, Box::new(inner), self.delimiter()?)
                    }
                    "begin" => {
                        if !self.take("{") {
                            return Err(error("expected matrix environment"));
                        }
                        let (name, rest) = self
                            .rest
                            .split_once('}')
                            .ok_or_else(|| error("unclosed environment name"))?;
                        self.rest = rest;
                        let (l, r) = match name {
                            "matrix" => ("", ""),
                            "pmatrix" => ("(", ")"),
                            "bmatrix" => ("[", "]"),
                            "cases" => ("{", ""),
                            _ => return Err(error("unsupported math environment")),
                        };
                        let end = format!("\\end{{{name}}}");
                        let mut rows = vec![];
                        let mut cells = vec![];
                        loop {
                            cells.push(self.sequence(&["&", "\\\\", &end])?);
                            if self.take("&") {
                                continue;
                            }
                            rows.push(std::mem::take(&mut cells));
                            if self.take(&end) {
                                break;
                            }
                            if !self.take("\\\\") {
                                return Err(error("unclosed matrix"));
                            }
                        }
                        let matrix = Expr::Matrix(rows);
                        if l.is_empty() {
                            matrix
                        } else {
                            Expr::Delimited(l.into(), Box::new(matrix), r.into())
                        }
                    }
                    "text" | "operatorname" => {
                        self.skip();
                        if !self.take("{") {
                            return Err(error("expected text group"));
                        }
                        let mut text = String::new();
                        let mut level = 1;
                        while level > 0 {
                            match self.one()? {
                                '\\' => text.push(self.one()?),
                                '{' => {
                                    level += 1;
                                    if level > 64 {
                                        return Err(error("text nesting exceeds 64"));
                                    }
                                }
                                '}' => level -= 1,
                                c => text.push(c),
                            }
                        }
                        Expr::Text(text)
                    }
                    "mathrm" | "mathbf" => self.atom()?,
                    _ => Expr::Text(
                        match cmd {
                            "sum" => "∑",
                            "int" => "∫",
                            "prod" => "∏",
                            "lim" => "lim",
                            "sin" => "sin",
                            "cos" => "cos",
                            "log" => "log",
                            "alpha" => "α",
                            "beta" => "β",
                            "gamma" => "γ",
                            "delta" => "δ",
                            "pi" => "π",
                            "theta" => "θ",
                            "lambda" => "λ",
                            "infty" => "∞",
                            "le" | "leq" => "≤",
                            "ge" | "geq" => "≥",
                            "neq" => "≠",
                            "times" => "×",
                            "cdot" => "·",
                            "pm" => "±",
                            "to" => "→",
                            "ldots" => "…",
                            _ => return Err(error(&format!("unsupported math command: {cmd}"))),
                        }
                        .into(),
                    ),
                }
            }
            '}' | '_' | '^' | '&' => return Err(error("unexpected math delimiter")),
            c => Expr::Text(c.to_string()),
        };
        self.depth -= 1;
        Ok(out)
    }
}
