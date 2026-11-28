//! Read-only VBA project inspection. No macro or p-code execution takes place.
use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use std::{
    collections::BTreeSet,
    io::{self, Read, Seek, SeekFrom},
};

mod compression;
mod directory;
pub use compression::decompress;
pub(super) const PROJECT_LIMIT: u64 = 64 * 1024 * 1024;
const SOURCE_LIMIT: usize = 8 * 1024 * 1024;
fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum SourceState {
    Available,
    Protected,
    Unsupported,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Module {
    pub name: String,
    pub kind: String,
    pub source: Option<String>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Project {
    pub name: Option<String>,
    pub codepage: Option<u16>,
    pub state: SourceState,
    pub modules: Vec<Module>,
}

fn encoding(cp: u16) -> io::Result<&'static Encoding> {
    let label = match cp {
        65001 => return Ok(UTF_8),
        936 => "gbk".into(),
        54936 => "gb18030".into(),
        950 => "big5".into(),
        932 => "shift_jis".into(),
        949 => "euc-kr".into(),
        874 => "windows-874".into(),
        10000 => "macintosh".into(),
        _ => format!("windows-{cp}"),
    };
    Encoding::for_label(label.as_bytes()).ok_or_else(|| invalid("unsupported VBA code page"))
}
fn decode(bytes: &[u8], enc: &'static Encoding) -> io::Result<String> {
    enc.decode_without_bom_handling_and_without_replacement(bytes)
        .map(|s| s.into_owned())
        .ok_or_else(|| invalid("invalid text in VBA code page"))
}

// Recognize only the three documented public settings. Never attempt to decode
// a password, or read any module stream before all three public sentinels pass.
fn public_setting(manifest: &str, key: &str, expected: &[u8]) -> bool {
    let mut vals = manifest
        .lines()
        .filter_map(|s| s.trim_end_matches('\r').split_once('='))
        .filter(|(k, _)| *k == key);
    let Some((_, s)) = vals.next() else {
        return false;
    };
    let Some(s) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
        return false;
    };
    if vals.next().is_some()
        || s.len() > 28
        || s.len() % 2 != 0
        || !s.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return false;
    }
    let Ok(bytes) = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    if bytes.len() < 3 {
        return false;
    }
    let ignore = usize::from((bytes[0] & 6) >> 1);
    if bytes[0] ^ bytes[1] != 2 || bytes.len() != 3 + ignore + 4 + expected.len() {
        return false;
    }
    let (mut prev, mut older, mut last) = (bytes[0] ^ bytes[2], bytes[1], bytes[2]);
    let mut public = (expected.len() as u32)
        .to_le_bytes()
        .into_iter()
        .chain(expected.iter().copied());
    for (i, &b) in bytes[3..].iter().enumerate() {
        let value = b ^ older.wrapping_add(prev);
        (older, last, prev) = (last, b, value);
        if i >= ignore && public.next() != Some(value) {
            return false;
        }
    }
    true
}

fn declarations(s: &str) -> (Option<String>, Vec<Module>) {
    let mut title = None;
    let mut modules = Vec::new();
    for line in s.lines().take_while(|s| !s.starts_with('[')) {
        let Some((kind, value)) = line.trim_end_matches('\r').split_once('=') else {
            continue;
        };
        if kind == "Name" {
            title = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .map(str::to_owned);
        }
        if ["Module", "Document", "Class", "BaseClass"]
            .iter()
            .any(|k| kind.eq_ignore_ascii_case(k))
        {
            modules.push(Module {
                name: value.split("/&H").next().unwrap_or(value).to_owned(),
                kind: kind.to_owned(),
                source: None,
            });
        }
    }
    (title, modules)
}
fn stream<R: Read + Seek>(
    cfb: &mut cfb::CompoundFile<R>,
    path: &str,
    skip: u64,
    limit: usize,
) -> io::Result<Vec<u8>> {
    let mut src = cfb.open_stream(path)?;
    let len = src
        .len()
        .checked_sub(skip)
        .ok_or_else(|| invalid("invalid VBA MODULEOFFSET"))?;
    if len > limit as u64 {
        return Err(invalid("VBA stream exceeds limit"));
    }
    src.seek(SeekFrom::Start(skip))?;
    let mut bytes = Vec::new();
    src.take(len + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != len {
        return Err(invalid("truncated VBA stream"));
    }
    Ok(bytes)
}
impl Project {
    pub fn read<R: Read + Seek>(mut reader: R) -> io::Result<Self> {
        if reader.seek(SeekFrom::End(0))? > PROJECT_LIMIT {
            return Err(invalid("oversize CFB project"));
        }
        reader.rewind()?;
        let mut file = cfb::CompoundFile::open_strict(reader)?;
        let manifest = stream(&mut file, "/PROJECT", 0, 1024 * 1024)?;
        let text = WINDOWS_1252.decode_without_bom_handling(&manifest).0;
        let (name, modules) = declarations(&text);
        let mut result = Self {
            name,
            modules,
            codepage: None,
            state: SourceState::Protected,
        };
        if !public_setting(&text, "CMG", &[0, 0, 0, 0])
            || !public_setting(&text, "DPB", &[0])
            || !public_setting(&text, "GC", &[255])
        {
            return Ok(result);
        }
        result.state = SourceState::Unsupported;
        let Some((cp, descriptors)) = stream(&mut file, "/VBA/dir", 0, SOURCE_LIMIT)
            .and_then(|data| decompress(&data, SOURCE_LIMIT))
            .and_then(|data| directory::modules(&data))
            .ok()
        else {
            return Ok(result);
        };
        let enc = encoding(cp)?;
        let (name, metadata) = declarations(&decode(&manifest, enc)?);
        let mut names = BTreeSet::new();
        let mut streams = BTreeSet::new();
        let mut modules = Vec::new();
        let mut remaining = PROJECT_LIMIT as usize;
        for desc in descriptors {
            if !names.insert(desc.name.to_lowercase())
                || !streams.insert(desc.stream.to_lowercase())
            {
                return Err(invalid("duplicate VBA module"));
            }
            let data = stream(
                &mut file,
                &format!("/VBA/{}", desc.stream),
                u64::from(desc.offset),
                SOURCE_LIMIT,
            )?;
            let bytes = decompress(&data, remaining.min(SOURCE_LIMIT))?;
            let source = decode(&bytes, enc)?;
            remaining = remaining
                .checked_sub(source.len().max(bytes.len()))
                .ok_or_else(|| invalid("VBA project expansion limit"))?;
            let kind = metadata
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(&desc.name))
                .map(|m| m.kind.to_owned())
                .unwrap_or(desc.kind);
            modules.push(Module {
                name: desc.name,
                kind,
                source: Some(source),
            });
        }
        if metadata
            .iter()
            .any(|m| !names.contains(&m.name.to_lowercase()))
        {
            return Err(invalid("manifest refers to a missing VBA module"));
        }
        Ok(Self {
            name,
            codepage: Some(cp),
            state: SourceState::Available,
            modules,
        })
    }
    pub fn source(&self, name: &str) -> io::Result<&str> {
        if self.state != SourceState::Available {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "VBA source is unavailable",
            ));
        }
        self.modules
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
            .and_then(|m| m.source.as_deref())
            .ok_or_else(|| invalid("unknown VBA module"))
    }
}
