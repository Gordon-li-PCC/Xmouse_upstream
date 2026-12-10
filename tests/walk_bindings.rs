use xstreampad::{mapper::{Mapper, TAP_MS}, profile::{builtin_profiles, Action, BindMode, Binding, Layer, Profile, Stick, WalkSettings}};

fn binding(input: &str, action: Action) -> Binding {
    Binding { input: input.into(), action, extra_actions: vec![], walk: None,
        mode: BindMode::Hold, switch_layer: None, label: String::new() }
}

fn walk(input: &str, stick: Stick, magnitude: f32) -> Binding {
    let mut b = binding(input, Action::Walk);
    b.walk = Some(WalkSettings { stick, magnitude });
    b
}

fn profile() -> Profile {
    let mut p = builtin_profiles().remove(0);
    p.mouse.enabled = false;
    p.walk_magnitude = 0.4;
    p.layers = vec![Layer { name: "Base".into(), bindings: vec![
        binding("W", Action::LeftStickUp), binding("D", Action::LeftStickRight),
        binding("I", Action::RightStickUp), binding("L", Action::RightStickRight),
    ] }];
    p
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
}

#[test]
fn ordinary_direction_keys_are_full_deflection_and_walk_alone_never_moves() {
    let mut p = profile(); p.layers[0].bindings.push(walk("Alt", Stick::Left, 0.4));
    let mut m = Mapper::new(p);
    m.press("Alt", 0.0);
    let f = m.tick(0.0); assert_eq!((f.lx, f.ly, f.rx, f.ry), (0.0, 0.0, 0.0, 0.0));
    m.release("Alt"); m.press("W", 1.0); m.press("I", 1.0);
    let f = m.tick(1.0); near(f.ly, -1.0); near(f.ry, -1.0);
    m.press("D", 2.0); m.press("L", 2.0);
    let f = m.tick(2.0); near(f.lx.hypot(f.ly), 1.0); near(f.rx.hypot(f.ry), 1.0);
}

#[test]
fn left_walk_scales_diagonals_and_releasing_restores_full_deflection() {
    let mut p = profile(); p.layers[0].bindings.push(walk("LAlt", Stick::Left, 0.35));
    let mut m = Mapper::new(p);
    for k in ["W", "D", "I", "L", "LAlt"] { m.press(k, 0.0); }
    let f = m.tick(0.0); near(f.lx.hypot(f.ly), 0.35); near(f.rx.hypot(f.ry), 1.0);
    m.release("LAlt");
    let f = m.tick(1.0); near(f.lx.hypot(f.ly), 1.0); near(f.rx.hypot(f.ry), 1.0);
}

#[test]
fn independently_configured_walk_keys_can_slow_both_sticks_without_multiplying() {
    let mut p = profile(); p.layers[0].bindings.extend([
        walk("LAlt", Stick::Left, 0.6), walk("RAlt", Stick::Right, 0.2), walk("J", Stick::Left, 0.3)]);
    let mut m = Mapper::new(p);
    for k in ["W", "I", "LAlt", "RAlt", "J"] { m.press(k, 0.0); }
    let f = m.tick(0.0); near(f.ly, -0.3); near(f.ry, -0.2);
    m.release("J"); let f = m.tick(1.0); near(f.ly, -0.6); near(f.ry, -0.2);
    m.release("LAlt"); let f = m.tick(2.0); near(f.ly, -1.0); near(f.ry, -0.2);
    m.release("RAlt"); let f = m.tick(3.0); near(f.ry, -1.0);
}

#[test]
fn selected_walk_target_also_scales_mouse_output_after_merging() {
    for stick in [Stick::Left, Stick::Right] {
        let mut p = profile();
        p.mouse.enabled = true; p.mouse.stick = stick; p.mouse.smoothing = 0.0; p.mouse.hold_ms = 0.0;
        p.layers[0].bindings.push(walk("Alt", stick, 0.25));
        let mut m = Mapper::new(p);
        // Keyboard output on both sticks must not bypass the selected deflection.
        m.press("W", 0.0); m.press("I", 0.0); m.press("Alt", 0.0); m.mouse_move(1000.0, 0.0);
        let f = m.tick(0.0);
        match stick {
            Stick::Left => { near(f.lx.hypot(f.ly), 0.25); near(f.ry, -1.0); }
            Stick::Right => { near(f.rx.hypot(f.ry), 0.25); near(f.ly, -1.0); }
        }
        m.release("Alt"); m.mouse_move(1000.0, 0.0);
        let f = m.tick(10.0); near(f.lx.hypot(f.ly), 1.0); near(f.rx.hypot(f.ry), 1.0);
    }
}

