use super::*;
use iced::futures::StreamExt;
use std::io::{Cursor, SeekFrom};
use tempfile::{tempdir, tempfile};

type Test = anyhow::Result<()>;

#[test]
fn markdown_format_shortcuts_combine_toggle_clear_and_undo_unicode() -> Test {
    let mut writing = Writing::markdown("前中文后".into())?;
    writing.select("前".len(), "前中文".len())?;
    for (mark, expected) in [
        ("**", "前**中文**后"),
        ("*", "前***中文***后"),
        ("<u>", "前***<u>中文</u>***后"),
        ("*", "前**<u>中文</u>**后"),
        ("**", "前<u>中文</u>后"),
        ("<u>", "前中文后"),
    ] {
        writing.update(WritingMsg::Mark(mark))?;
        assert_eq!(writing.source(), Some(expected));
        assert_eq!(writing.slice(writing.selected())?, "中文");
    }
    writing.update(WritingMsg::Mark("<u>"))?;
    writing.update(WritingMsg::ClearFormat)?;
    assert_eq!(writing.source(), Some("前中文后"));
    writing.update(WritingMsg::Undo)?;
    assert_eq!(writing.source(), Some("前<u>中文</u>后"));
    Ok(())
}

#[test]
fn markdown_clipboard_roundtrips_source_plain_text_and_html_separately() -> Test {
    let selection = "**中文🖋** 与 [链接](https://example.com)";
    let mut writing = Writing::markdown(format!("前缀{selection}后缀"))?;
    writing.select("前缀".len(), "前缀".len() + selection.len())?;
    let Effect::CopyRich {
        source,
        plain,
        html,
    } = writing.update(WritingMsg::CopyHtml)?
    else {
        anyhow::bail!("missing rich selection")
    };
    assert_eq!(source, selection);
    assert_eq!(plain, "中文🖋 与 链接");
    assert!(
        html.contains("<strong>中文🖋</strong>")
            && html.contains("<a href=\"https://example.com\">链接</a>")
    );
    let mut other = Writing::markdown(String::new())?;
    other.update(WritingMsg::Paste(source.clone()))?;
    assert_eq!(other.source(), Some(selection));
    other.update(WritingMsg::Undo)?;
    other.update(WritingMsg::PastePlain(source))?;
    assert_eq!(other.source(), Some(plain.as_str()));
    other.update(WritingMsg::Undo)?;
    let lines = "  第一句\r\n\r\n  第二句\r\n";
    other.update(WritingMsg::PastePlain(lines.into()))?;
    assert_eq!(other.source(), Some(lines));
    Ok(())
}
#[test]
fn repeated_ribbon_insertions_make_two_independently_editable_fences() -> Test {
    for eol in ["\n", "\r\n", "\r"] {
        let original = format!("引言{eol}后文");
        let mut w = Writing::markdown(original.clone())?;
        // Match a live editor, which measures its viewport before the first Ribbon click.
        w.frame(680., 540., &theme())?;
        w.jump_source_byte("引言".len())?;
        let insert = WritingMsg::InsertBlock(markdown::InsertBlock::Code);
        w.update(insert.clone())?;
        let first = w.source().unwrap().to_owned();
        w.update(insert)?;
        let empty = format!("```{eol}{eol}```");
        assert_eq!(
            w.source(),
            Some(format!("引言{eol}{empty}{eol}{empty}{eol}后文").as_str())
        );
        let both = w.source().unwrap().to_owned();
        let frame = w.frame(680., 540., &theme())?;
        assert_eq!(w.fence_regions.len(), 2);
        let regions = &w.fence_regions;
        assert_eq!(regions[0].0.height, regions[1].0.height);
        assert_eq!(regions[1].0.y - (regions[0].0.y + regions[0].0.height), 8.);
        assert!(regions[1].0.height >= 50.);
        let numbers = frame.display_list().items.iter().filter(|i|
            matches!(&i.command, wenlan_model::drawing::DrawCommand::Glyphs(g) if g.text == "1")
        ).count();
        assert_eq!(numbers, 2);
        w.insert("second")?;
        assert!(
            w.source()
                .unwrap()
                .contains(&format!("{empty}{eol}```{eol}second{eol}```"))
        );
        for expected in [&both, &first, &original] {
            w.update(WritingMsg::Undo)?;
            assert_eq!(w.source(), Some(expected.as_str()));
        }
    }
    Ok(())
}

