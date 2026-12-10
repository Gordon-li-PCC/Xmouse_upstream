//! Exercise real Keys clicks with an isolated profile store, without opening a window.
use super::*;

fn editor_app() -> XStreamPadApp {
    crate::init_crypto();
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let dir = std::env::temp_dir().join(format!("xstreampad-profile-{}", uuid::Uuid::new_v4()));
    let storage = Storage::new(dir);
    let profiles = storage.profiles();
    XStreamPadApp {
        rt: tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap(),
        desktop: crate::desktop_cn::Desktop::new(&storage.dir, true, ctx.clone(), false),
        auth: Arc::new(Auth::new(storage.token_file())), storage,
        settings: Settings::default(), profiles, current: 0, page: Page::Keys,
        login_skipped: false, bg: Arc::new(Mutex::new(Bg { signed_in: true, ..Default::default() })),
        session: None, ps: None, ps_panel: ps::Panel::default(),
        editor: Editor { list_view: true, selected: Some(0), ..Default::default() },
        toasts: vec![], play_on_start: false, ctx, frame_no: 0, nav: Nav::new(),
        frame_start: Instant::now(), demo: true, tried_gamertag: false, came_from_keys: false,
        pipe: None, pipe_failed: false, support: crate::support::SupportPanel::default(),
    }
}

#[test]
fn home_capture_card_toggle_is_tv_only_and_persists_its_preference() {
    fn draw(app: &mut XStreamPadApp, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx=app.ctx.clone();
        app.tried_gamertag=true;
        crate::test_frame(&ctx, egui::RawInput {
            screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1280.0,1000.0))),
            events,..Default::default()
        },|ui| {egui::CentralPanel::default().show(ui,|ui|app.home_page(ui));})
    }
    for (mode,external,signed_in,expected) in [
        (PlayMode::Tv,false,true,true),(PlayMode::Pc,false,true,false),
        (PlayMode::Tv,true,true,false),(PlayMode::Tv,false,false,false)] {
        let mut app=editor_app();
        app.settings.last_mode=mode;
        app.settings.external_mapping=external;
        app.bg.lock().unwrap().signed_in=signed_in;
        draw(&mut app,vec![]);
        let output=draw(&mut app,vec![]);
        if external && !crate::i18n::is_en(){
            let labels=format!("{:?}",output.shapes);
            assert!(!labels.contains("采集卡模式"));continue;
        }
        let pos=text_position(&output.shapes,crate::i18n::t("采集卡模式"));
        let button=|pressed|egui::Event::PointerButton {pos,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()};
        draw(&mut app,vec![egui::Event::PointerMoved(pos),button(true)]);
        draw(&mut app,vec![button(false)]);
        assert_eq!(app.settings.capture_card,expected,"mode={mode:?}, local={external}, signed_in={signed_in}");
        assert_eq!(app.storage.settings().capture_card,expected);
        let dir=app.storage.dir.clone();
        drop(app);
        let _=std::fs::remove_dir_all(dir);
    }
}

#[test]
fn compact_settings_scrolls_to_support_without_moving_it_over_the_menu() {
    let mut app = editor_app();
    let ctx = app.ctx.clone();
    let mut output = None;
    for frame in 0..30 {
        let events = if frame == 3 {
            vec![egui::Event::PointerMoved(egui::pos2(700.0, 550.0)),
                egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line,
                    delta: vec2(0.0, -30.0), phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown, modifiers: Default::default() }]
        } else { vec![] };
        output = Some(crate::test_frame(&ctx, egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 820.0))),
            time: Some(frame as f64 / 30.0), events, ..Default::default()
        }, |ui| app.page_body(ui, View::Page(Page::More), (1.0, 0.0), |app, ui| app.more_page(ui))));
    }
    let output = output.unwrap();
    let support = text_position(&output.shapes, crate::i18n::t("自愿赞助"));
    let repository = text_position(&output.shapes, crate::i18n::t("项目仓库"));
    assert!(support.y < 350.0, "Support card must scroll into view: {support:?}");
    assert!(repository.y < 820.0, "Repository link must be reachable: {repository:?}");
}

