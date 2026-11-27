//! Local mail merge and native Word comparison outputs.
mod compare;
mod merge;
pub use compare::{
    Difference, DifferenceKind, compare, compare_packages, comparison_report, tracked_comparison,
    tracked_package_comparison,
};
pub use merge::mail_merge;

use crate::docx::{Content, Element};

fn word(local: &str) -> Element {
    Element::word(local)
}

fn paragraph(text: &str) -> Element {
    word("p").with(text_run(None, text))
}

/// Word requires explicit break/tab objects inside a run for multiline CSV values.
fn text_run(properties: Option<&Element>, text: &str) -> Element {
    let mut run = word("r");
    if let Some(properties) = properties {
        run.push(properties.clone());
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if matches!(ch, '\t' | '\n') {
            if start < i {
                run.push(
                    word("t")
                        .with_attr("xml:space", "preserve")
                        .with_text(&text[start..i]),
                );
            }
            run.push(word(if ch == '\t' { "tab" } else { "br" }));
            start = i + 1;
        }
    }
    if start < text.len() || text.is_empty() {
        run.push(
            word("t")
                .with_attr("xml:space", "preserve")
                .with_text(&text[start..]),
        );
    }
    run
}

fn visible_text(node: &Element, out: &mut String) {
    if node.is("w", "t") || node.is("m", "t") || node.is("w", "delText") {
        out.push_str(&node.text());
    } else if node.is("w", "br") {
        out.push('\n');
    } else if node.is("w", "tab") {
        out.push('\t');
    } else {
        for (i, child) in node.elements().enumerate() {
            if i != 0 && child.is("w", "tc") {
                out.push('\t');
            } else if i != 0 && child.is("w", "tr") {
                out.push('\n');
            }
            visible_text(child, out);
        }
    }
}

fn indent_or_element(content: &Content) -> bool {
    match content {
        Content::Element(_) => true,
        Content::Text { value, .. } => value.trim().is_empty(),
        Content::Markup(_) => false,
    }
}
