use std::{
    io::Cursor,
    sync::atomic::{AtomicBool, Ordering},
};
use wenlan_doc::text::{
    Error, LineCommand as Cmd, LineEnding as Eol, TextDocument, TextEncoding as Enc, detect,
};

fn open(b: &[u8], enc: Option<Enc>) -> TextDocument {
    TextDocument::open(&mut Cursor::new(b), enc).unwrap()
}
fn bytes(d: &TextDocument) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    d.write_to(&mut out, &AtomicBool::new(false))?;
    Ok(out)
}
fn view(d: &TextDocument) -> String {
    d.viewport(0, d.line_count()).unwrap()
}
fn encoded(s: &str, enc: Enc) -> Vec<u8> {
    match enc {
        Enc::Utf8 => s.as_bytes().to_vec(),
        Enc::Utf16Le | Enc::Utf16Be => s
            .encode_utf16()
            .flat_map(|u| {
                if enc == Enc::Utf16Le {
                    u.to_le_bytes()
                } else {
                    u.to_be_bytes()
                }
            })
            .collect(),
        _ => panic!("fixture requires a Unicode encoding"),
    }
}

#[test]
fn readers_bom_mixed_ending_blank_and_missing_final_separator() {
    let s = "第一行\r\n\r\n第三行\n第四行\r最后";
    for enc in [Enc::Utf8, Enc::Utf16Le, Enc::Utf16Be] {
        let data = encoded(&format!("\u{feff}{s}"), enc);
        let mut d = open(&data, None);
        assert_eq!(detect(&data).candidates, [enc]);
        assert_eq!(view(&d), "第一行\n\n第三行\n第四行\n最后");
        assert!(d.format().mixed_endings);
        assert!(!d.format().trailing_newline);
        assert_eq!(bytes(&d).unwrap(), data);
        let at = d.line_range(3).unwrap().end;
        d.edit_ranges(&[
            (0..1, &['改' as u16]),
            (at..at, &[10, '新' as u16, '行' as u16]),
        ])
        .unwrap();
        let expected = format!(
            "\u{feff}{}",
            s.replacen('第', "改", 1)
                .replace("第四行", "第四行\r\n新行")
        );
        assert_eq!(bytes(&d).unwrap(), encoded(&expected, enc));
        assert!(d.undo());
        assert_eq!(bytes(&d).unwrap(), data);
    }
}
#[test]
fn readers_legacy_preview_is_explicit_then_lossless() {
    let b = [0xd6, 0xd0, 0xce, 0xc4];
    assert!(
        matches!(TextDocument::open(&mut Cursor::new(b),None),Err(Error::EncodingChoice(d)) if d.candidates==[Enc::Gbk,Enc::Gb18030])
    );
    let d = open(&b, Some(Enc::Gb18030));
    assert_eq!(view(&d), "中文");
    assert_eq!(bytes(&d).unwrap(), b);
}

