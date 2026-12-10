use xstreampad::{mapper::{Mapper, DOUBLE_TAP_MS}, profile::{builtin_profiles, Action, Binding, BindMode, Profile}};

fn vehicle() -> Profile {
    let mut p = builtin_profiles().remove(0);
    p.layers = vec![p.layers.remove(1)];
    p.builtin = false;
    p.normalize()
}
fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.00001, "expected {expected}, got {actual}");
}
fn double(m: &mut Mapper, first: f64, second: f64) {
    m.press("W", first);
    near(m.tick(first).rt, 1.0);
    m.release("W");
    near(m.tick(first + 1.0).rt, 0.0);
    m.press("W", second);
}

#[test]
fn normal_press_is_full_throttle_until_release() {
    let mut m = Mapper::new(vehicle());
    m.press("W", 0.0);
    near(m.tick(0.0).rt, 1.0);
    near(m.tick(1600.0).rt, 1.0);
    m.release("W");
    near(m.tick(1601.0).rt, 0.0);
}

#[test]
fn double_press_is_linear_from_twenty_to_one_hundred_percent() {
    let mut m = Mapper::new(vehicle());
    double(&mut m, 0.0, 150.0);
    for (elapsed, expected) in [(0.0, 0.2), (375.0, 0.4), (750.0, 0.6), (1125.0, 0.8), (1500.0, 1.0), (3000.0, 1.0)] {
        near(m.tick(150.0 + elapsed).rt, expected);
    }
    m.release("W");
    near(m.tick(3200.0).rt, 0.0);
}

#[test]
fn release_mid_ramp_stops_and_the_next_press_starts_full() {
    let mut m = Mapper::new(vehicle());
    double(&mut m, 0.0, 150.0);
    near(m.tick(900.0).rt, 0.6);
    m.release("W");
    near(m.tick(901.0).rt, 0.0);
    m.press("W", 902.0);
    near(m.tick(902.0).rt, 1.0);
}

#[test]
fn double_press_window_is_inclusive_and_expired_presses_are_full() {
    for (interval, expected) in [(DOUBLE_TAP_MS, 0.2), (DOUBLE_TAP_MS + 0.001, 1.0)] {
        let mut m = Mapper::new(vehicle());
        double(&mut m, 0.0, interval);
        near(m.tick(interval).rt, expected);
    }
}

#[test]
fn os_repeat_does_not_start_or_restart_a_ramp() {
    let mut m = Mapper::new(vehicle());
    m.press("W", 0.0);
    m.press("W", 50.0);
    m.press("W", 100.0);
    near(m.tick(100.0).rt, 1.0);
    m.release("W");
    m.press("W", 150.0);
    m.press("W", 800.0);
    near(m.tick(900.0).rt, 0.6);
}

#[test]
fn double_press_between_ticks_still_starts_a_ramp() {
    let mut m = Mapper::new(vehicle());
    m.press("W", 0.0);
    m.release("W");
    m.press("W", 30.0);
    near(m.tick(30.0).rt, 0.2);
    m.release("W");
    near(m.tick(31.0).rt, 0.0);
}

#[test]
fn reset_clears_throttle_and_double_press_history() {
    let mut m = Mapper::new(vehicle());
    double(&mut m, 0.0, 150.0);
    near(m.tick(200.0).rt, 0.2 + 0.8 * 50.0 / 1500.0);
    m.reset();
    near(m.last_frame.rt, 0.0);
    near(m.tick(210.0).rt, 0.0);
    m.press("W", 220.0);
    near(m.tick(220.0).rt, 1.0);
}

#[test]
fn held_w_cannot_accelerate_after_entering_vehicle_layer() {
    let mut m = Mapper::new(builtin_profiles().remove(0));
    m.press("W", 0.0);
    assert!(m.tick(0.0).ly < 0.0);
    m.press("Backtick", 10.0);
    near(m.tick(10.0).rt, 0.0);
    m.release("Backtick");
    m.release("W");
    near(m.tick(11.0).rt, 0.0);
    m.press("W", 20.0);
    near(m.tick(20.0).rt, 1.0);
}

#[test]
fn layer_changes_clear_ramps_and_the_double_press_history() {
    let mut m = Mapper::new(builtin_profiles().remove(0));
    m.press("Backtick", 0.0); m.tick(0.0); m.release("Backtick");
    double(&mut m, 10.0, 150.0);
    near(m.tick(150.0).rt, 0.2);
    m.press("Backtick", 160.0); m.tick(160.0); m.release("Backtick");
    m.press("Backtick", 170.0);
    near(m.tick(170.0).rt, 0.0);
    m.release("Backtick"); m.release("W");
    near(m.tick(171.0).rt, 0.0);
    m.press("W", 180.0);
    near(m.tick(180.0).rt, 1.0);
}

