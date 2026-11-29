//! Rich Markdown → Word (`.docx`) exporter preserving headings, inline styles,
//! tables, fenced code blocks, lists/task lists, blockquotes, horizontal rules, and local images.
use super::{Document, Element, RunSpec, build_paragraph, build_table};
use std::{fs, io, path::Path};

/// Convert a Markdown document into a complete `.docx` byte buffer.
/// When `base_dir` is provided, relative local PNG/JPEG images are embedded inline.
pub fn markdown_to_docx(markdown: &str, base_dir: Option<&Path>) -> io::Result<Vec<u8>> {
    let mut doc = Document::new();
    let _ = doc.delete_block(0);
    let mut has_blocks = false;
    let mut img_count = 0usize;

    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block (``` or ~~~)
        if let Some((fence_ch, fence_len, lang)) = parse_fence_open(trimmed) {
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                let close = lines[i].trim();
                let count = close.bytes().take_while(|&b| b == fence_ch).count();
                if count >= fence_len && close[count..].trim().is_empty() {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            let code_text = code_lines.join("\n");
            let mut p = Element::word("p");
            let mut ppr = Element::word("pPr");
            ppr.push(
                Element::word("shd")
                    .with_attr("w:val", "clear")
                    .with_attr("w:color", "auto")
                    .with_attr("w:fill", "F4F6F9"),
            );
            ppr.push(
                Element::word("spacing")
                    .with_attr("w:before", "120")
                    .with_attr("w:after", "120")
                    .with_attr("w:line", "276"),
            );
            p.push(ppr);
            if !lang.is_empty() {
                p.push(
                    RunSpec {
                        text: format!("[{lang}]\n"),
                        family: Some("Consolas".into()),
                        size_half_points: Some(17),
                        bold: true,
                        color: Some("5F6878".into()),
                        ..Default::default()
                    }
                    .to_element(),
                );
            }
            p.push(
                RunSpec {
                    text: code_text,
                    family: Some("Consolas".into()),
                    size_half_points: Some(18),
                    color: Some("1E2430".into()),
                    ..Default::default()
                }
                .to_element(),
            );
            doc.insert_block(p)?;
            has_blocks = true;
            continue;
        }

        // Horizontal rule (---, ***, ___)
        if is_horizontal_rule(trimmed) {
            let mut p = Element::word("p");
            let mut ppr = Element::word("pPr");
            let mut pbdr = Element::word("pBdr");
            pbdr.push(
                Element::word("bottom")
                    .with_attr("w:val", "single")
                    .with_attr("w:sz", "6")
                    .with_attr("w:space", "1")
                    .with_attr("w:color", "C6CDD6"),
            );
            ppr.push(pbdr);
            p.push(ppr);
            doc.insert_block(p)?;
            has_blocks = true;
            i += 1;
            continue;
        }

        // ATX Heading (# .. ######)
        if let Some((lvl, heading_text)) = parse_heading(trimmed) {
            let sz = match lvl {
                1 => 40,
                2 => 32,
                3 => 28,
                4 => 24,
                _ => 22,
            };
            let mut runs = parse_inline_runs(heading_text);
            for r in &mut runs {
                r.bold = true;
                if r.size_half_points.is_none() {
                    r.size_half_points = Some(sz);
                }
            }
            if runs.is_empty() {
                runs.push(RunSpec {
                    text: heading_text.to_owned(),
                    bold: true,
                    size_half_points: Some(sz),
                    ..Default::default()
                });
            }
            doc.insert_block(build_paragraph(&runs, None, Some(lvl)))?;
            has_blocks = true;
            i += 1;
            continue;
        }

        // Standalone Markdown image ![alt](src)
        if let Some((alt, src)) = parse_standalone_image(trimmed) {
            let mut embedded = false;
            if let Some(dir) = base_dir {
                let candidate = dir.join(src);
                if let Ok(bytes) = fs::read(&candidate) {
                    if let Some((mime, ext, (w_px, h_px))) = sniff_image(&bytes) {
                        img_count += 1;
                        let part = format!("word/media/md_export_{img_count}.{ext}");
                        let max_w = 5_400_000i64;
                        let mut w_emu = (w_px as i64) * 9_525;
                        let mut h_emu = (h_px as i64) * 9_525;
                        if w_emu > max_w && w_emu > 0 {
                            h_emu = h_emu * max_w / w_emu;
                            w_emu = max_w;
                        }
                        if doc
                            .insert_inline_picture(None, &part, mime, bytes, w_emu, h_emu)
                            .is_ok()
                        {
                            embedded = true;
                            has_blocks = true;
                        }
                    }
                }
            }
            if !embedded {
                let label = if alt.is_empty() { src } else { alt };
                doc.insert_block(build_paragraph(
                    &[RunSpec {
                        text: format!("[图片: {label}]"),
                        italic: true,
                        color: Some("5F6878".into()),
                        ..Default::default()
                    }],
                    None,
                    None,
                ))?;
                has_blocks = true;
            }
            i += 1;
            continue;
        }

        // GFM pipe table
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()) {
            let mut rows = vec![split_table_row(trimmed)];
            i += 2;
            while i < lines.len() {
                let row_line = lines[i].trim();
                if row_line.is_empty() || !row_line.contains('|') {
                    break;
                }
                rows.push(split_table_row(row_line));
                i += 1;
            }
            doc.insert_block(build_table(&rows, None, Some("EEF2F6")))?;
            has_blocks = true;
            continue;
        }

        // Blockquote (> ...)
        if let Some(quoted) = trimmed.strip_prefix('>') {
            let mut quote_lines = vec![quoted.trim_start()];
            i += 1;
            while i < lines.len() {
                if let Some(next_q) = lines[i].trim().strip_prefix('>') {
                    quote_lines.push(next_q.trim_start());
                    i += 1;
                } else {
                    break;
                }
            }
            let joined = quote_lines.join("\n");
            let mut runs = parse_inline_runs(&joined);
            for r in &mut runs {
                if r.color.is_none() {
                    r.color = Some("4B5563".into());
                }
            }
            let mut p = build_paragraph(&runs, None, None);
            let mut ppr = p
                .child("w", "pPr")
                .cloned()
                .unwrap_or_else(|| Element::word("pPr"));
            let mut pbdr = Element::word("pBdr");
            pbdr.push(
                Element::word("left")
                    .with_attr("w:val", "single")
                    .with_attr("w:sz", "18")
                    .with_attr("w:space", "8")
                    .with_attr("w:color", "1B4E8A"),
            );
            ppr.push(pbdr);
            ppr.push(
                Element::word("shd")
                    .with_attr("w:val", "clear")
                    .with_attr("w:color", "auto")
                    .with_attr("w:fill", "F7F9FC"),
            );
            ppr.push(Element::word("ind").with_attr("w:left", "360"));
            p.children
                .retain(|c| !c.as_element().is_some_and(|e| e.is("w", "pPr")));
            p.children.insert(0, super::Content::Element(ppr));
            doc.insert_block(p)?;
            has_blocks = true;
            continue;
        }

        // List / task list item
        if let Some((prefix, body)) = parse_list_item(line) {
            let mut runs = vec![RunSpec::plain(prefix)];
            runs.extend(parse_inline_runs(body));
            doc.insert_block(build_paragraph(&runs, None, None))?;
            has_blocks = true;
            i += 1;
            continue;
        }

        // Ordinary paragraph (collect consecutive non-blank plain lines)
        let mut para_lines = vec![line];
        i += 1;
        while i < lines.len() {
            let next = lines[i];
            let nt = next.trim();
            if nt.is_empty()
                || parse_fence_open(nt).is_some()
                || is_horizontal_rule(nt)
                || parse_heading(nt).is_some()
                || parse_standalone_image(nt).is_some()
                || nt.starts_with('>')
                || parse_list_item(next).is_some()
                || (nt.contains('|')
                    && i + 1 < lines.len()
                    && is_table_separator(lines[i + 1].trim()))
            {
                break;
            }
            para_lines.push(next);
            i += 1;
        }
        let joined = para_lines.join(" ");
        let runs = parse_inline_runs(&joined);
        doc.insert_block(build_paragraph(&runs, None, None))?;
        has_blocks = true;
    }

    if !has_blocks {
        doc.insert_block(Element::word("p"))?;
    }
    let mut out = Vec::new();
    doc.write_new(&mut out)?;
    Ok(out)
}

fn parse_fence_open(trimmed: &str) -> Option<(u8, usize, &str)> {
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    if count < 3 {
        return None;
    }
    let lang = trimmed[count..].split_whitespace().next().unwrap_or("");
    Some((first, count, lang))
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && (compact.bytes().all(|b| b == b'-')
            || compact.bytes().all(|b| b == b'*')
            || compact.bytes().all(|b| b == b'_'))
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let text = rest.trim().trim_end_matches('#').trim();
    Some((hashes as u8, text))
}

fn parse_standalone_image(trimmed: &str) -> Option<(&str, &str)> {
    let rest = trimmed.strip_prefix("![")?;
    let split = rest.find("](")?;
    let end = rest[split + 2..].find(')')?;
    if split + 2 + end + 1 != rest.len() {
        return None;
    }
    let alt = &rest[..split];
    let src = rest[split + 2..split + 2 + end].trim();
    Some((alt, src))
}

fn is_table_separator(trimmed: &str) -> bool {
    if !trimmed.contains('-') || !trimmed.contains('|') {
        return false;
    }
    trimmed.trim_matches('|').split('|').all(|col| {
        let c = col.trim();
        !c.is_empty() && c.bytes().all(|b| matches!(b, b'-' | b':'))
    })
}

fn split_table_row(trimmed: &str) -> Vec<String> {
    trimmed
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn parse_list_item(line: &str) -> Option<(String, &str)> {
    let leading = line.bytes().take_while(|&b| b == b' ').count();
    let indent = "  ".repeat(leading / 2);
    let rest = &line[leading..];
    if let Some(after) = rest
        .strip_prefix("- [x] ")
        .or_else(|| rest.strip_prefix("- [X] "))
        .or_else(|| rest.strip_prefix("* [x] "))
        .or_else(|| rest.strip_prefix("* [X] "))
    {
        return Some((format!("{indent}☑ "), after));
    }
    if let Some(after) = rest
        .strip_prefix("- [ ] ")
        .or_else(|| rest.strip_prefix("* [ ] "))
    {
        return Some((format!("{indent}☐ "), after));
    }
    if let Some(after) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        return Some((format!("{indent}• "), after));
    }
    let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 {
        if let Some(after) = rest[digits..].strip_prefix(". ") {
            return Some((format!("{indent}{}. ", &rest[..digits]), after));
        }
    }
    None
}

fn parse_inline_runs(text: &str) -> Vec<RunSpec> {
    let mut runs = Vec::new();
    let mut plain = String::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;

    let flush_plain = |runs: &mut Vec<RunSpec>, plain: &mut String| {
        if !plain.is_empty() {
            runs.push(RunSpec::plain(std::mem::take(plain)));
        }
    };

    while i < bytes.len() {
        // Inline code `...`
        if bytes[i] == b'`' {
            if let Some(end) = text[i + 1..].find('`') {
                flush_plain(&mut runs, &mut plain);
                runs.push(RunSpec {
                    text: text[i + 1..i + 1 + end].to_owned(),
                    family: Some("Consolas".into()),
                    size_half_points: Some(19),
                    color: Some("1E2430".into()),
                    highlight: Some("EFF3F8".into()),
                    ..Default::default()
                });
                i += end + 2;
                continue;
            }
        }
        // Bold **...** or __...__
        if (text[i..].starts_with("**") || text[i..].starts_with("__")) && i + 2 < bytes.len() {
            let delim = &text[i..i + 2];
            if let Some(end) = text[i + 2..].find(delim) {
                flush_plain(&mut runs, &mut plain);
                runs.push(RunSpec {
                    text: text[i + 2..i + 2 + end].to_owned(),
                    bold: true,
                    ..Default::default()
                });
                i += end + 4;
                continue;
            }
        }
        // Strikethrough ~~...~~
        if text[i..].starts_with("~~") && i + 2 < bytes.len() {
            if let Some(end) = text[i + 2..].find("~~") {
                flush_plain(&mut runs, &mut plain);
                runs.push(RunSpec {
                    text: text[i + 2..i + 2 + end].to_owned(),
                    strike: true,
                    ..Default::default()
                });
                i += end + 4;
                continue;
            }
        }
        // Italic *...*
        if bytes[i] == b'*' && !text[i..].starts_with("**") && i + 1 < bytes.len() {
            if let Some(end) = text[i + 1..].find('*') {
                if end > 0 {
                    flush_plain(&mut runs, &mut plain);
                    runs.push(RunSpec {
                        text: text[i + 1..i + 1 + end].to_owned(),
                        italic: true,
                        ..Default::default()
                    });
                    i += end + 2;
                    continue;
                }
            }
        }
        // Link [label](url)
        if bytes[i] == b'[' {
            if let Some(split) = text[i + 1..].find("](") {
                let url_start = i + 1 + split + 2;
                if let Some(url_end) = text[url_start..].find(')') {
                    flush_plain(&mut runs, &mut plain);
                    runs.push(RunSpec {
                        text: text[i + 1..i + 1 + split].to_owned(),
                        underline: true,
                        color: Some("1B4E8A".into()),
                        ..Default::default()
                    });
                    i = url_start + url_end + 1;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }
    flush_plain(&mut runs, &mut plain);
    runs
}

fn sniff_image(bytes: &[u8]) -> Option<(&'static str, &'static str, (u32, u32))> {
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]).max(1);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]).max(1);
        return Some(("image/png", "png", (w, h)));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("image/jpeg", "jpg", (600, 400)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opc::{Limits, Package};
    use std::io::Cursor;

    #[test]
    fn exports_rich_markdown_with_tables_code_lists_and_quotes_to_valid_docx() -> io::Result<()> {
        let md = "# 项目方案\n\n正文含 **加粗**、*斜体*、~~删除~~ 与 `inline_code`。\n\n> 这是一段引用说明。\n\n- [x] 已完成任务\n- [ ] 待办任务\n\n| 指标 | 数值 |\n| --- | --- |\n| 收入 | 1200 |\n\n```rust\nfn main() { println!(\"ok\"); }\n```\n\n---\n";
        let bytes = markdown_to_docx(md, None)?;
        let mut pkg = Package::open(Cursor::new(bytes), Limits::default())?;
        let doc = Document::read(&mut pkg)?;
        assert!(doc.body_block_count() >= 7);
        let tbl = doc
            .body()
            .children_named("w", "tbl")
            .next()
            .expect("table exported");
        let parsed = doc.parse_table(tbl)?;
        assert_eq!(parsed.rows.len(), 2);
        assert_eq!(parsed.rows[1].cells[1].text, "1200");
        Ok(())
    }
}
