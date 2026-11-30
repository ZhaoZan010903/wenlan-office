//! Wave 3 PDF toolkit extensions: diagonal translucent text watermarks (ASCII & CJK)
//! and PDF 1.6+ AES-128 (V4/R4) password encryption.
use crate::{Limits, PdfDocument, cancelled, invalid, preflight};
use lopdf::{
    Dictionary, Document, EncryptionState, EncryptionVersion, LoadOptions, Object, ObjectId,
    Permissions, Stream, StringFormat, dictionary,
    encryption::crypt_filters::{Aes128CryptFilter, CryptFilter},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    io::{self, Read, Seek, SeekFrom},
    sync::{Arc, atomic::AtomicBool},
};
use wenlan_model::drawing::Rgba;

/// Configuration for injecting a diagonal semi-transparent text watermark on every PDF page.
#[derive(Clone, Debug, PartialEq)]
pub struct WatermarkOptions {
    pub text: String,
    pub font_size: f64,
    pub opacity: f64,
    pub angle_deg: f64,
    pub color: Rgba,
}

impl Default for WatermarkOptions {
    fn default() -> Self {
        Self {
            text: "CONFIDENTIAL".to_owned(),
            font_size: 48.0,
            opacity: 0.22,
            angle_deg: 45.0,
            color: Rgba::rgb(100, 116, 139),
        }
    }
}

