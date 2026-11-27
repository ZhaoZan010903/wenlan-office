use std::io::{Cursor, Result};
use wenlan_ooxml::{
    docx::*,
    opc::{Limits, Package},
};
fn w(s: &str) -> Element {
    Element::word(s)
}
fn pos(paragraph: usize, character: usize) -> Position {
    Position {
        paragraph,
        character,
    }
}
fn who(author: &str) -> Reviewer<'_> {
    Reviewer {
        author,
        date: "2026-11-26T10:00:00Z",
    }
}
fn d(ps: &[&str]) -> Document {
    let mut d = Document::new();
    d.body_mut()
        .children
        .retain(|n| !n.as_element().is_some_and(|p| p.is("w", "p")));
    for text in ps {
        d.insert_block(paragraph(text)).unwrap()
    }
    d
}
fn content(doc: &Document) -> Vec<String> {
    doc.body()
        .children_named("w", "p")
        .map(|p| p.descendants("w", "t").iter().map(|e| e.text()).collect())
        .collect()
}
fn round(d: &Document) -> Result<Document> {
    let mut buf = vec![];
    d.write_new(&mut buf)?;
    Document::read(&mut Package::open(Cursor::new(buf), Limits::default())?)
}
#[test]
fn revision1_cross_paragraph_delete_paste_split_native_marks_and_undo() -> Result<()> {
    for (end, insert, expected) in [
        (pos(1, 1), "", vec!["AEF"]),
        (pos(1, 1), "替换", vec!["A替换EF"]),
        (pos(0, 1), "一\n二", vec!["A一", "二BC", "DEF"]),
        (pos(1, 1), "一\n二", vec!["A一", "二EF"]),
        (pos(0, 1), "\n", vec!["A", "BC", "DEF"]),
        (pos(1, 1), "\n", vec!["A", "EF"]),
    ] {
        let mut doc = d(&["ABC", "DEF"]);
        let p = doc
            .body_mut()
            .elements_mut()
            .filter(|p| p.is("w", "p"))
            .nth(1)
            .unwrap();
        p.children.insert(
            0,
            Content::Element(w("pPr").with(w("jc").with_attr("w:val", "right"))),
        );
        p.child_mut("w", "r")
            .unwrap()
            .children
            .insert(0, Content::Element(w("rPr").with(w("b"))));
        let orig = doc.main.xml();
        let mut hist = ReviewHistory::default();
        hist.edit(&mut doc, |doc| {
            doc.track_replace(pos(0, 1), end, insert, who("甲"))
        })?;
        assert!(doc.main.descendants("w", "pPr").iter().any(|p| {
            p.child("w", "rPr")
                .is_some_and(|r| r.elements().any(|m| m.is("w", "del") || m.is("w", "ins")))
        }));
        assert!(hist.undo(&mut doc));
        assert_eq!(doc.main.xml(), orig);
        assert!(hist.redo(&mut doc));
        let mut reject = round(&doc)?;
        reject.resolve_revisions(Decision::Reject)?;
        assert_eq!(content(&reject), ["ABC", "DEF"]);
        let p = reject.body().children_named("w", "p").nth(1).unwrap();
        assert_eq!(
            p.child("w", "pPr")
                .unwrap()
                .child("w", "jc")
                .unwrap()
                .attr("w:val"),
            Some("right")
        );
        assert!(
            p.children_named("w", "r")
                .filter(|r| !r.text().is_empty())
                .all(|r| r.child("w", "rPr").unwrap().child("w", "b").is_some())
        );
        let mut accept = round(&doc)?;
        accept.resolve_revisions(Decision::Accept)?;
        assert_eq!(content(&accept), expected);
        assert!(accept.main.descendants("w", "del").is_empty());
        assert!(accept.main.descendants("w", "ins").is_empty());
    }
    Ok(())
}
#[test]
fn table_cell_revisions_share_boundaries_but_cannot_cross_cells_or_fields() -> Result<()> {
    let mut doc = d(&[]);
    doc.insert_block(table(&[vec![
        TableCell {
            column_span: 1,
            row_span: 1,
            blocks: vec![paragraph("AB"), paragraph("CD")],
        },
        TableCell::text("外部单元格"),
    ]])?)?;
    let tc = doc
        .body_mut()
        .child_mut("w", "tbl")
        .unwrap()
        .child_mut("w", "tr")
        .unwrap()
        .child_mut("w", "tc")
        .unwrap();
    track_in_container(tc, pos(0, 1), pos(1, 1), "新\n段", who("甲"), 0)?;
    let mut accepted = round(&doc)?;
    accepted.resolve_revisions(Decision::Accept)?;
    let cells = accepted.main.descendants("w", "tc");
    assert_eq!(
        cells[0]
            .children_named("w", "p")
            .map(|p| p.text())
            .collect::<Vec<_>>(),
        ["A新", "段D"]
    );
    assert_eq!(cells[1].text(), "外部单元格");
    let mut malformed = d(&[]);
    malformed.insert_block(
        w("p")
            .with(w("r").with(w("fldChar").with_attr("w:fldCharType", "begin")))
            .with(w("ins").with_attr("w:id", "0").with(run("protected")))
            .with(w("r").with(w("fldChar").with_attr("w:fldCharType", "end"))),
    )?;
    let original = malformed.main.xml();
    assert!(malformed.resolve_revisions(Decision::Accept).is_err());
    assert_eq!(malformed.main.xml(), original);
    Ok(())
}
#[test]
fn revision2_unsupported_edit_rolls_back_entire_transaction() -> Result<()> {
    let mut doc = d(&["甲", "乙"]);
    doc.body_mut().child_mut("w", "p").unwrap().children.insert(
        0,
        Content::Element(w("pPr").with(Section::default().element())),
    );
    let orig = doc.main.xml();
    let mut h = ReviewHistory::default();
    assert!(
        h.edit(&mut doc, |d| {
            d.track_replace(pos(0, 1), pos(0, 1), "一", who("甲"))?;
            d.track_replace(pos(0, 1), pos(1, 0), "", who("甲"))
        })
        .is_err()
    );
    assert_eq!(doc.main.xml(), orig);
    assert!(!h.undo(&mut doc));
    for protected in [
        w("drawing"),
        w("fldChar").with_attr("w:fldCharType", "begin"),
    ] {
        let mut doc = d(&["A"]);
        doc.body_mut()
            .child_mut("w", "p")
            .unwrap()
            .push(w("r").with(protected));
        let orig = doc.main.xml();
        assert!(
            doc.track_replace(pos(0, 0), pos(0, 1), "", who("甲"))
                .is_err()
        );
        assert_eq!(doc.main.xml(), orig);
    }
    Ok(())
}
#[test]
fn revision3_full_delete_consecutive_empty_paragraph_marks() -> Result<()> {
    for (from, to, expected) in [(pos(0, 0), pos(3, 1), ""), (pos(0, 1), pos(3, 0), "AZ")] {
        let mut doc = d(&["A", "", "", "Z"]);
        doc.track_replace(from, to, "", who("甲"))?;
        let marked = round(&doc)?;
        let mut neg = marked.clone();
        neg.resolve_revisions(Decision::Reject)?;
        assert_eq!(content(&neg), ["A", "", "", "Z"]);
        let mut yes = marked;
        yes.resolve_revisions(Decision::Accept)?;
        assert_eq!(content(&yes), [expected]);
    }
    Ok(())
}
#[test]
fn revision4_own_inserted_paragraph_mark_can_be_withdrawn() -> Result<()> {
    let mut doc = d(&["ABC"]);
    doc.track_replace(pos(0, 1), pos(0, 1), "\n", who("甲"))?;
    let tracked = doc.main.xml();
    assert!(
        doc.track_replace(pos(0, 1), pos(1, 0), "", who("乙"))
            .is_err()
    );
    assert_eq!(doc.main.xml(), tracked);
    doc.track_replace(pos(0, 1), pos(1, 0), "", who("甲"))?;
    assert_eq!(content(&doc), ["ABC"]);
    assert!(doc.main.descendants("w", "ins").is_empty());
    Ok(())
}
#[test]
fn revision5_backspaces_across_deleted_mark_progress_left() -> Result<()> {
    let mut doc = d(&["AB", "CD"]);
    doc.track_replace(pos(0, 2), pos(1, 0), "", who("甲"))?;
    doc.track_replace(pos(0, 1), pos(0, 2), "", who("甲"))?;
    doc.track_replace(pos(0, 0), pos(0, 1), "", who("甲"))?;
    doc.resolve_revisions(Decision::Accept)?;
    assert_eq!(content(&doc), ["CD"]);
    Ok(())
}
#[test]
fn revision6_inline_replace_history_reject_all() -> Result<()> {
    let mut doc = d(&["ABC", "DEF"]);
    let before = doc.main.clone();
    let mut h = ReviewHistory::default();
    h.edit(&mut doc, |d| {
        d.track_replace(pos(0, 1), pos(0, 2), "新", who("甲"))
    })?;
    assert_eq!(doc.main.descendants("w", "del")[0].text(), "B");
    assert_eq!(doc.main.descendants("w", "ins")[0].text(), "新");
    assert!(h.undo(&mut doc));
    assert_eq!(doc.main, before);
    assert!(h.redo(&mut doc));
    h.edit(&mut doc, |d| d.resolve_revisions(Decision::Reject))?;
    assert_eq!(content(&doc), ["ABC", "DEF"]);
    assert!(h.undo(&mut doc));
    assert!(!doc.main.descendants("w", "del").is_empty());
    Ok(())
}
#[test]
fn revision7_same_author_preedit_replaces_only_own_insertion() -> Result<()> {
    let mut doc = d(&["好"]);
    doc.track_replace(pos(0, 0), pos(0, 0), "ni", who("甲"))?;
    doc.track_replace(pos(0, 0), pos(0, 2), "你", who("甲"))?;
    assert_eq!(doc.main.descendants("w", "ins").len(), 1);
    assert_eq!(doc.main.descendants("w", "ins")[0].text(), "你");
    assert!(doc.main.descendants("w", "del").is_empty());
    doc.resolve_revisions(Decision::Accept)?;
    assert_eq!(content(&doc), ["你好"]);
    Ok(())
}
#[test]
fn revision8_other_author_insert_protected_and_property_revisions_restore() -> Result<()> {
    let mut doc = d(&["A"]);
    doc.track_replace(pos(0, 1), pos(0, 1), "B", who("甲"))?;
    let original = doc.main.clone();
    assert!(
        doc.track_replace(pos(0, 1), pos(0, 2), "", who("乙"))
            .is_err()
    );
    assert_eq!(doc.main, original);
    assert!(doc.clear_run_format(pos(0, 0), pos(0, 2), "乙").is_err());
    assert_eq!(doc.main, original);
    doc.resolve_revisions(Decision::Accept)?;
    assert_eq!(content(&doc), ["AB"]);
    let mut doc = d(&["A"]);
    let p = doc.body_mut().child_mut("w", "p").unwrap();
    p.children.insert(
        0,
        Content::Element(
            w("pPr").with(w("jc").with_attr("w:val", "right")).with(
                w("pPrChange")
                    .with_attr("w:id", "3")
                    .with(w("pPr").with(w("jc").with_attr("w:val", "center"))),
            ),
        ),
    );
    p.child_mut("w", "r").unwrap().children.insert(
        0,
        Content::Element(
            w("rPr").with(w("i")).with(
                w("rPrChange")
                    .with_attr("w:id", "4")
                    .with(w("rPr").with(w("b"))),
            ),
        ),
    );
    let mut changed = round(&doc)?;
    changed.resolve_revisions(Decision::Reject)?;
    let p = changed.body().child("w", "p").unwrap();
    assert!(p.descendants("w", "b").len() == 1 && p.descendants("w", "i").is_empty());
    assert_eq!(p.descendants("w", "jc")[0].attr("w:val"), Some("center"));
    Ok(())
}
