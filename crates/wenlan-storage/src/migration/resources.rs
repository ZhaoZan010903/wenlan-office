use super::{
    model::{IdMap, array, required, text},
    replay::Legacy,
    snapshot::valid_sha,
};
use crate::files::FileCenter;
use anyhow::{Context, Result, bail, ensure};
use base64::{engine::general_purpose::STANDARD, read::DecoderReader};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    path::Path,
};
use wenlan_model::id::{AssetId, DocumentId, FileId};

fn sha(raw: &str) -> Result<[u8; 32]> {
    ensure!(valid_sha(raw), "invalid legacy SHA-256");
    Ok(hex::decode(raw)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid digest length"))?)
}

pub(super) fn format_draft(
    tx: &Transaction<'_>,
    page: &Value,
    id: [u8; 16],
    scope: &str,
    ids: &mut IdMap,
) -> Result<()> {
    let c = &page["content"];
    match text(page, "kind") {
        "spreadsheet" => super::sheet_extras::project(tx, c, id, scope, ids)?,
        "word" => {
            if let Some(properties) = c.as_object() {
                for (key, value) in properties.iter().filter(|(key, _)| key.as_str() != "doc") {
                    let item = ids.get("word-property", scope, key).to_be_bytes();
                    tx.execute(
                        "INSERT INTO entities VALUES(?,?,'word_property')",
                        params![item, id],
                    )?;
                    tx.execute(
                        "INSERT INTO doc_items(item_id,doc_id,kind,payload) VALUES(?,?,?,?)",
                        params![item, id, key, serde_json::to_vec(value)?],
                    )?;
                }
            }
        }
        "txt" => {
            let encoding = c["encoding"].as_str().unwrap_or("utf-8");
            ensure!(
                matches!(
                    encoding,
                    "utf-8" | "utf-16le" | "utf-16be" | "gbk" | "gb18030"
                ),
                "unknown TXT encoding"
            );
            let eol = c["eol"].as_str().unwrap_or("w");
            let lines = c["lineMap"].as_str();
            ensure!(
                matches!(eol, "w" | "r" | "n"),
                "invalid default TXT separator"
            );
            if let Some(lines) = lines {
                ensure!(
                    lines.bytes().all(|b| matches!(b, b'w' | b'r' | b'n'))
                        && lines.len() == text(c, "text").bytes().filter(|b| *b == b'\n').count(),
                    "TXT separator count mismatch"
                );
            }
            tx.execute(
                "INSERT INTO text_file_formats VALUES(?,?,?,?,?)",
                params![
                    id,
                    encoding,
                    c["bom"].as_bool().unwrap_or(false),
                    eol,
                    lines
                ],
            )?;
        }
        "pdf" => {
            let source = page["disk"]["revision"]
                .as_str()
                .filter(|s| valid_sha(s))
                .map(sha)
                .transpose()?;
            for (i, p) in array(c, "pdfPages")?.iter().enumerate() {
                let src = p["source"]
                    .as_u64()
                    .filter(|v| *v > 0)
                    .context("invalid PDF page index")?;
                let page_id = ids.get("pdf-page", scope, &src.to_string()).to_be_bytes();
                let rotation = p["rotation"].as_i64().unwrap_or(0);
                ensure!(
                    matches!(rotation, 0 | 90 | 180 | 270),
                    "invalid PDF rotation"
                );
                tx.execute(
                    "INSERT INTO entities VALUES(?,?,'pdf_page')",
                    params![page_id, id],
                )?;
                tx.execute("INSERT INTO pdf_pages(page_id,doc_id,source_sha256,source_index,order_key,rotation) VALUES(?,?,?,?,?,?)",params![page_id,id,source,src-1,i as i64,rotation])?;
                for (key, kind) in [("notes", "note"), ("highlights", "highlight")] {
                    for a in array(p, key)? {
                        let aid = ids
                            .get("annotation", scope, required(a, "id")?)
                            .to_be_bytes();
                        match kind {
                            "note" => ensure!(
                                a["x"].as_f64().is_some() && a["y"].as_f64().is_some(),
                                "invalid note geometry"
                            ),
                            _ => ensure!(
                                a["quads"].as_array().is_some_and(|qs| !qs.is_empty()
                                    && qs
                                        .iter()
                                        .all(|q| q.as_array().is_some_and(|q| q.len() == 8
                                            && q.iter().all(|n| n.as_f64().is_some())))),
                                "invalid highlight geometry"
                            ),
                        }
                        tx.execute(
                            "INSERT INTO entities VALUES(?,?,'pdf_annotation')",
                            params![aid, id],
                        )?;
                        tx.execute(
                            "INSERT INTO pdf_annotations VALUES(?,?,?,?,?,?)",
                            params![
                                aid,
                                id,
                                page_id,
                                kind,
                                serde_json::to_vec(a)?,
                                text(a, "text")
                            ],
                        )?;
                    }
                }
            }
        }
        _ => (),
    }
    Ok(())
}

fn options(
    format: wenlan_model::files::FileFormat,
    page: &Value,
) -> Result<wenlan_model::files::FormatDetails> {
    use wenlan_model::files::{
        CsvFormat, FileClass, FileFormat, FormatDetails, LineEnding, PdfInfo, PresentationInfo,
        TextEncoding, TextFormat, WordInfo, WorkbookInfo,
    };
    let c = &page["content"];
    let text_format = || -> Result<TextFormat> {
        let txt = format == FileFormat::Txt;
        let input = if txt {
            text(c, "text")
        } else {
            text(page, "markdown")
        };
        let preferred_ending = match c["eol"].as_str() {
            Some("r") => LineEnding::Cr,
            Some("w") => LineEnding::CrLf,
            Some("n") => LineEnding::Lf,
            _ if input.contains("\r\n") => LineEnding::CrLf,
            _ if input.contains('\r') => LineEnding::Cr,
            _ => LineEnding::Lf,
        };
        let encoding = match c["encoding"].as_str().unwrap_or("utf-8") {
            "utf-8" => TextEncoding::Utf8,
            "utf-16le" => TextEncoding::Utf16Le,
            "utf-16be" => TextEncoding::Utf16Be,
            "gbk" => TextEncoding::Gbk,
            "gb18030" => TextEncoding::Gb18030,
            _ => bail!("invalid text encoding"),
        };
        Ok(TextFormat {
            encoding,
            bom: c["bom"].as_bool().unwrap_or(false),
            preferred_ending,
            mixed_endings: c["lineMap"].as_str().is_some_and(|m| !m.is_empty()),
            trailing_newline: input.ends_with(['\r', '\n']),
        })
    };
    Ok(match format.class() {
        FileClass::Word => FormatDetails::Word(WordInfo {
            sections: None,
            tracks_revisions: c["trackChanges"] == true,
        }),
        FileClass::Spreadsheet if format == FileFormat::Csv => FormatDetails::Csv(CsvFormat {
            text: text_format()?,
            delimiter: b',',
        }),
        FileClass::Spreadsheet => FormatDetails::Workbook(WorkbookInfo {
            sheets: c["sheets"]
                .as_array()
                .map(Vec::len)
                .map(u32::try_from)
                .transpose()?,
            contains_vba: !c["preserved"]["project"].is_null(),
            preserve_package: format == FileFormat::Xlsm || !c["preserved"].is_null(),
        }),
        FileClass::Presentation => FormatDetails::Presentation(PresentationInfo {
            slides: c["slides"]
                .as_array()
                .map(Vec::len)
                .map(u32::try_from)
                .transpose()?,
            masters: c["masters"]
                .as_array()
                .map(Vec::len)
                .map(u32::try_from)
                .transpose()?,
        }),
        FileClass::Pdf => FormatDetails::Pdf(PdfInfo {
            pages: c["pdfPages"]
                .as_array()
                .map(Vec::len)
                .map(u32::try_from)
                .transpose()?,
            encrypted: false,
        }),
        FileClass::Markdown => FormatDetails::Markdown(text_format()?),
        FileClass::Text => FormatDetails::Text(text_format()?),
    })
}

pub(super) fn import(
    src: &Path,
    stage: &Path,
    db: &Connection,
    data: &Legacy,
    library: Option<&Value>,
    ids: &mut IdMap,
) -> Result<()> {
    let files = FileCenter::open(stage, db)?;
    let mut registered = BTreeSet::new();
    let mut bindings = BTreeMap::new();
    let rev = data.metadata["revision"]
        .as_u64()
        .context("legacy revision missing")?;
    for p in &data.pages {
        let d = &p["disk"];
        if !d.is_null() {
            let key = required(d, "id")?;
            let revision = required(d, "revision")?;
            if valid_sha(revision) {
                bindings.entry(key).or_insert(sha(revision)?);
            }
        }
    }
    if let Some(lib) = library {
        ensure!(lib["version"] == 1, "unsupported file-library.json version");
        ensure!(lib["files"].is_array(), "invalid legacy file list");
        if let Some(root) = lib["root"].as_str() {
            files.import_root(Path::new(root))?;
        }
        let rows = array(lib, "files")?;
        for (i, f) in rows.iter().enumerate() {
            let key = required(f, "id")?;
            ensure!(
                registered.insert(key.to_owned()),
                "duplicate legacy file ID"
            );
            let id = FileId::from_u128(ids.get("file", "", key))?;
            files.import_file(
                id,
                Path::new(required(f, "path")?),
                i64::try_from(rows.len() - i)?,
                bindings.get(key).copied(),
            )?;
        }
    }
    for p in &data.pages {
        let doc = DocumentId::from_u128(ids.get("page", "", required(p, "id")?))?;
        let scope = doc.to_string();
        let d = &p["disk"];
        if !d.is_null() {
            let k = required(d, "id")?;
            let fid = FileId::from_u128(ids.get("file", "", k))?;
            // Older business validators also accepted opaque file revision tokens.
            // Retain the token in provenance; it cannot authorize overwriting a file.
            let raw_revision = required(d, "revision")?;
            let digest = valid_sha(raw_revision)
                .then(|| sha(raw_revision))
                .transpose()?;
            let dirty = d["dirty"].as_bool().context("invalid disk dirty flag")?;
            let ack = d["closeAcknowledged"].as_bool().unwrap_or(false);
            let ext = required(d, "extension")?;
            ensure!(
                wenlan_model::files::FileFormat::from_extension(ext).is_some(),
                "unknown binding format"
            );
            required(d, "name")?;
            if registered.contains(k) {
                files.import_binding(fid, doc, rev, rev, digest, dirty, ack)?;
                let format = wenlan_model::files::FileFormat::from_extension(ext)
                    .context("unknown binding format")?;
                files.set_format_options(fid, doc, options(format, p)?)?;
            } else {
                // An old index may have evicted an entry still referenced by a draft. Never invent a writable path.
                db.execute(
                    "INSERT INTO legacy_unlocated_files VALUES(?,?,?,?,?,?)",
                    params![
                        doc.to_bytes(),
                        fid.to_bytes(),
                        d.to_string(),
                        digest,
                        dirty,
                        ack
                    ],
                )?;
            }
        }
        let base = &p["content"]["preserved"]["base"];
        if !base.is_null() {
            let key = required(base, "id")?;
            let parsed = uuid::Uuid::parse_str(key)?;
            let digest = sha(required(base, "revision")?)?;
            let file = FileId::from_u128(ids.get("file", "", key))?;
            let name = format!("{parsed}-{}.base", hex::encode(digest));
            let path = src.join("workbook-sources").join(name);
            let available = registered.contains(key) && path.try_exists()?;
            if available {
                files.pin_imported_base(file, digest, File::open(path)?)?;
                files.attach_workbook_base(file, doc, rev, digest)?;
            }
            db.execute(
                "INSERT INTO legacy_package_status VALUES(?,?,?,?)",
                params![doc.to_bytes(), file.to_bytes(), digest, available],
            )?;
        }
        if p["kind"] == "presentation" {
            for s in array(&p["content"], "slides")? {
                if s["image"].is_null() {
                    continue;
                }
                let slide = ids.get("slide", &scope, required(s, "id")?);
                let asset =
                    AssetId::from_u128(ids.get("image", &format!("{slide:032x}"), "image"))?;
                let uri = if let Some(uri) = s["image"].as_str() {
                    uri
                } else {
                    required(&s["image"], "data")?
                };
                save_image(&files, db, doc, asset, uri)?;
            }
        }
        if p["kind"] == "word" {
            fn images<'a>(node: &'a Value, path: &str, output: &mut Vec<(String, &'a str)>) {
                if let Some(uri) = node["attrs"]["src"]
                    .as_str()
                    .filter(|s| s.starts_with("data:image/"))
                {
                    output.push((path.to_owned(), uri));
                }
                if let Some(items) = node["content"].as_array() {
                    for (i, n) in items.iter().enumerate() {
                        let sub = if path.is_empty() {
                            i.to_string()
                        } else {
                            format!("{path}/{i}")
                        };
                        images(n, &sub, output);
                    }
                }
            }
            let mut uris = Vec::new();
            images(&p["content"]["doc"], "", &mut uris);
            for (path, uri) in uris {
                let asset = AssetId::from_u128(ids.get("word-image", &scope, &path))?;
                save_image(&files, db, doc, asset, uri)?;
            }
        }
    }
    let backups = src.join("file-backups");
    if backups.try_exists()? {
        for entry in fs::read_dir(backups)? {
            let path = entry?.path();
            let key = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("invalid backup name")?;
            if registered.contains(key) {
                let id = FileId::from_u128(ids.get("file", "", key))?;
                files.import_backup(id, File::open(path)?)?;
            }
        }
    }
    let bases = src.join("workbook-sources");
    if bases.try_exists()? {
        for entry in fs::read_dir(bases)? {
            let path = entry?.path();
            let (k, h) = path
                .file_stem()
                .and_then(|v| v.to_str())
                .and_then(|s| s.rsplit_once('-'))
                .context("invalid base filename")?;
            let digest = sha(h)?;
            if registered.contains(k) {
                let file = FileId::from_u128(ids.get("file", "", k))?;
                let pinned = db
                    .query_row(
                        "SELECT 1 FROM package_bases WHERE file_id=? AND base_sha256=?",
                        params![file.to_bytes(), digest],
                        |r| r.get::<_, i64>(0),
                    )
                    .optional()?
                    .is_some();
                if !pinned {
                    files.pin_imported_base(file, digest, File::open(path)?)?;
                }
            } else {
                use sha2::{Digest, Sha256};
                let mut hasher = Sha256::new();
                std::io::copy(&mut File::open(&path)?, &mut hasher)?;
                ensure!(
                    hasher.finalize().as_slice() == digest,
                    "orphaned base digest mismatch"
                );
            }
        }
    }
    Ok(())
}
fn save_image(
    center: &FileCenter<'_>,
    db: &Connection,
    doc: DocumentId,
    asset: AssetId,
    uri: &str,
) -> Result<()> {
    let (head, body) = uri.split_once(',').context("invalid image data URI")?;
    let Some(mime) = head
        .strip_prefix("data:")
        .and_then(|h| h.strip_suffix(";base64"))
    else {
        bail!("unsupported embedded image encoding")
    };
    ensure!(mime.starts_with("image/"), "embedded asset is not an image");
    let digest = center.put_blob(
        asset,
        "image",
        DecoderReader::new(body.as_bytes(), &STANDARD),
    )?;
    db.execute(
        "INSERT INTO migrated_assets VALUES(?,?,?,?)",
        params![asset.to_bytes(), doc.to_bytes(), mime, digest],
    )?;
    Ok(())
}