#[test]
fn existing_empty_fences_have_a_first_row_and_an_editable_insertion_point() -> Test {
    let mut w = Writing::markdown("~~~xml\r\n~~~\r\n```\r\n```".into())?;
    let frame = w.frame(600., 360., &theme())?;
    assert_eq!(w.fence_regions.len(), 2);
    assert!(w.fence_regions.iter().all(|(r, _)| r.height >= 50.));
    assert_eq!(frame.display_list().items.iter().filter(|i|
        matches!(&i.command, wenlan_model::drawing::DrawCommand::Glyphs(g) if g.text == "1")
    ).count(), 2);
    let (trigger, _, _) = w
        .tools
        .iter()
        .rev()
        .find(|(_, _, m)| matches!(m, WritingMsg::LanguagePicker))
        .unwrap();
    let point = (trigger.x as f32 + 1., trigger.y as f32 + 1.);
    assert!(matches!(
        w.pointer_down(point.0, point.1, false)?,
        Effect::FocusLanguage
    ));
    let ui = crate::ui::UiTheme::default();
    for size in [iced::Size::new(600., 360.), iced::Size::new(160., 140.)] {
        let (r, _) = w.language_picker(&ui, size).unwrap();
        assert!(r.x >= 0. && r.y >= 0. && r.x + r.width <= f64::from(size.width));
        assert!(r.y + r.height <= f64::from(size.height) && r.height >= 106.);
    }
    w.update(WritingMsg::Language("html".into()))?;
    assert_eq!(w.source(), Some("~~~xml\r\n~~~\r\n```html\r\n```"));
    let second = w.source().unwrap().rfind("```").unwrap();
    w.jump_source_byte(second)?;
    w.insert("内容")?;
    assert!(w.source().unwrap().ends_with("```html\r\n内容\r\n```"));
    w.update(WritingMsg::Undo)?;
    assert!(w.source().unwrap().ends_with("```html\r\n```"));
    Ok(())
}

fn finish(w: &mut Writing, effect: Effect) -> Test {
    let Effect::Task(task) = effect else {
        anyhow::bail!("expected an editor job")
    };
    let mut stream = iced_runtime::task::into_stream(task).expect("task stream");
    let mut messages = 0;
    while let Some(action) = pollster::block_on(stream.next()) {
        if let iced_runtime::Action::Output(m) = action {
            w.update(m)?;
            messages += 1;
        }
    }
    assert_eq!(messages, 1);
    Ok(())
}
#[test]
fn focus_fades_each_visible_block_and_hover_retargets_without_jumping() -> Test {
    use crate::ui::motion::{self, DURATION};
    let mut w = Writing::markdown("开头\n\n另一段落\n".into())?;
    w.motion_enabled = true;
    w.frame(740., 400., &theme())?;
    let block = w.block_regions.last().unwrap().1;
    w.update(WritingMsg::Focus)?;
    w.frame(740., 400., &theme())?;
    let at = w.last_animation;
    let tween = w.focus_opacity[&block];
    assert_eq!(tween.at(at), 1.);
    let halfway = at + DURATION / 2;
    assert!((tween.at(halfway) - (1. - 0.75 * motion::ease(0.5))).abs() < 0.001);
    assert_eq!(tween.at(at + DURATION), 0.25);
    let range = &w.block_regions.iter().find(|(_, i)| *i == block).unwrap().0;
    assert!(w.hover_fence(120., ((range.start + range.end) / 2.) as f32));
    w.frame(740., 400., &theme())?;
    let now = w.last_animation;
    assert!((w.focus_opacity[&block].at(now) - tween.at(now)).abs() < 0.001);
    assert!((w.focus_opacity[&block].at(now + DURATION) - 0.80).abs() < 0.001);
    w.motion_enabled = false;
    w.update(WritingMsg::Focus)?;
    w.frame(740., 400., &theme())?;
    assert_eq!(w.focus_opacity[&block].at(w.last_animation), 1.);
    assert_eq!(w.animation_remaining_ms(), 0);
    Ok(())
}

#[test]
fn ribbon_styles_language_and_theme_preserve_source_and_hit_offsets() -> Test {
    use wenlan_model::drawing::ColorToken as T;
    let mut w = Writing::markdown(
        "序😀\n\n~~~rs\npub fn patch(n: usize) { debug!(\"{}\", 4); } // note\n~~~\n".into(),
    )?;
    w.jump_hit_utf16(1..3)?;
    assert_eq!(w.slice(w.selected())?, "😀");
    w.update(WritingMsg::InsertBlock(markdown::InsertBlock::Heading(2)))?;
    assert!(w.source().unwrap().starts_with("## 序😀"));
    w.update(WritingMsg::Undo)?;
    w.jump_source_byte(w.source().unwrap().find("pub fn").unwrap())?;
    let f = w.frame(840., 500., &theme())?;
    let glyph_text = f
        .display_list()
        .items
        .iter()
        .filter_map(|i| {
            if let wenlan_model::drawing::DrawCommand::Glyphs(g) = &i.command {
                Some(g.text.as_str())
            } else {
                None
            }
        })
        .collect::<String>();
    assert!(glyph_text.contains("Rust") && !glyph_text.contains("~~~"));
    for mode in ManuscriptTheme::ALL {
        let colors = mode.apply(&theme());
        for token in [
            T::SyntaxKeyword,
            T::SyntaxFunction,
            T::SyntaxType,
            T::SyntaxString,
            T::SyntaxNumber,
            T::SyntaxMacro,
            T::SyntaxComment,
        ] {
            assert!(
                colors
                    .color(token)
                    .contrast_ratio(colors.color(T::CodeSurface))
                    .unwrap()
                    >= 4.5
            );
        }
    }
    Ok(())
}

