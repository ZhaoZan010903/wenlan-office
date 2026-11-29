//! Rich Markdown → structured Word export blocks powered by `pulldown-cmark`.
//! Kept free of `wenlan-ooxml` runtime dependency so `wenlan-doc` stays strictly below `wenlan-ooxml`;
//! for direct `.docx` byte generation see `wenlan_ooxml::docx::markdown_to_docx`.
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ExportRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExportBlock {
    Heading { level: u8, runs: Vec<ExportRun> },
    Paragraph { runs: Vec<ExportRun>, quote: bool },
    CodeBlock { language: String, code: String },
    Table { rows: Vec<Vec<String>> },
    Image { alt: String, src: String },
    Rule,
}

/// Parse GFM Markdown (headings, inline styles, tables, code fences, lists, task lists,
/// blockquotes, images, horizontal rules) into structured blocks ready for Word export.
pub fn parse_markdown_blocks(markdown: &str) -> Vec<ExportBlock> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(markdown, opts);

    let mut blocks = Vec::new();
    let mut bold = false;
    let mut italic = false;
    let mut strike = false;
    let mut active_link: Option<String> = None;
    let mut heading: Option<u8> = None;
    let mut in_quote = false;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut task_prefix: Option<&'static str> = None;
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();

    let mut in_table = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut cur_row: Vec<String> = Vec::new();
    let mut cur_cell = String::new();
    let mut in_cell = false;

    let mut runs: Vec<ExportRun> = Vec::new();

    let flush = |blocks: &mut Vec<ExportBlock>,
                 runs: &mut Vec<ExportRun>,
                 heading: Option<u8>,
                 quote: bool| {
        if runs.is_empty() {
            return;
        }
        let taken = std::mem::take(runs);
        if let Some(level) = heading {
            blocks.push(ExportBlock::Heading { level, runs: taken });
        } else {
            blocks.push(ExportBlock::Paragraph { runs: taken, quote });
        }
    };

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                heading = None;
            }
            Event::Start(Tag::Paragraph) => {}
            Event::End(TagEnd::Paragraph) => {
                if !in_table {
                    flush(&mut blocks, &mut runs, heading, in_quote);
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                in_quote = true;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                in_quote = false;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                in_code_block = true;
                code_buf.clear();
                code_lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_owned()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                blocks.push(ExportBlock::CodeBlock {
                    language: std::mem::take(&mut code_lang),
                    code: std::mem::take(&mut code_buf),
                });
            }
            Event::Start(Tag::List(start)) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                list_stack.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                list_stack.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                let depth = list_stack.len().saturating_sub(1);
                let indent = "  ".repeat(depth);
                let bullet = match list_stack.last_mut() {
                    Some(Some(n)) => {
                        let cur = *n;
                        *n += 1;
                        format!("{indent}{cur}. ")
                    }
                    _ => format!("{indent}• "),
                };
                runs.push(ExportRun {
                    text: bullet,
                    ..Default::default()
                });
            }
            Event::End(TagEnd::Item) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                task_prefix = None;
            }
            Event::TaskListMarker(checked) => {
                task_prefix = Some(if checked { "☑ " } else { "☐ " });
                if let Some(last) = runs.last_mut() {
                    if last.text.trim_end().ends_with('•') {
                        let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                        last.text = format!("{indent}{}", task_prefix.unwrap_or(""));
                        task_prefix = None;
                    }
                }
            }
            Event::Start(Tag::Table(_)) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                in_table = true;
                table_rows.clear();
            }
            Event::End(TagEnd::Table) => {
                in_table = false;
                if !table_rows.is_empty() {
                    blocks.push(ExportBlock::Table {
                        rows: std::mem::take(&mut table_rows),
                    });
                }
            }
            Event::Start(Tag::TableHead) | Event::Start(Tag::TableRow) => {
                cur_row.clear();
            }
            Event::End(TagEnd::TableHead) | Event::End(TagEnd::TableRow) => {
                if !cur_row.is_empty() {
                    table_rows.push(std::mem::take(&mut cur_row));
                }
            }
            Event::Start(Tag::TableCell) => {
                in_cell = true;
                cur_cell.clear();
            }
            Event::End(TagEnd::TableCell) => {
                in_cell = false;
                cur_row.push(cur_cell.trim().to_owned());
                cur_cell.clear();
            }
            Event::Start(Tag::Strong) => bold = true,
            Event::End(TagEnd::Strong) => bold = false,
            Event::Start(Tag::Emphasis) => italic = true,
            Event::End(TagEnd::Emphasis) => italic = false,
            Event::Start(Tag::Strikethrough) => strike = true,
            Event::End(TagEnd::Strikethrough) => strike = false,
            Event::Start(Tag::Link { dest_url, .. }) => active_link = Some(dest_url.to_string()),
            Event::End(TagEnd::Link) => active_link = None,
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                blocks.push(ExportBlock::Image {
                    alt: title.to_string(),
                    src: dest_url.to_string(),
                });
            }
            Event::Rule => {
                flush(&mut blocks, &mut runs, heading, in_quote);
                blocks.push(ExportBlock::Rule);
            }
            Event::Text(text) => {
                if in_code_block {
                    code_buf.push_str(&text);
                } else if in_cell {
                    cur_cell.push_str(&text);
                } else {
                    if let Some(tp) = task_prefix.take() {
                        runs.push(ExportRun {
                            text: tp.into(),
                            ..Default::default()
                        });
                    }
                    runs.push(ExportRun {
                        text: text.to_string(),
                        bold,
                        italic,
                        strike,
                        code: false,
                        link: active_link.clone(),
                    });
                }
            }
            Event::Code(code) => {
                if in_cell {
                    cur_cell.push_str(&code);
                } else {
                    runs.push(ExportRun {
                        text: code.to_string(),
                        bold,
                        italic,
                        strike,
                        code: true,
                        link: active_link.clone(),
                    });
                }
            }
            Event::SoftBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else if in_cell {
                    cur_cell.push(' ');
                } else {
                    runs.push(ExportRun {
                        text: " ".into(),
                        ..Default::default()
                    });
                }
            }
            Event::HardBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else if in_cell {
                    cur_cell.push('\n');
                } else {
                    runs.push(ExportRun {
                        text: "\n".into(),
                        ..Default::default()
                    });
                }
            }
            _ => {}
        }
    }
    flush(&mut blocks, &mut runs, heading, in_quote);
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rich_markdown_blocks_cleanly() {
        let md = "# 标题\n\n**加粗** 与 `code`\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```rust\nfn x() {}\n```\n";
        let blocks = parse_markdown_blocks(md);
        assert!(matches!(blocks[0], ExportBlock::Heading { level: 1, .. }));
        assert!(
            blocks
                .iter()
                .any(|b| matches!(b, ExportBlock::Table { rows } if rows.len() == 2))
        );
        assert!(
            blocks.iter().any(
                |b| matches!(b, ExportBlock::CodeBlock { language, .. } if language == "rust")
            )
        );
    }
}
