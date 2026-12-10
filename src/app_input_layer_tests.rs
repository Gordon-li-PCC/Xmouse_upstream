use super::*;

fn picture(app: &mut XStreamPadApp, events: Vec<egui::Event>, offset: Option<f32>) -> (egui::FullOutput, f32) {
    let ctx = app.ctx.clone();
    let mut actual = 0.0;
    let output = crate::test_frame(&ctx, egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO,
            vec2(1280.0, if offset.is_some() { 460.0 } else { 1500.0 }))),
        events, ..Default::default()
    }, |ui| {
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(offset) = offset {
                let out = egui::ScrollArea::vertical().id_salt("diagram-scroll-test")
                    .auto_shrink([false, false]).vertical_scroll_offset(offset)
                    .show(ui, |ui| app.keys_picture(ui, app.editor.layer));
                actual = out.state.clamped_offset().y;
            } else { app.keys_picture(ui, app.editor.layer); }
        });
    });
    (output, actual)
}

fn picture_click(app: &mut XStreamPadApp, pos: egui::Pos2) {
    let event = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    picture(app, vec![egui::Event::PointerMoved(pos), event(true)], None);
    picture(app, vec![event(false)], None);
}

fn picture_click_text(app: &mut XStreamPadApp, label: &str) {
    for _ in 0..3 { picture(app, vec![], None); }
    let (out, _) = picture(app, vec![], None);
    // Popup entries paint after the same words printed on a bound keycap.
    let mut shapes = out.shapes; shapes.reverse();
    let pos = text_position(&shapes, label);
    picture_click(app, pos);
}

fn key(key: egui::Key, pressed: bool) -> egui::Event {
    egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Default::default() }
}