#[test]
fn wrapped_text_keeps_original_line_endings_and_regex_uses_utf16_ranges() -> Test {
    let raw = format!("{}\r\n甲😀A12\n甲😀a34\r", "abc文".repeat(120));
    let mut w = txt(&raw)?;
    w.update(WritingMsg::ToggleWrap)?;
    w.update(WritingMsg::ToggleEndings)?;
    w.frame(280., 170., &theme())?;
    assert!(w.visual_rows.len() > 2);
    let offset = w.visual_rows[2];
    w.scroll(2);
    assert_eq!((w.top, w.wrap_start), offset);
    w.update(WritingMsg::ToggleCase)?;
    w.update(WritingMsg::ToggleRegex)?;
    let effect = w.update(WritingMsg::Query("a[0-9]{2}".into()))?;
    finish(&mut w, effect)?;
    assert_eq!(w.panel.hits.len(), 2);
    assert_eq!(w.slice(w.panel.hits[1].clone())?, "a34");
    w.update(WritingMsg::Replacement("乙".into()))?;
    let effect = w.update(WritingMsg::ReplaceAll)?;
    finish(&mut w, effect)?;
    assert_eq!(
        String::from_utf8(materialize(&w)?)?,
        raw.replace("A12", "乙").replace("a34", "乙")
    );
    w.update(WritingMsg::Undo)?;
    assert_eq!(materialize(&w)?, raw.as_bytes());
    Ok(())
}

fn materialize(w: &Writing) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    w.write_to(&mut out)?;
    Ok(out)
}
fn txt(s: &str) -> anyhow::Result<Writing> {
    Ok(Writing::txt(&mut Cursor::new(s), Some(TextEncoding::Utf8))?)
}
fn theme() -> Theme {
    Theme::corporate_clean_light()
}

#[test]
fn blank_markdown_lines_share_the_manuscript_margin_and_native_caret() -> Test {
    let mut w = Writing::markdown(String::new())?;
    let bounds = iced::Rectangle {
        x: 10.,
        y: 80.,
        width: 1000.,
        height: 400.,
    };
    for source in [false, true] {
        let mut previous = 0.;
        for (i, at) in [0, 1, 2].into_iter().enumerate() {
            if !source && i > 0 {
                w.key(Key::Enter, false)?;
            }
            w.select(at, at)?;
            w.frame(bounds.width, bounds.height, &theme())?;
            assert_eq!(w.caret.x, markdown_inset(1000.));
            assert!(
                w.caret.height >= 16. && w.caret.y > previous,
                "{:?}",
                w.caret
            );
            let window = w.input_window()?;
            let snapshot = w.snapshot(&window, bounds, 1.);
            let active = snapshot
                .carets
                .iter()
                .find(|(p, _)| *p == window.head)
                .expect("native caret")
                .1;
            assert_eq!(active.left, (bounds.x as f64 + w.caret.x) as i32);
            previous = w.caret.y;
        }
        w.update(WritingMsg::ToggleMode)?;
    }
    w.insert("中文")?;
    assert_eq!(w.source(), Some("\n\n中文"));
    let mut indented = Writing::markdown("   \n下一段".into())?;
    indented.select(3, 3)?;
    indented.frame(bounds.width, bounds.height, &theme())?;
    assert!(indented.caret_visible && indented.caret.x > markdown_inset(1000.));
    Ok(())
}

#[test]
fn code_block_and_footer_share_a_continuous_surface() -> Test {
    use wenlan_model::drawing::ColorToken as T;
    let mut w = Writing::markdown("~~~rust\nlet x = 42;\nlet y = 7;\n~~~\n".into())?;
    let colors = w.theme.apply(&theme());
    let c = colors.color(T::CodeSurface);
    let frame = w.frame(840., 300., &theme())?;
    let pixels = frame.cpu(840, 300, 1.)?;
    let region = w.fence_regions[0].0;
    let x = (region.x + 256.) as usize;
    let footer = w
        .tools
        .iter()
        .find(|(_, _, m)| matches!(m, WritingMsg::LanguagePicker))
        .expect("language control")
        .0;
    for y in (region.y + 4.) as usize..(footer.y + footer.height / 2.) as usize {
        let offset = (y * 840 + x) * 4;
        assert_eq!(
            &pixels[offset..offset + 4],
            &[c.r, c.g, c.b, c.a],
            "code background at y={y}"
        );
    }
    Ok(())
}

