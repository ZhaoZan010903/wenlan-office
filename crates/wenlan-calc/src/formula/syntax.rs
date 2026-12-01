use super::{FormulaError as E, Scalar};
use std::ops::Range;
use wenlan_model::{
    id::{AxisRunId, SheetId},
    sheet::{MAX_COLUMNS, MAX_ROWS},
};

#[derive(Clone, Debug)]
pub(super) enum Expr {
    Value(Scalar),
    Ref(usize),
    Name(Option<String>, String, Range<usize>),
    Unary(char, usize),
    Binary(String, usize, usize),
    Call(String, Vec<usize>),
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Coord {
    pub rank: u32,
    pub absolute: bool,
    pub id: Option<(AxisRunId, u32)>,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct End {
    pub row: Option<Coord>,
    pub col: Option<Coord>,
}
#[derive(Clone, Debug)]
pub(super) struct Reference {
    pub span: Range<usize>,
    pub qualifier: Option<String>,
    pub sheet: Option<SheetId>,
    pub original_name: Option<String>,
    pub named: bool,
    pub start: End,
    pub end: Option<End>,
}
#[derive(Clone, Debug)]
pub(super) struct Formula {
    pub source: String,
    pub expr: Vec<Expr>,
    pub root: usize,
    pub refs: Vec<Reference>,
}

#[derive(Debug)]
struct Token {
    kind: Kind,
    span: Range<usize>,
}
#[derive(Debug, PartialEq)]
enum Kind {
    Word(String),
    Number(f64),
    Sheet(String),
    Text(String),
    Error(E),
    Op(String),
    L,
    R,
    Comma,
    Bang,
    Colon,
}

fn lex(src: &str) -> Result<Vec<Token>, E> {
    let mut out = Vec::new();
    let mut i = 1;
    let bytes = src.as_bytes();
    while i < bytes.len() {
        let start = i;
        let ch = src[i..].chars().next().ok_or(E::Value)?;
        if ch.is_whitespace() {
            i += ch.len_utf8();
            continue;
        }
        let kind = match ch {
            '"' | '\'' => {
                i += 1;
                let mut value = String::new();
                loop {
                    let c = src[i..].chars().next().ok_or(E::Value)?;
                    i += c.len_utf8();
                    if c == ch {
                        if bytes.get(i) == Some(&(ch as u8)) {
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    value.push(c);
                }
                if ch == '"' {
                    Kind::Text(value)
                } else {
                    Kind::Sheet(value)
                }
            }
            '#' => {
                let error = E::ALL
                    .into_iter()
                    .find(|e| {
                        src[i..]
                            .get(..e.label().len())
                            .is_some_and(|s| s.eq_ignore_ascii_case(e.label()))
                    })
                    .ok_or(E::Value)?;
                i += error.label().len();
                Kind::Error(error)
            }
            c if c.is_ascii_digit()
                || (c == '.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)) =>
            {
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1
                }
                if bytes.get(i) == Some(&b'.') {
                    i += 1;
                    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1
                    }
                }
                if matches!(bytes.get(i), Some(b'e' | b'E')) {
                    i += 1;
                    if matches!(bytes.get(i), Some(b'+' | b'-')) {
                        i += 1
                    }
                    let exp = i;
                    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1
                    }
                    if exp == i {
                        return Err(E::Value);
                    }
                }
                Kind::Number(src[start..i].parse().map_err(|_| E::Value)?)
            }
            c if c.is_alphabetic() || c == '_' || c == '$' => {
                i += c.len_utf8();
                while let Some(c) = src[i..].chars().next() {
                    if !c.is_alphanumeric() && !matches!(c, '_' | '.' | '$') {
                        break;
                    }
                    i += c.len_utf8();
                }
                Kind::Word(src[start..i].to_owned())
            }
            '(' | ')' | ',' | '!' | ':' => {
                i += 1;
                match ch {
                    '(' => Kind::L,
                    ')' => Kind::R,
                    ',' => Kind::Comma,
                    '!' => Kind::Bang,
                    _ => Kind::Colon,
                }
            }
            '+' | '-' | '*' | '/' | '^' | '&' | '=' | '<' | '>' => {
                i += 1;
                if matches!(
                    (ch, bytes.get(i)),
                    ('<', Some(b'=' | b'>')) | ('>', Some(b'='))
                ) {
                    i += 1
                }
                Kind::Op(src[start..i].to_owned())
            }
            _ => return Err(E::Value),
        };
        out.push(Token {
            kind,
            span: start..i,
        });
    }
    Ok(out)
}
pub(super) fn column_name(mut col: u32) -> String {
    let mut bytes = [0u8; 3];
    let mut i = bytes.len();
    col += 1;
    while col > 0 {
        col -= 1;
        i -= 1;
        bytes[i] = b'A' + (col % 26) as u8;
        col /= 26;
    }
    String::from_utf8(bytes[i..].to_vec()).expect("ASCII column")
}
fn parse_end(text: &str) -> Result<End, E> {
    let bytes = text.as_bytes();
    let mut i = 0;
    let leading = bytes.first() == Some(&b'$');
    if leading {
        i += 1
    }
    let letters = i;
    let mut col = 0u32;
    while let Some(b) = bytes.get(i).filter(|b| b.is_ascii_alphabetic()) {
        col = col
            .checked_mul(26)
            .and_then(|v| v.checked_add(u32::from(b.to_ascii_uppercase() - b'A') + 1))
            .ok_or(E::Ref)?;
        i += 1;
    }
    let has_col = letters < i;
    let row_abs = if has_col && bytes.get(i) == Some(&b'$') {
        i += 1;
        true
    } else {
        !has_col && leading
    };
    let row = if i < bytes.len() {
        let digits = &text[i..];
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(E::Value);
        }
        let rank = digits.parse::<u32>().map_err(|_| E::Ref)?;
        if rank == 0 || rank > MAX_ROWS {
            return Err(E::Ref);
        }
        Some(Coord {
            rank: rank - 1,
            absolute: row_abs,
            id: None,
        })
    } else {
        None
    };
    if col > MAX_COLUMNS || (!has_col && row.is_none()) {
        return Err(E::Ref);
    }
    Ok(End {
        row,
        col: has_col.then(|| Coord {
            rank: col - 1,
            absolute: leading,
            id: None,
        }),
    })
}
struct Parser<'a> {
    src: &'a str,
    t: Vec<Token>,
    at: usize,
    expr: Vec<Expr>,
    refs: Vec<Reference>,
}
impl Parser<'_> {
    fn peek(&self) -> Option<&Kind> {
        self.t.get(self.at).map(|t| &t.kind)
    }
    fn eat(&mut self, kind: &Kind) -> bool {
        if self.peek() == Some(kind) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn node(&mut self, expr: Expr) -> usize {
        let n = self.expr.len();
        self.expr.push(expr);
        n
    }
    fn reference(
        &mut self,
        start: usize,
        qualifier: Option<String>,
        first: End,
    ) -> Result<usize, E> {
        let end = if self.eat(&Kind::Colon) {
            let tok = self.t.get(self.at).ok_or(E::Ref)?;
            let last = parse_end(&self.src[tok.span.clone()])?;
            self.at += 1;
            if first.row.is_some() != last.row.is_some()
                || first.col.is_some() != last.col.is_some()
            {
                return Err(E::Ref);
            }
            Some(last)
        } else {
            if first.row.is_none() || first.col.is_none() {
                return Err(E::Name);
            }
            None
        };
        let id = self.refs.len();
        self.refs.push(Reference {
            span: start..self.t[self.at - 1].span.end,
            qualifier,
            sheet: None,
            original_name: None,
            named: false,
            start: first,
            end,
        });
        Ok(self.node(Expr::Ref(id)))
    }
    fn parse(&mut self, min: u8, depth: usize) -> Result<usize, E> {
        if depth > 128 {
            return Err(E::Limit);
        }
        let token = self.t.get(self.at).ok_or(E::Value)?;
        let span = token.span.clone();
        self.at += 1;
        let mut left = match &token.kind {
            Kind::Op(op) if op == "+" || op == "-" => {
                let op = op.as_bytes()[0] as char;
                let n = self.parse(7, depth + 1)?;
                self.node(Expr::Unary(op, n))
            }
            Kind::L => {
                let n = self.parse(0, depth + 1)?;
                if !self.eat(&Kind::R) {
                    return Err(E::Value);
                }
                n
            }
            Kind::Error(e) => self.node(Expr::Value(Scalar::Error(*e))),
            Kind::Text(s) => self.node(Expr::Value(Scalar::Text(s.clone()))),
            Kind::Number(n) if self.peek() != Some(&Kind::Colon) => {
                self.node(Expr::Value(Scalar::number(*n)))
            }
            Kind::Number(_) => {
                self.reference(span.start, None, parse_end(&self.src[span.clone()])?)?
            }
            Kind::Word(s) | Kind::Sheet(s) => {
                let word = s.clone();
                let quoted = matches!(&token.kind, Kind::Sheet(_));
                if self.eat(&Kind::Bang) {
                    let tok = self.t.get(self.at).ok_or(E::Ref)?;
                    let text = self.src[tok.span.clone()].to_owned();
                    let end = tok.span.end;
                    self.at += 1;
                    match parse_end(&text) {
                        Ok(first)
                            if first.row.is_some() && first.col.is_some()
                                || self.peek() == Some(&Kind::Colon) =>
                        {
                            self.reference(span.start, Some(word), first)?
                        }
                        _ => self.node(Expr::Name(Some(word), text, span.start..end)),
                    }
                } else if quoted {
                    return Err(E::Value);
                } else if self.eat(&Kind::L) {
                    let mut args = Vec::new();
                    if !self.eat(&Kind::R) {
                        loop {
                            args.push(if matches!(self.peek(), Some(Kind::Comma | Kind::R)) {
                                self.node(Expr::Value(Scalar::Blank))
                            } else {
                                self.parse(0, depth + 1)?
                            });
                            if self.eat(&Kind::R) {
                                break;
                            }
                            if !self.eat(&Kind::Comma) {
                                return Err(E::Value);
                            }
                        }
                    }
                    self.node(Expr::Call(
                        word.trim_start_matches("_xlfn.")
                            .trim_start_matches("_xlws.")
                            .to_ascii_uppercase(),
                        args,
                    ))
                } else if word.eq_ignore_ascii_case("TRUE") || word.eq_ignore_ascii_case("FALSE") {
                    self.node(Expr::Value(Scalar::Boolean(
                        word.eq_ignore_ascii_case("TRUE"),
                    )))
                } else {
                    match parse_end(&word) {
                        Ok(end)
                            if end.row.is_some() && end.col.is_some()
                                || self.peek() == Some(&Kind::Colon) =>
                        {
                            self.reference(span.start, None, end)?
                        }
                        _ => self.node(Expr::Name(None, word, span)),
                    }
                }
            }
            _ => return Err(E::Value),
        };
        while let Some(Kind::Op(op)) = self.peek() {
            let (prec, right) = match op.as_str() {
                "=" | "<>" | "<" | ">" | "<=" | ">=" => (1, false),
                "&" => (2, false),
                "+" | "-" => (3, false),
                "*" | "/" => (4, false),
                "^" => (6, true),
                _ => break,
            };
            if prec < min {
                break;
            }
            let op = op.clone();
            self.at += 1;
            let rhs = self.parse(prec + u8::from(!right), depth + 1)?;
            left = self.node(Expr::Binary(op, left, rhs));
        }
        Ok(left)
    }
}
impl Formula {
    pub fn parse(source: String) -> Self {
        let parsed = (|| -> Result<_, E> {
            let mut p = Parser {
                src: &source,
                t: lex(&source)?,
                at: 0,
                expr: Vec::new(),
                refs: Vec::new(),
            };
            let root = p.parse(0, 0)?;
            if p.at != p.t.len() {
                return Err(E::Value);
            }
            Ok((p.expr, root, p.refs))
        })();
        let (expr, root, refs) =
            parsed.unwrap_or_else(|e| (vec![Expr::Value(Scalar::Error(e))], 0, Vec::new()));
        Self {
            source,
            expr,
            root,
            refs,
        }
    }
}
