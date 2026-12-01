use super::*;
use iced::keyboard::{
    self, Key,
    key::{Code, Named},
};
use std::io::Cursor;
use wenlan_app::office::{
    Message as O, RibbonEvent as R, RibbonMenu as Menu, SheetEvent as E, SwatchColor, WordCmd,
    WordEvent,
};
use wenlan_ooxml::{
    docx::{self, Element, RunSpec},
    opc::Package,
    xlsx::Spreadsheet,
};

fn key(s: &mut Shell, key: Named) -> Result<()> {
    let k = Key::Named(key);
    let physical = match key {
        Named::ArrowRight => Code::ArrowRight,
        Named::Enter => Code::Enter,
        Named::Escape => Code::Escape,
        _ => Code::ArrowDown,
    };
    let event = keyboard::Event::KeyPressed {
        key: k.clone(),
        modified_key: k,
        physical_key: keyboard::key::Physical::Code(physical),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::empty(),
        text: None,
        repeat: false,
    };
    let id = s.window.unwrap_or_else(window::Id::unique);
    let action = s.event(
        id,
        iced::Event::Keyboard(event),
        iced::event::Status::Ignored,
    )?;
    settle(s, action)
}
fn preview(s: &Shell) -> &wenlan_app::office::Preview {
    let Body::Office(p) = &s.tab().body else {
        panic!("expected office tab")
    };
    p
}
fn ribbon(s: &mut Shell, e: R) -> Result<()> {
    send(s, Msg::Office(s.active, O::Ribbon(e)))
}

