use xstreampad::{
    mapper::Mapper,
    profile::{builtin_profiles, Action, BindMode, Binding, Layer, MouseSettings, Profile},
};

fn near(a: f32, b: f32) { assert!((a-b).abs()<1e-5, "{a} != {b}"); }

fn profile() -> Profile {
    let mut p=builtin_profiles().remove(0);
    p.mouse=MouseSettings { sensitivity:0.4, sensitivity_y:0.3, aim_multiplier:1.5,
        aim_multiplier_y:0.5, deadzone:0.0, curve:1.0, smoothing:0.0, hold_ms:0.0,
        ..Default::default() };
    let binding=|input:&str,action| Binding { input:input.into(),action,extra_actions:vec![],
        walk:None,mode:BindMode::Hold,switch_layer:None,label:String::new() };
    p.layers=vec![Layer { name:"Base".into(),bindings:vec![
        binding("MouseRight",Action::LeftTrigger),binding("W",Action::LeftStickUp)] }];
    p
}

fn output(p:Profile,aim:bool)->(f32,f32) {
    let mut m=Mapper::new(p);m.tick(0.0);
    if aim {m.press("MouseRight",1.0);}
    m.mouse_move(16.0,16.0);let f=m.tick(16.0);(f.rx,f.ry)
}

#[test]
fn legacy_profiles_keep_all_four_effective_sensitivities() {
    let p=profile();let mut json=serde_json::to_value(&p).unwrap();
    let mouse=json["mouse"].as_object_mut().unwrap();
    for key in ["globalSensitivity","aimSensitivity","aimSensitivityY"] {mouse.remove(key);}
    let p:Profile=serde_json::from_value(json).unwrap();
    near(p.mouse.global_sensitivity,1.0);
    let (x,y)=output(p.clone(),false);near(x,0.4);near(y,0.3);
    let (x,y)=output(p,true);near(x,0.6);near(y,0.15);
}

#[test]
fn global_scales_view_and_aim_on_both_axes_without_rewriting_individual_values() {
    let mut p=profile();p.mouse.aim_sensitivity=0.2;p.mouse.aim_sensitivity_y=0.1;
    let original=p.mouse.clone();p.mouse.set_global_sensitivity(1.5);
    near(p.mouse.sensitivity,original.sensitivity);near(p.mouse.sensitivity_y,original.sensitivity_y);
    near(p.mouse.aim_sensitivity,original.aim_sensitivity);near(p.mouse.aim_sensitivity_y,original.aim_sensitivity_y);
    let (x,y)=output(p.clone(),false);near(x,0.6);near(y,0.45);
    let (x,y)=output(p,true);near(x,0.3);near(y,0.15);
}

#[test]
fn editing_either_view_axis_preserves_the_other_axis_and_legacy_aim_values() {
    let mut m=profile().mouse;m.sensitivity_y=0.0;m.yx_ratio=0.75;
    m.set_view_horizontal(0.8);
    near(m.sensitivity,0.8);near(m.view_vertical(),0.3);
    near(m.aim_horizontal(),0.6);near(m.aim_vertical(),0.15);
    m.set_view_vertical(0.5);
    near(m.sensitivity,0.8);near(m.view_vertical(),0.5);
    near(m.aim_horizontal(),0.6);near(m.aim_vertical(),0.15);
}

#[test]
fn aim_axes_are_independent_and_release_restores_view_values() {
    let mut p=profile();p.mouse.aim_sensitivity=0.2;p.mouse.aim_sensitivity_y=0.1;
    let mut m=Mapper::new(p);m.tick(0.0);m.press("MouseRight",1.0);
    m.mouse_move(16.0,16.0);let f=m.tick(16.0);near(f.rx,0.2);near(f.ry,0.1);
    m.release("MouseRight");m.mouse_move(16.0,16.0);let f=m.tick(32.0);
    near(f.rx,0.4);near(f.ry,0.3);
}

#[test]
fn five_values_survive_save_and_live_profile_updates_without_scaling_keyboard_sticks() {
    let mut p=profile();let mut m=Mapper::new(p.clone());m.tick(0.0);
    p.mouse.global_sensitivity=0.5;p.mouse.set_view_horizontal(0.8);p.mouse.set_view_vertical(0.4);
    p.mouse.aim_sensitivity=0.6;p.mouse.aim_sensitivity_y=0.2;
    let saved=serde_json::to_string(&p).unwrap();let loaded:Profile=serde_json::from_str(&saved).unwrap();
    assert_eq!(p.mouse,loaded.mouse);m.set_profile(loaded);m.press("W",1.0);
    m.mouse_move(16.0,16.0);let f=m.tick(16.0);near(f.rx,0.4);near(f.ry,0.2);near(f.ly,-1.0);
    m.press("MouseRight",17.0);m.mouse_move(16.0,16.0);let f=m.tick(32.0);near(f.rx,0.3);near(f.ry,0.1);
}

#[test]
fn invalid_global_values_cannot_disable_or_invert_the_mouse() {
    let mut p=profile();for bad in [0.0,-1.0,f32::NAN,f32::INFINITY] {
        p.mouse.set_global_sensitivity(bad);near(p.mouse.global_sensitivity,1.0);
        let mut bad_profile=p.clone();bad_profile.mouse.global_sensitivity=bad;
        let(x,y)=output(bad_profile,false);near(x,0.4);near(y,0.3);
    }
}