#[test]
fn ribbon_reflects_cursor_formatting_history_and_editor_modes() -> Test {
    use markdown::InlineKind;
    let mut w = Writing::markdown("<u>中文</u> **bold** tail".into())?;
    let content = "<u>".len();
    w.select(content, content + "中文".len())?;
    w.frame(800., 300., &theme())?;
    assert!(w.ribbon_active(&WritingMsg::Mark("<u>")));
    assert!(!w.ribbon_active(&WritingMsg::Mark("**")));
    let Body::Markdown { doc, .. } = &mut w.body else {
        unreachable!()
    };
    doc.select(doc.source().len(), doc.source().len())?;
    assert!(doc.visible(0..1)?.iter().any(|p| {
        p.pieces
            .iter()
            .any(|run| run.text == "中文" && run.marks.contains(&InlineKind::Underline))
    }));
    w.frame(800., 300., &theme())?;
    assert!(!w.ribbon_active(&WritingMsg::Mark("<u>")));
    for message in [
        WritingMsg::Focus,
        WritingMsg::Typewriter,
        WritingMsg::ToggleMode,
        WritingMsg::OpenFind,
    ] {
        assert!(!w.ribbon_active(&message));
        w.update(message.clone())?;
        assert!(w.ribbon_active(&message));
        w.update(message.clone())?;
        assert!(!w.ribbon_active(&message));
    }
    let mut t = txt("first\nsecond")?;
    t.update(WritingMsg::Bookmark)?;
    assert!(t.ribbon_active(&WritingMsg::Bookmark));
    t.select(6, 6)?;
    assert!(!t.ribbon_active(&WritingMsg::Bookmark));
    Ok(())
}

#[test]
fn markdown_preview_source_and_inline_fence_controls_preserve_the_original() -> Test {
    let raw = "# 项目进度\r\n\r\n```ts\r\nconst value = 4;\r\n```\r\n\r\n末段\r\n";
    let mut bound = b"\xef\xbb\xbf".to_vec();
    bound.extend_from_slice(raw.as_bytes());
    let mut w = Writing::markdown_bytes(bound.clone())?;
    w.frame(720., 540., &theme())?;
    assert!(
        !w.tools
            .iter()
            .any(|(_, _, m)| matches!(m, WritingMsg::CopyCode))
    );
    let (fence, _) = w.fence_regions[0];
    assert!(w.hover_fence(fence.x as f32 + 2., fence.y as f32 + 2.));
    w.frame(720., 540., &theme())?;
    let (copy, ..) = w
        .tools
        .iter()
        .find(|(_, _, m)| matches!(m, WritingMsg::CopyCode))
        .expect("inline copy button");
    let Effect::Copy(code) = w.pointer_down(copy.x as f32 + 2., copy.y as f32 + 2., false)? else {
        anyhow::bail!("copy action")
    };
    assert_eq!(code, "const value = 4;\r\n");
    let range = w.selected();
    w.toggle_mode();
    w.frame(720., 420., &theme())?;
    w.toggle_mode();
    assert_eq!(range, w.selected());
    w.update(WritingMsg::LanguagePicker)?;
    w.update(WritingMsg::LanguageQuery("ru".into()))?;
    w.update(WritingMsg::Language("rust".into()))?;
    assert_eq!(w.source(), Some(raw.replacen("ts", "rust", 1).as_str()));
    w.update(WritingMsg::Undo)?;
    assert_eq!(materialize(&w)?, bound);
    let at = raw.find("4;").unwrap();
    w.jump_source_byte(at)?;
    w.frame(720., 420., &theme())?;
    w.insert("2")?;
    let Body::Markdown { doc, .. } = &w.body else {
        unreachable!()
    };
    assert_eq!(doc.last_work.highlighted_lines, 1);
    assert!(!doc.last_work.reindexed);
    assert_eq!(w.fence_edits.len(), 1);
    assert!(w.fence_latency().is_some());
    w.update(WritingMsg::ToggleFold)?;
    let id = w.fence().unwrap();
    assert!(matches!(&w.body,Body::Markdown{doc,..} if doc.is_folded(id)));
    Ok(())
}

