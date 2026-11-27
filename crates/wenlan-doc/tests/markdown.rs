use std::{collections::HashSet, io};
use wenlan_doc::markdown::{
    Alignment, BlockKind, Document, InlineKind, Mode, initial_mode, languages,
};
fn open(s: &str) -> Document {
    Document::open(s.into()).unwrap()
}
fn code(d: &Document) -> usize {
    d.blocks()
        .iter()
        .position(|b| matches!(b.kind, BlockKind::Fence { .. }))
        .unwrap()
}

#[test]
fn writing_tools_disk_utf8_threshold() {
    let mut s = "界".repeat(87381);
    assert_eq!(initial_mode(&s, true), Mode::Preview);
    s.push('a');
    assert_eq!(s.len(), 262144);
    assert_eq!(initial_mode(&s, true), Mode::Source);
    assert_eq!(initial_mode(&s, false), Mode::Preview);
}
#[test]
fn writing_tools_literal_search_across_marks_stops_at_objects() {
    let s = "系**统**![image](x)A.\n\na.😀";
    let d = open(s);
    let hits = d.search("系统", true);
    assert_eq!(hits.len(), 1);
    assert_eq!(&s[hits[0].clone()], "系**统");
    assert!(d.search("统A", false).is_empty());
    assert!(d.search(".a", false).is_empty());
    assert_eq!(d.search("a.", false).len(), 2);
    assert_eq!(d.search("a.", true).len(), 1);
    assert_eq!(open(&"A".repeat(60_000)).search("a", false).len(), 10_001);
    assert_eq!(open("literal: [x]. $").search("[x].", false), vec![9..13]);
}
#[test]
fn writing_tools_unicode_patch_mixed_eol() {
    let src = "😀记录\r\n甲\n乙\r丙\r\n";
    let mut d = open(src);
    d.apply_normalized_source("😀记录\n甲\n展开\n乙\n丙\n")
        .unwrap();
    assert_eq!(d.source(), "😀记录\r\n甲\n展开\r\n乙\r丙\r\n");
    d.apply_normalized_source("😀记录\n甲\n乙\n丙\n").unwrap();
    assert_eq!(d.source(), src);
    let rev = d.revision;
    d.apply_normalized_source("😀记录\n甲\n乙\n丙\n").unwrap();
    assert_eq!(d.revision, rev);
    let fenced_math = open("$$\nx_1 / y_1\n$$");
    assert_eq!(fenced_math.blocks()[0].kind, BlockKind::Math);
    assert!(fenced_math.contains_source_only_constructs());
}
#[test]
fn writing_tools_figures_and_delimiters() {
    let s = [
        "片段 `$hidden$`；$x^2$。",
        "\\$ignore$ and $10 and $20",
        "```js",
        "$no$",
        "```",
        "$$",
        "a + b",
        "$$",
        "~~~~mermaid",
        "flowchart LR",
        "  A --> B",
        "~~~~",
        "```math",
        "a^2",
        "```",
    ]
    .join("\r\n");
    let mut d = open(&s);
    let ps = d.print_blocks(0..d.blocks().len()).unwrap();
    let mut got = Vec::new();
    for p in ps {
        for m in p.marks.iter().filter(|m| m.kind == InlineKind::Math) {
            got.push((
                d.line_at(m.range.start) + 1,
                "inline",
                s[m.range.clone()].trim_matches('$').into(),
            ));
        }
        if let Some(m) = p.math {
            got.push((d.line_at(p.range.start) + 1, "math", m));
        }
        if p.diagram.is_some() {
            got.push((
                d.line_at(p.range.start) + 1,
                "mermaid",
                d.extract_code(p.block)
                    .unwrap()
                    .trim_end()
                    .replace("\r\n", "\n"),
            ));
        }
    }
    assert_eq!(
        got,
        vec![
            (1, "inline", "x^2".to_owned()),
            (6, "math", "a + b".into()),
            (9, "mermaid", "flowchart LR\n  A --> B".into()),
            (13, "math", "a^2".into())
        ]
    );
}
#[test]
fn interop_exact_final_739_bytes_and_editable_retarget() -> io::Result<()> {
    let base = include_str!("fixtures/markdown-interop.md")
        .replace("\r\n", "\n")
        .replace('\n', "\r\n");
    let mut d = open(&base);
    assert_eq!(base.matches("\r\n").count(), 32);
    assert_eq!(base.len(), 704);
    for text in [" · 初校", " · 定稿"] {
        let end = d.line_range(0).unwrap().end;
        d.replace(end..end, text)?;
    }
    let end = d.source().find("同一份文稿。").unwrap() + "同一份文稿。".len();
    d.replace(end..end, "砚页复核。")?;
    assert_eq!(d.source().len(), 739);
    assert_eq!(d.source().matches("\r\n").count(), 32);
    let refs = d.references();
    for name in ["guide", "^ink"] {
        assert_eq!(refs[name].uses.len(), 2);
        assert_ne!(refs[name].uses[0], refs[name].uses[1]);
    }
    assert_eq!(refs["guide"].target, "https://example.org/handbook");
    let diagrams = d
        .print_blocks(0..d.blocks().len())?
        .into_iter()
        .filter(|p| p.diagram.is_some())
        .count();
    assert_eq!(diagrams, 2);
    let target = "https://example.org/handbook";
    let at = d.source().find(target).unwrap();
    d.replace(at..at + target.len(), "relative.md")?;
    assert_eq!(d.references()["guide"].target, "relative.md");
    for _ in 0..4 {
        assert!(d.undo()?)
    }
    assert_eq!(d.source().as_bytes(), base.as_bytes());
    Ok(())
}
#[test]
fn ast_marks_live_and_source_modes_share_selection_scroll_history() -> io::Result<()> {
    let raw = "---\r\nlang: zh\r\n---\r\n\n**粗体** *斜体* ~~删~~ `代码` [链](u) ![图](a) $x^2$ [^f]\r\n\n[^f]: 脚注\n\n<div data-a='x'>原</div>\r\n~~~~custom\nkeep\r\n~~~~";
    let mut d = open(raw);
    let i = d.block_at(raw.find("粗体").unwrap());
    for token in [
        "**粗体**",
        "*斜体*",
        "~~删~~",
        "`代码`",
        "[链](u)",
        "![图](a)",
        "$x^2$",
        "[^f]",
    ] {
        let pos = raw.find(token).unwrap() + 1;
        d.select(pos, pos)?;
        assert!(d.visible(i..i + 1)?[0].text.contains(token), "{token}");
    }
    d.select(0, 0)?;
    let clean = &d.visible(i..i + 1)?[0];
    assert!(!clean.text.contains("**"));
    assert_eq!(clean.marks.len(), 8);
    let at = raw.find("粗体").unwrap();
    d.select(at, at + "粗体".len())?;
    d.view.scroll_byte = at;
    let view = d.view.clone();
    d.toggle_mode();
    assert_eq!(d.view.head, view.head);
    assert_eq!(d.view.scroll_byte, at);
    d.replace(at..at + "粗体".len(), "新版")?;
    d.toggle_mode();
    assert!(d.undo()?);
    assert_eq!(d.source(), raw);
    assert_eq!(d.view.head, view.head);
    assert!(d.redo()?);
    assert_eq!(d.source(), raw.replacen("粗体", "新版", 1));
    Ok(())
}
#[test]
fn grammars_registry_incremental_multiline_convergence_and_unchanged_zero() -> io::Result<()> {
    assert_eq!(languages::LANGUAGES.len(), 192);
    assert_eq!(
        languages::LANGUAGES.iter().collect::<HashSet<_>>().len(),
        192
    );
    for (alias, n) in [
        ("py", "python"),
        ("ts", "typescript"),
        ("JS", "javascript"),
        ("rs", "rust"),
        ("cpp", "cpp"),
        ("c++", "cpp"),
        ("sh", "bash"),
        ("yml", "yaml"),
        ("md", "markdown"),
        ("sql", "sql"),
    ] {
        assert_eq!(languages::normalize(alias), n);
        assert_eq!(languages::suggestions(alias)[0], n);
    }
    assert!(languages::suggestions("jvspt").contains(&"javascript"));
    let mut d = open(
        "```rust  title\r\nlet a=1;\r\nlet b=2;\r\nlet c=3;\r\nlet d=4;\r\n```\n\n~~~python\nx=3\n~~~",
    );
    let other = d.blocks().len() - 1;
    let prev = d.highlight(other)?;
    let initial = d.highlight(0)?;
    assert!(
        initial
            .iter()
            .map(|h| h.color)
            .collect::<HashSet<_>>()
            .len()
            > 1
    );
    let at = d.source().find("1;").unwrap();
    d.replace(at..at + 1, "5")?;
    assert_eq!(d.last_work.blocks, vec![0]);
    assert_eq!(d.last_work.highlighted_lines, 1);
    d.highlight(other)?;
    assert_eq!(d.last_work.blocks, vec![0]);
    assert_eq!(d.highlight(other)?, prev);
    let at = d.source().find("let b").unwrap();
    d.replace(at..at, "/*")?;
    assert!(d.last_work.highlighted_lines >= 3);
    assert_eq!(d.last_work.blocks, vec![0]);
    let old = d.source().to_owned();
    d.set_language(0, "py")?;
    assert_eq!(d.source(), old.replacen("rust", "python", 1));
    assert_eq!(d.last_work.blocks, vec![0]);
    assert!(d.extract_code(0)?.ends_with("\r\n"));
    Ok(())
}
#[test]
fn code_editing_fences_pairs_indentation_fold() -> io::Result<()> {
    for marker in ["```", "~~~~"] {
        let typed = format!("{marker}rs");
        let mut d = open(&typed);
        d.select(typed.len(), typed.len())?;
        d.enter(4)?;
        assert_eq!(d.source(), format!("{typed}\n\n{marker}"));
        assert_eq!(d.view.head, typed.len() + 1);
        d.type_pair('{')?;
        assert!(d.extract_code(0)?.contains("{}"));
        d.backspace(4)?;
        assert_eq!(d.extract_code(0)?, "\n");
        d.type_pair('(')?;
        let current = d.source().to_owned();
        d.type_pair(')')?;
        assert_eq!(d.source(), current);
        let at = d.blocks()[0].body.start;
        d.replace(at..at + 2, "if x {")?;
        d.enter(4)?;
        assert!(d.extract_code(0)?.contains("if x {\n    "));
        d.backspace(4)?;
        assert_eq!(d.extract_code(0)?, "if x {\n\n");
        let r = d.blocks()[0].body.clone();
        d.select(r.start, r.end)?;
        d.indent_selection(2, false)?;
        assert!(d.extract_code(0)?.starts_with("  if"));
        d.indent_selection(2, true)?;
        assert!(d.extract_code(0)?.starts_with("if"));
        d.toggle_fold(0)?;
        let p = d.visible(0..1)?;
        assert!(p[0].folded && p[0].text.contains("rs") && p[0].text.contains("2 lines"));
        d.toggle_fold(0)?;
        assert!(!d.visible(0..1)?[0].folded);
    }
    Ok(())
}
#[test]
fn diagram_diagnostic_original_bytes_and_repair() -> io::Result<()> {
    let mut d = open("上文\r\n\r\n~~~mermaid\r\ngantt\r\n~~~\r\n");
    let i = code(&d);
    let p = d.visible(i..i + 1)?.remove(0);
    let (r, _) = p.diagnostic.unwrap();
    assert_eq!(&d.source()[r.clone()], "gantt");
    assert!(p.show_source);
    d.replace(r, "flowchart LR\r\nA --> B")?;
    let p = d.visible(i..i + 1)?.remove(0);
    assert!(p.show_source && p.diagram.is_some() && p.diagnostic.is_none());
    d.select(0, 0)?;
    assert!(!d.visible(i..i + 1)?[0].show_source);
    Ok(())
}
#[test]
fn table_surgical_navigation_and_list_tools() -> io::Result<()> {
    let mut d = open("上\r\n\r\n| 列1 | 列2 |");
    d.select(d.source().len(), d.source().len())?;
    d.enter(2)?;
    assert!(d.source().contains("| --- | --- |\r\n|   |   |"));
    d.table_tab(false)?;
    d.table_tab(false)?;
    assert_eq!(d.source().matches("|   |   |").count(), 2);
    d.table_tab(true)?;
    d.table_insert_below()?;
    assert_eq!(d.source().matches("|   |   |").count(), 3);
    d.set_alignment(1, Alignment::Center)?;
    assert!(d.source().contains("| --- | :---: |"));
    d.align_pipes()?;
    assert!(d.source().starts_with("上\r\n\r\n"));
    d.undo()?;
    let mut d = open("1. one\r\n2. two\n3. three\r\n\n* [x] 完成\n> 摘要\r");
    d.select(6, 6)?;
    d.enter(2)?;
    assert!(d.source().starts_with("1. one\r\n2. \r\n3. two\n4. three"));
    d.enter(2)?;
    assert!(d.source().starts_with("1. one\r\n\r\n3."));
    let ln = d.line_at(d.source().find("[x]").unwrap());
    let before = d.source().to_owned();
    d.toggle_task(ln)?;
    assert_eq!(d.source(), before.replacen("[x]", "[ ]", 1));
    let end = d.line_range(ln).unwrap().end;
    d.select(end, end)?;
    d.enter(2)?;
    assert!(d.source().contains("完成\r\n* [ ] "));
    Ok(())
}
#[test]
fn writing_outline_statistics_focus_url_and_asset_root() -> io::Result<()> {
    let mut d =
        open("# 计划\n\n## 子项\n\n- [x] 完成\n- [ ] 写作\n\nHello world\n\n```rs\nlet x=1;\n```");
    let out = d.outline();
    assert_eq!(out[1].parent, Some(0));
    let at = d.source().find("Hello").unwrap();
    d.select(at, at + 5)?;
    assert_eq!(d.active_heading(), Some(1));
    d.view.focus = true;
    d.view.typewriter = true;
    assert_eq!(d.scroll_target(250., 200.), Some(150.));
    assert!(d.focus_mask(d.block_at(at)));
    assert!(!d.focus_mask(0));
    let stats = d.statistics();
    assert_eq!(
        (
            stats.tasks,
            stats.done,
            stats.code_lines,
            stats.chinese,
            stats.words
        ),
        (2, 1, 1, 8, 2)
    );
    d.paste("https://example.org")?;
    assert!(d.source().contains("[Hello](https://example.org)"));
    d.toggle_fold(0)?;
    assert_eq!(d.visible(0..d.blocks().len())?.len(), 1);
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("docs");
    std::fs::create_dir(&root)?;
    std::fs::write(root.join("图.png"), b"test")?;
    std::fs::write(dir.path().join("out"), b"test")?;
    assert_eq!(
        wenlan_doc::markdown::resolve_resource(
            &root.join("a.md"),
            "图.png".as_ref(),
            std::slice::from_ref(&root)
        )?,
        root.join("图.png").canonicalize()?
    );
    assert!(
        wenlan_doc::markdown::resolve_resource(
            &root.join("a.md"),
            "../out".as_ref(),
            &[root.clone()]
        )
        .is_err()
    );
    Ok(())
}