#[test]
fn preview_switch_does_not_move_source_or_open_a_draft_and_detects_late_legacy_bytes() {
    use wenlan_doc::text::EncodingPreview;
    let mut reader = Cursor::new([0xd6, 0xd0, 0xce, 0xc4]);
    reader.set_position(2);
    let preview = EncodingPreview::read(&mut reader).unwrap();
    assert_eq!(reader.position(), 2);
    assert_eq!(preview.text(Enc::Gbk).unwrap(), "中文");
    assert_eq!(preview.text(Enc::Gb18030).unwrap(), "中文");
    assert!(preview.text(Enc::Utf8).is_err());
    let mut late = vec![b'x'; 100_000];
    late.extend([0xd6, 0xd0]);
    assert!(
        matches!(TextDocument::open(&mut Cursor::new(&late),None),Err(Error::EncodingChoice(d)) if d.candidates==[Enc::Gbk,Enc::Gb18030])
    );
    late.truncate(100_000);
    late.extend([0x94, 0x39, 0xfc, 0x36]);
    let d = open(&late, None);
    assert_eq!(d.format().encoding, Enc::Gb18030);
    assert_eq!(bytes(&d).unwrap(), late);
}
#[test]
fn history_mixed_minorities_and_grouped_delete() {
    let orig = encoded("\u{feff}a\r\nb\nc\rd\r\ne", Enc::Utf16Le);
    let mut d = open(&orig, None);
    d.edit(3..4, "").unwrap();
    let single = encoded("\u{feff}a\r\nbc\rd\r\ne", Enc::Utf16Le);
    assert_eq!(bytes(&d).unwrap(), single);
    assert!(d.undo());
    assert_eq!(bytes(&d).unwrap(), orig);
    assert!(d.redo());
    assert_eq!(bytes(&d).unwrap(), single);
    assert!(d.undo());
    d.edit_group(&[(5..6, &[]), (3..5, &[])]).unwrap();
    let grouped = encoded("\u{feff}a\r\nbd\r\ne", Enc::Utf16Le);
    assert_eq!(bytes(&d).unwrap(), grouped);
    assert!(d.undo());
    assert_eq!(bytes(&d).unwrap(), orig);
    assert!(d.redo());
    assert_eq!(bytes(&d).unwrap(), grouped);
}
#[test]
fn history_multi_range_surrogates_replay_exact_units_utf8_quota() {
    let orig = "a😀\r\n题\n末".as_bytes();
    let mut d = open(orig, None);
    let mut oracle = "a😀\n题\n末".encode_utf16().collect::<Vec<_>>();
    for edits in [
        vec![(2..3, vec![0xd802]), (4..5, vec![10, 34])],
        vec![(1..2, vec![10]), (5..5, vec![0xdffe])],
    ] {
        for (r, v) in edits.iter().rev() {
            oracle.splice(r.clone(), v.iter().copied());
        }
        let incoming = edits
            .iter()
            .map(|(r, v)| (r.clone(), v.as_slice()))
            .collect::<Vec<_>>();
        d.edit_ranges(&incoming).unwrap();
        assert_eq!(d.slice_utf16(0..d.len_utf16()).unwrap(), oracle);
        assert_eq!(d.len_utf8(), String::from_utf16_lossy(&oracle).len());
        assert!(matches!(bytes(&d), Err(Error::UnpairedSurrogate(_))));
    }
    assert!(d.undo());
    assert!(d.undo());
    assert_eq!(bytes(&d).unwrap(), orig);
    // Rejoining two surrogate pieces after replacement emits one scalar.
    d.edit_group(&[(2..3, &[0xde09])]).unwrap();
    assert_eq!(view(&d), "a😉\n题\n末");
    assert_eq!(bytes(&d).unwrap(), "a😉\r\n题\n末".as_bytes());
}
#[test]
fn writing_tools_conversion_undoes_and_redoes_format_and_exact_source() {
    let orig = "\u{feff}A\r\n乙\nC\r末".as_bytes();
    let mut d = open(orig, None);
    d.convert(Enc::Utf8, true, Some(Eol::Lf)).unwrap();
    assert_eq!(bytes(&d).unwrap(), "\u{feff}A\n乙\nC\n末".as_bytes());
    d.convert(Enc::Utf16Le, true, None).unwrap();
    assert_eq!(
        bytes(&d).unwrap(),
        encoded("\u{feff}A\n乙\nC\n末", Enc::Utf16Le)
    );
    assert!(d.undo());
    assert_eq!(d.format().encoding, Enc::Utf8);
    assert!(d.undo());
    assert_eq!(bytes(&d).unwrap(), orig);
    assert!(d.redo());
    assert!(!d.format().mixed_endings);
    assert!(d.redo());
    assert_eq!(d.format().encoding, Enc::Utf16Le);
}
#[test]
fn writing_tools_line_commands_and_trailing_line() {
    let mut d = open(b"b2\nb10\nb2\na \n", None);
    d.edit_lines(None, Cmd::Unique).unwrap();
    assert_eq!(view(&d), "b2\nb10\na \n");
    d.edit_lines(None, Cmd::Sort).unwrap();
    assert_eq!(view(&d), "a \nb2\nb10\n");
    d.edit_lines(Some(0..3), Cmd::TrimEnd).unwrap();
    assert_eq!(view(&d), "a\nb2\nb10\n");
    d.edit_lines(Some(0..1), Cmd::Upper).unwrap();
    assert_eq!(view(&d), "A\nb2\nb10\n");
    assert!(d.undo());
    assert_eq!(view(&d), "a\nb2\nb10\n");
    d.edit_lines(Some(0..1), Cmd::MoveDown).unwrap();
    assert_eq!(view(&d), "b2\na\nb10\n");
    d.edit_lines(Some(3..4), Cmd::MoveUp).unwrap();
    assert_eq!(view(&d), "a\nb2\nb10\n");
    d.edit_lines(Some(0..1), Cmd::Duplicate).unwrap();
    assert_eq!(view(&d), "a\na\nb2\nb10\n");
    let mut d = open(b"A\r\nB \rC ", None);
    d.edit_lines(Some(0..2), Cmd::Lower).unwrap();
    assert_eq!(bytes(&d).unwrap(), b"a\r\nB \rC ");
}
#[test]
fn writing_tools_bookmarks_follow_insertions_and_cycle() {
    let mut d = open("一\n二\n三".as_bytes(), None);
    d.restore_bookmarks([2, 3, 0, 8]).unwrap();
    d.edit(0..0, "首\n").unwrap();
    assert_eq!(d.bookmarks().collect::<Vec<_>>(), [4, 6]);
    assert_eq!(d.jump_bookmark(6, true), Some(4));
    assert_eq!(d.jump_bookmark(4, false), Some(6));
    d.toggle_bookmark(6).unwrap();
    assert_eq!(d.bookmarks().collect::<Vec<_>>(), [4]);
}
#[test]
fn writing_tools_gb18030_canonical_four_byte_and_rejection() {
    let raw = [
        0xd6, 0xd0, 0xce, 0xc4, 13, 10, 0x94, 0x39, 0xfc, 0x36, 10, 0x95, 0x32, 0x82, 0x36,
    ];
    let mut d = open(&raw, Some(Enc::Gb18030));
    assert_eq!(view(&d), "中文\n😀\n𠀀");
    assert!(!d.has_original_encoding_aliases());
    assert_eq!(bytes(&d).unwrap(), raw);
    let n = d.len_utf16();
    d.edit(n..n, "新").unwrap();
    assert_eq!(bytes(&d).unwrap(), [raw.as_slice(), &[0xd0, 0xc2]].concat());
    let n = d.len_utf16();
    d.edit(n..n, "\u{e5e5}").unwrap();
    assert!(matches!(
        bytes(&d),
        Err(Error::Unencodable(Enc::Gb18030, '\u{e5e5}'))
    ));
}
#[test]
fn writing_tools_gbk_alias_keeps_source_bytes_and_rejects_loss() {
    let raw = [0xd6, 0xd0, 0xa2, 0xe3];
    let mut d = open(&raw, Some(Enc::Gbk));
    assert_eq!(view(&d), "中€");
    assert!(d.has_original_encoding_aliases());
    assert_eq!(bytes(&d).unwrap(), raw);
    d.edit(2..2, "😀").unwrap();
    assert!(matches!(bytes(&d), Err(Error::Unencodable(Enc::Gbk, '😀'))));
    d.convert(Enc::Utf8, false, None).unwrap();
    assert_eq!(bytes(&d).unwrap(), "中€😀".as_bytes());
    d.edit_group(&[(4..4, &[0xd800])]).unwrap();
    assert!(matches!(bytes(&d), Err(Error::UnpairedSurrogate(0xd800))));
    assert!(d.undo());
    assert!(d.undo());
    assert!(d.undo());
    assert_eq!(bytes(&d).unwrap(), raw);
}
#[test]
fn physical_chunk_boundaries_in_gb18030_and_utf16_and_crlf() {
    let mut gb = vec![b'a'; 32767];
    gb.extend([0x94, 0x39, 0xfc, 0x36, 13, 10, b'b']);
    let d = open(&gb, Some(Enc::Gb18030));
    assert!(d.piece_count() >= 2);
    assert_eq!(d.line_range(1).unwrap(), 32770..32771);
    assert_eq!(bytes(&d).unwrap(), gb);
    for (s, enc) in [
        (format!("{}\r\n行", "a".repeat(32767)), Enc::Utf8),
        (format!("{}😀\r\n乙", "a".repeat(16383)), Enc::Utf16Be),
    ] {
        let raw = encoded(&s, enc);
        let mut d = open(&raw, Some(enc));
        assert_eq!(d.line_count(), 2);
        let r = d.line_range(1).unwrap();
        d.edit(r, "甲").unwrap();
        assert_eq!(
            bytes(&d).unwrap(),
            encoded(&format!("{}甲", s.trim_end_matches(['行', '乙'])), enc)
        );
        assert!(d.undo());
        assert_eq!(bytes(&d).unwrap(), raw);
    }
}
#[test]
fn cross_piece_stream_search_replace_and_atomic_cancellation() {
    let s = format!("{}毛猫\r\n猫咪{}毛猫", "a".repeat(32767), "b".repeat(32767));
    let mut d = open(s.as_bytes(), None);
    let token = AtomicBool::new(false);
    let mut ranges = Vec::new();
    assert_eq!(
        d.search("毛猫", &token, |r| {
            ranges.push(r);
            Ok(true)
        })
        .unwrap(),
        2
    );
    assert_eq!(ranges[0], 32767..32769);
    assert!(matches!(
        d.search("毛猫", &token, |_| {
            token.store(true, Ordering::Relaxed);
            Ok(true)
        }),
        Err(Error::Cancelled)
    ));
    assert!(matches!(
        d.replace_all("毛猫", "😀", &token),
        Err(Error::Cancelled)
    ));
    assert_eq!(bytes(&d).unwrap(), s.as_bytes());
    token.store(false, Ordering::Relaxed);
    assert_eq!(d.replace_all("毛猫", "😀", &token).unwrap(), 2);
    assert_eq!(bytes(&d).unwrap(), s.replace("毛猫", "😀").as_bytes());
    assert!(d.undo());
    assert_eq!(bytes(&d).unwrap(), s.as_bytes());
}
#[test]
fn invalid_input_and_format_change_do_not_commit() {
    assert!(TextDocument::open(&mut Cursor::new([0x81, 0x30, 0x80]), Some(Enc::Gb18030)).is_err());
    let mut d = open("😀\n".as_bytes(), None);
    assert!(d.convert(Enc::Gbk, false, None).is_err());
    assert_eq!(d.format().encoding, Enc::Utf8);
    assert!(!d.undo());
    assert!(d.edit_group(&[(0..0, &[65]), (200..200, &[66])]).is_err());
    assert_eq!(view(&d), "😀\n");
    assert!(d.convert(Enc::Gbk, true, None).is_err());
}