#[test]
fn ime_utf16_replacement_is_one_undo_and_stale_snapshot_is_rejected() -> Test {
    let raw = "起😀中\n第二行";
    for mut w in [Writing::markdown(raw.into())?, txt(raw)?] {
        w.jump_source_byte("起".len())?;
        w.key(Key::Right, true)?;
        let bounds = iced::Rectangle {
            x: 80.,
            y: 50.,
            width: 600.,
            height: 180.,
        };
        w.frame(bounds.width, bounds.height, &theme())?;
        let window = w.input_window()?;
        assert_eq!(window.head - window.anchor, 2);
        let host = w.snapshot(&window, bounds, 1.5);
        assert_eq!(host.selection, 1..3);
        assert!(
            host.carets.iter().any(|(i, r)| *i == window.head
                && r.left >= 120
                && r.top >= 75
                && r.right > r.left)
        );
        w.ime_select(&window, 1..3, true)?;
        assert!(w.input_window()?.head < w.input_window()?.anchor);
        w.set_preedit(Some(("ni'hao".into(), None)));
        w.frame(bounds.width, bounds.height, &theme())?;
        assert_eq!(materialize(&w)?, raw.as_bytes());
        let composing = w.snapshot(&window, bounds, 1.5);
        assert_eq!(composing.text, "起ni'hao中\n第二行");
        assert_eq!(composing.selection, 7..7);
        let (before, _) = composing.text_rect(1..2).expect("preedit first glyph");
        let (after, _) = composing.text_rect(7..8).expect("shifted suffix");
        assert!(after.left > before.left);
        let moved = w.snapshot(
            &window,
            iced::Rectangle {
                x: bounds.x - 25.,
                ..bounds
            },
            1.5,
        );
        assert!(moved.text_rect(1..2).unwrap().0.left < before.left);
        w.apply_ime(&window, 1..3, "你好")?;
        assert_eq!(materialize(&w)?, "起你好中\n第二行".as_bytes());
        assert!(w.apply_ime(&window, 1..3, "重复").is_err());
        w.update(WritingMsg::Undo)?;
        assert_eq!(materialize(&w)?, raw.as_bytes());
        w.update(WritingMsg::Redo)?;
        assert_eq!(materialize(&w)?, "起你好中\n第二行".as_bytes());
    }
    Ok(())
}

#[test]
fn text_formats_detect_preview_convert_and_restore_exact_source_bytes() -> Test {
    let bytes = [0xd6, 0xd0, b'\r', b'\n', 0xce, 0xc4, b'\n'];
    let detected = Writing::txt(&mut Cursor::new(bytes), None);
    assert!(matches!(
        detected,
        Err(wenlan_doc::text::Error::EncodingChoice(_))
    ));
    let mut w = Writing::txt(&mut Cursor::new(bytes), Some(TextEncoding::Gbk))?;
    assert_eq!(w.note_text()?, "中\n文\n");
    assert_eq!(materialize(&w)?, bytes);
    assert!(w.status().contains("混合"));
    w.update(WritingMsg::Encoding(TextEncoding::Utf16Be))?;
    w.update(WritingMsg::Bom)?;
    w.update(WritingMsg::Ending(LineEnding::Cr))?;
    let result = materialize(&w)?;
    assert!(result.starts_with(&[0xfe, 0xff]));
    assert!(w.status().contains("UTF-16BE"));
    let converted = Writing::txt(&mut Cursor::new(result), None)?;
    assert_eq!(converted.note_text()?, w.note_text()?);
    for _ in 0..3 {
        w.update(WritingMsg::Undo)?;
    }
    assert_eq!(materialize(&w)?, bytes);
    let mut emoji = txt("😀")?;
    assert!(
        emoji
            .update(WritingMsg::Encoding(TextEncoding::Gbk))
            .is_err()
    );
    assert_eq!(materialize(&emoji)?, "😀".as_bytes());
    Ok(())
}

#[test]
fn txt_finding_and_replacing_drive_the_actual_async_editor_job() -> Test {
    let original = "零 😀\r\n查找 😀\n查找\r末尾";
    let mut w = txt(original)?;
    w.update(WritingMsg::Query("查找".into()))?;
    let first = w.update(WritingMsg::Search)?;
    finish(&mut w, first)?;
    assert_eq!(w.panel.hits, vec![5..7, 11..13]);
    w.update(WritingMsg::HitResult(1))?;
    assert_eq!(w.slice(w.selected())?, "查找");
    w.update(WritingMsg::Replacement("结果!".into()))?;
    let work = w.update(WritingMsg::ReplaceAll)?;
    finish(&mut w, work)?;
    assert_eq!(
        materialize(&w)?,
        original.replace("查找", "结果!").as_bytes()
    );
    w.update(WritingMsg::Undo)?;
    assert_eq!(materialize(&w)?, original.as_bytes());
    Ok(())
}

#[test]
fn cancelling_or_advancing_revision_never_publishes_an_old_result() -> Test {
    let mut w = txt(&"旧项\n".repeat(3000))?;
    w.update(WritingMsg::Query("旧".into()))?;
    w.update(WritingMsg::Replacement("新".into()))?;
    let stale = w.update(WritingMsg::ReplaceAll)?;
    w.insert("仍在编辑")?;
    finish(&mut w, stale)?;
    assert!(w.note_text()?.starts_with("仍在编辑旧项\n旧项"));
    assert!(w.panel.hits.is_empty());
    let cancelled = w.update(WritingMsg::Search)?;
    w.update(WritingMsg::CancelJob)?;
    finish(&mut w, cancelled)?;
    assert!(w.panel.hits.is_empty());
    assert_eq!(w.status(), "已取消");
    let current = w.update(WritingMsg::Search)?;
    finish(&mut w, current)?;
    assert_eq!(w.panel.hits.len(), 1000);
    assert!(w.panel.limit);
    Ok(())
}

