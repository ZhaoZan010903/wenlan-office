use std::io;
use wenlan_doc::markdown::{Document, GrammarCoverage, grammar_coverage, languages::LANGUAGES};
use wenlan_model::drawing::ColorToken;

#[test]
fn registry_exposes_language_specific_and_conservative_fallback_tiers() -> io::Result<()> {
    let mut tiers = [0; 4];
    for &lang in LANGUAGES {
        let i = match grammar_coverage(lang) {
            GrammarCoverage::Bundled => 0,
            GrammarCoverage::Related => 1,
            GrammarCoverage::Lexical => 2,
            GrammarCoverage::PlainText => 3,
        };
        tiers[i] += 1;
    }
    println!(
        "grammar tiers bundled={} related={} lexical={} plain={}",
        tiers[0], tiers[1], tiers[2], tiers[3]
    );
    for (language, body) in [
        (
            "ts",
            "interface Person {\n  name: string;\n}\nconst one: Person = { name: '文' };\n",
        ),
        ("powershell", "<# first\ncomment #>\nWrite-Host \"one\"\n"),
        (
            "dockerfile",
            "FROM busybox\nARG value=one\nRUN echo \"$value\"\n",
        ),
    ] {
        assert_eq!(
            grammar_coverage(language),
            GrammarCoverage::Bundled,
            "{language}"
        );
        let mut doc = Document::open(format!("~~~{language}\n{body}~~~\n\n~~~rs\nlet y=2;\n~~~"))?;
        let other = doc.blocks().len() - 1;
        doc.highlight(other)?;
        let spans = doc.highlight(0)?;
        assert!(
            spans.iter().any(|s| s.color != ColorToken::Text),
            "{language}"
        );
        let at = doc.source().find("one").unwrap();
        doc.replace(at..at + 3, "two")?;
        assert_eq!(doc.last_work.blocks, vec![0]);
        assert_eq!(doc.last_work.highlighted_lines, 1);
        doc.highlight(other)?;
        assert_eq!(doc.last_work.blocks, vec![0]);
    }
    assert_eq!(tiers.iter().sum::<usize>(), 192);
    assert_eq!(tiers[3], 1);
    assert_eq!(grammar_coverage("plaintext"), GrammarCoverage::PlainText);
    assert_eq!(
        grammar_coverage("unknown-WenLan-fence"),
        GrammarCoverage::PlainText
    );
    let rare = LANGUAGES
        .iter()
        .find(|l| grammar_coverage(l) == GrammarCoverage::Lexical)
        .unwrap();
    let mut d = Document::open(format!("```{rare}\nif x 341 \"text\"\n```"))?;
    let tokens = d.highlight(0)?;
    for token in [
        ColorToken::SyntaxKeyword,
        ColorToken::SyntaxNumber,
        ColorToken::SyntaxString,
    ] {
        assert!(tokens.iter().any(|t| t.color == token))
    }
    Ok(())
}
#[test]
fn rust_sample_exposes_all_seven_syntax_roles() -> io::Result<()> {
    use ColorToken::*;
    let mut doc=Document::open("~~~rust\n#[inline]\npub fn patch_line(n: usize) -> usize {\n // 回写\n debug!(\"UTF-8\"); n + 64\n}\n~~~".into())?;
    let spans = doc.highlight(0)?;
    let roles = spans
        .iter()
        .map(|s| s.color)
        .collect::<std::collections::HashSet<_>>();
    for expected in [
        SyntaxKeyword,
        SyntaxFunction,
        SyntaxType,
        SyntaxString,
        SyntaxNumber,
        SyntaxMacro,
        SyntaxComment,
    ] {
        assert!(roles.contains(&expected), "missing {expected:?}: {spans:?}");
    }
    Ok(())
}

#[test]
fn across_mark_preview_replacement_removes_empty_wrappers_in_one_undo() -> io::Result<()> {
    let src = "# head\n\n系**统**输出";
    let mut d = Document::open(src.into())?;
    let block = d.block_at(src.find('系').unwrap());
    d.replace_presented(block, 0.."系统".len(), "文澜")?;
    assert_eq!(d.source(), "# head\n\n文澜输出");
    d.undo()?;
    assert_eq!(d.source(), src);
    Ok(())
}
