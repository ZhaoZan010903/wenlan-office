use super::*;

#[test]
fn text_store_receives_the_same_scaled_line_that_the_active_editor_draws() {
    let mut editor = Editor::new("第一行\n替换 👩‍💻");
    editor.select_acp(4..6);
    editor.ime_open();
    editor.ime_preedit("ni", Some((2, 2)));
    let scene = editor.scene(&mut TextEngine::new(), 260., 18.);
    let bounds = Rectangle {
        x: 25.,
        y: 88.,
        width: 300.,
        height: 210.,
    };
    for zoom in [1., 1.25, 1.5, 2.] {
        for dpi in [1., 1.25, 1.5, 2.] {
            let t = PaneTransform {
                origin: [45., 108.],
                scroll: [7., 9.],
                frozen_inset: [12., 5.],
                zoom,
                dpi,
                ..Default::default()
            };
            let snap = snapshot(&scene, t, bounds);
            assert_eq!(snap.text, "第一行\nni 👩‍💻");
            assert_eq!(snap.selection, 6..6);
            let (caret, clipped) = snap.text_rect(6..6).expect("current insertion point");
            assert!(!clipped);
            let projected = t.to_window([scene.caret.x, scene.caret.y]);
            assert_eq!(caret.left, (projected[0] * dpi).floor() as i32);
            assert_eq!(caret.top, (projected[1] * dpi).floor() as i32);
            assert_eq!(
                caret.bottom,
                ((projected[1] + scene.caret.height * zoom) * dpi).ceil() as i32
            );
            assert!(
                snap.carets
                    .iter()
                    .any(|(i, _)| *i == snap.text.encode_utf16().count())
            );
        }
    }
}

#[test]
fn graphics_process_boundary_preserves_draft_replacement_and_history() {
    let seed = supervisor::recovery_fixture();
    let pipe = serde_json::to_vec(&Notice::State(seed.clone())).unwrap();
    let Notice::State(restored) = serde_json::from_slice(&pipe).unwrap() else {
        panic!("missing session")
    };
    assert_eq!(restored, seed);
    let mut editor = Editor::restore(restored.editor).unwrap();
    assert_eq!(editor.selected_text(), "甲");
    assert_eq!(editor.phase(), InputPhase::Preedit);
    assert_eq!(
        editor.scene(&mut TextEngine::new(), 400., 16.).text,
        "ni乙丙"
    );
    assert!(editor.ime_commit("你"));
    assert_eq!(editor.committed(), "你乙丙");
    assert!(editor.undo());
    assert_eq!(editor.committed(), "甲乙丙");
    assert!(editor.undo());
    assert_eq!(editor.committed(), "甲乙");
}