#[test]
fn palette_arrows_apply_correct_theme_hex_stays_explicit_and_dismiss_preserves_active_cell()
-> Result<()> {
    let dir = TempDir::new()?;
    let mut s = start(dir.path());
    send(&mut s, Msg::Act(Act::NewFile("xlsx".into())))?;
    let id = s.active;
    send(&mut s, Msg::Office(id, O::Sheet(E::Select((2, 3), false))))?;
    ribbon(&mut s, R::Open(Menu::Fill))?;
    key(&mut s, Named::ArrowRight)?;
    key(&mut s, Named::ArrowDown)?;
    assert_eq!(preview(&s).ribbon.focus, Some(11));
    let chosen = preview(&s).ribbon.palette.swatch_at_index(11).unwrap();
    key(&mut s, Named::Enter)?;
    assert!(preview(&s).ribbon.menu.is_none());
    assert_eq!(preview(&s).current_swatch(Menu::Fill), chosen);
    ribbon(&mut s, R::Open(Menu::Font))?;
    ribbon(&mut s, R::Hex("#145A9D".into()))?;
    ribbon(&mut s, R::ApplyHex)?;
    ribbon(&mut s, R::Open(Menu::Fill))?;
    ribbon(&mut s, R::Close)?;
    let mut pkg = Package::open(Cursor::new(preview(&s).bytes()?), Default::default())?;
    let doc = Spreadsheet::read(&mut pkg)?;
    let x = &doc.styles[doc.sheets[0].cell("D3")?.unwrap().style];
    assert_eq!(x.style.color, Some([20, 90, 157]));
    assert!(matches!(
        x.fill_source,
        Some(wenlan_calc::style::StyleColor::Theme { slot: 1, .. })
    ));
    assert_eq!(
        preview(&s).current_swatch(Menu::Font),
        SwatchColor::Rgb([20, 90, 157])
    );
    let rev = preview(&s).revision();
    let swatches = |s: &Shell| {
        (0..70)
            .map(|i| preview(s).ribbon.palette.swatch_at_index(i))
            .collect::<Vec<_>>()
    };
    let document_palette = swatches(&s);
    for theme in [desktop::AppTheme::Dark, desktop::AppTheme::Warm] {
        send(&mut s, Msg::Preference(desktop::Preference::Theme(theme)))?;
        assert_eq!(swatches(&s), document_palette);
        assert_eq!(preview(&s).current_swatch(Menu::Fill), chosen);
        assert_eq!(preview(&s).revision(), rev);
    }
    Ok(())
}
#[test]
fn composition_escape_keeps_palette_open_until_second_escape_at_125_percent() -> Result<()> {
    let dir = TempDir::new()?;
    let mut s = start(dir.path());
    send(&mut s, Msg::Act(Act::NewFile("xlsx".into())))?;
    let id = s.active;
    send(&mut s, Msg::Office(id, O::Sheet(E::Edit(true))))?;
    s.dpi = 1.25;
    let i = s.index(id).unwrap();
    if let Body::Office(p) = &mut s.tabs[i].body {
        p.ime(platform::ImeEvent::Start { selection: 0..0 });
        p.ime(platform::ImeEvent::Preedit {
            text: "拼".into(),
            cursor: Some((1, 1)),
        });
    }
    s.composing = true;
    s.text_focus = true;
    ribbon(&mut s, R::Open(Menu::Font))?;
    assert!(s.composing);
    key(&mut s, Named::Escape)?;
    assert!(!s.composing);
    assert_eq!(preview(&s).ribbon.menu, Some(Menu::Font));
    assert_eq!(preview(&s).snapshot(1.25).unwrap().text, "");
    key(&mut s, Named::Escape)?;
    assert!(preview(&s).ribbon.menu.is_none());
    Ok(())
}
#[test]
fn word_comment_anchor_selects_exact_chinese_range_and_colors_keep_that_range() -> Result<()> {
    let dir = TempDir::new()?;
    let path = dir.path().join("校阅.docx");
    let mut d = docx::Document::new();
    d.replace_paragraph_runs(0, &[RunSpec::plain("前言")], None)?;
    let id = d.add_comment_on_paragraph(0, "审阅人", "", "核对目标文字")?;
    let p = d.body_mut().child_mut("w", "p").unwrap();
    p.children.clear();
    let mark = |name| Element::word(name).with_attr("w:id", id.to_string());
    let run = |s: &str| Element::word("r").with(Element::word("t").with_text(s));
    p.push(run("甲"));
    p.push(mark("commentRangeStart"));
    p.push(run("乙😀丙"));
    p.push(mark("commentRangeEnd"));
    p.push(run("丁"));
    p.push(Element::word("r").with(mark("commentReference")));
    d.write_new(fs::File::create(&path)?)?;
    let mut s = start(&dir.path().join("profile"));
    let tab = open_text(&mut s, &path)?;
    send(&mut s, Msg::Act(Act::EditorTab(4)))?;
    send(
        &mut s,
        Msg::Office(tab, O::Word(WordEvent::CommentAnchor(id))),
    )?;
    assert_eq!(preview(&s).copy_text()?, "乙😀丙");
    let mut heights = Vec::new();
    for width in [440., 220.] {
        send(
            &mut s,
            Msg::Office(
                tab,
                O::EntryBounds(iced::Rectangle {
                    x: 20.,
                    y: 40.,
                    width,
                    height: 80.,
                }),
            ),
        )?;
        let snap = preview(&s).snapshot(1.25).context("缺少正文输入位置")?;
        let glyph = snap.glyphs[0].1;
        heights.push(glyph.bottom - glyph.top);
        assert_eq!(preview(&s).copy_text()?, "乙😀丙");
    }
    assert!(
        heights[1] < heights[0],
        "缩窄正文时编辑字形与页面须同步缩小: {heights:?}"
    );
    for op in [WordCmd::Track, WordCmd::Markup, WordCmd::Review] {
        send(&mut s, Msg::Office(tab, O::Word(WordEvent::Cmd(op))))?;
        assert_eq!(preview(&s).copy_text()?, "乙😀丙");
    }
    for menu in [Menu::Font, Menu::Fill] {
        ribbon(&mut s, R::Open(menu))?;
        ribbon(&mut s, R::Pick(menu, SwatchColor::Rgb([23, 98, 151])))?;
    }
    assert_eq!(preview(&s).copy_text()?, "乙😀丙");
    let mut pkg = Package::open(Cursor::new(preview(&s).bytes()?), Default::default())?;
    let doc = docx::Document::read(&mut pkg)?;
    let p = doc.body().child("w", "p").unwrap();
    let runs = doc.resolved_runs(p)?;
    let picked = runs.iter().find(|r| r.text == "乙😀丙").unwrap();
    assert_eq!(picked.style.color.as_deref(), Some("176297"));
    assert_eq!(picked.style.highlight.as_deref(), Some("176297"));
    assert!(
        runs.iter()
            .filter(|r| r.text == "甲" || r.text == "丁")
            .all(|r| r.style.highlight.is_none())
    );
    Ok(())
}