fn draw_keys(app: &mut XStreamPadApp, events: Vec<egui::Event>) -> egui::FullOutput {
    let ctx = app.ctx.clone();
    app.frame_no += 1;
    crate::test_frame(&ctx, egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1000.0))),
        events, ..Default::default()
    }, |ui| { egui::CentralPanel::default().show(ui, |ui| app.keys_page(ui, &ctx)); })
}

fn text_position(shapes: &[egui::epaint::ClippedShape], label: &str) -> egui::Pos2 {
    fn find(shape: &egui::epaint::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::epaint::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
            egui::epaint::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, label)),
            _ => None,
        }
    }
    shapes.iter().find_map(|s| find(&s.shape, label).map(|pos| s.transform_after_tessellation * pos)).unwrap_or_else(|| panic!("UI label missing: {label}"))
}

fn click(app: &mut XStreamPadApp, pos: egui::Pos2) -> egui::FullOutput {
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary,
        pressed, modifiers: Default::default() };
    draw_keys(app, vec![egui::Event::PointerMoved(pos), button(true)]);
    draw_keys(app, vec![button(false)])
}

#[test]
fn keys_save_and_profile_picker_execute_their_clicks_and_keep_the_active_id() {
    let mut app = editor_app();
    let dir = app.storage.dir.clone();
    let mut a = app.profile().clone();
    a.id = "regression-a".into(); a.name = "Regression A".into(); a.file_name.clear(); a.builtin = false;
    a.layers.truncate(1); a.layers[0].bindings.truncate(1);
    let mut b = a.clone(); b.id = "regression-b".into(); b.name = "Regression B".into();
    app.storage.save_profile(&a).unwrap();
    app.storage.save_profile(&b).unwrap();
    app.profiles = vec![a.clone(), b.clone()];
    draw_keys(&mut app, vec![]);
    let output = draw_keys(&mut app, vec![]);
    let save = text_position(&output.shapes, crate::i18n::t("保存"));
    // An explicit save must work even without an autosave dirty marker.
    app.profiles[0].layers[0].bindings[0].input = "J".into();
    click(&mut app, save);
    let disk = app.storage.profiles().into_iter().find(|p| p.id == a.id).unwrap();
    assert_eq!(disk.layers[0].bindings[0].input, "J", "Save click must actually write the edited profile");
    draw_keys(&mut app, vec![]);
    let output = draw_keys(&mut app, vec![]);
    let picker = text_position(&output.shapes, "regression-a.json");
    click(&mut app, picker);
    let output = draw_keys(&mut app, vec![]);
    let choice = text_position(&output.shapes, "regression-b.json");
    click(&mut app, choice);
    assert_eq!(app.profile().id, "regression-b");
    assert_eq!(app.settings.last_profile, "regression-b");
    assert_eq!(app.storage.settings().last_profile, "regression-b");
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_profile_save_keeps_pending_edits_and_prevents_profile_switch() {
    let mut app = editor_app();
    let dir = app.storage.dir.clone();
    std::fs::remove_dir(&app.storage.profile_dir).unwrap();
    std::fs::write(&app.storage.profile_dir, "Block writes for this test").unwrap();
    app.mark_dirty();
    assert!(!app.flush_profile());
    assert!(app.editor.dirty_since.is_some());
    app.select_profile(1);
    assert_eq!(app.current, 0);
    std::fs::remove_file(&app.storage.profile_dir).unwrap();
    std::fs::create_dir(&app.storage.profile_dir).unwrap();
    assert!(app.flush_profile());
    assert!(app.editor.dirty_since.is_none());
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn file_helpers_flush_pending_edits_activate_copies_and_preserve_selection_on_failure() {
    let mut app = editor_app();
    let dir = app.storage.dir.clone();
    let old_id = app.profile().id.clone();
    let external = dir.join("external.json");
    std::fs::write(&external, serde_json::to_vec(app.profile()).unwrap()).unwrap();
    app.profiles[app.current].notes = "Pending edit".into();
    app.mark_dirty();
    assert!(app.import_profile_file(&external));
    let imported_id = app.profile().id.clone();
    assert_ne!(imported_id, old_id);
    assert_eq!(app.settings.last_profile, imported_id);
    assert_eq!(app.storage.settings().last_profile, imported_id);
    assert_eq!(app.profile().display_file_name(), "external.json");
    assert_eq!(app.storage.profiles().iter().find(|p| p.id == old_id).unwrap().notes, "Pending edit");
    assert!(!app.import_profile_file(&dir.join("missing.json")));
    assert_eq!(app.profile().id, imported_id);
    let new_path = dir.join("new.json");
    assert!(app.create_profile_file(&new_path));
    let new_id = app.profile().id.clone();
    assert_ne!(new_id, imported_id);
    assert_eq!(app.storage.settings().last_profile, new_id);
    assert!(app.profile().layers[0].bindings.is_empty());
    assert!(!app.create_profile_file(&new_path));
    assert_eq!(app.profile().id, new_id);
    drop(app); std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn file_helpers_do_not_switch_or_create_external_files_when_pending_save_fails() {
    let mut app = editor_app();
    let dir = app.storage.dir.clone();
    let id = app.profile().id.clone();
    let external = dir.join("external.json");
    std::fs::write(&external, serde_json::to_vec(app.profile()).unwrap()).unwrap();
    std::fs::remove_dir(&app.storage.profile_dir).unwrap();
    std::fs::write(&app.storage.profile_dir, "block writes").unwrap();
    app.mark_dirty();
    assert!(!app.import_profile_file(&external));
    assert!(!app.create_profile_file(&dir.join("new.json")));
    assert!(!dir.join("new.json").exists());
    assert_eq!(app.profile().id, id);
    assert!(app.editor.dirty_since.is_some());
    drop(app); std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_toolbar_orders_filename_and_actions_and_collects_clicks_at_two_widths() {
    let profiles = crate::profile::builtin_profiles();
    for width in [1000.0, 360.0] {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let frame = |events| {
            let mut result = (None, None);
            let output = crate::test_frame(&ctx, egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 120.0))),
                events, ..Default::default()
            }, |ui| { egui::CentralPanel::default().show(ui, |ui| result = profile_file_toolbar(ui, &profiles, 0)); });
            (output, result)
        };
        frame(vec![]);
        let (output, _) = frame(vec![]);
        let load = text_position(&output.shapes, crate::i18n::t("加载"));
        let filename = text_position(&output.shapes, &profiles[0].display_file_name());
        let save = text_position(&output.shapes, crate::i18n::t("保存"));
        let new = text_position(&output.shapes, crate::i18n::t("新建"));
        assert!(load.x < filename.x && filename.x < save.x && save.x < new.x);
        assert!(new.x < width, "Toolbar must fit available width");
        for (pos, expected) in [(load, ProfileFileAction::Load), (save, ProfileFileAction::Save), (new, ProfileFileAction::New)] {
            let event = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            frame(vec![egui::Event::PointerMoved(pos), event(true)]);
            let (_, result) = frame(vec![event(false)]);
            assert_eq!(result.1, Some(expected));
        }
    }
}