#[test]
fn dense_replacement_packs_bounded_pages_and_preserves_aliases_and_separators() {
    let raw = [0xd6, 0xd0, 0xa2, 0xe3, 13, 10];
    let mut d = open(&raw, Some(Enc::Gbk));
    assert_eq!(d.line_ending(0).unwrap(), Some(Eol::CrLf));
    d.convert(Enc::Gbk, false, Some(Eol::Lf)).unwrap();
    assert_eq!(bytes(&d).unwrap(), [0xd6, 0xd0, 0xa2, 0xe3, 10]);
    assert!(d.undo());
    d.edit(1..2, "€").unwrap();
    assert_eq!(bytes(&d).unwrap(), [0xd6, 0xd0, 0x80, 13, 10]);
    let mut d = open(&vec![b'a'; 128 * 1024], None);
    let count = d.replace_all("a", "题", &AtomicBool::new(false)).unwrap();
    assert_eq!(count, 131072);
    assert!(d.piece_count() <= 14);
    assert_eq!(bytes(&d).unwrap(), "题".repeat(131072).as_bytes());
    assert!(d.undo());
    assert_eq!(bytes(&d).unwrap(), vec![b'a'; 131072]);
}
#[test]
fn exact_line_endings_and_bookmarks_remain_at_line_starts_after_joins() {
    let mut d = open(b"A\r\nB\rC\nD", None);
    assert_eq!(
        (0..4)
            .map(|i| d.line_ending(i).unwrap())
            .collect::<Vec<_>>(),
        [Some(Eol::CrLf), Some(Eol::Cr), Some(Eol::Lf), None]
    );
    d.restore_bookmarks([2, 3]).unwrap();
    d.edit(2..2, "foo").unwrap();
    assert_eq!(d.bookmarks().collect::<Vec<_>>(), [2, 7]);
    d.edit(1..2, "").unwrap();
    assert_eq!(d.bookmarks().collect::<Vec<_>>(), [0, 6]);
    d.edit(0..0, "😀\n").unwrap();
    for i in 0..=d.len_utf16() {
        let byte = d.utf8_offset(i).unwrap();
        assert_eq!(d.utf16_offset(byte).unwrap(), i);
    }
}