#[test]
fn pending_save_uses_frozen_piece_tree_and_line_tools_remain_undoable() -> Test {
    let mut w = txt("第一\r\nb  \nC\rd")?;
    let mut original = Vec::new();
    w.file_snapshot().write_to(&mut original)?;
    w.update(WritingMsg::Goto("2".into()))?;
    w.update(WritingMsg::Go)?;
    let second = w.selection();
    w.update(WritingMsg::Bookmark)?;
    w.update(WritingMsg::Line(LineCommand::TrimEnd))?;
    assert!(w.note_text()?.contains("\nb\nC\n"));
    w.update(WritingMsg::Undo)?;
    assert_eq!(materialize(&w)?, original);
    w.update(WritingMsg::Goto("4".into()))?;
    w.update(WritingMsg::Go)?;
    w.update(WritingMsg::Bookmark)?;
    w.update(WritingMsg::NextBookmark(true))?;
    assert_eq!(w.selection(), second);
    let copy = w.file_snapshot();
    w.insert("新增")?;
    let mut frozen = vec![];
    copy.write_to(&mut frozen)?;
    assert_eq!(frozen, original);
    assert_ne!(materialize(&w)?, original);
    assert!(w.source().is_none());
    Ok(())
}

#[test]
fn hundred_mib_text_keeps_viewport_and_tsf_bounded_even_for_select_all() -> Test {
    let mut file = tempfile()?;
    let mut chunk = [b'a'; 64 * 1024];
    for i in (127..chunk.len()).step_by(128) {
        chunk[i] = b'\n';
    }
    for _ in 0..1600 {
        file.write_all(&chunk)?;
    }
    file.seek(SeekFrom::Start(0))?;
    let mut w = Writing::txt(&mut file, Some(TextEncoding::Utf8))?;
    assert_eq!(w.len(), 100 * 1024 * 1024);
    assert_eq!(w.count_lines(), 819201);
    w.update(WritingMsg::Goto("819200".into()))?;
    w.update(WritingMsg::Go)?;
    w.frame(800., 320., &theme())?;
    assert!(w.boxes.len() < 200);
    assert!(w.visible_rows <= 2);
    assert!(matches!(&w.body,Body::Text{doc,..} if doc.piece_count()<8192));
    w.key(Key::SelectAll, false)?;
    let window = w.input_window()?;
    assert!(window.truncated);
    assert!(window.text.len() <= 4096);
    w.apply_ime(&window, window.head..window.head, "新")?;
    assert_eq!(w.note_text()?, "新");
    w.update(WritingMsg::Undo)?;
    assert_eq!(w.len(), 100 * 1024 * 1024);
    Ok(())
}

#[test]
fn markdown_assets_require_verified_local_roots_and_match_theme_raster() -> Test {
    let dir = tempdir()?;
    let root = dir.path().join("approved");
    std::fs::create_dir(&root)?;
    let input = root.join("文稿.md");
    std::fs::write(&input, "")?;
    let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([13, 79, 32, 255]));
    image.save(root.join("图.png"))?;
    image.save(dir.path().join("外.png"))?;
    let mut w = Writing::markdown("# 图片\n\n![本地](图.png)\n\n![越界](../外.png)\n".into())?;
    w.bind_resources(&input, &[root])?;
    assert_eq!(w.image_refs.len(), 1);
    assert_eq!(w.image_bytes.len(), 1);
    assert!(w.status().contains("1 项图片"));
    let pixels = w.frame(450., 240., &theme())?.cpu(450, 240, 1.)?;
    assert!(pixels.chunks_exact(4).any(|p| p == [13, 79, 32, 255]));
    assert_eq!(pixels.len(), 450 * 240 * 4);
    let recolored = Theme::try_from_fn(|role| {
        let mut c = theme().color(role);
        if role == wenlan_model::drawing::ColorToken::Paper {
            c.r = 252;
            c.g = 254;
            c.b = 253;
        }
        c
    })?;
    let next = w.frame(450., 240., &recolored)?.cpu(450, 240, 1.)?;
    assert_eq!(&next[next.len() - 4..], &[252, 254, 253, 255]);
    let at = w.source().unwrap().find("图.png").unwrap();
    w.select(at, at + "图.png".len())?;
    w.insert("无此图.png")?;
    w.frame(450., 240., &theme())?;
    assert!(w.image_refs.is_empty());
    assert!(w.image_bytes.is_empty());
    w.update(WritingMsg::Undo)?;
    w.frame(450., 240., &theme())?;
    assert_eq!(w.image_refs.len(), 1);
    w.deactivate();
    assert!(w.boxes.is_empty());
    assert!(w.shaper.is_none());
    assert!(w.image_bytes.is_empty());
    w.frame(450., 240., &theme())?;
    assert_eq!(w.image_refs.len(), 1);
    Ok(())
}