#[test]
fn slow_key_controls_edit_only_selected_modifier_and_save_per_binding_settings() {
    fn draw(app: &mut XStreamPadApp, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = app.ctx.clone();
        crate::test_frame(&ctx, egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1440.0, 1500.0))),
            events, ..Default::default()
        }, |ui| { egui::CentralPanel::default().show(ui, |ui| app.keys_picture(ui, 0)); })
    }
    fn click(app: &mut XStreamPadApp, pos: egui::Pos2) {
        let event = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        draw(app, vec![egui::Event::PointerMoved(pos), event(true)]);
        draw(app, vec![event(false)]);
    }
    let mut app = editor_app(); let dir = app.storage.dir.clone();
    app.editor.list_view = false; app.editor.key_sel = Some("LAlt".into());
    app.profiles[0].layers.truncate(1);
    app.profiles[0].layers[0].bindings.retain(|b| !matches!(b.input.as_str(), "Alt"|"LAlt"|"RAlt"));
    app.profiles[0].layers[0].bindings.push(Binding { input:"Alt".into(), action:Action::Walk, extra_actions:vec![],
        walk:Some(WalkSettings{stick:Stick::Left,magnitude:0.4}),mode:BindMode::Hold,switch_layer:None,label:String::new() });
    draw(&mut app,vec![]); let out = draw(&mut app,vec![]);
    let right=text_position(&out.shapes,crate::i18n::t("右摇杆")); click(&mut app,right);
    let current=crate::mapper::effective_bindings(app.profile(),0,"LAlt")[0].clone();
    assert_eq!(current.input,"LAlt");
    assert_eq!(current.walk,Some(WalkSettings{stick:Stick::Right,magnitude:0.4}));
    assert_eq!(crate::mapper::effective_bindings(app.profile(),0,"RAlt")[0].walk.unwrap().stick,Stick::Left);
    let out=draw(&mut app,vec![]); let mut shapes=out.shapes; shapes.reverse();
    let plus=text_position(&shapes,"+"); click(&mut app,plus);
    assert!(app.flush_profile());
    let saved=app.storage.profiles().into_iter().find(|p|p.id==app.profile().id).unwrap();
    let settings=crate::mapper::effective_bindings(&saved,0,"LAlt")[0].walk.unwrap();
    assert!((settings.magnitude-0.45).abs()<1e-5);
    assert_eq!(settings.stick,Stick::Right);
    drop(app);std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sensitivity_more_settings_no_longer_shows_walking_speed() {
    fn has(shape: &egui::epaint::Shape, text: &str) -> bool {
        match shape {
            egui::epaint::Shape::Text(t) => t.galley.text() == text,
            egui::epaint::Shape::Vec(v) => v.iter().any(|s|has(s,text)), _=>false,
        }
    }
    let mut app=editor_app(); let dir=app.storage.dir.clone(); app.editor.more_mouse=true;
    let ctx=app.ctx.clone();
    let mut draw=|| crate::test_frame(&ctx, egui::RawInput {
        screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1200.0,2000.0))),..Default::default()
    }, |ui| { egui::CentralPanel::default().show(ui,|ui|app.mouse_page(ui)); });
    draw(); let out=draw();
    assert!(out.shapes.iter().any(|s|has(&s.shape,crate::i18n::t("补间隙"))));
    assert!(!out.shapes.iter().any(|s|has(&s.shape,crate::i18n::t("走路速度"))));
    drop(app);std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sensitivity_page_exposes_the_five_controls_without_opening_more() {
    let mut app=editor_app();let dir=app.storage.dir.clone();app.editor.more_mouse=false;
    let ctx=app.ctx.clone();
    let mut draw=||crate::test_frame(&ctx, egui::RawInput {
        screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1200.0,2000.0))),..Default::default()
    },|ui|{egui::CentralPanel::default().show(ui,|ui|app.mouse_page(ui));});
    draw();let out=draw();
    for label in ["全局灵敏度","视角横向","视角纵向","瞄准横向","瞄准纵向"] {
        text_position(&out.shapes,crate::i18n::t(label));
    }
    drop(app);std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn picture_settings_keep_decode_scaling_denoise_and_sharpen_without_removed_features() {
    let mut app=editor_app();let dir=app.storage.dir.clone();let ctx=app.ctx.clone();
    let mut draw=||crate::test_frame(&ctx, egui::RawInput {
        screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,vec2(1500.0,2200.0))),..Default::default()
    },|ui|{egui::CentralPanel::default().show(ui,|ui|app.picture_page(ui));});
    draw();let out=draw();
    for label in ["清理压缩噪点","锐化","显卡视频解码","Scaling"] {
        text_position(&out.shapes,crate::i18n::t(label));
    }
    fn text(shape:&egui::epaint::Shape,out:&mut String) {
        match shape { egui::epaint::Shape::Text(t)=>{out.push_str(t.galley.text());out.push('\n');},
            egui::epaint::Shape::Vec(v)=>for s in v{text(s,out)},_=>{} }
    }
    let mut labels=String::new();for s in &out.shapes{text(&s.shape,&mut labels);}
    for removed in ["RTX", "FSR", "DLSS", "顺滑动态", "Smooth motion", "清晰放大", "Sharp upscaling", "色彩", "Color"] {
        assert!(!labels.contains(removed),"Removed control still present: {removed}");
    }
    drop(app);std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn normal_picture_fallback_displays_queued_nv12_and_rejects_incomplete_frames() {
    let img=plain_picture(VideoFrame::Nv12{width:2,height:2,data:vec![16,235,16,235,128,128]}).unwrap();
    assert_eq!(img.size,[2,2]);assert_eq!(img.pixels[0],Color32::BLACK);assert_eq!(img.pixels[1],Color32::WHITE);
    assert!(plain_picture(VideoFrame::Nv12{width:2,height:2,data:vec![16;4]}).is_none());
    assert!(plain_picture(VideoFrame::Nv12{width:3,height:2,data:vec![16;10]}).is_none());
    let rgba=egui::ColorImage::filled([2,2],Color32::RED);
    assert_eq!(plain_picture(VideoFrame::Rgba(rgba)).unwrap().pixels[0],Color32::RED);
}

