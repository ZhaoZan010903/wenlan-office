use super::{Expr, error};
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use std::io;
#[derive(Default)]
struct Node {
    name: String,
    text: String,
    children: Vec<Node>,
    value: Option<String>,
}
impl Node {
    fn new(e: &BytesStart<'_>) -> io::Result<Self> {
        let mut n = Self {
            name: e.local_name().as_ref().to_string(),
            ..Default::default()
        };
        for a in e.attributes() {
            let a = a.map_err(|e| error(&e.to_string()))?;
            if a.key.local_name().as_ref() == "val" {
                n.value = Some(
                    quick_xml::escape::unescape(&a.value)
                        .map_err(|e| error(&e.to_string()))?
                        .into_owned(),
                );
            }
        }
        Ok(n)
    }
    fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|c| c.name == name)
    }
    fn arg(&self, name: &str) -> io::Result<Box<Expr>> {
        Ok(Box::new(
            self.child(name)
                .ok_or_else(|| error(&format!("missing OMath {name}")))?
                .expr()?,
        ))
    }
    fn prop(&self, pr: &str, key: &str, default: &str) -> String {
        self.child(pr)
            .and_then(|p| p.child(key))
            .and_then(|k| k.value.clone())
            .unwrap_or_else(|| default.into())
    }
    fn expr(&self) -> io::Result<Expr> {
        Ok(match self.name.as_str() {
            "t" => Expr::Text(self.text.clone()),
            "f" => Expr::Fraction(self.arg("num")?, self.arg("den")?),
            "rad" => Expr::Root(
                self.arg("e")?,
                self.child("deg")
                    .filter(|n| !n.children.is_empty())
                    .map(|n| n.expr().map(Box::new))
                    .transpose()?,
            ),
            "sSub" | "sSup" | "sSubSup" | "limLow" | "limUpp" => Expr::Scripts {
                base: self.arg("e")?,
                lower: if matches!(self.name.as_str(), "sSub" | "sSubSup") {
                    Some(self.arg("sub")?)
                } else if self.name == "limLow" {
                    Some(self.arg("lim")?)
                } else {
                    None
                },
                upper: if matches!(self.name.as_str(), "sSup" | "sSubSup") {
                    Some(self.arg("sup")?)
                } else if self.name == "limUpp" {
                    Some(self.arg("lim")?)
                } else {
                    None
                },
                limits: self.name.starts_with("lim"),
            },
            "nary" => Expr::Row(vec![
                Expr::Scripts {
                    base: Box::new(Expr::Text(self.prop("naryPr", "chr", "∫"))),
                    lower: self
                        .child("sub")
                        .map(|c| c.expr().map(Box::new))
                        .transpose()?,
                    upper: self
                        .child("sup")
                        .map(|c| c.expr().map(Box::new))
                        .transpose()?,
                    limits: self.prop("naryPr", "limLoc", "undOvr") == "undOvr",
                },
                *self.arg("e")?,
            ]),
            "d" => Expr::Delimited(
                self.prop("dPr", "begChr", "("),
                self.arg("e")?,
                self.prop("dPr", "endChr", ")"),
            ),
            "m" | "eqArr" => {
                let rows = self
                    .children
                    .iter()
                    .filter(|c| matches!(c.name.as_str(), "mr" | "e"))
                    .map(|r| {
                        if r.name == "e" {
                            Ok(vec![r.expr()?])
                        } else {
                            r.children
                                .iter()
                                .filter(|e| e.name == "e")
                                .map(Node::expr)
                                .collect()
                        }
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                Expr::Matrix(rows)
            }
            "oMath" | "oMathPara" | "r" | "e" | "num" | "den" | "sub" | "sup" | "deg" | "lim" => {
                Expr::Row(
                    self.children
                        .iter()
                        .filter(|c| !c.name.ends_with("Pr"))
                        .map(Node::expr)
                        .collect::<io::Result<_>>()?,
                )
            }
            _ => return Err(error(&format!("unsupported OMath element {}", self.name))),
        })
    }
}
pub(super) fn parse(source: &str) -> io::Result<Expr> {
    if source.len() > 1024 * 1024 {
        return Err(error("OMath exceeds 1 MiB"));
    }
    let mut r = Reader::from_str(source);
    let mut stack = vec![Node::default()];
    loop {
        match r.read_event().map_err(|e| error(&e.to_string()))? {
            Event::Start(e) => {
                if stack.len() > 64 {
                    return Err(error("OMath nesting exceeds 64"));
                }
                stack.push(Node::new(&e)?);
            }
            Event::Empty(e) => stack
                .last_mut()
                .ok_or_else(|| error("missing math element"))?
                .children
                .push(Node::new(&e)?),
            Event::End(_) => {
                let n = stack.pop().ok_or_else(|| error("unexpected closing tag"))?;
                stack
                    .last_mut()
                    .ok_or_else(|| error("mismatched OMath root"))?
                    .children
                    .push(n);
            }
            Event::Text(t) => stack
                .last_mut()
                .ok_or_else(|| error("missing math element"))?
                .text
                .push_str(&t.xml10_content()),
            Event::GeneralRef(r) => {
                let reference = &*r;
                let entity = format!("&{reference};");
                stack
                    .last_mut()
                    .ok_or_else(|| error("missing math element"))?
                    .text
                    .push_str(
                        &quick_xml::escape::unescape(&entity).map_err(|e| error(&e.to_string()))?,
                    );
            }
            Event::DocType(_) => return Err(error("DTD in OMath")),
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1
        || stack[0].children.len() != 1
        || !matches!(stack[0].children[0].name.as_str(), "oMath" | "oMathPara")
    {
        return Err(error("expected a single complete OMath root"));
    }
    stack[0].children[0].expr()
}
