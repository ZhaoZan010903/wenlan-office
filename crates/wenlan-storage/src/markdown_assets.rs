//! Resolve a local reference using the original Markdown file as authority.
use crate::files::{DirectoryGuard, FileCenter, read_file, valid_name, within};
use anyhow::{Context, Result, ensure};
use percent_encoding::percent_decode_str;
use std::{
    fs::File,
    io::{Read, Seek},
    path::{Path, PathBuf},
};
use wenlan_model::id::FileId;

fn resolve(source: &Path, root: Option<&Path>, reference: &str) -> Result<PathBuf> {
    ensure!(
        source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md")),
        "expected a bound Markdown source"
    );
    read_file(source, true)?;
    let directory = dunce::canonicalize(
        source
            .parent()
            .context("Markdown source has no directory")?,
    )?;
    let boundary = match root {
        Some(root) if within(root, &directory)? => root,
        _ => &directory,
    };
    let reference = reference.split(['#', '?']).next().unwrap_or_default();
    ensure!(
        !reference.is_empty() && reference.len() <= 8192,
        "invalid local reference"
    );
    let decoded = percent_decode_str(reference).decode_utf8()?;
    ensure!(
        !decoded.starts_with(['/', '\\']),
        "expected a relative local path"
    );
    let mut path = directory.clone();
    for segment in decoded.split(['/', '\\']) {
        match segment {
            "" | "." => (),
            ".." => {
                ensure!(
                    path != boundary && path.pop(),
                    "link escapes authorized directory"
                );
            }
            name => path.push(valid_name(name)?),
        }
    }
    let _pin = DirectoryGuard::acquire(path.parent().context("no resource parent")?)?;
    read_file(&path, true)?;
    let canonical = dunce::canonicalize(path)?;
    ensure!(
        within(boundary, &canonical)?,
        "link escapes authorized directory"
    );
    Ok(canonical)
}
pub struct LocalImage {
    pub mime: &'static str,
    pub reader: File,
}
impl FileCenter<'_> {
    pub fn markdown_link(&self, source: FileId, reference: &str) -> Result<crate::files::OpenFile> {
        let target = resolve(
            &self.bound_path(source)?,
            self.root()?.as_deref(),
            reference,
        )?;
        self.open_path(&target)
    }
    pub fn markdown_image(&self, source: FileId, reference: &str) -> Result<LocalImage> {
        let target = resolve(
            &self.bound_path(source)?,
            self.root()?.as_deref(),
            reference,
        )?;
        self.check_external(&target)?;
        let mut reader = read_file(&target, false)?;
        let mut header = Vec::with_capacity(12);
        reader.by_ref().take(12).read_to_end(&mut header)?;
        reader.rewind()?;
        let mime = if header.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if header.starts_with(b"\xff\xd8\xff") {
            "image/jpeg"
        } else if header.starts_with(b"GIF89a") || header.starts_with(b"GIF87a") {
            "image/gif"
        } else if header.starts_with(b"RIFF") && header.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else if header.starts_with(b"BM") {
            "image/bmp"
        } else if header.starts_with(&[0, 0, 1, 0]) {
            "image/x-icon"
        } else {
            anyhow::bail!("unsupported local image header")
        };
        Ok(LocalImage { mime, reader })
    }
}
