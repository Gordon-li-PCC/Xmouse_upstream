use xstreampad::{mapper::{Mapper, unbound_controls, TAP_MS, TAP_GAP_MS}, profile::{builtin_profiles, Action, Binding, BindMode, Layer, Profile}};

fn combo(input: &str, mode: BindMode) -> Binding {
    Binding { input: input.into(), action: Action::LeftThumb, extra_actions: vec![Action::RightThumb], walk: None, mode, switch_layer: None, label: String::new() }
}
fn profile(mode: BindMode) -> Profile {
    let mut p = builtin_profiles().remove(0);
    p.mouse.enabled = false;
    p.layers = vec![Layer { name: "Base".into(), bindings: vec![combo("V", mode)] }];
    p
}
fn pair(m: &mut Mapper, time: f64, expected: bool) {
    let f = m.tick(time);
    assert_eq!(f.pressed(Action::LeftThumb), expected, "L3 at {time}");
    assert_eq!(f.pressed(Action::RightThumb), expected, "R3 at {time}");
}

#[test]
fn hold_press_repeat_and_release_are_simultaneous() {
    let mut m = Mapper::new(profile(BindMode::Hold));
    pair(&mut m, 0.0, false);
    m.press("V", 1.0);
    pair(&mut m, 1.0, true);
    m.press("V", 20.0);
    pair(&mut m, 1000.0, true);
    m.release("V");
    pair(&mut m, 1001.0, false);
}
#[test]
fn fast_press_release_sends_one_complete_combination() {
    let mut m = Mapper::new(profile(BindMode::Hold));
    m.press("V", 0.0);
    m.release("V");
    pair(&mut m, 1.0, true);
    pair(&mut m, 2.0, false);
}
#[test]
fn tap_pulses_share_start_and_end_and_repeat_gap() {
    let mut m = Mapper::new(profile(BindMode::Tap));
    m.press("V", 0.0);
    pair(&mut m, 0.0, true);
    m.release("V");
    m.press("V", 10.0);
    m.release("V");
    pair(&mut m, TAP_MS - 1.0, true);
    pair(&mut m, TAP_MS, false);
    pair(&mut m, TAP_MS + TAP_GAP_MS, true);
    pair(&mut m, TAP_MS * 2.0 + TAP_GAP_MS, false);
}
#[test]
fn overlapping_queued_tap_delays_the_entire_combination() {
    let mut p = profile(BindMode::Tap);
    let mut single = combo("C", BindMode::Tap);
    single.action = Action::RightThumb;
    single.extra_actions.clear();
    p.layers[0].bindings.push(single);
    let mut m = Mapper::new(p);
    m.press("C", 0.0);
    m.tick(0.0);
    m.release("C");
    m.press("V", 10.0);
    let f = m.tick(10.0);
    assert!(!f.pressed(Action::LeftThumb));
    assert!(f.pressed(Action::RightThumb));
    pair(&mut m, TAP_MS, false);
    pair(&mut m, TAP_MS + TAP_GAP_MS, true);
    pair(&mut m, TAP_MS * 2.0 + TAP_GAP_MS, false);
}
#[test]
fn toggle_and_reset_apply_to_all_members() {
    let mut m = Mapper::new(profile(BindMode::Toggle));
    m.press("V", 0.0);
    pair(&mut m, 0.0, true);
    m.release("V");
    pair(&mut m, 100.0, true);
    m.press("V", 101.0);
    pair(&mut m, 101.0, false);
    m.release("V");
    m.press("V", 102.0);
    pair(&mut m, 102.0, true);
    m.reset();
    pair(&mut m, 103.0, false);
}
#[test]
fn turbo_members_stay_in_the_same_phase() {
    let mut m = Mapper::new(profile(BindMode::Turbo));
    m.press("V", 0.0);
    for (t, on) in [(0.0, true), (59.0, true), (60.0, false), (120.0, true), (180.0, false)] {
        pair(&mut m, t, on);
    }
    m.release("V");
    pair(&mut m, 240.0, false);
}
#[test]
fn inherited_combination_and_local_none_mask_match_coverage() {
    let mut p = profile(BindMode::Hold);
    p.layers[0].bindings.push(Binding { action: Action::None, extra_actions: vec![], walk: None, switch_layer: Some("Vehicle".into()), ..combo("F", BindMode::Hold) });
    p.layers.push(Layer { name: "Vehicle".into(), bindings: vec![] });
    for layer in [0, 1] {
        let missing = unbound_controls(&p, layer);
        assert!(!missing.contains(&Action::LeftThumb));
        assert!(!missing.contains(&Action::RightThumb));
    }
    let mut m = Mapper::new(p.clone());
    m.press("F", 0.0);
    m.press("V", 1.0);
    pair(&mut m, 1.0, true);
    m.release("V");
    pair(&mut m, 2.0, false);
    p.layers[1].bindings.push(Binding { action: Action::None, extra_actions: vec![], walk: None, ..combo("V", BindMode::Hold) });
    let missing = unbound_controls(&p, 1);
    assert!(missing.contains(&Action::LeftThumb));
    assert!(missing.contains(&Action::RightThumb));
    m.set_profile(p);
    m.press("V", 3.0);
    pair(&mut m, 3.0, false);
}
#[test]
fn wheel_combination_is_one_synchronized_pulse() {
    let mut p = profile(BindMode::Hold);
    p.layers[0].bindings[0].input = "WheelUp".into();
    let mut m = Mapper::new(p);
    m.wheel(true, 0.0);
    pair(&mut m, 0.0, true);
    pair(&mut m, TAP_MS, false);
}
#[test]
fn legacy_json_and_combination_json_roundtrip() {
    let legacy: Binding = serde_json::from_str(r#"{"input":"V","action":"LeftThumb"}"#).unwrap();
    assert!(legacy.extra_actions.is_empty());
    assert!(!serde_json::to_string(&legacy).unwrap().contains("extraActions"));
    let p = profile(BindMode::Hold);
    let json = serde_json::to_string(&p).unwrap();
    assert!(json.contains(r#""extraActions":["RightThumb"]"#));
    let loaded: Profile = serde_json::from_str(&json).unwrap();
    assert_eq!(loaded.normalize().layers, p.layers);
}
#[test]
fn normalization_removes_invalid_duplicate_and_primary_members() {
    let mut p = profile(BindMode::DoubleTapRamp);
    p.layers[0].bindings[0].extra_actions = vec![Action::LeftThumb, Action::None, Action::RightThumb, Action::RightThumb, Action::Walk, Action::LeftStickUp];
    let p = p.normalize();
    let b = &p.layers[0].bindings[0];
    assert_eq!(b.extra_actions, vec![Action::RightThumb]);
    assert_eq!(b.mode, BindMode::Hold);
    let mut b = b.clone();
    b.action = Action::None;
    b.normalize_combo();
    assert!(b.extra_actions.is_empty());
}
#[test]
fn trigger_combination_cannot_use_throttle_ramp() {
    let mut p = profile(BindMode::DoubleTapRamp);
    p.layers[0].bindings[0].action = Action::RightTrigger;
    let mut m = Mapper::new(p);
    assert_eq!(m.profile().layers[0].bindings[0].mode, BindMode::Hold);
    m.press("V", 0.0);
    let f = m.tick(0.0);
    assert_eq!(f.rt, 1.0);
    assert!(f.pressed(Action::RightThumb));
    m.release("V");
    let f = m.tick(1.0);
    assert_eq!(f.rt, 0.0);
    assert!(!f.pressed(Action::RightThumb));
}
#[test]
fn builtin_v_binding_works_in_both_gta_layers() {
    let p = builtin_profiles().remove(0);
    let mut m = Mapper::new(p);
    m.press("V", 0.0);
    pair(&mut m, 0.0, true);
    m.release("V");
    pair(&mut m, 1.0, false);
    m.press("Backtick", 2.0);
    m.tick(2.0);
    m.release("Backtick");
    m.press("V", 3.0);
    pair(&mut m, 3.0, true);
}
