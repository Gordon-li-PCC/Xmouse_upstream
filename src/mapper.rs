//! The mapping engine: turns mouse/keyboard events into Xbox controller frames.

use std::collections::{HashMap, HashSet};

use crate::profile::{Action, BindMode, Binding, DeadzoneShape, LayerTarget, Profile, Stick};

pub const TAP_MS: f64 = 80.0;
/// Release time between two taps of the same button (fast wheel notches), so each one counts.
pub const TAP_GAP_MS: f64 = 40.0;
pub const TURBO_PERIOD_MS: f64 = 120.0;
/// Maximum press-to-press interval; OS key repeats never count as a second press.
pub const DOUBLE_TAP_MS: f64 = 300.0;
pub const THROTTLE_RAMP_MS: f64 = 1500.0;
pub const THROTTLE_START: f32 = 0.2;

/// The same effective mapping is used for editing, coverage, legends and actual play.
pub fn effective_bindings(profile: &Profile, layer: usize, input: &str) -> Vec<Binding> {
    if profile.layer_shortcut(layer, input).is_some() { return Vec::new(); }
    // 左右修饰键：没有专门绑定就退回通用的 Shift/Ctrl/Alt/Win
    let found = resolve_exact(profile, layer, input);
    if !found.is_empty() {
        return found;
    }
    let base = match input {
        "LShift" | "RShift" => Some("Shift"),
        "LCtrl" | "RCtrl" => Some("Ctrl"),
        "LAlt" | "RAlt" => Some("Alt"),
        "LWin" | "RWin" => Some("Win"),
        _ => None,
    };
    match base {
        Some(b) => resolve_exact(profile, layer, b),
        None => found,
    }
}