#[test]
fn editing_bindings_suppresses_held_throttle_but_sensitivity_edits_preserve_ramp() {
    let mut p = vehicle();
    let mut m = Mapper::new(p.clone());
    double(&mut m, 0.0, 150.0);
    p.mouse.sensitivity += 0.1;
    m.set_profile(p.clone());
    near(m.tick(900.0).rt, 0.6);
    p.layers[0].bindings[0].label = "Updated throttle".into();
    m.set_profile(p);
    near(m.tick(901.0).rt, 0.0);
    m.release("W");
    m.press("W", 902.0);
    near(m.tick(902.0).rt, 1.0);
}

#[test]
fn other_full_trigger_bindings_take_priority_without_disrupting_ramp() {
    let mut p = vehicle();
    let mut extra = p.layers[0].bindings[0].clone();
    extra.input = "E".into(); extra.mode = BindMode::Hold;
    p.layers[0].bindings.push(extra);
    let mut m = Mapper::new(p);
    double(&mut m, 0.0, 150.0);
    m.press("E", 200.0);
    near(m.tick(200.0).rt, 1.0);
    m.release("E");
    near(m.tick(900.0).rt, 0.6);
}

#[test]
fn brake_and_throttle_are_independent_analog_outputs() {
    let mut m = Mapper::new(vehicle());
    double(&mut m, 0.0, 150.0);
    m.press("S", 200.0);
    let frame = m.tick(900.0);
    near(frame.rt, 0.6); near(frame.lt, 1.0);
    m.release("S");
    near(m.tick(901.0).lt, 0.0);
}

#[test]
fn ramp_works_on_left_trigger_and_rejects_digital_buttons_and_wheel() {
    let mut p = vehicle();
    let binding = &mut p.layers[0].bindings[0];
    binding.action = Action::LeftTrigger;
    let mut m = Mapper::new(p.clone());
    m.press("W", 0.0); near(m.tick(0.0).lt, 1.0); m.release("W");
    m.press("W", 150.0); near(m.tick(150.0).lt, 0.2);
    p.layers[0].bindings[0].action = Action::A;
    assert_eq!(p.clone().normalize().layers[0].bindings[0].mode, BindMode::Hold);
    p.layers[0].bindings[0].action = Action::RightTrigger;
    p.layers[0].bindings[0].input = "WheelUp".into();
    assert_eq!(p.normalize().layers[0].bindings[0].mode, BindMode::Hold);
}

#[test]
fn legacy_bindings_load_and_new_profile_mode_roundtrips() {
    let legacy: Binding = serde_json::from_str(r#"{"input":"W","action":"RightTrigger"}"#).unwrap();
    assert_eq!(legacy.mode, BindMode::Hold);
    let p = vehicle();
    let saved = serde_json::to_string(&p).unwrap();
    assert!(saved.contains("doubletapramp"));
    let loaded: Profile = serde_json::from_str(&saved).unwrap();
    assert_eq!(loaded, p);
    let mut m = Mapper::new(loaded);
    double(&mut m, 0.0, 150.0);
    near(m.tick(150.0).rt, 0.2);
}

#[test]
fn streaming_packet_keeps_the_analog_trigger_strength() {
    use xstreampad::packet::{input_packet, parse};
    let mut m = Mapper::new(vehicle());
    double(&mut m, 0.0, 150.0);
    for (time, fraction) in [(150.0, 0.2_f32), (900.0, 0.6), (1650.0, 1.0)] {
        let frame = m.tick(time);
        let bytes = input_packet(1, &[], Some(&frame), time);
        let (_, _, _, decoded) = parse(&bytes).unwrap();
        let encoded = decoded.unwrap().rt;
        assert!((encoded as f32 / 65535.0 - fraction).abs() < 0.00002);
    }
}

#[test]
fn saved_profile_keeps_ramp_mode_when_reopened() {
    use xstreampad::storage::Storage;
    let dir = std::env::temp_dir().join(format!("gta6-ramp-{}", uuid::Uuid::new_v4()));
    let store = Storage::new(dir.clone());
    let mut p = vehicle();
    p.id = "gta6-test-roundtrip".into();
    store.save_profile(&p).unwrap();
    let loaded = store.profiles().into_iter().find(|p| p.id == "gta6-test-roundtrip").unwrap();
    assert_eq!(loaded.layers[0].bindings[0].mode, BindMode::DoubleTapRamp);
    let mut m = Mapper::new(loaded);
    double(&mut m, 0.0, 150.0);
    near(m.tick(900.0).rt, 0.6);
    std::fs::remove_dir_all(dir).unwrap();
}
