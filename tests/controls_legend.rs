use xstreampad::{mapper::Mapper, profile::{builtin_profiles, Action, Binding, BindMode, Layer, Profile}};

fn binding(input: &str, action: Action) -> Binding {
    Binding { input: input.into(), action, extra_actions: vec![], walk: None, mode: BindMode::Hold, switch_layer: None, label: "Custom game action".into() }
}
fn profile() -> Profile {
    let mut p = builtin_profiles().remove(0);
    p.layers = vec![Layer { name: "Base".into(), bindings: vec![] }];
    p
}

#[test]
fn legend_preserves_keys_list_order_and_filters_unusable_or_layer_only_inputs() {
    let mut p = profile();
    p.layers[0].bindings = vec![binding("Z", Action::Y), binding("Mouse0", Action::RightTrigger),
        binding("Q", Action::A), binding("F7", Action::B), binding("", Action::X),
        binding("InvalidInput", Action::B), binding("F", Action::None)];
    p.layers[0].bindings.last_mut().unwrap().switch_layer = Some("Base".into());
    let m = Mapper::new(p);
    assert_eq!(m.legend_bindings().iter().map(|b| b.input.as_str()).collect::<Vec<_>>(), vec!["Z", "Mouse0", "Q"]);
}
#[test]
fn vehicle_legend_uses_local_order_then_inherited_rows_and_respects_masks() {
    let mut p = profile();
    let mut v = binding("V", Action::LeftThumb);
    v.extra_actions.push(Action::RightThumb);
    p.layers[0].bindings = vec![binding("Q", Action::A), binding("E", Action::X), v.clone(), binding("Escape", Action::Menu), binding("F", Action::None)];
    p.layers[0].bindings.last_mut().unwrap().switch_layer = Some("Vehicle".into());
    p.layers.push(Layer { name: "Vehicle".into(), bindings: vec![binding("W", Action::RightTrigger), binding("Q", Action::B), binding("E", Action::None)] });
    let mut m = Mapper::new(p);
    m.press("F", 0.0);
    let rows = m.legend_bindings();
    assert_eq!(rows.iter().map(|b| b.input.as_str()).collect::<Vec<_>>(), vec!["W", "Q", "V", "Escape"]);
    assert_eq!(rows[2].actions().collect::<Vec<_>>(), vec![Action::LeftThumb, Action::RightThumb]);
    assert!(!rows.iter().any(|b| b.action == Action::A || b.action == Action::X));
}
#[test]
fn generic_modifiers_appear_once_and_disappear_when_both_sides_are_masked() {
    let mut p = profile();
    p.layers[0].bindings = vec![binding("Shift", Action::A), binding("LShift", Action::None)];
    assert_eq!(Mapper::new(p.clone()).legend_bindings().len(), 1);
    p.layers[0].bindings.push(binding("RShift", Action::None));
    assert!(Mapper::new(p).legend_bindings().is_empty());
}

#[test]
fn generic_modifier_legend_names_only_the_side_still_using_the_legacy_binding() {
    let mut p = profile();
    p.layers[0].bindings = vec![binding("Shift", Action::A), binding("LShift", Action::LeftThumb),
        binding("Ctrl", Action::LeftThumb), binding("LCtrl", Action::RightShoulder)];
    let m = Mapper::new(p);
    let rows = m.legend_bindings();
    assert_eq!(rows.iter().map(|b| (b.input.as_str(), b.action)).collect::<Vec<_>>(),
        vec![("RShift", Action::A), ("LShift", Action::LeftThumb),
             ("RCtrl", Action::LeftThumb), ("LCtrl", Action::RightShoulder)]);
}