fn resolve_exact(profile: &Profile, layer: usize, input: &str) -> Vec<Binding> {
    let layers = &profile.layers;
    let own: Vec<Binding> = layers
        .get(layer)
        .map(|l| {
            l.bindings
                .iter()
                .filter(|b| b.input == input)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if !own.is_empty() || layer == 0 {
        return own;
    }
    layers
        .first()
        .map(|l| {
            l.bindings
                .iter()
                .filter(|b| b.input == input)
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}


/// Controller controls that cannot be reached from the selected layer's effective inputs.
/// Reuse the mapper's resolver so overrides, "None" masks and modifier fallback agree with play.
pub fn unbound_controls(profile: &Profile, layer: usize) -> Vec<Action> {
    let mut mapper = Mapper::new(profile.clone());
    mapper.layer = if layer < mapper.profile.layers.len() { layer } else { 0 };
    let inputs = egui::Key::ALL.iter().map(|key| key.name())
        .chain(crate::keys::MODS.iter().map(|(_, code)| *code))
        .chain(["Mouse0", "Mouse1", "Mouse2", "Mouse3", "Mouse4", "WheelUp", "WheelDown"]);
    let mut bound = HashSet::new();
    for input in inputs {
        if matches!(input, "F6" | "F7" | "F8" | "F11") {
            continue; // consumed by the app before they can reach the mapper
        }
        for binding in mapper.resolve(input) {
            bound.extend(binding.actions());
        }
    }
    if mapper.profile.mouse.enabled {
        let directions = match mapper.profile.mouse.stick {
            Stick::Left => [Action::LeftStickUp, Action::LeftStickDown, Action::LeftStickLeft, Action::LeftStickRight],
            Stick::Right => [Action::RightStickUp, Action::RightStickDown, Action::RightStickLeft, Action::RightStickRight],
        };
        bound.extend(directions);
    }
    Action::ALL.into_iter()
        .filter(|action| !matches!(action, Action::Walk | Action::None) && !bound.contains(action))
        .collect()
}


/// One controller state, browser axis convention (stick up = -1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadFrame {
    pub buttons: u16,
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
}

impl PadFrame {
    pub fn pressed(&self, a: Action) -> bool {
        match a {
            Action::LeftTrigger => self.lt > 0.0,
            Action::RightTrigger => self.rt > 0.0,
            _ => a.button_bit() != 0 && self.buttons & a.button_bit() != 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct V2 {
    x: f32,
    y: f32,
}

struct ActiveState {
    strengths: HashMap<Action, f32>,
    walk_left: f32,
    walk_right: f32,
}

impl ActiveState {
    fn new() -> Self { Self { strengths: HashMap::new(), walk_left: 1.0, walk_right: 1.0 } }

    fn include(&mut self, binding: &Binding, value: f32, legacy_walk: f32) {
        for action in binding.actions() {
            let strength = self.strengths.entry(action).or_default();
            *strength = strength.max(value);
        }
        if binding.action == Action::Walk {
            let walk = binding.walk_settings(legacy_walk);
            let magnitude = match walk.stick { Stick::Left => &mut self.walk_left, Stick::Right => &mut self.walk_right };
            // Multiple walk bindings on one stick select the gentlest deflection, not a product.
            *magnitude = magnitude.min(walk.magnitude);
        }
    }
}

pub struct Mapper {
    profile: Profile,
    held: HashMap<String, f64>,
    /// Pressed since the last tick: a release is held back until one tick has sent the press.
    unseen: HashSet<String>,
    /// Released before any tick saw the press; dropped right after the next tick.
    late_release: HashSet<String>,
    toggles: HashSet<String>,
    double_presses: HashMap<String, f64>,
    ramps: HashMap<String, f64>,
    /// A held key must be released after a layer/profile change before it can drive a ramp.
    ramp_blocked: HashSet<String>,
    /// Keep the binding settings with a tap, including its slow-stick target and strength.
    taps: Vec<(Binding, f64, f64)>,
    layer: usize,
    acc_x: f64,
    acc_y: f64,
    sample_dt: f64,
    last_sample: Option<f64>,
    sample_period: f64,
    last_tick: Option<f64>,
    last_move: f64,
    last_target: V2,
    out: V2,
    pub last_frame: PadFrame,
    /// Mouse speed (counts/ms) of the last tick with movement.
    pub last_speed: f32,
    pub last_tick_moved: bool,
}

impl Mapper {
    pub fn new(profile: Profile) -> Self {
        Self {
            profile: profile.normalize(),
            held: HashMap::new(),
            unseen: HashSet::new(),
            late_release: HashSet::new(),
            toggles: HashSet::new(),
            double_presses: HashMap::new(),
            ramps: HashMap::new(),
            ramp_blocked: HashSet::new(),
            taps: Vec::new(),
            layer: 0,
            acc_x: 0.0,
            acc_y: 0.0,
            sample_dt: 0.0,
            last_sample: None,
            // Until two reports establish a cadence, avoid amplifying a 125Hz
            // mouse's first packet as though it represented only 1ms of motion.
            sample_period: 8.0,
            last_tick: None,
            last_move: f64::NEG_INFINITY,
            last_target: V2::default(),
            out: V2::default(),
            last_frame: PadFrame::default(),
            last_speed: 0.0,
            last_tick_moved: false,
        }
    }

    pub fn set_profile(&mut self, profile: Profile) {
        let profile = profile.normalize();
        if profile.id != self.profile.id || profile.layers != self.profile.layers || profile.layer_shortcuts != self.profile.layer_shortcuts {
            self.clear_ramps();
        }
        if self.layer >= profile.layers.len() {
            self.layer = 0;
        }
        self.profile = profile;
    }

    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The bindings of the active layer (for the on-screen controls legend).
    pub fn layer_bindings(&self) -> &[crate::profile::Binding] {
        self.profile
            .layers
            .get(self.layer)
            .map(|l| l.bindings.as_slice())
            .unwrap_or(&[])
    }

    /// Effective controller bindings in the Keys list order, followed by inherited base rows.
    /// Resolve physical inputs so masks, reserved app keys and modifier fallback match play.
    pub fn legend_bindings(&self) -> Vec<Binding> {
        let inputs = egui::Key::ALL.iter().map(|key| key.name())
            .chain(crate::keys::MODS.iter().map(|(_, code)| *code))
            .chain(["Mouse0", "Mouse1", "Mouse2", "Mouse3", "Mouse4", "WheelUp", "WheelDown"]);
        let mut reachable = Vec::new();
        for input in inputs {
            if matches!(input, "F6" | "F7" | "F8" | "F11") { continue; }
            for binding in self.resolve(input) {
                if binding.actions().next().is_some() && !reachable.contains(&binding) {
                    reachable.push(binding);
                }
            }
        }
        let inherited = self.profile.layers.first().into_iter()
            .filter(|_| self.layer > 0).flat_map(|layer| &layer.bindings);
        let mut rows = Vec::new();
        for binding in self.layer_bindings().iter().chain(inherited) {
            if reachable.contains(binding) {
                let mut displayed = binding.clone();
                let sides = match binding.input.as_str() {
                    "Shift" => Some(["LShift", "RShift"]), "Ctrl" => Some(["LCtrl", "RCtrl"]),
                    "Alt" => Some(["LAlt", "RAlt"]), "Win" => Some(["LWin", "RWin"]), _ => None,
                };
                if let Some(sides) = sides {
                    let effective: Vec<_> = sides.into_iter().filter(|side| self.resolve(side).contains(binding)).collect();
                    if effective.len() == 1 { displayed.input = effective[0].into(); }
                }
                if !rows.contains(&displayed) { rows.push(displayed); }
            }
        }
        rows
    }

    pub fn layer_name(&self) -> &str {
        self.profile
            .layers
            .get(self.layer)
            .map(|l| l.name.as_str())
            .unwrap_or("")
    }

    /// Start an editor test with precisely the layer currently shown in Keys.
    pub fn select_layer(&mut self, index: usize) {
        self.reset();
        self.layer = index.min(self.profile.layers.len().saturating_sub(1));
    }

    pub fn layer_index(&self) -> usize { self.layer }

    /// Release everything (e.g. when capture ends) so no key gets stuck on the console.
    pub fn reset(&mut self) {
        self.held.clear();
        self.unseen.clear();
        self.late_release.clear();
        self.toggles.clear();
        self.taps.clear();
        self.double_presses.clear();
        self.ramps.clear();
        self.ramp_blocked.clear();
        self.acc_x = 0.0;
        self.acc_y = 0.0;
        self.sample_dt = 0.0;
        self.last_sample = None;
        self.sample_period = 8.0;
        self.out = V2::default();
        self.last_target = V2::default();
        self.last_move = f64::NEG_INFINITY;
        self.last_tick = None;
        self.last_frame = PadFrame::default();
    }

    fn clear_ramps(&mut self) {
        self.double_presses.clear();
        self.ramps.clear();
        self.ramp_blocked.extend(self.held.keys().cloned());
    }

    /// Specific physical keys override their generic modifier fallback.
    fn resolve(&self, input: &str) -> Vec<Binding> {
        effective_bindings(&self.profile, self.layer, input)
    }

    fn binding_id(b: &Binding) -> String {
        format!(
            "{}|{:?}|{:?}|{:?}|{}|{:?}",
            b.input,
            b.action,
            b.extra_actions,
            b.mode,
            b.switch_layer.as_deref().unwrap_or(""),
            b.walk,
        )
    }

    /// Toggles belong to the layer they were switched on in: changing layer turns them off,
    /// so a latched button can't leak into a layer where it means something else (or where
    /// its key does something else and can't switch it back off).
    fn switch_layer(&mut self, name: &str) {
        if let Some(i) = self.profile.layers.iter().position(|l| l.name == name) {
            if i != self.layer {
                self.toggles.clear();
                self.clear_ramps();
            }
            self.layer = i;
        }
    }

    fn flip_toggle(&mut self, b: &Binding) {
        let id = Self::binding_id(b);
        if !self.toggles.remove(&id) {
            self.toggles.insert(id);
        }
    }

    /// Queue one tap of `a`: right away, or after the taps of `a` already queued.
    fn tap(&mut self, binding: &Binding, now: f64) {
        let actions: Vec<_> = binding.actions().collect();
        let from = self
            .taps
            .iter()
            .filter(|(queued, _, until)| *until > now && queued.actions().any(|a| actions.contains(&a)
                && (a != Action::Walk || queued.walk_settings(self.profile.walk_magnitude).stick
                    == binding.walk_settings(self.profile.walk_magnitude).stick)))
            .map(|(_, _, until)| until + TAP_GAP_MS)
            .fold(now, f64::max);
        if !actions.is_empty() {
            self.taps.push((binding.clone(), from, from + TAP_MS));
        }
    }

    /// Run a press (key, button or wheel notch) through its bindings.
    fn trigger(&mut self, input: &str, now: f64, wheel: bool) {
        if let Some(shortcut) = self.profile.layer_shortcut(self.layer, input) {
            let target = match &shortcut.target {
                LayerTarget::Next => self.profile.layers[(self.layer + 1) % self.profile.layers.len()].name.clone(),
                LayerTarget::Target(name) => name.clone(),
            };
            self.switch_layer(&target);
            return;
        }
        let bindings = self.resolve(input);
        for b in &bindings {
            match b.mode {
                BindMode::Toggle => self.flip_toggle(b),
                BindMode::Tap => self.tap(b, now),
                _ if wheel => self.tap(b, now),
                _ => {}
            }
        }
    }

    pub fn press(&mut self, input: &str, now: f64) {
        if self.profile.layer_shortcut(self.layer, input).is_some() {
            if !self.held.contains_key(input) {
                self.held.insert(input.into(), now);
                self.trigger(input, now, false);
            }
            return;
        }
        if self.late_release.remove(input) {
            if !self.resolve(input).iter().any(|b| b.mode == BindMode::DoubleTapRamp) {
                return; // retain legacy pulse coalescing for ordinary bindings
            }
            // A real release and re-press can both arrive before a controller tick.
            self.held.remove(input);
            self.unseen.remove(input);
            self.ramps.remove(input);
            self.ramp_blocked.remove(input);
        }
        if self.held.contains_key(input) {
            return; // key repeat
        }
        if self.resolve(input).iter().any(|b| b.mode == BindMode::DoubleTapRamp) {
            let double = self.double_presses.remove(input)
                .is_some_and(|first| (0.0..=DOUBLE_TAP_MS).contains(&(now - first)));
            if double {
                self.ramps.insert(input.to_string(), now);
            } else {
                self.double_presses.insert(input.to_string(), now);
                self.ramps.remove(input);
            }
        }
        self.held.insert(input.to_string(), now);
        self.unseen.insert(input.to_string());
        self.trigger(input, now, false);
    }

    pub fn release(&mut self, input: &str) {
        if self.ramp_blocked.remove(input) {
            self.held.remove(input);
            self.unseen.remove(input);
            self.late_release.remove(input);
            self.ramps.remove(input);
            return;
        }
        if self.unseen.contains(input) {
            // A press and release between two ticks: keep it down for one tick so it's sent.
            self.late_release.insert(input.to_string());
        } else {
            self.held.remove(input);
            self.ramps.remove(input);
        }
        // A physical release re-arms an input suppressed by a layer/profile change.
        self.ramp_blocked.remove(input);
    }

    pub fn is_held(&self, input: &str) -> bool {
        self.held.contains_key(input) && !self.late_release.contains(input)
    }

    /// One scroll wheel notch: always a tap (or a toggle flip).
    pub fn wheel(&mut self, up: bool, now: f64) {
        let input = if up { "WheelUp" } else { "WheelDown" };
        self.trigger(input, now, true);
    }

    /// Whether the aim button is down because of the key that aims in the base layer (in other
    /// layers the same button can mean something else, e.g. braking with LT in a vehicle).
    fn aiming(&self, active: &HashSet<Action>) -> bool {
        let aim = self.profile.mouse.aim_button;
        if !active.contains(&aim) {
            return false;
        }
        let Some(base) = self.profile.layers.first() else {
            return true;
        };
        base.bindings
            .iter()
            .filter(|b| b.actions().any(|a| a == aim))
            .any(|b| self.is_held(&b.input) && self.resolve(&b.input).iter().any(|r| r.actions().any(|a| a == aim)))
    }

    pub fn mouse_move(&mut self, dx: f64, dy: f64) {
        self.acc_x += dx;
        self.acc_y += dy;
    }

    /// Raw counts arrive at the mouse's cadence, independently of controller sends.
    pub(crate) fn mouse_move_at(&mut self, dx: f64, dy: f64, now: f64) {
        if dx == 0.0 && dy == 0.0 { return; }
        let interval = self.last_sample.map(|t| now - t);
        let dt = match interval {
            Some(dt) if (0.5..=20.0).contains(&dt) => { self.sample_period = dt; dt }
            Some(dt) if dt < 0.5 => 0.0,
            _ => self.sample_period,
        };
        self.last_sample = Some(now);
        self.sample_dt += dt;
        self.mouse_move(dx,dy);
    }

    /// Merge strengths with max: another binding of the same trigger can still demand 100%.
    fn active_strengths(&mut self, now: f64) -> ActiveState {
        let mut active = ActiveState::new();
        for (input, since) in &self.held {
            for b in self.resolve(input) {
                let value = match b.mode {
                    BindMode::Hold => 1.0,
                    BindMode::Turbo if ((now - since) / (TURBO_PERIOD_MS / 2.0)).floor() as i64 % 2 == 0 => 1.0,
                    BindMode::DoubleTapRamp if !self.ramp_blocked.contains(input) => {
                        self.ramps.get(input).map_or(1.0, |start| {
                            let progress = ((now - start) / THROTTLE_RAMP_MS).clamp(0.0, 1.0) as f32;
                            THROTTLE_START + (1.0 - THROTTLE_START) * progress
                        })
                    }
                    _ => 0.0,
                };
                if value > 0.0 {
                    active.include(&b, value, self.profile.walk_magnitude);
                }
            }
        }
        for l in &self.profile.layers {
            for b in &l.bindings {
                if self.toggles.contains(&Self::binding_id(b)) {
                    active.include(b, 1.0, self.profile.walk_magnitude);
                }
            }
        }
        self.taps.retain(|(_, _, until)| *until > now);
        for (binding, from, _) in &self.taps {
            if *from <= now {
                active.include(binding, 1.0, self.profile.walk_magnitude);
            }
        }
        active
    }

    pub fn active_actions(&mut self, now: f64) -> HashSet<Action> {
        self.active_strengths(now).strengths.into_keys().collect()
    }

    /// Produce the controller frame for this moment. Call at a fixed rate.
    pub fn tick(&mut self, now: f64) -> PadFrame {
        let state = self.active_strengths(now);
        let strengths = &state.strengths;
        let active: HashSet<Action> = strengths.keys().copied().collect();
        let aiming = self.aiming(&active);
        // Every press has now been sent at least once; apply the releases that waited for that.
        self.unseen.clear();
        for input in std::mem::take(&mut self.late_release) {
            self.held.remove(&input);
            self.ramps.remove(&input);
        }
        let mut f = PadFrame::default();
        for a in &active {
            f.buttons |= a.button_bit();
        }
        f.lt = strengths.get(&Action::LeftTrigger).copied().unwrap_or(0.0);
        f.rt = strengths.get(&Action::RightTrigger).copied().unwrap_or(0.0);

        let left = key_stick(&active, true);
        let right_keys = key_stick(&active, false);

        let mouse = self.mouse_stick(now, aiming);

        let (mut l, mut r) = (left, right_keys);
        if self.profile.mouse.enabled {
            match self.profile.mouse.stick {
                Stick::Right => r = louder(right_keys, mouse),
                Stick::Left => l = louder(left, mouse),
            }
        }
        l.x *= state.walk_left;
        l.y *= state.walk_left;
        r.x *= state.walk_right;
        r.y *= state.walk_right;
        f.lx = l.x;
        f.ly = l.y;
        f.rx = r.x;
        f.ry = r.y;
        self.last_frame = f;
        f
    }

    fn mouse_stick(&mut self, now: f64, aiming: bool) -> V2 {
        let m = self.profile.mouse.clone();
        let tick_dt = match self.last_tick {
            None => 16.0,
            Some(t) => (now - t).clamp(1.0, 50.0),
        };
        self.last_tick = Some(now);
        let dt = if self.sample_dt > 0.0 { self.sample_dt } else { tick_dt };
        self.sample_dt = 0.0;

        let (mut dx, mut dy) = (self.acc_x, self.acc_y);
        self.acc_x = 0.0;
        self.acc_y = 0.0;
        // 最小步进：小于阈值的微动直接丢弃，压掉慢速时的抖动
        let min_step = m.min_step as f64;
        if min_step > 0.0 {
            if dx.abs() < min_step {
                dx = 0.0;
            }
            if dy.abs() < min_step {
                dy = 0.0;
            }
        }
        self.last_tick_moved = dx != 0.0 || dy != 0.0;
        if !m.enabled {
            return V2::default();
        }

        let target = if dx != 0.0 || dy != 0.0 {
            // Global is common to all four independent view/aim values. Legacy profiles
            // resolve the old aim multipliers until an axis is edited in the new controls.
            let (axis_x, axis_y) = if aiming {
                (m.aim_horizontal(), m.aim_vertical())
            } else { (m.sensitivity, m.view_vertical()) };
            let global = if m.global_sensitivity.is_finite() && m.global_sensitivity > 0.0 {
                m.global_sensitivity as f64
            } else { 1.0 };
            let base_x = axis_x as f64 * global;
            let base_y = axis_y as f64 * global;
            let vx = dx / dt;
            let vy = dy / dt;
            self.last_speed = (vx * vx + vy * vy).sqrt() as f32;
            let sy = vy * base_y * if m.invert_y { -1.0 } else { 1.0 };
            let t = shape_stick(
                (vx * base_x) as f32,
                sy as f32,
                m.curve,
                m.deadzone,
                m.deadzone_shape,
            );
            self.last_target = t;
            self.last_move = now;
            t
        } else if now - self.last_move <= m.hold_ms as f64 {
            self.last_target
        } else {
            V2::default()
        };

        let s = m.smoothing.clamp(0.0, 0.95);
        let mut x = self.out.x * s + target.x * (1.0 - s);
        let mut y = self.out.y * s + target.y * (1.0 - s);
        if target == V2::default() && (x * x + y * y).sqrt() < m.deadzone * 0.5 {
            x = 0.0;
            y = 0.0;
        }
        self.out = V2 { x, y };
        clamp(self.out)
    }
}

fn key_stick(active: &HashSet<Action>, left: bool) -> V2 {
    let (u, d, l, r) = if left {
        (
            Action::LeftStickUp,
            Action::LeftStickDown,
            Action::LeftStickLeft,
            Action::LeftStickRight,
        )
    } else {
        (
            Action::RightStickUp,
            Action::RightStickDown,
            Action::RightStickLeft,
            Action::RightStickRight,
        )
    };
    let mut v = V2::default();
    if active.contains(&l) {
        v.x -= 1.0;
    }
    if active.contains(&r) {
        v.x += 1.0;
    }
    if active.contains(&u) {
        v.y -= 1.0;
    }
    if active.contains(&d) {
        v.y += 1.0;
    }
    let mag = (v.x * v.x + v.y * v.y).sqrt();
    if mag > 1.0 {
        v.x /= mag;
        v.y /= mag;
    }
    v
}

fn louder(a: V2, b: V2) -> V2 {
    if a.x.hypot(a.y) >= b.x.hypot(b.y) {
        a
    } else {
        b
    }
}

fn clamp(v: V2) -> V2 {
    V2 {
        x: v.x.clamp(-1.0, 1.0),
        y: v.y.clamp(-1.0, 1.0),
    }
}

/// Apply response curve and anti-deadzone to a raw stick vector.
fn shape_stick(x: f32, y: f32, curve: f32, deadzone: f32, shape: DeadzoneShape) -> V2 {
    let dz = deadzone.clamp(0.0, 0.9);
    let c = curve.max(0.2);
    match shape {
        DeadzoneShape::Square => {
            let f = |v: f32| {
                if v == 0.0 {
                    0.0
                } else {
                    v.signum() * (dz + (1.0 - dz) * v.abs().min(1.0).powf(c))
                }
            };
            V2 { x: f(x), y: f(y) }
        }
        DeadzoneShape::Circle => {
            let mag = x.hypot(y);
            if mag == 0.0 {
                return V2::default();
            }
            let out = dz + (1.0 - dz) * mag.min(1.0).powf(c);
            V2 {
                x: x / mag * out,
                y: y / mag * out,
            }
        }
    }
}

pub struct Suggestion {
    pub sensitivity: f32,
    pub p50: f32,
    pub p95: f32,
}

/// Pick a sensitivity so the player's fastest comfortable turns just reach a full stick.
pub fn suggest_sensitivity(speeds: &[f32]) -> Option<Suggestion> {
    let mut moving: Vec<f32> = speeds.iter().copied().filter(|s| *s > 0.05).collect();
    if moving.len() < 20 {
        return None;
    }
    moving.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let pct = |p: f32| moving[((p * moving.len() as f32) as usize).min(moving.len() - 1)];
    let p50 = pct(0.5);
    let p95 = pct(0.95);
    Some(Suggestion {
        sensitivity: ((1.0 / p95) * 1000.0).round() / 1000.0,
        p50,
        p95,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_mouse_velocity_is_independent_of_device_polling_and_send_ticks() {
        for period in [1.0,2.0,8.0] {
            let mut p = crate::profile::builtin_profiles().remove(0);
            p.mouse.smoothing = 0.0; p.mouse.deadzone = 0.0;
            p.mouse.global_sensitivity = 1.0; p.mouse.sensitivity = 1.0;
            p.mouse.curve = 1.0; p.mouse.hold_ms = 10.0; p.mouse.enabled = true;
            let mut m = Mapper::new(p);
            for n in 0..20 {
                let t = n as f64 * period;
                m.mouse_move_at(0.05*period,0.0,t);
                let f = m.tick(t);
                assert!(f.rx <= 0.05+1e-5,"first report must not overshoot at {period}ms");
                if n > 0 { assert!((f.rx-0.05).abs()<1e-5,"period {period}: {}",f.rx); }
                if period > 1.0 {
                    let held = m.tick(t+1.0);
                    assert_eq!(held.rx,f.rx);
                }
            }
            let t = 19.0*period;
            assert_eq!(m.tick(t+11.0).rx,0.0,"stop must not keep the last target");
            m.mouse_move_at(-0.05*period,0.0,t+12.0);
            assert!(m.tick(t+12.0).rx<0.0,"direction reversal must take effect immediately");
            m.reset(); assert_eq!(m.tick(t+20.0).rx,0.0);
        }
    }

    #[test]
    fn batched_raw_reports_share_elapsed_time_without_changing_sensitivity() {
        let mut p = crate::profile::builtin_profiles().remove(0);
        p.mouse.enabled=true; p.mouse.smoothing=0.0; p.mouse.deadzone=0.0;
        p.mouse.global_sensitivity=1.0; p.mouse.sensitivity=1.0; p.mouse.curve=1.0;
        let mut m=Mapper::new(p);
        m.mouse_move_at(0.1,0.0,0.0); m.tick(0.0);
        m.mouse_move_at(0.1,0.0,2.0); m.mouse_move_at(0.1,0.0,2.05);
        assert!((m.tick(2.1).rx-0.1).abs()<1e-5);
    }
    use crate::profile::{builtin_profiles, Layer, MouseSettings};

    fn simple(m: MouseSettings) -> Profile {
        let bind = |i: &str, a: Action, mode: BindMode, sl: Option<&str>| Binding {
            input: i.into(),
            action: a,
            extra_actions: Vec::new(), walk: None,
            mode,
            switch_layer: sl.map(|s| s.into()),
            label: String::new(),
        };
        Profile {
            id: "t".into(),
            name: "t".into(),
            file_name: String::new(),
            game: String::new(),
            notes: String::new(),
            builtin: false,
            mouse: m,
            walk_magnitude: 0.4,
            layer_shortcuts: Vec::new(),
            layers: vec![
                Layer {
                    name: "Base".into(),
                    bindings: vec![
                        bind("W", Action::LeftStickUp, BindMode::Hold, None),
                        bind("D", Action::LeftStickRight, BindMode::Hold, None),
                        bind("Mouse2", Action::LeftTrigger, BindMode::Hold, None),
                        bind("T", Action::A, BindMode::Toggle, None),
                        bind("Q", Action::B, BindMode::Tap, None),
                        bind("Shift", Action::X, BindMode::Turbo, None),
                        bind("Alt", Action::Walk, BindMode::Hold, None),
                        bind("F", Action::None, BindMode::Hold, Some("Car")),
                        bind("WheelUp", Action::DPadUp, BindMode::Hold, None),
                    ],
                },
                Layer {
                    name: "Car".into(),
                    bindings: vec![
                        bind("W", Action::RightTrigger, BindMode::Hold, None),
                        bind("F", Action::None, BindMode::Hold, Some("Base")),
                    ],
                },
            ],
        }
    }
    fn mouse(f: impl FnOnce(&mut MouseSettings)) -> MouseSettings {
        let mut m = MouseSettings {
            smoothing: 0.0,
            hold_ms: 0.0,
            ..Default::default()
        };
        f(&mut m);
        m
    }

    #[test]
    fn button_modes() {
        let mut m = Mapper::new(simple(mouse(|_| {})));
        m.press("Mouse2", 0.0);
        assert_eq!(m.tick(0.0).lt, 1.0);
        m.release("Mouse2");
        assert_eq!(m.tick(16.0).lt, 0.0);

        m.press("T", 20.0);
        m.release("T");
        assert!(m.tick(30.0).pressed(Action::A));
        m.press("T", 40.0);
        m.release("T");
        assert!(!m.tick(50.0).pressed(Action::A));

        m.press("Q", 100.0);
        m.release("Q");
        assert!(m.tick(110.0).pressed(Action::B));
        assert!(!m.tick(100.0 + TAP_MS + 1.0).pressed(Action::B));

        m.press("Shift", 1000.0);
        let p: Vec<bool> = [1000.0, 1030.0, 1060.0, 1090.0, 1120.0]
            .iter()
            .map(|t| m.tick(*t).pressed(Action::X))
            .collect();
        assert_eq!(p, vec![true, true, false, false, true]);
    }

    #[test]
    fn diagonal_and_walk() {
        let mut m = Mapper::new(simple(mouse(|_| {})));
        m.press("W", 0.0);
        m.press("D", 0.0);
        let f = m.tick(0.0);
        assert!((f.lx.hypot(f.ly) - 1.0).abs() < 1e-5);
        assert!(f.ly < 0.0);
        m.press("Alt", 1.0);
        let w = m.tick(16.0);
        assert!((w.lx.hypot(w.ly) - 0.4).abs() < 1e-5);
    }

    #[test]
    fn layers_and_fallback() {
        let mut m = Mapper::new(simple(mouse(|_| {})));
        m.press("F", 0.0);
        m.release("F");
        assert_eq!(m.layer_name(), "Car");
        m.press("W", 10.0);
        let f = m.tick(10.0);
        assert_eq!(f.rt, 1.0);
        assert_eq!(f.ly, 0.0);
        m.press("Mouse2", 12.0);
        assert_eq!(m.tick(14.0).lt, 1.0);
        m.release("W");
        m.release("Mouse2");
        m.press("F", 20.0);
        m.release("F");
        assert_eq!(m.layer_name(), "Base");
    }

    #[test]
    fn wheel_tap() {
        let mut m = Mapper::new(simple(mouse(|_| {})));
        m.wheel(true, 0.0);
        assert!(m.tick(1.0).pressed(Action::DPadUp));
        assert!(!m.tick(TAP_MS + 5.0).pressed(Action::DPadUp));
    }

    #[test]
    fn a_press_released_before_any_tick_is_still_sent() {
        let mut m = Mapper::new(simple(mouse(|_| {})));
        m.tick(0.0);
        m.press("Mouse2", 5.0);
        m.release("Mouse2");
        assert_eq!(m.tick(8.0).lt, 1.0, "sent once");
        assert_eq!(m.tick(16.0).lt, 0.0, "then released");
        // Pressed again before the tick: it stays down.
        m.press("Mouse2", 20.0);
        m.release("Mouse2");
        m.press("Mouse2", 21.0);
        assert_eq!(m.tick(24.0).lt, 1.0);
        assert_eq!(m.tick(32.0).lt, 1.0);
    }

    #[test]
    fn toggles_end_when_the_layer_changes() {
        let mut m = Mapper::new(simple(mouse(|_| {})));
        m.press("T", 0.0);
        m.release("T");
        assert!(m.tick(1.0).pressed(Action::A));
        m.press("F", 2.0); // to the Car layer
        m.release("F");
        m.tick(3.0);
        assert!(!m.tick(4.0).pressed(Action::A), "toggle stays in its layer");
    }

    #[test]
    fn the_aim_button_from_another_key_is_not_aiming() {
        let mut p = simple(mouse(|m| {
            m.sensitivity = 1.0;
            m.deadzone = 0.0;
            m.aim_multiplier = 0.5;
            m.yx_ratio = 1.0;
        }));
        p.layers[1].bindings.push(Binding {
            input: "S".into(),
            action: Action::LeftTrigger,
            extra_actions: Vec::new(), walk: None,
            mode: BindMode::Hold,
            switch_layer: None,
            label: "Brake".into(),
        });
        let mut m = Mapper::new(p);
        m.press("F", 0.0);
        m.release("F");
        m.tick(0.0);
        m.press("S", 1.0); // brake (LT) in the Car layer
        m.mouse_move(8.0, 0.0);
        let f = m.tick(16.0);
        assert_eq!(f.lt, 1.0);
        assert!((f.rx - 0.5).abs() < 1e-5, "full sensitivity, got {}", f.rx);
    }

    #[test]
    fn fast_wheel_notches_are_separate_presses() {
        let mut m = Mapper::new(simple(mouse(|_| {})));
        m.wheel(true, 0.0);
        m.wheel(true, 10.0);
        let at = |m: &mut Mapper, t: f64| m.tick(t).pressed(Action::DPadUp);
        assert!(at(&mut m, 1.0));
        assert!(!at(&mut m, TAP_MS + TAP_GAP_MS / 2.0), "released between the two");
        assert!(at(&mut m, TAP_MS + TAP_GAP_MS + 5.0), "second press");
        assert!(!at(&mut m, 2.0 * TAP_MS + TAP_GAP_MS + 5.0));
    }

    #[test]
    fn changed_sensitivity_applies_to_the_running_mapper_without_restarting() {
        let mut profile = simple(mouse(|m| {
            m.sensitivity = 0.4;
            m.sensitivity_y = 0.3;
            m.deadzone = 0.0;
        }));
        let mut mapper = Mapper::new(profile.clone());
        mapper.tick(0.0);
        mapper.mouse_move(16.0, 0.0);
        let before = mapper.tick(16.0).rx;
        profile.mouse.sensitivity = 0.8;
        profile.mouse.sensitivity_y = 0.6;
        mapper.set_profile(profile);
        mapper.mouse_move(16.0, 0.0);
        assert!((mapper.tick(32.0).rx - before * 2.0).abs() < 0.00001);
        mapper.mouse_move(0.0, 16.0);
        assert!((mapper.tick(48.0).ry - 0.6).abs() < 0.00001);
    }

    #[test]
    fn mouse_to_stick() {
        let mut m = Mapper::new(simple(mouse(|m| {
            m.sensitivity = 0.5;
            m.deadzone = 0.2;
            m.yx_ratio = 1.0;
        })));
        m.tick(0.0);
        m.mouse_move(16.0, 0.0);
        let f = m.tick(16.0);
        assert!((f.rx - (0.2 + 0.8 * 0.5)).abs() < 1e-5);
        assert_eq!(f.ry, 0.0);
        m.mouse_move(1.0, 0.0);
        assert!(m.tick(32.0).rx >= 0.2);
        assert_eq!(m.tick(48.0).rx, 0.0);
    }

    #[test]
    fn aim_invert_clamp_hold() {
        let mut m = Mapper::new(simple(mouse(|m| {
            m.sensitivity = 1.0;
            m.deadzone = 0.0;
            m.aim_multiplier = 0.5;
            m.invert_y = true;
            m.yx_ratio = 1.0;
        })));
        m.tick(0.0);
        m.press("Mouse2", 0.0);
        m.mouse_move(8.0, 0.0);
        assert!((m.tick(16.0).rx - 0.25).abs() < 1e-5);
        m.release("Mouse2");
        m.mouse_move(0.0, 160.0);
        assert_eq!(m.tick(32.0).ry, -1.0);

        let mut h = Mapper::new(simple(mouse(|m| {
            m.hold_ms = 20.0;
            m.deadzone = 0.0;
            m.sensitivity = 1.0;
        })));
        h.tick(0.0);
        h.mouse_move(8.0, 0.0);
        let a = h.tick(16.0).rx;
        assert!((h.tick(30.0).rx - a).abs() < 1e-6);
        assert_eq!(h.tick(60.0).rx, 0.0);
    }

    #[test]
    fn left_stick_and_disabled() {
        let mut m = Mapper::new(simple(mouse(|m| {
            m.stick = Stick::Left;
            m.deadzone = 0.0;
            m.sensitivity = 1.0;
        })));
        m.tick(0.0);
        m.mouse_move(8.0, 0.0);
        assert!(m.tick(16.0).lx > 0.0);
        let mut off = Mapper::new(simple(mouse(|m| m.enabled = false)));
        off.tick(0.0);
        off.mouse_move(50.0, 50.0);
        assert_eq!(off.tick(16.0).rx, 0.0);
    }

    #[test]
    fn square_deadzone_and_suggest() {
        let s = shape_stick(0.5, 0.0, 1.0, 0.2, DeadzoneShape::Square);
        assert!((s.x - 0.6).abs() < 1e-5 && s.y == 0.0);
        let speeds: Vec<f32> = (1..=200).map(|i| i as f32 / 50.0).collect();
        let r = suggest_sensitivity(&speeds).unwrap();
        assert!((r.p95 * r.sensitivity - 1.0).abs() < 0.05);
        assert!(suggest_sensitivity(&[1.0, 2.0]).is_none());
    }

    /// The key editor shows a key as bound exactly when pressing it does something: in every
    /// built-in profile and layer, compare its rule with what the mapper really does.
    #[test]
    fn key_editor_bound_keys_match_what_the_mapper_does() {
        for p in builtin_profiles() {
            let inputs: HashSet<String> = p
                .layers
                .iter()
                .flat_map(|l| l.bindings.iter().map(|b| b.input.clone()))
                .collect();
            for li in 0..p.layers.len() {
                for input in &inputs {
                    // The key editor's rule: this layer's binding, else the base layer's.
                    let shown = p.layers[li]
                        .bindings
                        .iter()
                        .find(|b| &b.input == input)
                        .or_else(|| {
                            (li > 0)
                                .then(|| p.layers[0].bindings.iter().find(|b| &b.input == input))
                                .flatten()
                        })
                        .is_some_and(|b| b.does_something());
                    // What the mapper does when the key is pressed in that layer.
                    let mut m = Mapper::new(p.clone());
                    m.layer = li;
                    if input.starts_with("Wheel") {
                        m.wheel(input == "WheelUp", 0.0);
                    } else {
                        m.press(input, 0.0);
                    }
                    let acts = !m.active_actions(1.0).is_empty() || m.layer != li;
                    assert_eq!(
                        shown, acts,
                        "{} / {}: key {input} shown as bound = {shown}, does something = {acts}",
                        p.name, p.layers[li].name
                    );
                }
            }
        }
    }

    #[test]
    fn builtins_are_valid() {
        let special = [
            "Shift",
            "Ctrl",
            "Alt",
            "Mouse0",
            "Mouse1",
            "Mouse2",
            "Mouse3",
            "Mouse4",
            "WheelUp",
            "WheelDown",
        ];
        for p in builtin_profiles() {
            let n = p.clone().normalize();
            assert_eq!(n, p, "{} changed on normalize", p.id);
            for l in &p.layers {
                for b in &l.bindings {
                    assert!(
                        special.contains(&b.input.as_str())
                            || egui::Key::from_name(&b.input).is_some(),
                        "unknown key {} in {}",
                        b.input,
                        p.id
                    );
                }
            }
        }
        let mut m = Mapper::new(builtin_profiles()[0].clone());
        m.press("F", 0.0);
        m.release("F");
        assert_eq!(m.layer_name(), "步行", "F must only send Y, never change layers");
        m.press("Backtick", 1.0);
        assert_eq!(m.layer_name(), "载具");
    }
}
