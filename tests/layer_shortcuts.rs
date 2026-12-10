use xstreampad::{mapper::{Mapper, PadFrame}, profile::{builtin_profiles, Action, BindMode, Binding, Layer, LayerTarget, Profile}};

fn binding(input: &str, action: Action) -> Binding {
    Binding { input: input.into(), action, extra_actions: vec![], walk: None,
        mode: BindMode::Hold, switch_layer: None, label: String::new() }
}

fn profile() -> Profile {
    let mut p = builtin_profiles().remove(0);
    p.layer_shortcuts.clear();
    p.builtin = false;
    p.mouse.enabled = false;
    p.layers = ["Foot", "Car", "Plane"].into_iter().enumerate().map(|(i, name)| Layer {
        name: name.into(), bindings: vec![binding("F", Action::Y),
            binding("Mouse3", [Action::X, Action::LeftShoulder, Action::A][i]),
            binding("Mouse4", [Action::Walk, Action::RightShoulder, Action::B][i])],
    }).collect();
    p.normalize()
}

#[test]
fn cycle_wraps_all_layers_counts_real_presses_and_ignores_repeats() {
    let mut p = profile(); p.set_layer_shortcut("K", Some(LayerTarget::Next));
    let mut m = Mapper::new(p);
    for (time, name) in [(1.0, "Car"), (2.0, "Plane"), (3.0, "Foot"), (4.0, "Car")] {
        m.press("K", time);
        assert_eq!(m.layer_name(), name);
        m.press("K", time + 0.1);
        assert_eq!(m.layer_name(), name, "key repeats must not advance again");
        m.release("K"); // Even a press/release before a mapper tick must count once.
    }
    assert_eq!(m.tick(5.0), PadFrame::default());
}

#[test]
fn target_keys_work_from_any_layer_and_never_send_controller_buttons() {
    let mut p = profile();
    p.set_layer_shortcut("J", Some(LayerTarget::Target("Plane".into())));
    p.set_layer_shortcut("K", Some(LayerTarget::Target("Foot".into())));
    p.set_layer_shortcut("L", Some(LayerTarget::Next));
    let mut m = Mapper::new(p);
    for (key, name) in [("J", "Plane"), ("J", "Plane"), ("K", "Foot"), ("L", "Car"), ("J", "Plane")] {
        m.press(key, 0.0); m.release(key);
        assert_eq!(m.layer_name(), name);
        assert_eq!(m.tick(1.0), PadFrame::default());
    }
}

#[test]
fn old_controller_layer_side_effect_is_removed_but_action_and_user_mouse_bindings_survive() {
    let mut p = profile();
    p.layers[0].bindings[0].switch_layer = Some("Car".into());
    p.layers[1].bindings[0].switch_layer = Some("Foot".into());
    let before_mouse: Vec<_> = p.layers.iter().flat_map(|l| l.bindings.iter().filter(|b| b.input.starts_with("Mouse")).cloned()).collect();
    let p = p.normalize();
    assert!(p.layers.iter().flat_map(|l| &l.bindings).all(|b| b.switch_layer.is_none()));
    assert!(p.layer_shortcuts.is_empty());
    let after_mouse: Vec<_> = p.layers.iter().flat_map(|l| l.bindings.iter().filter(|b| b.input.starts_with("Mouse")).cloned()).collect();
    assert_eq!(before_mouse, after_mouse);
    let mut m = Mapper::new(p);
    m.press("F", 0.0);
    assert!(m.tick(0.0).pressed(Action::Y));
    assert_eq!(m.layer_name(), "Foot");
    m.release("F"); m.tick(1.0);
    m.press("Mouse3", 2.0);
    assert!(m.tick(2.0).pressed(Action::X));
    assert!(!m.tick(3.0).pressed(Action::LeftShoulder));
}