#[test]
fn real_palette_overlay_consumes_outside_press_and_release_on_both_renderers() -> Result<()> {
    use iced::advanced::{clipboard, renderer::Headless};
    use iced::{Point, Size, mouse};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut targets = Vec::new();
    for backend in ["tiny-skia", "wgpu"] {
        let Some(mut renderer) = pollster::block_on(iced::Renderer::new(
            iced::Font::DEFAULT,
            iced::Pixels(14.),
            Some(backend),
        )) else {
            // The software path is mandatory even on machines without a GPU.
            anyhow::ensure!(backend == "wgpu", "software renderer unavailable");
            continue;
        };
        eprintln!("palette mouse dispatch backend={}", renderer.name());
        let dir = TempDir::new()?;
        let mut s = start(dir.path());
        send(&mut s, Msg::Act(Act::NewFile("xlsx".into())))?;
        s.width = 1200.;
        s.height = 740.;
        let id = s.active;
        send(&mut s, Msg::Office(id, O::Sheet(E::Select((2, 3), false))))?;
        ribbon(&mut s, R::Open(Menu::Fill))?;
        let pos = mouse::Cursor::Available(Point::new(655., 438.));
        let size = Size::new(s.width, s.height);
        let mut cache = Cache::new();
        let mut press = |app: &mut Shell, down: bool, cache: Cache| -> Result<(Cache, Vec<Msg>)> {
            let mut view = UserInterface::build(app.view(), size, cache, &mut renderer);
            let mouse_event = if down {
                mouse::Event::ButtonPressed(mouse::Button::Left)
            } else {
                mouse::Event::ButtonReleased(mouse::Button::Left)
            };
            let mut messages = Vec::new();
            view.update(
                &[iced::Event::Mouse(mouse_event)],
                pos,
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            Ok((view.into_cache(), messages))
        };
        let (next, messages) = press(&mut s, true, cache)?;
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Msg::Office(_, O::Ribbon(R::Close)))),
            "{backend}"
        );
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, Msg::Office(_, O::Sheet(_)))),
            "{backend}"
        );
        for msg in messages {
            send(&mut s, msg)?;
        }
        assert!(preview(&s).ribbon.menu.is_none());
        let (next, messages) = press(&mut s, false, next)?;
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, Msg::Office(_, O::Sheet(_)))),
            "{backend}"
        );
        cache = next;
        let (_, messages) = press(&mut s, true, cache)?;
        let pos = messages
            .iter()
            .find_map(|m| match m {
                Msg::Office(_, O::Sheet(E::Select(pos, false))) => Some(*pos),
                _ => None,
            })
            .with_context(|| format!("{backend}: second click must reach the grid"))?;
        assert_ne!(pos, (2, 3));
        targets.push(pos);
    }
    assert!(targets.windows(2).all(|p| p[0] == p[1]));
    Ok(())
}

#[test]
fn hex_text_widget_submits_once_and_returns_keyboard_to_grid() -> Result<()> {
    use iced::advanced::{clipboard, renderer::Headless};
    use iced::{Point, Size, mouse};
    use iced_runtime::user_interface::{Cache, UserInterface};
    let dir = TempDir::new()?;
    let mut s = start(dir.path());
    s.width = 1200.;
    s.height = 740.;
    send(&mut s, Msg::Act(Act::NewFile("xlsx".into())))?;
    ribbon(&mut s, R::Open(Menu::Fill))?;
    let mut renderer = pollster::block_on(iced::Renderer::new(
        iced::Font::DEFAULT,
        iced::Pixels(14.),
        Some("tiny-skia"),
    ))
    .context("missing software backend")?;
    let mut cache = Cache::new();
    let pointer = mouse::Cursor::Available(Point::new(315., 400.));
    let mut physical_event = |app: &mut Shell, event: iced::Event| -> Result<()> {
        let mut v = UserInterface::build(
            app.view(),
            Size::new(1200., 740.),
            std::mem::replace(&mut cache, Cache::new()),
            &mut renderer,
        );
        let mut messages = Vec::new();
        let (_, statuses) = v.update(
            std::slice::from_ref(&event),
            pointer,
            &mut renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        cache = v.into_cache();
        for m in messages {
            send(app, m)?;
        }
        let task = app.event(
            app.window.unwrap_or_else(window::Id::unique),
            event,
            statuses[0],
        )?;
        settle(app, task)
    };
    for e in [
        mouse::Event::ButtonPressed(mouse::Button::Left),
        mouse::Event::ButtonReleased(mouse::Button::Left),
    ] {
        physical_event(&mut s, iced::Event::Mouse(e))?;
    }
    let k = |key: Key, code: Code, text| {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: keyboard::key::Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text,
            repeat: false,
        })
    };
    let before = preview(&s).revision();
    for ch in "#325698".chars() {
        let value = ch.to_string();
        physical_event(
            &mut s,
            k(
                Key::Character(value.clone().into()),
                Code::Digit3,
                Some(value.into()),
            ),
        )?;
    }
    assert_eq!(preview(&s).ribbon.hex, "#325698");
    physical_event(&mut s, k(Key::Named(Named::Enter), Code::Enter, None))?;
    assert_eq!(preview(&s).revision(), before + 1);
    assert!(preview(&s).ribbon.menu.is_none());
    let expected = SwatchColor::Rgb([0x32, 0x56, 0x98]);
    assert_eq!(preview(&s).current_swatch(Menu::Fill), expected);
    physical_event(
        &mut s,
        k(Key::Named(Named::ArrowRight), Code::ArrowRight, None),
    )?;
    assert_ne!(preview(&s).current_swatch(Menu::Fill), expected);
    physical_event(
        &mut s,
        k(Key::Named(Named::ArrowLeft), Code::ArrowLeft, None),
    )?;
    assert_eq!(preview(&s).current_swatch(Menu::Fill), expected);
    Ok(())
}

