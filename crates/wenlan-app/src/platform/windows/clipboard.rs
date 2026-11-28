//! Publish the HTML fragment, its Unicode fallback, and its original Markdown
//! under a single Windows clipboard lock. The native handles are owned by
//! clipboard-win, the same Windows backend used by iced.
use anyhow::{Context, Result, anyhow, ensure};
use clipboard_win::{Clipboard, formats, raw};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Representation {
    Unicode,
    Html,
    Markdown,
}

fn html_payload(fragment: &str) -> Result<Vec<u8>> {
    const PREFIX: &str = "<html><head><meta charset=\"utf-8\"></head><body><!--StartFragment-->";
    const SUFFIX: &str = "<!--EndFragment--></body></html>";
    let header = |start: u64, end: u64, start_fragment: u64, end_fragment: u64| {
        format!(
            "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
        )
    };
    // The offsets count UTF-8 bytes from the first header byte. The trailing
    // Windows NUL is outside both the HTML range and the fragment range.
    let start = header(0, 0, 0, 0).len() as u64;
    let start_fragment = start + PREFIX.len() as u64;
    let end_fragment = start_fragment + fragment.len() as u64;
    let end = end_fragment + SUFFIX.len() as u64;
    ensure!(end <= 9_999_999_999, "所选内容过长，无法复制为 HTML");
    let mut bytes = header(start, end, start_fragment, end_fragment).into_bytes();
    bytes.extend_from_slice(PREFIX.as_bytes());
    bytes.extend_from_slice(fragment.as_bytes());
    bytes.extend_from_slice(SUFFIX.as_bytes());
    bytes.push(0);
    Ok(bytes)
}

fn publish(
    source: &str,
    plain: &str,
    html: &str,
    mut put: impl FnMut(Representation, &[u8], bool) -> Result<()>,
) -> Result<()> {
    let html = html_payload(html)?;
    let mut markdown = source.as_bytes().to_vec();
    markdown.push(0);
    let unicode: Vec<_> = plain
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    put(Representation::Unicode, &unicode, true)?;
    put(Representation::Html, &html, false)?;
    put(Representation::Markdown, &markdown, false)
}

pub fn copy_markdown_html(hwnd: isize, source: &str, plain: &str, html: &str) -> Result<()> {
    ensure!(hwnd != 0, "窗口尚未就绪");
    let html_id = formats::Html::new()
        .context("无法注册 HTML 剪贴板格式")?
        .code();
    let md_id = raw::register_format("text/markdown")
        .context("无法注册 Markdown 剪贴板格式")?
        .get();
    let _lock =
        Clipboard::new_attempts_for(hwnd as _, 6).map_err(|e| anyhow!("剪贴板正忙：{e}"))?;
    publish(source, plain, html, |format, bytes, clear| {
        let id = match format {
            Representation::Unicode => formats::CF_UNICODETEXT,
            Representation::Html => html_id,
            Representation::Markdown => md_id,
        };
        if clear {
            raw::set(id, bytes)
        } else {
            raw::set_without_clear(id, bytes)
        }
        .map_err(|e| anyhow!("无法复制所选内容：{e}"))
    })
}

fn markdown_text(mut bytes: Vec<u8>) -> Option<String> {
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    String::from_utf8(bytes).ok()
}
pub fn clipboard_markdown(hwnd: isize) -> Result<Option<String>> {
    let Some(format) = raw::register_format("text/markdown") else {
        return Ok(None);
    };
    if !raw::is_format_avail(format.get()) {
        return Ok(None);
    }
    let _lock =
        Clipboard::new_attempts_for(hwnd as _, 6).map_err(|e| anyhow!("剪贴板正忙：{e}"))?;
    if !raw::is_format_avail(format.get()) {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    raw::get_vec(format.get(), &mut bytes).map_err(|e| anyhow!("无法读取剪贴板：{e}"))?;
    // An invalid custom representation can still have a valid Windows text fallback.
    Ok(markdown_text(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_publisher_preserves_all_formats_and_utf8_byte_ranges() -> Result<()> {
        let source = "# 标题\r\n**中🖋文**";
        let plain = "标题\n中🖋文";
        let fragment = "<h1>标题</h1>\n<p><strong>中🖋文</strong></p>";
        let mut clipboard = vec![(Representation::Unicode, vec![0xff])];
        let mut cleared = 0;
        publish(source, plain, fragment, |format, data, clear| {
            if clear {
                clipboard.clear();
                cleared += 1;
            }
            clipboard.push((format, data.to_vec()));
            Ok(())
        })?;
        assert_eq!(cleared, 1);
        assert_eq!(clipboard.len(), 3);
        let get = |format| {
            clipboard
                .iter()
                .find(|(id, _)| *id == format)
                .map(|(_, data)| data)
                .unwrap()
        };
        assert_eq!(
            markdown_text(get(Representation::Markdown).clone()).as_deref(),
            Some(source)
        );
        let unicode: Vec<_> = get(Representation::Unicode)
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(unicode.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&unicode[..unicode.len() - 1])?,
            "标题\r\n中🖋文"
        );
        let payload = get(Representation::Html);
        let text = std::str::from_utf8(payload)?;
        let offset = |field: &str| -> Result<usize> {
            Ok(text
                .lines()
                .find_map(|line| line.strip_prefix(field))
                .context("missing CF_HTML offset")?
                .parse()?)
        };
        let (start, end) = (offset("StartHTML:")?, offset("EndHTML:")?);
        let (fs, fe) = (offset("StartFragment:")?, offset("EndFragment:")?);
        assert!(start < fs && fs < fe && fe < end);
        assert!(payload[start..end].starts_with(b"<html>"));
        assert!(payload[start..fs].ends_with(b"<!--StartFragment-->"));
        assert!(payload[fe..end].starts_with(b"<!--EndFragment-->"));
        assert_eq!(&payload[fs..fe], fragment.as_bytes());
        assert_eq!(&payload[end..], &[0]);
        Ok(())
    }
}