impl PdfDocument {
    /// Produce a new PDF byte buffer with a diagonal translucent text watermark drawn on every page.
    /// Keeps `&self` immutable; signed documents are rejected to protect digital signature integrity.
    pub fn apply_text_watermark(
        &self,
        opts: &WatermarkOptions,
        cancel: &AtomicBool,
    ) -> io::Result<Vec<u8>> {
        cancelled(cancel)?;
        if self.is_signed() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "signed PDF cannot be watermarked in place",
            ));
        }
        let text = opts.text.trim();
        if text.is_empty() || text.chars().count() > 256 {
            return Err(invalid("watermark text must be 1..=256 characters"));
        }
        if !opts.font_size.is_finite() || !(6.0..=300.0).contains(&opts.font_size) {
            return Err(invalid("watermark font_size must be within 6..=300 pt"));
        }
        if !opts.opacity.is_finite() || !(0.02..=1.0).contains(&opts.opacity) {
            return Err(invalid("watermark opacity must be within 0.02..=1.0"));
        }
        if !opts.angle_deg.is_finite() {
            return Err(invalid("watermark angle must be finite"));
        }

        let mut doc = self.parsed.clone();
        doc.encryption_state = None;
        doc.trailer.remove(b"Encrypt");

        let gs_id = doc.add_object(dictionary! {
            "Type" => "ExtGState",
            "ca" => opts.opacity as f32,
            "CA" => opts.opacity as f32,
        });

        let use_ascii = text.is_ascii();
        let font_id = if use_ascii {
            doc.add_object(dictionary! {
                "Type" => "Font",
                "Subtype" => "Type1",
                "BaseFont" => "Helvetica-Bold",
                "Encoding" => "WinAnsiEncoding",
            })
        } else {
            let descriptor_id = doc.add_object(dictionary! {
                "Type" => "FontDescriptor",
                "FontName" => "STSong-Light",
                "Flags" => 4,
                "FontBBox" => vec![0.into(), (-200).into(), 1000.into(), 900.into()],
                "ItalicAngle" => 0,
                "Ascent" => 880,
                "Descent" => -120,
                "CapHeight" => 750,
                "StemV" => 80,
            });
            let cid_font_id = doc.add_object(dictionary! {
                "Type" => "Font",
                "Subtype" => "CIDFontType0",
                "BaseFont" => "STSong-Light",
                "CIDSystemInfo" => dictionary! {
                    "Registry" => Object::string_literal("Adobe"),
                    "Ordering" => Object::string_literal("GB1"),
                    "Supplement" => 4,
                },
                "FontDescriptor" => descriptor_id,
                "DW" => 1000,
            });
            doc.add_object(dictionary! {
                "Type" => "Font",
                "Subtype" => "Type0",
                "BaseFont" => "STSong-Light-UniGB-UTF16-H",
                "Encoding" => "UniGB-UTF16-H",
                "DescendantFonts" => vec![Object::Reference(cid_font_id)],
            })
        };

        let save_id = doc.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
        let r = f64::from(opts.color.r) / 255.0;
        let g = f64::from(opts.color.g) / 255.0;
        let b = f64::from(opts.color.b) / 255.0;
        let rad = opts.angle_deg.to_radians();
        let (sin, cos) = rad.sin_cos();

        let char_units: f64 = text
            .chars()
            .map(|c| if c.is_ascii() { 0.58 } else { 1.0 })
            .sum();
        let approx_w = char_units * opts.font_size;
        let approx_h = opts.font_size * 0.72;
        let encoded_text = if use_ascii {
            encode_pdf_literal(text)
        } else {
            encode_utf16be_hex(text)
        };

        for info in &self.pages {
            cancelled(cancel)?;
            let box_rect = info.geometry.crop;
            let cx = box_rect.x + box_rect.width * 0.5;
            let cy = box_rect.y + box_rect.height * 0.5;
            let tx = cx - cos * (approx_w * 0.5) + sin * (approx_h * 0.5);
            let ty = cy - sin * (approx_w * 0.5) - cos * (approx_h * 0.5);

            let mut ops = String::with_capacity(256);
            let _ = writeln!(ops, "Q\nq");
            let _ = writeln!(ops, "/WlWmGS1 gs");
            let _ = writeln!(ops, "{r:.4} {g:.4} {b:.4} rg");
            let _ = writeln!(ops, "BT");
            let _ = writeln!(ops, "/WlWmF1 {:.2} Tf", opts.font_size);
            let _ = writeln!(
                ops,
                "{cos:.6} {sin:.6} {:.6} {cos:.6} {tx:.2} {ty:.2} Tm",
                -sin
            );
            let _ = writeln!(ops, "{encoded_text} Tj");
            let _ = writeln!(ops, "ET\nQ");

            let wm_stream_id = doc.add_object(Stream::new(Dictionary::new(), ops.into_bytes()));
            inject_page_watermark(&mut doc, info.object, font_id, gs_id, save_id, wm_stream_id)?;
        }

        let mut out = Vec::new();
        doc.save_to(&mut out).map_err(invalid)?;
        if out.len() > self.limits.max_input_bytes {
            return Err(invalid("watermarked PDF exceeds output byte budget"));
        }
        preflight::envelope(&out, &self.limits, cancel)?;
        Ok(out)
    }

    /// Encrypt an unencrypted PDF stream with PDF 1.6+ AES-128 (V4/R4) password protection.
    /// Returns standalone encrypted PDF bytes unlockable via `PdfDocument::open_with_password`.
    pub fn encrypt_bytes(
        mut source: impl Read + Seek,
        user_password: &str,
        owner_password: &str,
        limits: Limits,
        cancel: &AtomicBool,
    ) -> io::Result<Vec<u8>> {
        cancelled(cancel)?;
        if user_password.is_empty() && owner_password.is_empty() {
            return Err(invalid(
                "encryption requires a non-empty user or owner password",
            ));
        }
        let length = source.seek(SeekFrom::End(0))?;
        if length > limits.max_input_bytes as u64 {
            return Err(invalid("PDF input exceeds byte budget"));
        }
        source.rewind()?;
        let mut buf = Vec::new();
        buf.try_reserve_exact(length as usize)
            .map_err(io::Error::other)?;
        source.read_to_end(&mut buf)?;
        preflight::envelope(&buf, &limits, cancel)?;

        let mut doc = Document::load_mem_with_options(
            &buf,
            LoadOptions {
                strict: true,
                max_decompressed_size: Some(limits.max_decoded_bytes),
                ..Default::default()
            },
        )
        .map_err(invalid)?;
        if doc.is_encrypted() {
            return Err(invalid("PDF is already encrypted"));
        }

        // AES-128 V4/R4 requires PDF 1.6+ and a trailer /ID pair.
        if doc.version.as_str() < "1.6" {
            doc.version = "1.7".to_owned();
        }
        let has_id = doc
            .trailer
            .get(b"ID")
            .and_then(Object::as_array)
            .is_ok_and(|arr| !arr.is_empty());
        if !has_id {
            let digest = Sha256::digest(&buf);
            let id_bytes = digest[..16].to_vec();
            doc.trailer.set(
                "ID",
                Object::Array(vec![
                    Object::String(id_bytes.clone(), StringFormat::Hexadecimal),
                    Object::String(id_bytes, StringFormat::Hexadecimal),
                ]),
            );
        }

        let effective_owner = if owner_password.is_empty() {
            user_password
        } else {
            owner_password
        };
        let mut crypt_filters: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
        crypt_filters.insert(b"StdCF".to_vec(), Arc::new(Aes128CryptFilter));

        let state = EncryptionState::try_from(EncryptionVersion::V4 {
            document: &doc,
            encrypt_metadata: true,
            crypt_filters,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: effective_owner,
            user_password,
            permissions: Permissions::all(),
        })
        .map_err(invalid)?;

        doc.encrypt(&state).map_err(invalid)?;

        let mut out = Vec::new();
        doc.save_to(&mut out).map_err(invalid)?;
        if out.len() > limits.max_input_bytes {
            return Err(invalid("encrypted PDF exceeds output byte budget"));
        }
        Ok(out)
    }
}