#[test]
fn ppt_wps_shape_gallery_semantic_70_color_and_guides_work_through_shell() -> Result<()> {
    let dir = TempDir::new()?;
    let mut s = start(dir.path());
    send(&mut s, Msg::Act(Act::NewFile("pptx".into())))?;
    let id = s.active;
    let initial_palette = preview(&s).ribbon.palette;

    // Guides toggle flips active Ribbon state without modifying OOXML package revision
    let rev0 = preview(&s).revision();
    let toggle = O::Slide(wenlan_app::office::SlideEvent::Cmd(
        wenlan_app::office::SlideCmd::ToggleGuides,
    ));
    assert!(!preview(&s).ribbon_active(&toggle));
    send(&mut s, Msg::Office(id, toggle.clone()))?;
    assert!(preview(&s).ribbon_active(&toggle));
    assert_eq!(preview(&s).revision(), rev0);

    // Open 20-shape gallery popover, insert WPS preset shape, and apply 70-color theme fill/stroke/bg
    ribbon(&mut s, R::Open(Menu::SlideShapes))?;
    assert_eq!(preview(&s).ribbon.menu, Some(Menu::SlideShapes));
    let preset = &wenlan_ooxml::pptx::WPS_SHAPE_PRESETS[16]; // chevron
    send(
        &mut s,
        Msg::Office(
            id,
            O::Slide(wenlan_app::office::SlideEvent::Cmd(
                wenlan_app::office::SlideCmd::InsertPreset(preset),
            )),
        ),
    )?;
    assert!(preview(&s).ribbon.menu.is_none());

    // Apply semantic theme+tint fill via Menu::Fill & keyboard arrow + Enter on SlideBackground
    let fill_swatch = preview(&s).ribbon.palette.theme_swatch(4, 2);
    ribbon(&mut s, R::Open(Menu::Fill))?;
    ribbon(&mut s, R::Pick(Menu::Fill, fill_swatch))?;
    assert!(preview(&s).ribbon.menu.is_none());
    let stroke_swatch = preview(&s).ribbon.palette.theme_swatch(4, 4);
    ribbon(&mut s, R::Pick(Menu::Font, stroke_swatch))?;
    ribbon(&mut s, R::Open(Menu::SlideBackground))?;
    key(&mut s, Named::ArrowRight)?;
    key(&mut s, Named::Enter)?;
    assert!(preview(&s).ribbon.menu.is_none());

    // Switch deck theme palette and verify live 70-color picker palette updates immediately
    let emerald = &wenlan_ooxml::pptx::ThemePalette::presets()[1];
    send(
        &mut s,
        Msg::Office(
            id,
            O::Slide(wenlan_app::office::SlideEvent::Cmd(
                wenlan_app::office::SlideCmd::Palette(emerald),
            )),
        ),
    )?;
    assert_ne!(preview(&s).ribbon.palette, initial_palette);
    let saved_bytes = preview(&s).bytes()?;
    let mut reopened =
        wenlan_ooxml::pptx::Presentation::open(Cursor::new(saved_bytes), Default::default())?;
    let slide_id = reopened.slides()[0].id;
    let visual = reopened.resolved_visual_slide(slide_id)?;
    assert!(visual.graphics.iter().any(|g| matches!(
        &g.kind,
        wenlan_ooxml::pptx::SlideGraphicKind::Shape { preset, .. } if preset == "chevron"
    )));
    Ok(())
}