#[test]
fn walk_settings_follow_hold_toggle_tap_and_turbo_modes() {
    for mode in [BindMode::Hold, BindMode::Toggle, BindMode::Tap, BindMode::Turbo] {
        let mut p = profile(); let mut b = walk("J", Stick::Right, 0.3); b.mode = mode;
        p.layers[0].bindings.push(b);
        let mut m = Mapper::new(p); m.press("I", 0.0); m.press("J", 0.0);
        near(m.tick(0.0).ry, -0.3);
        match mode {
            BindMode::Hold => { m.release("J"); near(m.tick(1.0).ry, -1.0); }
            BindMode::Toggle => {
                m.release("J"); near(m.tick(1.0).ry, -0.3);
                m.press("J", 2.0); near(m.tick(2.0).ry, -1.0);
            }
            BindMode::Tap => { near(m.tick(TAP_MS + 1.0).ry, -1.0); }
            BindMode::Turbo => { near(m.tick(70.0).ry, -1.0); near(m.tick(130.0).ry, -0.3); }
            _ => unreachable!(),
        }
    }
}

#[test]
fn opposite_stick_taps_are_independent_and_wheel_pulses_keep_walk_settings() {
    let mut p = profile();
    for (input, stick, magnitude) in [("J", Stick::Left, 0.4), ("K", Stick::Right, 0.2)] {
        let mut b = walk(input, stick, magnitude); b.mode = BindMode::Tap; p.layers[0].bindings.push(b);
    }
    p.layers[0].bindings.push(walk("WheelUp", Stick::Right, 0.5));
    let mut m = Mapper::new(p); for k in ["W", "I", "J", "K"] { m.press(k, 0.0); }
    let f=m.tick(0.0); near(f.ly,-0.4); near(f.ry,-0.2);
    m.tick(TAP_MS+1.0); m.wheel(true,200.0);
    let f=m.tick(200.0); near(f.ly,-1.0); near(f.ry,-0.5);
    near(m.tick(200.0+TAP_MS+1.0).ry,-1.0);
}

#[test]
fn inherited_and_side_specific_walk_targets_match_effective_bindings() {
    let mut p = profile(); p.layers[0].bindings.push(walk("Alt", Stick::Left, 0.4));
    let mut layer_key=binding("F",Action::None); layer_key.switch_layer=Some("Vehicle".into());
    p.layers[0].bindings.push(layer_key);
    p.layers.push(Layer { name:"Vehicle".into(),bindings:vec![walk("LAlt",Stick::Right,0.2)] });
    let mut m=Mapper::new(p); for k in ["W","I","LAlt"] { m.press(k,0.0); }
    let f=m.tick(0.0); near(f.ly,-0.4); near(f.ry,-1.0);
    m.press("F",1.0); let f=m.tick(1.0); near(f.ly,-1.0); near(f.ry,-0.2);
    m.press("RAlt",2.0); let f=m.tick(2.0); near(f.ly,-0.4); near(f.ry,-0.2);
}

#[test]
fn legacy_speed_migrates_to_left_per_binding_and_new_settings_roundtrip() {
    let mut p=profile(); p.walk_magnitude=0.55;
    p.layers[0].bindings.extend([binding("Alt",Action::Walk),walk("J",Stick::Right,0.2)]);
    let mut json=serde_json::to_value(&p).unwrap();
    for layer in json["layers"].as_array_mut().unwrap() {
        for b in layer["bindings"].as_array_mut().unwrap() {
            if b["input"]=="Alt" { b.as_object_mut().unwrap().remove("walk"); }
        }
    }
    let migrated:Profile=serde_json::from_value::<Profile>(json).unwrap().normalize();
    assert_eq!(migrated.layers[0].bindings.iter().find(|b|b.input=="Alt").unwrap().walk,Some(WalkSettings{stick:Stick::Left,magnitude:0.55}));
    assert_eq!(migrated.layers[0].bindings.iter().find(|b|b.input=="J").unwrap().walk,Some(WalkSettings{stick:Stick::Right,magnitude:0.2}));
    let reopened:Profile=serde_json::from_str(&serde_json::to_string(&migrated).unwrap()).unwrap();
    assert_eq!(reopened.layers,migrated.layers);
    for (invalid,expected) in [(-1.0,0.01),(3.0,1.0),(f32::NAN,0.4),(f32::INFINITY,0.4)] {
        near(WalkSettings{stick:Stick::Right,magnitude:invalid}.normalized().magnitude,expected);
    }
}

#[test]
fn live_settings_updates_take_effect_and_reset_clears_slow_movement() {
    let mut p=profile(); p.layers[0].bindings.push(walk("Alt",Stick::Left,0.4));
    let mut m=Mapper::new(p.clone()); m.press("W",0.0); m.press("I",0.0); m.press("Alt",0.0);
    near(m.tick(0.0).ly,-0.4);
    p.layers[0].bindings.last_mut().unwrap().walk=Some(WalkSettings{stick:Stick::Right,magnitude:0.2});
    m.set_profile(p); let f=m.tick(1.0); near(f.ly,-1.0); near(f.ry,-0.2);
    m.reset(); assert_eq!(m.tick(2.0),Default::default());
    m.press("W",3.0); m.press("I",3.0); let f=m.tick(3.0); near(f.ly,-1.0); near(f.ry,-1.0);
}