#[test]
fn an_empty_key_can_select_cycle_or_target_without_a_controller_binding_and_save() {
    let mut app = editor_app(); let dir = app.storage.dir.clone();
    app.editor.list_view = false; app.editor.key_sel = Some("K".into());
    for l in &mut app.profiles[0].layers { l.bindings.retain(|b| b.input != "K"); }
    picture(&mut app, vec![], None);
    picture(&mut app, vec![], None);
    picture_click_text(&mut app, crate::i18n::t("未设置"));
    picture(&mut app, vec![], None);
    picture_click_text(&mut app, crate::i18n::t("按顺序循环切换"));
    assert_eq!(app.profile().layer_shortcut(0, "K").unwrap().target, LayerTarget::Next);
    assert!(app.profile().layers.iter().all(|l| l.bindings.iter().all(|b| b.input != "K")));
    picture(&mut app, vec![], None);
    picture_click_text(&mut app, crate::i18n::t("按顺序循环切换"));
    picture(&mut app, vec![], None);
    picture_click_text(&mut app, crate::i18n::t("切换到指定图层"));
    assert_eq!(app.profile().layer_shortcut(0, "K").unwrap().target, LayerTarget::Target("载具".into()));
    assert!(app.flush_profile());
    let loaded = app.storage.profiles().into_iter().find(|p| p.id == app.profile().id).unwrap();
    assert_eq!(loaded.layer_shortcuts, app.profile().layer_shortcuts);
    drop(app); std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn plus_next_to_layer_tabs_creates_and_selects_a_named_layer() {
    let mut app = editor_app(); let dir = app.storage.dir.clone();
    app.editor.list_view = false; app.editor.key_sel = None;
    draw_keys(&mut app, vec![]); let out = draw_keys(&mut app, vec![]);
    let plus = text_position(&out.shapes, "+");
    let foot = text_position(&out.shapes, &crate::i18n::layer_name("载具"));
    assert!(plus.x > foot.x);
    click(&mut app, plus);
    assert!(app.editor.adding_layer);
    app.editor.new_layer = "Flight".into();
    draw_keys(&mut app, vec![]); let out = draw_keys(&mut app, vec![]);
    click(&mut app, text_position(&out.shapes, crate::i18n::t("添加")));
    assert_eq!(app.profile().layers.len(), 3);
    assert_eq!(app.editor.layer, 2);
    assert_eq!(app.profile().layers[2].name, "Flight");
    assert!(app.profile().layers[2].bindings.is_empty());
    assert!(app.flush_profile());
    assert_eq!(app.storage.profiles().into_iter().find(|p| p.id == app.profile().id).unwrap().layers.len(), 3);
    drop(app); std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn f8_tests_the_selected_layer_and_f_never_switches_layers_or_edits_background_controls() {
    let mut app = editor_app(); let dir = app.storage.dir.clone();
    app.editor.list_view = false; app.editor.layer = 1; app.editor.key_sel = Some("K".into());
    draw_keys(&mut app, vec![]);
    draw_keys(&mut app, vec![key(egui::Key::F8, true)]);
    draw_keys(&mut app, vec![key(egui::Key::F8, false)]);
    assert!(app.editor.pad_mode);
    assert_eq!(app.editor.test.as_ref().unwrap().mapper.layer_name(), "载具");
    draw_keys(&mut app, vec![key(egui::Key::F, true)]);
    let test = app.editor.test.as_ref().unwrap();
    assert_eq!(test.mapper.layer_name(), "载具");
    assert!(test.mapper.last_frame.pressed(Action::Y));
    assert_eq!(app.editor.key_sel.as_deref(), Some("K"));
    draw_keys(&mut app, vec![key(egui::Key::F8, true)]);
    assert!(!app.editor.pad_mode);
    assert_eq!(app.editor.test.as_ref().unwrap().mapper.last_frame, PadFrame::default());
    draw_keys(&mut app, vec![key(egui::Key::F8, false), key(egui::Key::F, false)]);
    app.editor.layer = 0;
    draw_keys(&mut app, vec![key(egui::Key::F8, true)]);
    assert_eq!(app.editor.test.as_ref().unwrap().mapper.layer_name(), "步行");
    assert_eq!(app.editor.test.as_ref().unwrap().mapper.last_frame, PadFrame::default());
    app.stop_test(); drop(app); std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn physical_side_buttons_select_the_correct_binding_and_recorder_matches_runtime() {
    let mut app = editor_app(); let dir = app.storage.dir.clone(); app.editor.list_view = false;
    let pos = egui::pos2(100.0, 200.0);
    for (button, code, action, opposite) in [
        (egui::PointerButton::Extra1, "Mouse3", Action::LeftShoulder, Action::RightShoulder),
        (egui::PointerButton::Extra2, "Mouse4", Action::RightShoulder, Action::LeftShoulder),
    ] {
        let event = |pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        draw_keys(&mut app, vec![event(true)]);
        assert_eq!(app.editor.key_sel.as_deref(), Some(code));
        draw_keys(&mut app, vec![event(false)]);
        let ctx = egui::Context::default(); let mut mapper = Mapper::new(app.profile().clone());
        let mut mods = Default::default();
        let _ = crate::test_frame(&ctx, egui::RawInput { events: vec![event(true)], ..Default::default() }, |_ui| {
            assert_eq!(next_input_event(&ctx).0.as_deref(), Some(code));
            feed_input_with_modifier_edges(&ctx, &mut mapper, true, &mut mods, 0.0, Some((0, 0)));
        });
        let frame = mapper.tick(0.0);
        assert!(frame.pressed(action)); assert!(!frame.pressed(opposite));
        let _ = crate::test_frame(&ctx, egui::RawInput { events: vec![event(false)], ..Default::default() }, |_ui| {
            feed_input_with_modifier_edges(&ctx, &mut mapper, true, &mut mods, 1.0, Some((0, 0)));
        });
        assert_eq!(mapper.tick(1.0), PadFrame::default());
    }
    drop(app); std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn mouse_and_wheel_keep_their_content_positions_when_scrolled_past_the_window_edge() {
    let mut app = editor_app(); let dir = app.storage.dir.clone();
    app.editor.list_view = false; app.editor.key_sel = Some("K".into());
    picture(&mut app, vec![], Some(0.0));
    let (base, _) = picture(&mut app, vec![], Some(0.0));
    let names = [crate::i18n::t("辅助键 2"), crate::i18n::t("辅助键 1"), crate::i18n::t("滚轮上")];
    let original = names.map(|name| text_position(&base.shapes, name));
    for requested in [180.0, 360.0] {
        let (out, offset) = picture(&mut app, vec![], Some(requested));
        assert!(offset > 100.0);
        for (name, expected) in names.into_iter().zip(original) {
            let actual = text_position(&out.shapes, name);
            assert!((actual.x - expected.x).abs() < 1.0, "{name} moved horizontally");
            assert!((actual.y - (expected.y - offset)).abs() < 1.0,
                "{name} was pinned to the window: {:?} vs {:?}, offset {offset}", actual, expected);
        }
    }
    drop(app); std::fs::remove_dir_all(dir).unwrap();
}
