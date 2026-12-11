//! Exercise the real combination controls, commands and isolated profile persistence.
use super::*;

fn editor_app() -> XMouseApp {
    crate::init_crypto();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let storage = Storage::new(std::env::temp_dir().join(format!("xmouse-combo-{}", uuid::Uuid::new_v4())));
    let mut profiles = storage.profiles();
    profiles[0].layers[0].bindings.retain(|b| b.input != "J");
    XMouseApp {
        rt: tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap(),
        auth: Arc::new(Auth::new(storage.token_file())), storage, profiles,
        settings: Settings::default(), current: 0, page: Page::Keys,
        bg: Arc::new(Mutex::new(Bg::default())), session: None,
        editor: Editor { key_sel: Some("J".into()), selected: Some(0), ..Default::default() },
        toasts: vec![], play_on_start: false, plugins: vec![], pairing: None, host_entry: None,
        ctx, frame_no: 0, nav: Nav::new(), frame_start: Instant::now(), demo: true,
        came_from_keys: false,
        #[cfg(windows)] vsr: None,
        vsr_failed: false, vsr_watch: (0, 0), vsr_guard_armed: false, vsr_guard_target: [0, 0],
        pipe: None, pipe_failed: false,
        #[cfg(windows)] fg: None,
        fg_failed: false, fg_guard_armed: false, fg_confirm_dlss: false, fg_seen: [0; 2],
    }
}

fn draw(app: &mut XMouseApp, events: Vec<egui::Event>) -> egui::FullOutput {
    let ctx = app.ctx.clone();
    app.frame_no += 1;
    let mut output = ctx.run_ui(egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1200.0))),
        events, ..Default::default()
    }, |ui| { egui::CentralPanel::default().show(ui, |ui| app.keys_page(ui, &ctx)); });
    output.textures_delta.clear();
    output
}

fn text_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    fn find(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            egui::Shape::Vec(shapes) => shapes.iter().rev().find_map(|s| find(s, label)),
            _ => None,
        }
    }
    output.shapes.iter().rev().find_map(|s| find(&s.shape, label)
        .map(|pos| s.transform_after_tessellation * pos))
        .unwrap_or_else(|| {
            let labels: Vec<_> = output.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text(), t.pos, s.clip_rect)),
                _ => None,
            }).collect();
            panic!("Missing UI label: {label}; rendered: {labels:?}")
        })
}

fn click(app: &mut XMouseApp, pos: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default(),
    };
    draw(app, vec![egui::Event::PointerMoved(pos), button(true)]);
    draw(app, vec![button(false)]);
}

fn click_label(app: &mut XMouseApp, label: &str) {
    draw(app, vec![]);
    let output = draw(app, vec![]);
    click(app, text_position(&output, label));
}

fn make_combination(app: &mut XMouseApp) {
    click_label(app, &crate::i18n::text("Combinations"));
    click_label(app, &crate::i18n::text(Action::LeftThumb.label()));
    click_label(app, &crate::i18n::text(Action::RightThumb.label()));
    click_label(app, &crate::i18n::text("Apply combination"));
}

