//! Controller combinations retain single-action compatibility and synchronous output.
use xmouse::mapper::{Mapper, TAP_GAP_MS, TAP_MS, TURBO_PERIOD_MS};
use xmouse::profile::{builtin_profiles, Action, BindMode, Binding, Layer, Profile};
use xmouse::storage::Storage;

fn binding(input: &str, mode: BindMode) -> Binding {
    Binding { input: input.into(), action: Action::LeftShoulder,
        extra_actions: vec![Action::RightShoulder, Action::LeftTrigger], mode,
        switch_layer: None, label: String::new() }
}

fn profile(bindings: Vec<Binding>) -> Profile {
    let mut p = builtin_profiles().remove(0);
    p.layers = vec![Layer { name: "Base".into(), bindings }];
    p.mouse.enabled = false;
    p
}

fn assert_combo(mapper: &mut Mapper, now: f64, expected: bool) {
    let frame = mapper.tick(now);
    for action in [Action::LeftShoulder, Action::RightShoulder, Action::LeftTrigger] {
        assert_eq!(frame.pressed(action), expected, "{action:?} at {now}");
    }
}

#[test]
fn legacy_binding_defaults_to_no_extras_and_keeps_json_shape() {
    let b: Binding = serde_json::from_str(r#"{"input":"J","action":"A","mode":"hold"}"#).unwrap();
    assert!(b.extra_actions.is_empty());
    assert_eq!(b.actions().collect::<Vec<_>>(), [Action::A]);
    assert!(serde_json::to_value(&b).unwrap().get("extraActions").is_none());
}

#[test]
fn normalization_removes_duplicates_invalid_extras_and_none_masks() {
    let mut b = binding("J", BindMode::Hold);
    b.extra_actions.extend([Action::RightShoulder, Action::None, Action::LeftShoulder,
        Action::LeftStickUp, Action::Walk]);
    let mut p = profile(vec![b]).normalize();
    assert_eq!(p.layers[0].bindings[0].extra_actions, [Action::RightShoulder, Action::LeftTrigger]);
    p.layers[0].bindings[0].action = Action::None;
    let p = p.normalize();
    assert!(p.layers[0].bindings[0].extra_actions.is_empty());
    assert!(!p.layers[0].bindings[0].does_something());
}

#[test]
fn controller_names_change_display_without_changing_saved_actions() {
    use xmouse::profile::set_playstation_names;
    let b = binding("J", BindMode::Hold);
    let original = serde_json::to_string(&b).unwrap();
    set_playstation_names(false);
    assert!(b.title().contains("LB"));
    assert!(b.title().contains("RB"));
    set_playstation_names(true);
    assert_eq!(b.title(), "L1 + R1 + L2");
    assert_eq!(serde_json::to_string(&b).unwrap(), original);
    set_playstation_names(false);
}

#[test]
fn combination_round_trips_storage_and_exported_profile() {
    let dir = std::env::temp_dir().join(format!("xmouse-combo-storage-{}", uuid::Uuid::new_v4()));
    let storage = Storage::new(dir.clone());
    let p = profile(vec![binding("Mouse3", BindMode::Toggle)]).normalize();
    storage.save_profile(&p).unwrap();
    let saved = storage.profiles().into_iter().find(|s| s.id == p.id).unwrap();
    assert_eq!(saved.layers, p.layers);
    let json = serde_json::to_string(&saved).unwrap();
    assert!(json.contains("extraActions"));
    let exported: Profile = serde_json::from_str(&json).unwrap();
    assert_eq!(exported.layers, p.layers);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn hold_combination_presses_and_releases_keyboard_and_mouse_together() {
    for input in ["J", "Mouse3"] {
        let mut m = Mapper::new(profile(vec![binding(input, BindMode::Hold)]));
        m.press(input, 0.0);
        assert_combo(&mut m, 1.0, true);
        m.release(input);
        assert_combo(&mut m, 2.0, false);
    }
}

#[test]
fn subframe_combination_is_sent_for_one_frame_then_released() {
    let mut m = Mapper::new(profile(vec![binding("J", BindMode::Hold)]));
    m.press("J", 0.0);
    m.release("J");
    assert_combo(&mut m, 1.0, true);
    assert_combo(&mut m, 2.0, false);
}

#[test]
fn tap_combination_shares_one_pulse_and_ignores_key_repeat() {
    let mut m = Mapper::new(profile(vec![binding("J", BindMode::Tap)]));
    m.press("J", 0.0);
    m.press("J", 1.0);
    assert_combo(&mut m, 2.0, true);
    m.release("J");
    assert_combo(&mut m, TAP_MS - 1.0, true);
    assert_combo(&mut m, TAP_MS, false);
    assert_combo(&mut m, TAP_MS + TAP_GAP_MS, false);
}

#[test]
fn toggle_combination_latches_and_unlatches_all_buttons() {
    let mut m = Mapper::new(profile(vec![binding("J", BindMode::Toggle)]));
    m.press("J", 0.0);
    assert_combo(&mut m, 1.0, true);
    m.release("J");
    assert_combo(&mut m, 2.0, true);
    m.press("J", 3.0);
    assert_combo(&mut m, 4.0, false);
}

#[test]
fn turbo_combination_uses_the_same_on_and_off_intervals() {
    let mut m = Mapper::new(profile(vec![binding("J", BindMode::Turbo)]));
    m.press("J", 0.0);
    assert_combo(&mut m, 1.0, true);
    assert_combo(&mut m, TURBO_PERIOD_MS / 2.0 + 1.0, false);
    assert_combo(&mut m, TURBO_PERIOD_MS + 1.0, true);
    m.release("J");
    assert_combo(&mut m, TURBO_PERIOD_MS + 2.0, false);
}

#[test]
fn wheel_combinations_queue_complete_pulses_with_a_release_gap() {
    let mut m = Mapper::new(profile(vec![binding("WheelUp", BindMode::Hold)]));
    m.wheel(true, 0.0);
    m.wheel(true, 1.0);
    assert_combo(&mut m, 2.0, true);
    assert_combo(&mut m, TAP_MS + 1.0, false);
    assert_combo(&mut m, TAP_MS + TAP_GAP_MS + 1.0, true);
    assert_combo(&mut m, 2.0 * TAP_MS + TAP_GAP_MS + 1.0, false);
}

#[test]
fn overlapping_taps_keep_the_whole_combination_synchronized() {
    let mut other = binding("K", BindMode::Tap);
    other.action = Action::A;
    other.extra_actions = vec![Action::RightShoulder];
    let mut m = Mapper::new(profile(vec![other, binding("J", BindMode::Tap)]));
    m.press("K", 0.0);
    m.press("J", 1.0);
    let first = m.tick(2.0);
    assert!(first.pressed(Action::A));
    assert!(!first.pressed(Action::LeftShoulder));
    assert!(!first.pressed(Action::LeftTrigger));
    assert_combo(&mut m, TAP_MS + 1.0, false);
    assert_combo(&mut m, TAP_MS + TAP_GAP_MS + 1.0, true);
}

#[test]
fn layer_masks_and_layer_changes_do_not_leak_combination_toggles() {
    let mut p = profile(vec![binding("J", BindMode::Toggle), Binding {
        input: "L".into(), action: Action::None, extra_actions: vec![], mode: BindMode::Hold,
        switch_layer: Some("Other".into()), label: String::new(),
    }]);
    let mut mask = binding("J", BindMode::Hold);
    mask.action = Action::None;
    mask.extra_actions.clear();
    p.layers.push(Layer { name: "Other".into(), bindings: vec![mask] });
    let mut m = Mapper::new(p);
    m.press("J", 0.0);
    assert_combo(&mut m, 1.0, true);
    m.release("J");
    m.press("L", 2.0);
    assert_combo(&mut m, 3.0, false);
    m.press("J", 4.0);
    assert_combo(&mut m, 5.0, false);
}

#[test]
fn inherited_combination_works_in_an_upper_layer() {
    let mut p = profile(vec![binding("J", BindMode::Hold), Binding {
        input: "L".into(), action: Action::None, extra_actions: vec![], mode: BindMode::Hold,
        switch_layer: Some("Other".into()), label: String::new(),
    }]);
    p.layers.push(Layer { name: "Other".into(), bindings: vec![] });
    let mut m = Mapper::new(p);
    m.press("L", 0.0);
    m.press("J", 1.0);
    assert_combo(&mut m, 2.0, true);
    m.release("J");
    assert_combo(&mut m, 3.0, false);
}

#[test]
fn an_extra_aim_trigger_applies_the_existing_ads_multiplier() {
    let mut p = profile(vec![binding("J", BindMode::Hold)]);
    p.mouse.enabled = true;
    p.mouse.smoothing = 0.0;
    p.mouse.hold_ms = 0.0;
    p.mouse.deadzone = 0.0;
    p.mouse.curve = 1.0;
    p.mouse.sensitivity = 0.1;
    p.mouse.aim_button = Action::LeftTrigger;
    p.mouse.aim_multiplier = 0.5;
    let mut plain = Mapper::new(p.clone());
    plain.mouse_move(16.0, 0.0);
    let full = plain.tick(1.0).rx;
    let mut aiming = Mapper::new(p);
    aiming.press("J", 0.0);
    aiming.mouse_move(16.0, 0.0);
    let half = aiming.tick(1.0).rx;
    assert!((half - full * 0.5).abs() < 0.0001, "extra LT must activate ADS");
}

#[test]
fn toggle_identity_includes_combination_buttons() {
    let mut first = binding("J", BindMode::Toggle);
    first.extra_actions = vec![Action::RightShoulder];
    let mut second = first.clone();
    second.extra_actions = vec![Action::LeftTrigger];
    let mut m = Mapper::new(profile(vec![first, second]));
    m.press("J", 0.0);
    assert_combo(&mut m, 1.0, true);
}

#[test]
fn reset_releases_latched_held_and_queued_combination_buttons() {
    for mode in BindMode::ALL {
        let mut m = Mapper::new(profile(vec![binding("J", mode), binding("WheelUp", mode)]));
        m.press("J", 0.0);
        m.wheel(true, 0.0);
        m.reset();
        assert_combo(&mut m, 1.0, false);
        assert_combo(&mut m, TAP_MS + TAP_GAP_MS + 1.0, false);
    }
}