#[test]
fn markdown_word_export_keeps_rich_runs_links_tables_and_fenced_code() -> Test {
    let dir = tempdir()?;
    let output = dir.path().join("实施记录.docx");
    let mut writer = Writing::markdown("# 实施记录\n\n**结果**与[链接](https://example.org/report)\n\n|产品|状态|\n|---|---|\n|桌面|完成|\n\n~~~rust\nfn main() {}\n~~~".into())?;
    let job = writer.start_word_export(output.clone())?;
    finish(&mut writer, job)?;
    let mut pkg =
        wenlan_ooxml::opc::Package::open(std::fs::File::open(output)?, Default::default())?;
    let doc = wenlan_ooxml::docx::Document::read(&mut pkg)?;
    let body = doc.try_body()?;
    assert_eq!(body.descendants("w", "tbl").len(), 1);
    assert!(!body.descendants("w", "hyperlink").is_empty());
    assert!(!body.descendants("w", "b").is_empty());
    assert!(body.text().contains("fn main() {}"));
    Ok(())
}

#[test]
fn export_writes_a_pdf_with_searchable_chinese_and_a_real_outline() -> Test {
    let dir = tempdir()?;
    let output = dir.path().join("文澜报告.pdf");
    let mut w=Writing::markdown("# 实施记录\n\n正文为中西文混排 Native Rust。\n\n```rust\nlet code = 7;\n```\n\n[本地链接](https://example.org)\n".into())?;
    let work = w.start_export(output.clone(), theme())?;
    finish(&mut w, work)?;
    assert!(w.status().contains("PDF"), "{}", w.status());
    let pdf = wenlan_pdf::PdfDocument::open(
        std::fs::File::open(output)?,
        Default::default(),
        &AtomicBool::new(false),
    )?;
    assert!(!pdf.pages().is_empty());
    assert!(
        !pdf.search_text("中西文混排", &AtomicBool::new(false))?
            .is_empty()
    );
    assert_eq!(
        pdf.navigation(&AtomicBool::new(false))?.outlines[0].title,
        "实施记录"
    );
    // A long fence spans physical pages. Its invisible off-page text must
    // never appear as duplicate search hits in other pages' content streams.
    let mut code = String::from("~~~text\n");
    for i in 0..145 {
        code.push_str(&format!("校样{i:03}\n"));
    }
    code.push_str("~~~\n");
    let mut long = Writing::markdown(code)?;
    let path = dir.path().join("分页代码.pdf");
    let job = long.start_export(path.clone(), theme())?;
    finish(&mut long, job)?;
    let pdf = wenlan_pdf::PdfDocument::open(
        std::fs::File::open(path)?,
        Default::default(),
        &AtomicBool::new(false),
    )?;
    assert!(pdf.pages().len() >= 3);
    for i in [0, 48, 49, 50, 96, 144] {
        assert_eq!(
            pdf.search_text(&format!("校样{i:03}"), &AtomicBool::new(false))?
                .len(),
            1
        );
    }
    Ok(())
}

#[test]
fn both_task_states_indent_body_text_equally() -> Test {
    let source = "标题\n\n- [x] 已完成\n- [ ] 待处理\n";
    let mut w = Writing::markdown(source.into())?;
    w.frame(740., 360., &theme())?;
    let start = |label: &str| -> Option<f64> {
        let offset = source.find(label)?;
        w.boxes.iter().find(|b| b.lo == offset).map(|b| b.rect.x)
    };
    let checked = start("已完成").expect("checked label");
    let empty = start("待处理").expect("unchecked label");
    assert!((checked - empty).abs() < 1.);
    assert!(empty - markdown_inset(740.) >= 20.);
    Ok(())
}

#[test]
fn table_task_and_reference_tools_resolve_against_live_source() -> Test {
    let original = "# 项目\n\n- [ ] 完成审阅\n\n| 名称 | A |\r\n| --- | --- |\n| B | 英文 |\n\n注释[^one]。\n\n[^one]: 原始说明";
    let mut w = Writing::markdown(original.into())?;
    w.frame(740., 640., &theme())?;
    let box_y = w
        .gutter
        .iter()
        .find(|(_, _, is_task)| *is_task)
        .unwrap()
        .0
        .start as f32
        + 1.;
    w.hit(markdown_inset(740.) as f32 + 6., box_y, false)?;
    assert!(w.source().unwrap().contains("- [x] 完成审阅"));
    assert_eq!(w.stats.done, 1);
    w.jump_source_byte(w.source().unwrap().find("名称").unwrap())?;
    w.key(Key::Tab, false)?;
    w.update(WritingMsg::Align(Alignment::Right))?;
    assert!(w.source().unwrap().contains("---:"));
    w.key(Key::InsertRow, false)?;
    assert!(
        w.source()
            .unwrap()
            .lines()
            .filter(|l| l.starts_with('|'))
            .count()
            > 3
    );
    let label = w.references.keys().next().unwrap().clone();
    let original_use = w.references[&label].uses[0].start;
    w.update(WritingMsg::JumpRef(label.clone(), None))?;
    assert_eq!(w.selected().start, w.references[&label].definition.start);
    w.update(WritingMsg::JumpRef(label, Some(0)))?;
    assert_eq!(w.selected().start, original_use);
    w.update(WritingMsg::JumpHeading(0))?;
    assert_eq!(w.selection(), (0, 0));
    Ok(())
}