fn inject_page_watermark(
    doc: &mut Document,
    page_id: ObjectId,
    font_id: ObjectId,
    gs_id: ObjectId,
    save_id: ObjectId,
    wm_stream_id: ObjectId,
) -> io::Result<()> {
    // Resolve /Resources (handling inline, indirect, or inherited /Resources safely).
    let mut resources = resolve_page_resources(doc, page_id)?;
    let mut fonts = resolve_subdict(doc, &resources, b"Font")?;
    fonts.set("WlWmF1", Object::Reference(font_id));
    resources.set("Font", Object::Dictionary(fonts));

    let mut ext_gs = resolve_subdict(doc, &resources, b"ExtGState")?;
    ext_gs.set("WlWmGS1", Object::Reference(gs_id));
    resources.set("ExtGState", Object::Dictionary(ext_gs));

    // Resolve existing /Contents list before mutating page dictionary.
    let existing_contents: Vec<Object> = {
        let page = doc.get_dictionary(page_id).map_err(invalid)?;
        match page.get(b"Contents") {
            Ok(Object::Reference(id)) => {
                if let Ok(Object::Array(arr)) = doc.get_object(*id) {
                    arr.clone()
                } else {
                    vec![Object::Reference(*id)]
                }
            }
            Ok(Object::Array(arr)) => arr.clone(),
            _ => Vec::new(),
        }
    };

    let mut new_contents = Vec::with_capacity(existing_contents.len() + 2);
    new_contents.push(Object::Reference(save_id));
    new_contents.extend(existing_contents);
    new_contents.push(Object::Reference(wm_stream_id));

    let page = doc.get_dictionary_mut(page_id).map_err(invalid)?;
    page.set("Resources", Object::Dictionary(resources));
    page.set("Contents", Object::Array(new_contents));
    Ok(())
}

fn resolve_page_resources(doc: &Document, page_id: ObjectId) -> io::Result<Dictionary> {
    let mut cur = Some(page_id);
    let mut depth = 0usize;
    while let Some(id) = cur {
        depth += 1;
        if depth > 64 {
            return Err(invalid("page tree cycle while resolving resources"));
        }
        let dict = doc.get_dictionary(id).map_err(invalid)?;
        if let Ok(res_obj) = dict.get(b"Resources") {
            let resolved = doc
                .dereference(res_obj)
                .and_then(|(_, o)| o.as_dict())
                .map_err(invalid)?;
            return Ok(resolved.clone());
        }
        cur = dict.get(b"Parent").ok().and_then(|o| o.as_reference().ok());
    }
    Ok(Dictionary::new())
}

fn resolve_subdict(doc: &Document, parent: &Dictionary, key: &[u8]) -> io::Result<Dictionary> {
    let Ok(obj) = parent.get(key) else {
        return Ok(Dictionary::new());
    };
    let resolved = doc
        .dereference(obj)
        .and_then(|(_, o)| o.as_dict())
        .map_err(invalid)?;
    Ok(resolved.clone())
}

fn encode_pdf_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 4);
    out.push('(');
    for ch in text.chars() {
        match ch {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(ch);
            }
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push(')');
    out
}

fn encode_utf16be_hex(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 4 + 2);
    out.push('<');
    for unit in text.encode_utf16() {
        let _ = write!(out, "{unit:04X}");
    }
    out.push('>');
    out
}