#[test]
fn control_tables_show_each_slow_keys_target_and_percentage() {
    let mut app=editor_app();let dir=app.storage.dir.clone();
    let slow=|input:&str,stick,magnitude|Binding{input:input.into(),action:Action::Walk,extra_actions:vec![],
        walk:Some(WalkSettings{stick,magnitude}),mode:BindMode::Hold,switch_layer:None,label:String::new()};
    app.profiles[0].layers.truncate(1);
    app.profiles[0].layers[0].bindings=vec![slow("LAlt",Stick::Left,0.4),slow("RAlt",Stick::Right,0.2)];
    let rows=controls_legend_rows(&Mapper::new(app.profile().clone()));
    assert!(rows.basic.contains(&(format!("{} · {} 40%",crate::i18n::t("慢走"),crate::i18n::t("左摇杆")),input_label("LAlt"))));
    assert!(rows.basic.contains(&(format!("{} · {} 20%",crate::i18n::t("慢走"),crate::i18n::t("右摇杆")),input_label("RAlt"))));
    drop(app);std::fs::remove_dir_all(dir).unwrap();
}


#[test]
fn keys_combination_entry_creates_saves_and_cancels_a_controller_chord() {
    fn draw_picture(app: &mut XStreamPadApp, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = app.ctx.clone();
        crate::test_frame(&ctx, egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1200.0))),
            events, ..Default::default()
        }, |ui| { egui::CentralPanel::default().show(ui, |ui| app.keys_picture(ui, 0)); })
    }
    fn click(app: &mut XStreamPadApp, pos: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary,
            pressed, modifiers: Default::default() };
        draw_picture(app, vec![egui::Event::PointerMoved(pos), button(true)]);
        draw_picture(app, vec![button(false)]);
    }
    let mut app = editor_app();
    let dir = app.storage.dir.clone();
    app.editor.list_view = false;
    app.editor.key_sel = Some("J".into());
    app.profiles[0].layers.truncate(1);
    app.profiles[0].layers[0].bindings.retain(|b| b.input != "J");
    draw_picture(&mut app, vec![]);
    let output = draw_picture(&mut app, vec![]);
    let entry = text_position(&output.shapes, crate::i18n::t("组合键"));
    click(&mut app, entry);
    draw_picture(&mut app, vec![]);
    let output = draw_picture(&mut app, vec![]);
    let l3 = text_position(&output.shapes, Action::LeftThumb.label());
    click(&mut app, l3);
    let output = draw_picture(&mut app, vec![]);
    let r3 = text_position(&output.shapes, Action::RightThumb.label());
    click(&mut app, r3);
    let output = draw_picture(&mut app, vec![]);
    let apply = text_position(&output.shapes, crate::i18n::t("应用组合键"));
    click(&mut app, apply);
    let binding = app.profile().layers[0].bindings.iter().find(|b| b.input == "J").unwrap().clone();
    assert_eq!(binding.actions().collect::<Vec<_>>(), vec![Action::LeftThumb, Action::RightThumb]);
    assert!(app.flush_profile());
    let saved = app.storage.profiles().into_iter().find(|p| p.id == app.profile().id).unwrap();
    assert_eq!(saved.layers[0].bindings.iter().find(|b| b.input == "J"), Some(&binding));
    // Cancelling a changed draft must leave the real binding untouched.
    let output = draw_picture(&mut app, vec![]);
    let entry = text_position(&output.shapes, crate::i18n::t("组合键"));
    click(&mut app, entry);
    draw_picture(&mut app, vec![]);
    let output = draw_picture(&mut app, vec![]);
    let mut topmost_first = output.shapes.clone();
    topmost_first.reverse();
    let a = text_position(&topmost_first, Action::A.label());
    click(&mut app, a);
    let output = draw_picture(&mut app, vec![]);
    let cancel = text_position(&output.shapes, crate::i18n::t("取消"));
    click(&mut app, cancel);
    assert_eq!(app.profile().layers[0].bindings.iter().find(|b| b.input == "J"), Some(&binding));
    // A combination on a physical modifier must override only that side of its fallback.
    app.editor.key_sel = Some("LShift".into());
    app.profiles[0].layers[0].bindings.retain(|b| !matches!(b.input.as_str(), "Shift" | "LShift" | "RShift"));
    let fallback = Binding { input: "Shift".into(), action: Action::None, extra_actions: vec![], walk: None,
        mode: BindMode::Hold, switch_layer: None, label: String::new() };
    app.profiles[0].layers[0].bindings.push(fallback.clone());
    draw_picture(&mut app, vec![]);
    let output = draw_picture(&mut app, vec![]);
    click(&mut app, text_position(&output.shapes, crate::i18n::t("组合键")));
    draw_picture(&mut app, vec![]);
    let output = draw_picture(&mut app, vec![]);
    click(&mut app, text_position(&output.shapes, Action::LeftThumb.label()));
    let output = draw_picture(&mut app, vec![]);
    click(&mut app, text_position(&output.shapes, Action::RightThumb.label()));
    let output = draw_picture(&mut app, vec![]);
    click(&mut app, text_position(&output.shapes, crate::i18n::t("应用组合键")));
    assert_eq!(crate::mapper::effective_bindings(app.profile(), 0, "LShift")[0].actions().collect::<Vec<_>>(),
        vec![Action::LeftThumb, Action::RightThumb]);
    assert_eq!(crate::mapper::effective_bindings(app.profile(), 0, "RShift"), vec![fallback]);
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn freeing_a_side_specific_modifier_masks_legacy_fallback_without_deleting_other_keys() {
    fn draw_picture(app: &mut XStreamPadApp, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = app.ctx.clone();
        crate::test_frame(&ctx, egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 1200.0))),
            events, ..Default::default()
        }, |ui| { egui::CentralPanel::default().show(ui, |ui| app.keys_picture(ui, 0)); })
    }
    fn click(app: &mut XStreamPadApp, pos: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary,
            pressed, modifiers: Default::default() };
        draw_picture(app, vec![egui::Event::PointerMoved(pos), button(true)]);
        draw_picture(app, vec![button(false)]);
    }
    let mut app = editor_app();
    let dir = app.storage.dir.clone();
    app.editor.list_view = false; app.editor.key_sel = Some("LShift".into());
    app.profiles[0].layers.truncate(1);
    let binding = |input: &str, action| Binding { input: input.into(), action, extra_actions: vec![], walk: None,
        mode: BindMode::Hold, switch_layer: None, label: String::new() };
    app.profiles[0].layers[0].bindings = vec![binding("Shift", Action::A),
        binding("LShift", Action::LeftThumb), binding("LCtrl", Action::RightShoulder)];
    draw_picture(&mut app, vec![]);
    let output = draw_picture(&mut app, vec![]);
    let free = text_position(&output.shapes, crate::i18n::t("释放这个键"));
    click(&mut app, free);
    assert!(crate::mapper::effective_bindings(app.profile(), 0, "LShift").iter().all(|b| !b.does_something()));
    assert_eq!(crate::mapper::effective_bindings(app.profile(), 0, "RShift")[0].action, Action::A);
    assert_eq!(crate::mapper::effective_bindings(app.profile(), 0, "LCtrl")[0].action, Action::RightShoulder);
    app.editor.key_sel = Some("RShift".into());
    draw_picture(&mut app, vec![]);
    let output = draw_picture(&mut app, vec![]);
    click(&mut app, text_position(&output.shapes, crate::i18n::t("释放这个键")));
    assert!(crate::mapper::effective_bindings(app.profile(), 0, "RShift").iter().all(|b| !b.does_something()));
    assert_eq!(app.profile().layers[0].bindings.iter().find(|b| b.input == "Shift").unwrap().action, Action::A);
    assert_eq!(crate::mapper::effective_bindings(app.profile(), 0, "LCtrl")[0].action, Action::RightShoulder);
    assert!(app.flush_profile());
    drop(app); std::fs::remove_dir_all(dir).unwrap();
}

#[path = "app_input_layer_tests.rs"]
mod input_layer_tests;
