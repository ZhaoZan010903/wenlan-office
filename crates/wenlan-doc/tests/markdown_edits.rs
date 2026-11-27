use std::io;
use wenlan_doc::markdown::{BlockKind, Document, InsertBlock, Patch};

#[test]
fn preview_writes_minimal_source_preserves_author_bytes_and_undo_across_modes() -> io::Result<()> {
    let source = "---\r\nx: 1\r\n---\n\n前 **强调文本** 后。\r\n\r\n<div>\n不改\n</div>\r\n";
    let mut d = Document::open(source.into())?;
    let i = d.block_at(source.find("前").unwrap());
    let text = &d.visible(i..i + 1)?[0].text;
    let from = text.find("调文").unwrap();
    d.replace_presented(i, from..from + "调文".len(), "调过")?;
    assert_eq!(d.source(), source.replacen("强调文本", "强调过本", 1));
    d.toggle_mode();
    d.undo()?;
    assert_eq!(d.source(), source);
    let reversed = vec![
        Patch {
            range: 7..9,
            text: "1".into(),
        },
        Patch {
            range: 8..10,
            text: "2".into(),
        },
    ];
    assert!(d.transaction(reversed, 0, 0).is_err());
    assert_eq!(d.source(), source);
    Ok(())
}

#[test]
fn source_viewport_backlinks_and_slash_insertions_share_positions() -> io::Result<()> {
    let raw = "# 首\r\n\n甲[^n]，乙[^n]。\r\n\r\n[^n]: 脚注\r/";
    let mut d = Document::open(raw.into())?;
    let view = d.source_lines(1..3)?;
    assert_eq!(view[0].eol, "\n");
    assert_eq!(view[1].eol, "\r\n");
    assert_eq!(&raw[view[1].bytes.clone()], view[1].text);
    d.jump_reference("^n", None)?;
    assert_eq!(d.view.head, raw.rfind("[^n]").unwrap());
    d.jump_reference("^n", Some(1))?;
    assert_eq!(d.view.head, raw.find("乙").unwrap() + "乙".len());
    d.jump_heading(0)?;
    assert_eq!(d.view.scroll_byte, 0);
    let slash = raw.len() - 1;
    d.insert_block(slash..raw.len(), InsertBlock::Math)?;
    assert!(d.source().ends_with("$$\r\n\r\n$$"));
    assert!(matches!(d.blocks().last().unwrap().kind, BlockKind::Math));
    d.undo()?;
    assert_eq!(d.source(), raw);
    Ok(())
}
#[test]
fn untouched_fence_cache_survives_structural_edit_above_it() -> io::Result<()> {
    let mut d = Document::open("one\n\n```rs\nlet x = 1;\n```\n\n~~~js\nlet y=1;\n~~~".into())?;
    let last = d.blocks().len() - 1;
    d.highlight(last)?;
    d.replace(0..0, "# hi\n\n")?;
    let last = d.blocks().len() - 1;
    let s = d.highlight(last)?;
    assert!(!s.is_empty());
    assert_eq!(d.last_work.highlighted_lines, 0);
    assert!(d.last_work.blocks.is_empty());
    d.select(d.blocks()[last].body.start, d.blocks()[last].body.start)?;
    d.toggle_fold(last)?;
    assert!(d.visible(last..last + 1)?[0].folded);
    assert!(!d.print_blocks(last..last + 1)?[0].folded);
    Ok(())
}
#[test]
fn code_enter_handles_every_indent_trigger_and_typed_quotations() -> io::Result<()> {
    for c in ['{', ':', '(', '['] {
        let mut d = Document::open(format!("~~~python\n    x{c}\n~~~"))?;
        let at = d.line_range(1).unwrap().end;
        d.select(at, at)?;
        d.enter(2)?;
        assert!(d.extract_code(0)?.ends_with("\n      \n"));
        d.backspace(2)?;
        assert!(d.extract_code(0)?.ends_with("\n    \n"));
    }
    for (left, right) in [
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('"', '"'),
        ('\'', '\''),
        ('`', '`'),
    ] {
        let mut d = Document::open(String::new())?;
        d.type_pair(left)?;
        assert_eq!(d.source(), format!("{left}{right}"));
        d.type_pair(right)?;
        assert_eq!(d.view.head, 2);
        d.select(1, 1)?;
        d.backspace(4)?;
        assert!(d.source().is_empty());
        assert!(d.undo()?);
        assert_eq!(d.source(), format!("{left}{right}"));
    }
    Ok(())
}
