use super::invalid;
use std::io;

pub(super) fn part_name(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.len() > 4096
        || name.contains(['\\', '?', '#', ':'])
        || name.chars().any(char::is_control)
        || name
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == ".." || c.ends_with('.'))
    {
        return Err(invalid(format!("invalid OPC part name: {name}")));
    }
    let bytes = name.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|s| std::str::from_utf8(s).ok())
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .ok_or_else(|| invalid("invalid URI escape"))?;
            if hex.is_ascii_control()
                || hex.is_ascii_alphanumeric()
                || matches!(hex, b'/' | b'\\' | b'.' | b'%' | b':' | b'-' | b'_' | b'~')
            {
                return Err(invalid("ambiguous escaped part path"));
            }
        }
    }
    Ok(())
}
pub(super) fn resolve(source: &str, target: &str) -> io::Result<String> {
    let path = target.split('#').next().unwrap_or_default();
    if path.is_empty() && !source.is_empty() {
        return Ok(source.to_owned());
    }
    if path.starts_with("//") {
        return Err(invalid("network path on internal relationship"));
    }
    let mut chunks: Vec<&str> = if path.starts_with('/') {
        vec![]
    } else {
        source
            .rsplit_once('/')
            .map(|(dir, _)| dir.split('/').collect())
            .unwrap_or_default()
    };
    for c in path.trim_start_matches('/').split('/') {
        match c {
            "." => (),
            ".." => {
                chunks
                    .pop()
                    .ok_or_else(|| invalid("relationship escapes package"))?;
            }
            "" => return Err(invalid("empty relationship path segment")),
            _ => chunks.push(c),
        }
    }
    let name = chunks.join("/");
    part_name(&name)?;
    Ok(name)
}
pub(super) fn relative(source: &str, target: &str) -> String {
    let from: Vec<_> = source
        .rsplit_once('/')
        .map(|(d, _)| d.split('/').collect())
        .unwrap_or_default();
    let to: Vec<_> = target.split('/').collect();
    let n = from
        .iter()
        .zip(to.iter().take(to.len() - 1))
        .take_while(|(a, b)| a == b)
        .count();
    format!("{}{}", "../".repeat(from.len() - n), to[n..].join("/"))
}
pub(super) fn rel_name(source: &str) -> String {
    if source.is_empty() {
        return "_rels/.rels".to_string();
    }
    match source.rsplit_once('/') {
        Some((dir, n)) => format!("{dir}/_rels/{n}.rels"),
        None => format!("_rels/{source}.rels"),
    }
}
pub(super) fn rel_source(name: &str) -> Option<String> {
    if name == "_rels/.rels" {
        return Some(String::new());
    }
    let stem = name.strip_suffix(".rels")?;
    if let Some(s) = stem.strip_prefix("_rels/").filter(|s| !s.contains('/')) {
        return Some(s.into());
    }
    let (dir, file) = stem.rsplit_once("/_rels/")?;
    (!file.contains('/')).then(|| format!("{dir}/{file}"))
}