#[test]
fn old_pure_layer_keys_migrate_to_independent_cycle_and_roundtrip() {
    let mut p = profile();
    for i in 0..p.layers.len() {
        let mut b = binding("Backtick", Action::None);
        b.switch_layer = Some(p.layers[(i + 1) % p.layers.len()].name.clone());
        p.layers[i].bindings.push(b);
    }
    let p = p.normalize();
    assert_eq!(p.layer_shortcuts.len(), 1);
    assert_eq!(p.layer_shortcuts[0].target, LayerTarget::Next);
    assert!(p.layers.iter().all(|l| l.bindings.iter().all(|b| b.input != "Backtick")));
    let text = serde_json::to_string(&p).unwrap();
    assert!(!text.contains("switchLayer"));
    let loaded: Profile = serde_json::from_str(&text).unwrap();
    assert_eq!(loaded.normalize(), p);
}

#[test]
fn legacy_noncyclic_shortcuts_preserve_local_overrides_and_base_fallback() {
    let mut p = profile();
    for (index, target) in [(0, "Car"), (1, "Plane")] {
        let mut b = binding("K", Action::None); b.switch_layer = Some(target.into());
        p.layers[index].bindings.push(b);
    }
    let p = p.normalize();
    let mut m = Mapper::new(p.clone());
    for name in ["Car", "Plane", "Car"] {
        m.press("K", 0.0); m.release("K"); assert_eq!(m.layer_name(), name);
    }
    assert_eq!(p.clone().normalize(), p);
}

#[test]
fn repurposing_a_key_is_exclusive_and_removing_a_layer_prunes_only_its_shortcuts() {
    let mut p = profile();
    p.set_layer_shortcut("F", Some(LayerTarget::Next));
    assert!(p.layers.iter().all(|l| l.bindings.iter().all(|b| b.input != "F")));
    p.set_layer_shortcut("K", Some(LayerTarget::Target("Car".into())));
    p.set_layer_shortcut("J", Some(LayerTarget::Target("Plane".into())));
    let mouse = p.layers[0].bindings.clone();
    p.remove_layer(1);
    assert_eq!(p.layer_shortcuts.len(), 2);
    assert!(p.layer_shortcuts.iter().all(|s| s.input != "K"));
    assert_eq!(p.layers[0].bindings, mouse);
    let mut m = Mapper::new(p);
    m.press("F", 0.0); assert_eq!(m.layer_name(), "Plane");
    assert_eq!(m.tick(1.0), PadFrame::default());
}

#[test]
fn test_layer_selection_resets_held_state_and_uses_the_visible_mouse_bindings() {
    let mut m = Mapper::new(profile());
    m.press("Mouse3", 0.0); assert!(m.tick(0.0).pressed(Action::X));
    m.select_layer(1);
    assert_eq!(m.tick(1.0), PadFrame::default());
    m.press("Mouse3", 2.0); assert!(m.tick(2.0).pressed(Action::LeftShoulder));
    m.release("Mouse3"); m.tick(3.0);
    m.press("Mouse4", 4.0); assert!(m.tick(4.0).pressed(Action::RightShoulder));
    m.select_layer(0);
    assert_eq!(m.tick(5.0), PadFrame::default());
}

#[test]
fn reserved_app_keys_and_invalid_targets_cannot_become_layer_shortcuts() {
    let mut p = profile();
    for input in ["F6", "F7", "F8", "F11"] { p.set_layer_shortcut(input, Some(LayerTarget::Next)); }
    p.set_layer_shortcut("K", Some(LayerTarget::Target("Missing".into())));
    assert!(p.normalize().layer_shortcuts.is_empty());
}

#[test]
fn sided_controller_override_wins_over_a_generic_modifier_shortcut() {
    let mut p = profile();
    p.set_layer_shortcut("Shift", Some(LayerTarget::Next));
    p.layers[0].bindings.push(binding("LShift", Action::LeftThumb));
    let mut m = Mapper::new(p);
    m.press("LShift", 0.0); assert!(m.tick(0.0).pressed(Action::LeftThumb));
    assert_eq!(m.layer_name(), "Foot");
    m.release("LShift"); m.tick(1.0);
    m.press("RShift", 2.0); assert_eq!(m.layer_name(), "Car");
}
