use std::borrow::Cow;
use std::io::{Read, Seek, SeekFrom};

use super::{Error, Result, TextEncoding};
use TextEncoding::{Gb18030, Gbk, Utf8, Utf16Be, Utf16Le};

#[derive(Clone, Debug)]
pub struct Detection {
    pub candidates: Vec<TextEncoding>,
    pub bom: bool,
    pub heuristic: &'static str,
}

/// Bounded, read-only input for switching preview encodings before creating a draft.
pub struct EncodingPreview {
    pub detection: Detection,
    bytes: Vec<u8>,
    eof: bool,
}
impl EncodingPreview {
    pub fn read(source: &mut (impl Read + Seek)) -> Result<Self> {
        let position = source.stream_position()?;
        let result = (|| {
            let size = source.seek(SeekFrom::End(0))?;
            source.rewind()?;
            let mut bytes = vec![0; size.min(65_536) as usize];
            source.read_exact(&mut bytes)?;
            Ok(Self {
                detection: detect(&bytes),
                eof: bytes.len() as u64 == size,
                bytes,
            })
        })();
        source.seek(SeekFrom::Start(position))?;
        result
    }
    pub fn text(&self, choice: TextEncoding) -> Result<String> {
        let signed = signature(&self.bytes);
        let encoding = signed.unwrap_or(choice);
        let start = signed.map_or(0, |enc| bom(enc).len());
        let bytes = &self.bytes[start..];
        let n = complete(bytes, encoding, self.eof)?;
        Ok(decode(&bytes[..n], encoding)?.into_owned())
    }
}

fn signature(bytes: &[u8]) -> Option<TextEncoding> {
    [Utf8, Utf16Be, Utf16Le]
        .into_iter()
        .find(|&enc| bytes.starts_with(bom(enc)))
}

pub(super) fn bom(enc: TextEncoding) -> &'static [u8] {
    match enc {
        Utf8 => b"\xef\xbb\xbf",
        Utf16Be => b"\xfe\xff",
        Utf16Le => b"\xff\xfe",
        _ => &[],
    }
}

/// Detection never silently resolves the overlapping GBK/GB18030 repertoire.
pub fn detect(sample: &[u8]) -> Detection {
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(sample, true);
    let heuristic = detector.guess(None, true).name();
    if let Some(enc) = signature(sample) {
        return Detection {
            candidates: vec![enc],
            bom: true,
            heuristic,
        };
    }
    let valid = |enc| {
        complete(sample, enc, false)
            .and_then(|n| decode(&sample[..n], enc))
            .is_ok()
    };
    let mut candidates = Vec::new();
    let pairs = sample.len() / 2;
    if pairs > 0 {
        for (enc, at) in [(Utf16Le, 1), (Utf16Be, 0)] {
            if sample
                .chunks_exact(2)
                .filter(|p| p[at] == 0 && p[1 - at] != 0)
                .count()
                * 2
                > pairs
                && valid(enc)
            {
                candidates.push(enc);
            }
        }
    }
    if candidates.is_empty() {
        if valid(Utf8) {
            candidates.push(Utf8);
        } else {
            if valid(Gbk) {
                candidates.push(Gbk);
            }
            if valid(Gb18030) {
                candidates.push(Gb18030);
            }
        }
    }
    Detection {
        candidates,
        bom: false,
        heuristic,
    }
}

