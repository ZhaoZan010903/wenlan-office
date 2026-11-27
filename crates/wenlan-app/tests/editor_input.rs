use unicode_segmentation::UnicodeSegmentation;
use wenlan_app::editor::{Box2, Direction, Editor, InputPhase, PaneTransform, TextEngine};

#[test]
fn tsf_selection_preserves_active_end_in_text_and_restored_preedit() {
    let mut fonts = TextEngine::new();
    let mut editor = Editor::new("甲😀乙");
    assert!(editor.select_acp_directed(1..3, true));
    let scene = editor.scene(&mut fonts, 200., 18.);
    assert_eq!(scene.utf16_selection(), 1..3);
    assert!(scene.active_at_start());
    let start = scene.caret;
    assert!(editor.select_acp_directed(1..3, false));
    let scene = editor.scene(&mut fonts, 200., 18.);
    assert!(!scene.active_at_start());
    assert!(scene.caret.x > start.x);

    editor.ime_open();
    editor.ime_preedit("拼😀", None);
    assert!(editor.select_acp_directed(2..4, true));
    let persisted = serde_json::to_vec(&editor.snapshot()).unwrap();
    let mut editor = Editor::restore(serde_json::from_slice(&persisted).unwrap()).unwrap();
    let scene = editor.scene(&mut fonts, 200., 18.);
    assert_eq!(scene.display_text(), "甲拼😀乙");
    assert_eq!(scene.utf16_selection(), 2..4);
    assert!(scene.active_at_start());
    assert!(editor.select_acp_directed(2..2, true));
    assert!(!editor.scene(&mut fonts, 200., 18.).active_at_start());
    assert_eq!(editor.undo_depth(), 0);
    editor.ime_cancel();
    editor.select_acp_directed(1..3, true);
    editor.native_start(1..3);
    editor.native_preedit("ni", None);
    editor.native_commit("你", 1..3);
    assert!(editor.undo());
    let restored = editor.scene(&mut fonts, 200., 18.);
    assert_eq!(restored.display_text(), "甲😀乙");
    assert_eq!(restored.utf16_selection(), 1..3);
    assert!(restored.active_at_start());
}