#[test]
fn picture_combination_applies_saves_cancels_and_returns_to_single_action() {
    crate::i18n::with_language(true, || {
        let mut app = editor_app();
        make_combination(&mut app);
        let binding = app.profile().layers[0].bindings.iter().find(|b| b.input == "J").unwrap().clone();
        assert_eq!(binding.actions().collect::<Vec<_>>(), [Action::LeftThumb, Action::RightThumb]);
        assert!(app.editor.dirty_since.is_some());
        app.flush_profile();
        let saved = app.storage.profiles().into_iter().find(|p| p.id == app.profile().id).unwrap();
        assert_eq!(saved.layers[0].bindings.iter().find(|b| b.input == "J"), Some(&binding));
        click_label(&mut app, "Combinations");
        click_label(&mut app, Action::A.label());
        click_label(&mut app, "Cancel");
        assert_eq!(app.profile().layers[0].bindings.iter().find(|b| b.input == "J"), Some(&binding));
        assert!(app.editor.dirty_since.is_none(), "Cancelling must not save a draft");
        click_label(&mut app, Action::A.label());
        let single = app.profile().layers[0].bindings.iter().find(|b| b.input == "J").unwrap();
        assert_eq!(single.action, Action::A);
        assert!(single.extra_actions.is_empty());
        let dir = app.storage.dir.clone();
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn chinese_picture_combination_requires_two_actions_and_cancels_an_unbound_key() {
    crate::i18n::with_language(false, || {
        let mut app = editor_app();
        click_label(&mut app, "组合键");
        click_label(&mut app, &crate::i18n::text(Action::LeftThumb.label()));
        click_label(&mut app, "应用组合键");
        assert!(!app.profile().layers[0].bindings.iter().any(|b| b.input == "J"));
        click_label(&mut app, "取消");
        assert!(!app.profile().layers[0].bindings.iter().any(|b| b.input == "J"));
        make_combination(&mut app);
        assert_eq!(app.profile().layers[0].bindings.iter().find(|b| b.input == "J").unwrap().extra_actions,
            [Action::RightThumb]);
        let dir = app.storage.dir.clone();
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn list_combination_picker_edits_existing_binding_and_clears_extras() {
    crate::i18n::with_language(true, || {
        let mut app = editor_app();
        app.editor.list_view = true;
        app.profiles[0].layers[0].bindings.truncate(1);
        app.profiles[0].layers[0].bindings[0].action = Action::A;
        app.profiles[0].layers[0].bindings[0].extra_actions.clear();
        click_label(&mut app, Action::A.label()); // Controller selector
        click_label(&mut app, "Combinations");
        click_label(&mut app, Action::LeftThumb.label());
        click_label(&mut app, "Apply combination");
        assert_eq!(app.profile().layers[0].bindings[0].actions().collect::<Vec<_>>(),
            [Action::A, Action::LeftThumb]);
        let chip = binding_chip_text(&app.profile().layers[0].bindings[0]);
        // The extras selector shows just the chip, while Controller also shows its type.
        click_label(&mut app, &chip);
        click_label(&mut app, "Clear combined buttons");
        assert!(app.profile().layers[0].bindings[0].extra_actions.is_empty());
        app.flush_profile();
        let saved = app.storage.profiles().into_iter().find(|p| p.id == app.profile().id).unwrap();
        assert!(saved.layers[0].bindings[0].extra_actions.is_empty());
        let dir = app.storage.dir.clone();
        drop(app);
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn combination_picker_fits_the_minimum_window_in_both_languages() {
    for english in [true, false] {
        crate::i18n::with_language(english, || {
            let ctx = egui::Context::default();
            theme::install(&ctx);
            let id = egui::Id::unique("minimum-combination-picker");
            ctx.data_mut(|d| d.insert_temp(id, Action::BUTTONS.to_vec()));
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0));
            let mut last = None;
            for _ in 0..3 {
                let mut output = ctx.run_ui(egui::RawInput {
                    screen_rect: Some(screen), ..Default::default()
                }, |ui| { egui::CentralPanel::default().show(ui, |ui| {
                    assert!(combination_picker(ui, id).is_none());
                }); });
                output.textures_delta.clear();
                last = Some(output);
            }
            let output = last.unwrap();
            text_position(&output, &crate::i18n::text("Apply combination"));
            for action in Action::BUTTONS {
                text_position(&output, &crate::i18n::text(action.label()));
            }
            for shape in &output.shapes {
                if let egui::Shape::Text(t) = &shape.shape {
                    let min = shape.transform_after_tessellation * t.pos;
                    let max = shape.transform_after_tessellation * (t.pos + t.galley.size());
                    assert!(screen.contains_rect(egui::Rect::from_min_max(min, max)),
                        "Picker text exceeds 900x600: {} at {min:?}..{max:?}", t.galley.text());
                }
            }
        });
    }
}
