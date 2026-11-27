//! Bounded-depth JSON for the versioned local interchange format.
fn err(message: &str) -> ModelError {
    ModelError::new(message)
}
use std::collections::BTreeMap;
use std::fmt::Write;
use wenlan_model::ModelError;

#[derive(Debug)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    List(Vec<Json>),
    Map(BTreeMap<String, Json>),
}
impl Json {
    pub fn string(&self) -> Result<&str, ModelError> {
        if let Self::Str(v) = self {
            Ok(v)
        } else {
            Err(err("expected JSON string"))
        }
    }
    pub fn list(&self) -> Result<&[Json], ModelError> {
        if let Self::List(v) = self {
            Ok(v)
        } else {
            Err(err("expected JSON array"))
        }
    }
    pub fn number(&self) -> Result<f64, ModelError> {
        if let Self::Number(v) = self {
            Ok(*v)
        } else {
            Err(err("expected JSON number"))
        }
    }
    pub fn get(&self, key: &str) -> Result<&Json, ModelError> {
        if let Self::Map(v) = self {
            if let Some(item) = v.get(key) {
                return Ok(item);
            }
        }
        Err(err("missing JSON property"))
    }
    pub fn render(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Number(n) => out.push_str(&n.to_string()),
            Self::Str(s) => quote(s, out),
            Self::List(values) => {
                out.push('[');
                for (i, v) in values.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    v.render(out);
                }
                out.push(']');
            }
            Self::Map(values) => {
                out.push('{');
                for (i, (k, v)) in values.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    quote(k, out);
                    out.push(':');
                    v.render(out);
                }
                out.push('}');
            }
        }
    }
}
fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => {
                write!(out, "\\u{:04x}", u32::from(c)).expect("writing a String");
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
pub(crate) fn parse(input: &str) -> Result<Json, ModelError> {
    let mut p = Parser { src: input };
    let value = p.value(0)?;
    p.ws();
    if !p.src.is_empty() {
        return Err(err("trailing JSON data"));
    }
    Ok(value)
}
struct Parser<'a> {
    src: &'a str,
}
impl Parser<'_> {
    fn ws(&mut self) {
        self.src = self.src.trim_start_matches([' ', '\r', '\n', '\t']);
    }
    fn take(&mut self, p: &str) -> bool {
        if let Some(t) = self.src.strip_prefix(p) {
            self.src = t;
            true
        } else {
            false
        }
    }
    fn hex(&mut self) -> Result<u16, ModelError> {
        let s = self
            .src
            .get(..4)
            .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| err("bad JSON unicode escape"))?;
        let n = u16::from_str_radix(s, 16).map_err(|_| err("bad unicode scalar"))?;
        self.src = &self.src[4..];
        Ok(n)
    }
    fn string(&mut self) -> Result<String, ModelError> {
        if !self.take("\"") {
            return Err(err("expected quoted string"));
        }
        let mut s = String::new();
        while let Some(c) = self.src.chars().next() {
            self.src = &self.src[c.len_utf8()..];
            match c {
                '"' => return Ok(s),
                '\\' => {
                    let c = self
                        .src
                        .chars()
                        .next()
                        .ok_or_else(|| err("missing escape"))?;
                    self.src = &self.src[c.len_utf8()..];
                    s.push(match c {
                        '\\' | '/' | '"' => c,
                        'b' => '\x08',
                        'f' => '\x0c',
                        'r' => '\r',
                        't' => '\t',
                        'n' => '\n',
                        'u' => {
                            let first = self.hex()?;
                            let scalar = if (0xd800..=0xdbff).contains(&first) {
                                if !self.take("\\u") {
                                    return Err(err("missing low surrogate"));
                                }
                                let low = self.hex()?;
                                if !(0xdc00..=0xdfff).contains(&low) {
                                    return Err(err("invalid low surrogate"));
                                }
                                0x10000
                                    + ((u32::from(first) - 0xd800) << 10)
                                    + (u32::from(low) - 0xdc00)
                            } else {
                                u32::from(first)
                            };
                            char::from_u32(scalar).ok_or_else(|| err("invalid JSON scalar"))?
                        }
                        _ => return Err(err("invalid JSON escape")),
                    });
                }
                c if c < ' ' => return Err(err("unescaped control character")),
                c => s.push(c),
            }
        }
        Err(err("unterminated JSON string"))
    }
    fn value(&mut self, depth: u8) -> Result<Json, ModelError> {
        if depth > 32 {
            return Err(err("JSON nesting exceeds exchange schema"));
        }
        self.ws();
        if self.take("[") {
            let mut list = Vec::new();
            self.ws();
            if !self.take("]") {
                loop {
                    list.push(self.value(depth + 1)?);
                    self.ws();
                    if self.take("]") {
                        break;
                    }
                    if !self.take(",") {
                        return Err(err("expected array separator"));
                    }
                }
            }
            return Ok(Json::List(list));
        }
        if self.take("{") {
            let mut map = BTreeMap::new();
            self.ws();
            if !self.take("}") {
                loop {
                    self.ws();
                    let key = self.string()?;
                    self.ws();
                    if !self.take(":") {
                        return Err(err("expected object separator"));
                    }
                    let value = self.value(depth + 1)?;
                    if map.insert(key, value).is_some() {
                        return Err(err("duplicate JSON property"));
                    }
                    self.ws();
                    if self.take("}") {
                        break;
                    }
                    if !self.take(",") {
                        return Err(err("expected object member"));
                    }
                }
            }
            return Ok(Json::Map(map));
        }
        if self.src.starts_with('"') {
            return self.string().map(Json::Str);
        }
        for (token, value) in [
            ("true", Json::Bool(true)),
            ("false", Json::Bool(false)),
            ("null", Json::Null),
        ] {
            if self.take(token) {
                return Ok(value);
            }
        }
        let bytes = self.src.as_bytes();
        let mut i = usize::from(bytes.first() == Some(&b'-'));
        match bytes.get(i) {
            Some(b'0') => i += 1,
            Some(b'1'..=b'9') => {
                while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    i += 1
                }
            }
            _ => return Err(err("invalid JSON value")),
        }
        if bytes.get(i) == Some(&b'.') {
            i += 1;
            let start = i;
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            if i == start {
                return Err(err("missing decimal fraction"));
            }
        }
        if matches!(bytes.get(i), Some(b'e' | b'E')) {
            i += 1;
            if matches!(bytes.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            let start = i;
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            if i == start {
                return Err(err("missing exponent"));
            }
        }
        let n = self.src[..i]
            .parse::<f64>()
            .map_err(|_| err("invalid number"))?;
        if !n.is_finite() {
            return Err(err("nonfinite JSON number"));
        }
        self.src = &self.src[i..];
        Ok(Json::Number(n))
    }
}