#[test]
fn code_opening_line_completes_a_fence_and_inline_language_button_requests_focus() -> Test {
    let mut w = Writing::markdown(String::new())?;
    w.insert("~~~rust")?;
    w.key(Key::Enter, false)?;
    assert!(w.source().unwrap().contains("~~~rust"));
    assert!(w.source().unwrap().trim_end().ends_with("~~~"));
    w.insert("fn work() {")?;
    w.key(Key::Enter, false)?;
    w.insert("true")?;
    assert!(w.source().unwrap().contains("\n    true"));
    let code = match w.update(WritingMsg::CopyCode)? {
        Effect::Copy(v) => v,
        _ => anyhow::bail!("copy"),
    };
    assert!(!code.contains("~~~"));
    assert!(code.starts_with("fn work()"));
    w.frame(680., 360., &theme())?;
    let r = w
        .tools
        .iter()
        .find(|(_, _, m)| matches!(m, WritingMsg::LanguagePicker))
        .unwrap()
        .0;
    assert!(matches!(
        w.pointer_down(r.x as f32 + 1., r.y as f32 + 1., false)?,
        Effect::FocusLanguage
    ));
    assert!(w.panel_open());
    w.update(WritingMsg::LanguageQuery("py".into()))?;
    w.update(WritingMsg::Language("python".into()))?;
    assert!(w.source().unwrap().starts_with("~~~python"));
    Ok(())
}

#[test]
fn formula_and_mermaid_diagnostics_recover_and_source_selection_survives_mode_switch() -> Test {
    let original =
        "开头\n\n$$\n\\frac{x}{2}\n$$\n\n~~~mermaid\nflowchart LR\nA[输入] --> B[输出]\n~~~\n";
    let mut w = Writing::markdown(original.into())?;
    let view = w.frame(680., 520., &theme())?;
    assert!(view.cpu(680, 520, 1.)?.chunks_exact(4).any(|p| p[0] < 100));
    let start = original.find("flowchart").unwrap();
    w.select(start, start + "flowchart".len())?;
    w.insert("unknownDiagram")?;
    w.frame(680., 520., &theme())?;
    assert!(w.source().unwrap().contains("unknownDiagram"));
    let bad = w.source().unwrap().find("unknownDiagram").unwrap();
    w.select(bad, bad + "unknownDiagram".len())?;
    w.toggle_mode();
    let selection = w.selected();
    w.frame(320., 160., &theme())?;
    w.toggle_mode();
    assert_eq!(w.selected(), selection);
    w.insert("flowchart")?;
    assert_eq!(w.source(), Some(original));
    w.update(WritingMsg::Focus)?;
    w.update(WritingMsg::Typewriter)?;
    let Body::Markdown { doc, .. } = &w.body else {
        unreachable!()
    };
    assert!(doc.view.focus && doc.view.typewriter);
    Ok(())
}

#[test]
fn empty_documents_deleted_text_and_empty_fences_can_always_be_drawn() -> Test {
    let mut md = Writing::markdown_bytes(vec![])?;
    let mut text = Writing::txt(&mut Cursor::new([]), None)?;
    for w in [&mut md, &mut text] {
        w.frame(520., 390., &theme())?;
        w.insert("空文稿边界 🖋")?;
        w.key(Key::SelectAll, false)?;
        w.key(Key::Delete, false)?;
        w.frame(520., 390., &theme())?;
        assert!(materialize(w)?.is_empty());
        assert_eq!(w.input_window()?.text, "");
        w.update(WritingMsg::Undo)?;
        assert_eq!(materialize(w)?, "空文稿边界 🖋".as_bytes());
    }
    for fenced in ["```", "```rust\n```", "前段\r\n\r\n```rust\r\n```\r\n"] {
        let mut w = Writing::markdown(fenced.into())?;
        for _ in 0..2 {
            w.frame(520., 390., &theme())?;
            w.toggle_mode();
        }
        assert_eq!(materialize(&w)?, fenced.as_bytes());
    }
    Ok(())
}