#[test]
fn marked_text_replaces_selection_only_on_commit_and_survives_render_recovery() {
    let mut e = Editor::new("A旧文B");
    let mut fonts = TextEngine::new();
    assert!(e.select_acp(1..3));
    assert!(e.ime_open());
    assert!(e.ime_preedit("n", Some((1, 1))));
    assert!(e.ime_preedit("你好", Some((3, 3))));
    let scene = e.scene(&mut fonts, 150., 18.);
    assert_eq!(scene.display_text(), "A你好B");
    assert_eq!(scene.utf16_selection(), 2..2);
    assert_eq!(e.committed(), "A旧文B");
    assert_eq!(e.undo_depth(), 0);
    assert!(!scene.preedit.is_empty());
    assert!(scene.caret.height > 10.);
    assert!(!e.insert("n"));
    let persisted = serde_json::to_vec(&e.snapshot()).unwrap();
    let mut e = Editor::restore(serde_json::from_slice(&persisted).unwrap()).unwrap();
    assert_eq!(e.phase(), InputPhase::Preedit);
    assert_eq!(e.scene(&mut fonts, 150., 18.).display_text(), "A你好B");
    assert!(e.ime_commit("你好"));
    assert!(!e.ime_commit("你好"));
    assert!(e.ime_close());
    assert_eq!(e.committed(), "A你好B");
    assert_eq!(e.undo_depth(), 1);
    assert!(e.undo());
    assert_eq!(e.committed(), "A旧文B");
    assert_eq!(e.selected_text(), "旧文");
    let mut e = Editor::restore(e.snapshot()).unwrap();
    assert_eq!(e.redo_depth(), 1);
    assert!(e.redo());
    assert_eq!(e.committed(), "A你好B");
    e.select_all();
    e.ime_open();
    e.ime_preedit("取消", None);
    assert!(e.ime_cancel());
    assert_eq!(e.committed(), "A你好B");
    assert_eq!(e.selected_text(), "A你好B");
    assert_eq!(e.undo_depth(), 1);
}
#[test]
fn glyph_clusters_hit_and_selection_use_the_same_wrapped_mixed_script_layout() {
    let mut e =
        Editor::new("文澜 WenLan 👩‍💻 e\u{301}；分行排版测试，拖动选择。Line two and more text.");
    let mut fonts = TextEngine::new();
    let scene = e.scene(&mut fonts, 112., 19.);
    assert!(scene.lines >= 3);
    assert!(scene.height > scene.caret.height * 2.);
    let mut face_ids = std::collections::BTreeSet::new();
    for run in &scene.runs {
        face_ids.insert((run.font_id, run.face_index));
        assert!(!run.font.as_ref().as_ref().is_empty());
        for g in &run.glyphs {
            assert!(scene.text.get(g.cluster.clone()).is_some());
            assert!(g.x.is_finite() && g.y.is_finite());
        }
    }
    #[cfg(windows)]
    {
        assert!(
            face_ids.len() >= 2,
            "CJK and emoji must use actual fallback faces"
        );
        for sample in ["文", "👩"] {
            let i = scene.text.find(sample).unwrap();
            assert!(
                scene
                    .runs
                    .iter()
                    .flat_map(|run| &run.glyphs)
                    .any(|g| g.cluster.contains(&i) && g.id != 0),
                "missing {sample}"
            );
        }
    }
    let boundary =
        |i| i == scene.text.len() || scene.text.grapheme_indices(true).any(|(b, _)| b == i);
    for x in (0..112).step_by(3) {
        for y in (0..(scene.height as usize)).step_by(7) {
            assert!(boundary(scene.hit(x as f32, y as f32)));
        }
    }
    let last = scene
        .rect_for_acp(scene.text.encode_utf16().count()..scene.text.encode_utf16().count())
        .unwrap();
    e.click(&scene, 0., 0., false);
    e.drag(&scene, last.x + 2., last.y + last.height / 2.);
    assert_eq!(e.selected_text(), scene.text);
    let selected = e.scene(&mut fonts, 112., 19.);
    assert!(selected.selection.len() >= 3);
    assert!(e.insert("新值📝"));
    assert_eq!(e.committed(), "新值📝");
    assert!(e.undo());
    assert_eq!(e.selected_text(), scene.text);
}
#[test]
fn grapheme_movement_acp_surrogate_mapping_and_shift_replacement() {
    let mut e = Editor::new("A👩‍💻e\u{301}中Z");
    let mut engine = TextEngine::new();
    assert!(!e.select_acp(2..2)); // inside the first surrogate pair
    let scene = e.scene(&mut engine, 400., 20.);
    assert!(scene.rect_for_acp(2..2).is_none());
    e.navigate(&scene, Direction::Right, false);
    assert_eq!(e.selection(), 1..1);
    e.navigate(&scene, Direction::Right, true);
    assert_eq!(e.selected_text(), "👩‍💻");
    e.insert("图");
    assert_eq!(e.committed(), "A图e\u{301}中Z");
    let fresh = e.scene(&mut engine, 400., 20.);
    e.navigate(&fresh, Direction::Right, true);
    assert_eq!(e.selected_text(), "e\u{301}");
    e.backspace();
    assert_eq!(e.committed(), "A图中Z");
    e.undo();
    assert_eq!(e.selected_text(), "e\u{301}");
    e.click(&fresh, 9999., 10., false);
    e.backspace();
    assert_eq!(e.committed(), "A图e\u{301}中");
    let fresh = e.scene(&mut engine, 400., 20.);
    e.navigate(&fresh, Direction::Home, false);
    e.delete();
    assert_eq!(e.committed(), "图e\u{301}中");
}
#[test]
fn windows_empty_marker_before_commit_keeps_acp_replacement_and_one_undo_step() {
    let mut e = Editor::new("😀旧文");
    let mut fonts = TextEngine::new();
    assert!(e.select_acp(2..3));
    e.ime_open();
    e.ime_preedit("abc", Some((1, 2)));
    assert_eq!(e.scene(&mut fonts, 200., 16.).utf16_selection(), 3..4);
    assert!(e.select_acp(4..4));
    assert_eq!(e.scene(&mut fonts, 200., 16.).utf16_selection(), 4..4);
    assert!(e.ime_preedit("", None));
    assert_eq!(e.scene(&mut fonts, 200., 16.).display_text(), "😀旧文");
    assert!(e.ime_commit("中"));
    assert!(!e.ime_commit("第二次"));
    assert!(e.ime_close());
    assert_eq!(e.committed(), "😀中文");
    assert_eq!(e.undo_depth(), 1);
    assert!(e.undo());
    assert_eq!(e.selected_text(), "旧");
}
#[test]
fn repeated_real_character_survives_after_duplicate_ime_commit() {
    let mut e = Editor::new("");
    e.ime_open();
    assert!(e.ime_commit("A"));
    assert!(!e.ime_commit("A"));
    // Keyboard input is a new edit from the selected event source. A matching
    // glyph does not establish that this keystroke was an IME echo.
    assert!(e.insert("A"));
    assert_eq!(e.committed(), "AA");
    e.ime_open();
    assert!(e.ime_commit("A"));
    assert!(!e.ime_commit("A"));
    e.ime_preedit("", None);
    assert!(e.ime_commit("A"));
    assert_eq!(e.committed(), "AAAA");
    assert_eq!(e.undo_depth(), 4);
    e.undo();
    assert_eq!(e.committed(), "AAA");
}
#[test]
fn new_native_context_edits_the_restored_projection_and_cancel_returns_original_draft() {
    let mut fonts = TextEngine::new();
    let mut e = Editor::new("😀旧一尾");
    e.select_acp(2..3);
    e.ime_open();
    e.ime_preedit("abcde", Some((5, 5)));
    let mut e = Editor::restore(e.snapshot()).unwrap();
    assert_eq!(e.scene(&mut fonts, 320., 16.).display_text(), "😀abcde一尾");
    assert!(e.native_start(5..6));
    e.native_preedit("中", Some((3, 3)));
    let preview = e.scene(&mut fonts, 320., 16.);
    assert_eq!(preview.display_text(), "😀abc中e一尾");
    assert_eq!(preview.utf16_selection(), 6..6);
    assert_eq!(e.committed(), "😀旧一尾");
    assert!(e.native_cancel());
    let reverted = e.scene(&mut fonts, 320., 16.);
    assert_eq!(reverted.display_text(), "😀abcde一尾");
    assert_eq!(reverted.utf16_selection(), 7..7);
    assert!(e.native_start(5..6));
    assert!(e.native_commit("中", 5..6));
    assert_eq!(e.committed(), "😀abc中e一尾");
    assert_eq!(e.undo_depth(), 1);
    assert_eq!(e.scene(&mut fonts, 320., 16.).utf16_selection(), 6..6);
    assert!(e.undo());
    assert_eq!(e.committed(), "😀旧一尾");
    assert_eq!(e.selected_text(), "旧");
    e.redo();
    assert_eq!(e.scene(&mut fonts, 320., 16.).utf16_selection(), 6..6);
}
#[test]
fn direct_native_replacement_outside_a_restored_mark_uses_original_acp_snapshot() {
    let mut e = Editor::new("😀旧一尾");
    e.select_acp(2..3);
    e.ime_open();
    e.ime_preedit("abcdef", Some((6, 6)));
    let mut e = Editor::restore(e.snapshot()).unwrap();
    // Projection is 😀abcdef一尾; TSF can issue a direct edit without OnStartComposition.
    assert!(!e.native_commit("误", 1..2));
    assert!(e.native_commit("新", 9..10));
    assert_eq!(e.committed(), "😀abcdef一新");
    assert_eq!(e.undo_depth(), 1);
    e.undo();
    assert_eq!(e.committed(), "😀旧一尾");
    assert_eq!(e.selected_text(), "旧");
}
#[test]
fn acp_geometry_stream_includes_real_empty_and_multiline_bidi_grapheme_rectangles() {
    let mut fonts = TextEngine::new();
    let e = Editor::new("");
    let s = e.scene(&mut fonts, 80., 17.);
    assert_eq!(
        s.acp_geometry().collect::<Vec<_>>(),
        [(0..0, s.caret, s.caret)]
    );
    let sample = "测A👩‍💻e\u{301} אבג 漢\nlong wrap".repeat(30);
    let mut e = Editor::new(&sample);
    let s = e.scene(&mut fonts, 105., 17.);
    let entries: Vec<_> = s.acp_geometry().collect();
    assert_eq!(entries.len(), sample.graphemes(true).count() + 1);
    let mut n = 0;
    for (g, (r, caret, box_)) in sample.graphemes(true).zip(&entries) {
        let end = n + g.encode_utf16().count();
        assert_eq!(*r, n..end);
        assert!(caret.width > 0. && caret.height > 0. && box_.width > 0. && box_.height > 0.);
        assert_eq!(s.rect_for_acp(n..end), Some(*box_));
        assert_eq!(s.rect_for_acp(n..n), Some(*caret));
        // Parley's independent focus geometry must agree at a normal LTR caret.
        if g == "测" {
            e.select_acp(n..n);
            let now = e.scene(&mut fonts, 105., 17.);
            assert!((now.caret.x - caret.x).abs() < 0.01 && (now.caret.y - caret.y).abs() < 0.01);
        }
        n = end;
    }
    assert_eq!(entries.last().unwrap().0, n..n);
    assert!(s.rect_for_acp(n + 1..n + 1).is_none());
}
#[test]
fn long_paragraph_snapshot_iterates_cached_graphemes_once() {
    let text = "中A👩‍💻e\u{301}".repeat(4096);
    let mut fonts = TextEngine::new();
    let e = Editor::new(text);
    let scene = e.scene(&mut fonts, 480., 17.);
    let t = std::time::Instant::now();
    let mut records = 0;
    let mut last = 0;
    for (r, caret, b) in scene.acp_geometry() {
        assert_eq!(r.start, last);
        assert!(caret.y.is_finite() && b.width > 0.);
        last = r.end;
        records += 1;
    }
    let elapsed = t.elapsed();
    assert_eq!(records, 16_385);
    assert_eq!(last, 36_864);
    println!(
        "ACP snapshot: 16,384 graphemes, {records} geometry records, cached traversal {elapsed:?}"
    );
}
#[test]
fn real_caret_and_signed_candidate_rectangle_use_single_invertible_pane_transform() {
    let mut fonts = TextEngine::new();
    let mut e = Editor::new("第一行 long line\n页面输入");
    e.select_acp(15..15);
    let scene = e.scene(&mut fonts, 110., 16.);
    let caret = scene.caret;
    assert!(caret.height > 0.);
    for zoom in [1., 1.25, 1.5, 2.] {
        for dpi in [1., 1.25, 1.5, 2.] {
            for fixed_axis in [[false, false], [true, false], [false, true], [true, true]] {
                let t = PaneTransform {
                    origin: [70., 41.],
                    scroll: [32., 51.],
                    frozen_inset: [21., 12.],
                    fixed_axis,
                    zoom,
                    dpi,
                    screen_origin: [-2048, -180],
                };
                let p = t.to_window([caret.x, caret.y]);
                let back = t.from_window(p);
                assert!((back[0] - caret.x).abs() < 0.001 && (back[1] - caret.y).abs() < 0.001);
                let r = t.to_screen_px(caret);
                assert!(r.x < 0.);
                let client = t.to_client_px(caret);
                assert!((r.x - client.x + 2048.).abs() < 0.001);
                assert!((r.height - caret.height * zoom * dpi).abs() < 0.001);
                let back = t.from_screen_px([r.x, r.y]);
                assert!((back[0] - caret.x).abs() < 0.001 && (back[1] - caret.y).abs() < 0.001);
                let t2 = PaneTransform {
                    screen_origin: [155, -390],
                    ..t
                };
                assert_eq!(t.to_client_px(caret), t2.to_client_px(caret));
                assert!(t2.to_screen_px(caret).x > 0.);
            }
        }
    }
    assert_eq!(PaneTransform::default().to_window([1., 3.]), [1., 3.]);
    assert_eq!(
        PaneTransform::default().to_client_px(Box2::default()),
        Box2::default()
    );
}
