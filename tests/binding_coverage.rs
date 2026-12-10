use xstreampad::{mapper::unbound_controls, profile::{builtin_profiles, Action, Binding, BindMode, Layer, Profile, Stick}};

fn binding(input: &str, action: Action) -> Binding {
    Binding { input: input.into(), action, extra_actions: Vec::new(), walk: None, mode: BindMode::Hold, switch_layer: None, label: String::new() }
}
fn empty_profile() -> Profile {
    let mut p = builtin_profiles().remove(0);
    p.mouse.enabled = false;
    p.layers = vec![Layer { name: "Base".into(), bindings: vec![] }];
    p
}

#[test]
fn empty_profile_lists_only_the_twenty_five_physical_controls() {
    let missing = unbound_controls(&empty_profile(), 0);
    assert_eq!(missing.len(), 25);
    assert!(!missing.contains(&Action::None));
    assert!(!missing.contains(&Action::Walk));
}

#[test]
fn inherited_controls_count_but_local_overrides_and_none_masks_win() {
    let mut p = empty_profile();
    p.layers[0].bindings = vec![binding("Q", Action::A), binding("E", Action::X), binding("R", Action::Y)];
    p.layers.push(Layer { name: "Vehicle".into(), bindings: vec![binding("Q", Action::B), binding("E", Action::None)] });
    let missing = unbound_controls(&p, 1);
    assert!(missing.contains(&Action::A));
    assert!(missing.contains(&Action::X));
    assert!(!missing.contains(&Action::B));
    assert!(!missing.contains(&Action::Y));
    assert!(!unbound_controls(&p, 0).contains(&Action::A));
}

#[test]
fn mouse_covers_only_the_configured_stick_directions_not_stick_clicks() {
    let mut p = empty_profile();
    p.mouse.enabled = true;
    p.mouse.stick = Stick::Right;
    let missing = unbound_controls(&p, 0);
    for direction in [Action::RightStickUp, Action::RightStickDown, Action::RightStickLeft, Action::RightStickRight] {
        assert!(!missing.contains(&direction));
    }
    assert!(missing.contains(&Action::LeftStickUp));
    assert!(missing.contains(&Action::RightThumb));
    p.mouse.stick = Stick::Left;
    assert!(unbound_controls(&p, 0).contains(&Action::RightStickUp));
    assert!(!unbound_controls(&p, 0).contains(&Action::LeftStickUp));
    p.mouse.enabled = false;
    assert!(unbound_controls(&p, 0).contains(&Action::LeftStickUp));
}

#[test]
fn reserved_hotkeys_empty_and_unknown_inputs_do_not_count_as_bound() {
    let mut p = empty_profile();
    p.layers[0].bindings = vec![binding("F6", Action::A), binding("F7", Action::B), binding("F8", Action::X),
        binding("F11", Action::Y), binding("", Action::LeftTrigger), binding("InvalidKey", Action::RightTrigger)];
    assert_eq!(unbound_controls(&p, 0).len(), 25);
    p.layers[0].bindings.push(binding("F5", Action::A));
    assert!(!unbound_controls(&p, 0).contains(&Action::A));
}

#[test]
fn mouse_buttons_wheel_and_generic_modifiers_are_effective_inputs() {
    let mut p = empty_profile();
    p.layers[0].bindings = vec![binding("Mouse0", Action::RightTrigger), binding("WheelDown", Action::DPadDown), binding("Shift", Action::A)];
    p.layers.push(Layer { name: "Other".into(), bindings: vec![binding("LShift", Action::None)] });
    let missing = unbound_controls(&p, 1);
    assert!(!missing.contains(&Action::RightTrigger));
    assert!(!missing.contains(&Action::DPadDown));
    assert!(!missing.contains(&Action::A), "right Shift still reaches generic Shift");
    p.layers[1].bindings.push(binding("RShift", Action::None));
    assert!(unbound_controls(&p, 1).contains(&Action::A));
}

#[test]
fn deleting_the_last_binding_updates_coverage_and_duplicates_do_not_hide_it() {
    let mut p = empty_profile();
    p.layers[0].bindings = vec![binding("Q", Action::A), binding("E", Action::A)];
    assert!(!unbound_controls(&p, 0).contains(&Action::A));
    p.layers[0].bindings.remove(0);
    assert!(!unbound_controls(&p, 0).contains(&Action::A));
    p.layers[0].bindings.clear();
    assert!(unbound_controls(&p, 0).contains(&Action::A));
}

#[test]
fn gta_preset_accounts_for_vehicle_fallback_and_mouse_camera() {
    let p = builtin_profiles().remove(0);
    let missing = unbound_controls(&p, 1);
    for button in Action::BUTTONS { assert!(!missing.contains(&button), "{button:?} should be bound"); }
    assert!(missing.contains(&Action::LeftStickUp));
    assert!(!missing.contains(&Action::RightStickUp));
}