// Return a complete scalar-aligned prefix. On interior boundaries carry a trailing CR
// along with any incomplete code unit so a CRLF always belongs to one source piece.
pub(super) fn complete(bytes: &[u8], enc: TextEncoding, eof: bool) -> Result<usize> {
    let mut n = bytes.len();
    match enc {
        Utf8 => {
            if let Err(e) = std::str::from_utf8(bytes) {
                if e.error_len().is_some() || eof {
                    return Err(Error::InvalidEncoding(enc));
                }
                n = e.valid_up_to();
            }
        }
        Utf16Le | Utf16Be => {
            n &= !1;
            if n >= 2 && (0xd800..=0xdbff).contains(&word(&bytes[n - 2..n], enc)) {
                n -= 2;
            }
        }
        Gbk | Gb18030 => {
            let mut i = 0;
            while i < n {
                let b = bytes[i];
                if b < 0x81 {
                    i += 1;
                    continue;
                }
                if b > 0xfe {
                    return Err(Error::InvalidEncoding(enc));
                }
                if i + 1 == n {
                    break;
                }
                let trail = bytes[i + 1];
                let width = if enc == Gb18030 && trail.is_ascii_digit() {
                    4
                } else {
                    2
                };
                if i + width > n {
                    break;
                }
                if (width == 2 && (!(0x40..=0xfe).contains(&trail) || trail == 0x7f))
                    || (width == 4
                        && (!(0x81..=0xfe).contains(&bytes[i + 2])
                            || !bytes[i + 3].is_ascii_digit()))
                {
                    return Err(Error::InvalidEncoding(enc));
                }
                i += width;
            }
            n = i;
        }
    }
    if eof {
        if n != bytes.len() {
            return Err(Error::InvalidEncoding(enc));
        }
    } else if matches!(enc, Utf16Le | Utf16Be) {
        if n >= 2 && word(&bytes[n - 2..n], enc) == 13 {
            n -= 2;
        }
    } else if n > 0 && bytes[n - 1] == 13 {
        n -= 1;
    }
    Ok(n)
}
pub(super) fn word(b: &[u8], enc: TextEncoding) -> u16 {
    if enc == Utf16Be {
        u16::from_be_bytes([b[0], b[1]])
    } else {
        u16::from_le_bytes([b[0], b[1]])
    }
}
pub(super) fn decode(bytes: &[u8], enc: TextEncoding) -> Result<Cow<'_, str>> {
    match enc {
        Utf8 => std::str::from_utf8(bytes)
            .map(Cow::Borrowed)
            .map_err(|_| Error::InvalidEncoding(enc)),
        Utf16Le | Utf16Be => {
            if bytes.len() % 2 != 0 {
                return Err(Error::InvalidEncoding(enc));
            }
            char::decode_utf16(bytes.chunks_exact(2).map(|b| word(b, enc)))
                .collect::<std::result::Result<String, _>>()
                .map(Cow::Owned)
                .map_err(|_| Error::InvalidEncoding(enc))
        }
        Gbk | Gb18030 => if enc == Gbk {
            encoding_rs::GBK
        } else {
            encoding_rs::GB18030
        }
        .decode_without_bom_handling_and_without_replacement(bytes)
        .ok_or(Error::InvalidEncoding(enc)),
    }
}
pub(super) fn encode(s: &str, enc: TextEncoding) -> Result<Cow<'_, [u8]>> {
    match enc {
        Utf8 => Ok(Cow::Borrowed(s.as_bytes())),
        Utf16Le | Utf16Be => Ok(Cow::Owned(
            s.encode_utf16()
                .flat_map(|u| {
                    if enc == Utf16Be {
                        u.to_be_bytes()
                    } else {
                        u.to_le_bytes()
                    }
                })
                .collect(),
        )),
        Gbk | Gb18030 => {
            let codec = if enc == Gbk {
                encoding_rs::GBK
            } else {
                encoding_rs::GB18030
            };
            let (bytes, _, errors) = codec.encode(s);
            if errors || decode(&bytes, enc)?.as_ref() != s {
                for c in s.chars() {
                    let mut tmp = [0; 4];
                    let one = c.encode_utf8(&mut tmp);
                    let (b, _, e) = codec.encode(one);
                    if e || decode(&b, enc)?.as_ref() != one {
                        return Err(Error::Unencodable(enc, c));
                    }
                }
                return Err(Error::InvalidEncoding(enc));
            }
            Ok(bytes)
        }
    }
}
