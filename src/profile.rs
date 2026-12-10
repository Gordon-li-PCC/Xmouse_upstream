//! Profiles: which key does what, and how the mouse drives a stick.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Action {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    View,
    Menu,
    Nexus,
    LeftThumb,
    RightThumb,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    LeftStickUp,
    LeftStickDown,
    LeftStickLeft,
    LeftStickRight,
    RightStickUp,
    RightStickDown,
    RightStickLeft,
    RightStickRight,
    /// Reduce the selected stick's deflection while this binding is active.
    Walk,
    /// Does nothing (useful for a key that only switches layers).
    None,
}

impl Action {
    pub const ALL: [Action; 27] = [
        Action::A,
        Action::B,
        Action::X,
        Action::Y,
        Action::LeftShoulder,
        Action::RightShoulder,
        Action::LeftTrigger,
        Action::RightTrigger,
        Action::View,
        Action::Menu,
        Action::Nexus,
        Action::LeftThumb,
        Action::RightThumb,
        Action::DPadUp,
        Action::DPadDown,
        Action::DPadLeft,
        Action::DPadRight,
        Action::LeftStickUp,
        Action::LeftStickDown,
        Action::LeftStickLeft,
        Action::LeftStickRight,
        Action::RightStickUp,
        Action::RightStickDown,
        Action::RightStickLeft,
        Action::RightStickRight,
        Action::Walk,
        Action::None,
    ];

    /// Pad buttons that can be the "aiming" button.
    pub const BUTTONS: [Action; 17] = [
        Action::A,
        Action::B,
        Action::X,
        Action::Y,
        Action::LeftShoulder,
        Action::RightShoulder,
        Action::LeftTrigger,
        Action::RightTrigger,
        Action::View,
        Action::Menu,
        Action::Nexus,
        Action::LeftThumb,
        Action::RightThumb,
        Action::DPadUp,
        Action::DPadDown,
        Action::DPadLeft,
        Action::DPadRight,
    ];

    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            Action::A => "A",
            Action::B => "B",
            Action::X => "X",
            Action::Y => "Y",
            Action::LeftShoulder => "LB（左肩）",
            Action::RightShoulder => "RB（右肩）",
            Action::LeftTrigger => "LT（左扳机）",
            Action::RightTrigger => "RT（右扳机）",
            Action::View => "View",
            Action::Menu => "Menu",
            Action::Nexus => "Xbox 键",
            Action::LeftThumb => "L3（按左摇杆）",
            Action::RightThumb => "R3（按右摇杆）",
            Action::DPadUp => "十字键上",
            Action::DPadDown => "十字键下",
            Action::DPadLeft => "十字键左",
            Action::DPadRight => "十字键右",
            Action::LeftStickUp => "左摇杆上",
            Action::LeftStickDown => "左摇杆下",
            Action::LeftStickLeft => "左摇杆左",
            Action::LeftStickRight => "左摇杆右",
            Action::RightStickUp => "右摇杆上",
            Action::RightStickDown => "右摇杆下",
            Action::RightStickLeft => "右摇杆左",
            Action::RightStickRight => "右摇杆右",
            Action::Walk => "慢走（摇杆慢）",
            Action::None => "不做（只切图层）",
        })
    }

    /// Bit in the xHome gamepad button mask (0 for analog/special actions).
    pub fn button_bit(self) -> u16 {
        match self {
            Action::Nexus => 2,
            Action::Menu => 4,
            Action::View => 8,
            Action::A => 16,
            Action::B => 32,
            Action::X => 64,
            Action::Y => 128,
            Action::DPadUp => 256,
            Action::DPadDown => 512,
            Action::DPadLeft => 1024,
            Action::DPadRight => 2048,
            Action::LeftShoulder => 4096,
            Action::RightShoulder => 8192,
            Action::LeftThumb => 16384,
            Action::RightThumb => 32768,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BindMode {
    /// Active while held.
    #[default]
    Hold,
    /// Each press flips it on/off.
    Toggle,
    /// A short pulse on press.
    Tap,
    /// Rapid repeated presses while held (e.g. GTA sprint).
    Turbo,
    /// Hold at full strength, or double-press and hold for a 20% -> 100% trigger ramp.
    DoubleTapRamp,
}

impl BindMode {
    pub fn supports(self, action: Action, input: &str) -> bool {
        self != Self::DoubleTapRamp
            || (matches!(action, Action::LeftTrigger | Action::RightTrigger)
                && !input.starts_with("Wheel"))
    }

    pub const ALL: [BindMode; 5] = [
        BindMode::Hold,
        BindMode::Toggle,
        BindMode::Tap,
        BindMode::Turbo,
        BindMode::DoubleTapRamp,
    ];
    pub fn label(self) -> &'static str {
        crate::i18n::t(match self {
            BindMode::Hold => "按住",
            BindMode::Toggle => "开关",
            BindMode::Tap => "轻按",
            BindMode::Turbo => "连发(重复)",
            BindMode::DoubleTapRamp => "双击渐进",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    /// Key name (egui key name, e.g. "W", "Space"), "Shift"/"Ctrl"/"Alt",
    /// "Mouse0".."Mouse4", "WheelUp" or "WheelDown".
    pub input: String,
    pub action: Action,
    /// Additional controller buttons pressed and released with the primary action.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_actions: Vec<Action>,
    /// Per-key slow-stick settings. Missing in legacy files; filled from walk_magnitude.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walk: Option<WalkSettings>,
    #[serde(default)]
    pub mode: BindMode,
    /// Legacy layer action. Normalization moves pure layer keys into layer_shortcuts
    /// and removes the layer side effect from controller bindings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_layer: Option<String>,
    /// What it does in the game, e.g. "Shoot" (optional, shown in the key list).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl Binding {
    pub fn walk_settings(&self, legacy_magnitude: f32) -> WalkSettings {
        self.walk.unwrap_or(WalkSettings { stick: Stick::Left, magnitude: legacy_magnitude }).normalized()
    }

    pub fn actions(&self) -> impl Iterator<Item = Action> + '_ {
        std::iter::once(self.action).chain(self.extra_actions.iter().copied())
            .filter(|a| *a != Action::None)
    }

    pub fn supports_mode(&self, mode: BindMode) -> bool {
        mode.supports(self.action, &self.input)
            && (mode != BindMode::DoubleTapRamp || self.extra_actions.is_empty())
    }

    pub fn normalize_combo(&mut self) {
        if self.action != Action::Walk { self.walk = None; }
        let mut seen = vec![self.action];
        self.extra_actions.retain(|a| {
            if self.action == Action::None || !Action::BUTTONS.contains(a) || seen.contains(a) {
                return false;
            }
            seen.push(*a);
            true
        });
        if !self.supports_mode(self.mode) {
            self.mode = BindMode::Hold;
        }
    }

    /// Whether pressing the key does anything: presses a controller button or switches layer.
    /// A key bound to "Nothing" in a layer only stops the base layer's binding from applying.
    pub fn does_something(&self) -> bool {
        self.action != Action::None || self.switch_layer.is_some()
    }

    /// Give the binding an in-game name.
    pub fn named(mut self, label: &str) -> Self {
        self.label = label.to_string();
        self
    }

    /// Title for lists: the in-game name, or the controller button.
    pub fn title(&self) -> std::borrow::Cow<'_, str> {
        if self.label.is_empty() {
            if self.extra_actions.is_empty() {
                self.action.label().into()
            } else {
                self.actions().map(|a| a.label()).collect::<Vec<_>>().join(" + ").into()
            }
        } else if playstation_names() {
            let label = crate::i18n::binding_name(&self.label);
            playstation_label(&label).into_owned().into()
        } else {
            crate::i18n::binding_name(&self.label)
        }
    }
}

/// Button names follow the console you play: Xbox names normally, PlayStation names when a
/// PlayStation is chosen. Only what's shown changes; what's sent never does.
static PLAYSTATION_NAMES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_playstation_names(on: bool) {
    PLAYSTATION_NAMES.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn playstation_names() -> bool {
    PLAYSTATION_NAMES.load(std::sync::atomic::Ordering::Relaxed)
}

/// A binding's in-game name with Xbox button names swapped for PlayStation ones, e.g.
/// "Cover (RB)" → "Cover (R1)", or a label that is just "A" → "Cross".
pub fn playstation_label(label: &str) -> std::borrow::Cow<'_, str> {
    let whole = match label {
        "A" => Some("Cross"),
        "B" => Some("Circle"),
        "X" => Some("Square"),
        "Y" => Some("Triangle"),
        "Xbox导航" | "Xbox 键" | "Xbox guide" | "Xbox button" => Some("PS 键"),
        _ => None,
    };
    if let Some(w) = whole {
        return crate::i18n::t(w).into();
    }
    const SWAPS: [(&str, &str); 4] = [("(LB)", "(L1)"), ("(RB)", "(R1)"), ("(LT)", "(L2)"), ("(RT)", "(R2)")];
    if SWAPS.iter().any(|(x, _)| label.contains(x)) {
        let mut s = label.to_string();
        for (x, p) in SWAPS {
            s = s.replace(x, p);
        }
        s.into()
    } else {
        label.into()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub name: String,
    #[serde(default)]
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stick {
    #[default]
    Right,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WalkSettings {
    pub stick: Stick,
    /// Fraction of full deflection, applied after keyboard and mouse output are merged.
    pub magnitude: f32,
}

impl Default for WalkSettings {
    fn default() -> Self { Self { stick: Stick::Left, magnitude: default_walk() } }
}

impl WalkSettings {
    pub fn normalized(mut self) -> Self {
        self.magnitude = if self.magnitude.is_finite() { self.magnitude.clamp(0.01, 1.0) } else { default_walk() };
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeadzoneShape {
    #[default]
    Circle,
    Square,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MouseSettings {
    pub enabled: bool,
    pub stick: Stick,
    /// Common multiplier for both view and aim axes. Neutral for legacy profiles.
    pub global_sensitivity: f32,
    /// View horizontal deflection per (mouse count / ms).
    pub sensitivity: f32,
    /// Independent aim axes. Zero preserves the old view-axis times aim-multiplier value.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub aim_sensitivity: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub aim_sensitivity_y: f32,
    /// Legacy aim multiplier, read only when the corresponding independent value is absent.
    pub aim_multiplier: f32,
    /// Vertical sensitivity on its own (0 = fall back to sensitivity × yx_ratio).
    #[serde(default)]
    pub sensitivity_y: f32,
    /// Aim multiplier for the vertical axis (0 = use aim_multiplier for both).
    #[serde(default)]
    pub aim_multiplier_y: f32,
    /// 最小步进（鼠标 count）：小于它的移动被丢弃，抑制慢速抖动。
    #[serde(default)]
    pub min_step: f32,
    pub aim_button: Action,
    pub yx_ratio: f32,
    /// Response curve exponent. 1 = linear.
    pub curve: f32,
    /// Anti-deadzone: smallest stick value the game reacts to.
    pub deadzone: f32,
    pub deadzone_shape: DeadzoneShape,
    /// 0 = raw, 0.9 = very smooth.
    pub smoothing: f32,
    /// Keep the last stick value this long after the mouse stops (ms).
    pub hold_ms: f32,
    pub invert_y: bool,
}

impl Default for MouseSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            stick: Stick::Right,
            global_sensitivity: 1.0,
            sensitivity: 0.45,
            aim_sensitivity: 0.0,
            aim_sensitivity_y: 0.0,
            aim_multiplier: 1.65,
            sensitivity_y: 0.0,
            aim_multiplier_y: 0.0,
            min_step: 0.0,
            aim_button: Action::LeftTrigger,
            yx_ratio: 0.9,
            curve: 1.0,
            deadzone: 0.22,
            deadzone_shape: DeadzoneShape::Circle,
            smoothing: 0.25,
            hold_ms: 20.0,
            invert_y: false,
        }
    }
}

fn is_zero(value: &f32) -> bool { *value == 0.0 }

impl MouseSettings {
    pub fn view_vertical(&self) -> f32 {
        if self.sensitivity_y > 0.0 { self.sensitivity_y } else { self.sensitivity * self.yx_ratio }
    }

    pub fn aim_horizontal(&self) -> f32 {
        if self.aim_sensitivity > 0.0 { self.aim_sensitivity } else { self.sensitivity * self.aim_multiplier }
    }

    pub fn aim_vertical(&self) -> f32 {
        if self.aim_sensitivity_y > 0.0 { self.aim_sensitivity_y } else {
            self.view_vertical() * if self.aim_multiplier_y > 0.0 { self.aim_multiplier_y } else { self.aim_multiplier }
        }
    }

    fn preserve_aim_axes(&mut self) {
        self.aim_sensitivity = self.aim_horizontal();
        self.aim_sensitivity_y = self.aim_vertical();
    }

    /// Editing a view axis leaves the other view axis and both aim axes unchanged.
    pub fn set_view_horizontal(&mut self, value: f32) {
        if !value.is_finite() || value <= 0.0 { return; }
        self.preserve_aim_axes();
        self.sensitivity_y = self.view_vertical();
        self.sensitivity = value;
        self.yx_ratio = self.sensitivity_y / value;
    }

    pub fn set_view_vertical(&mut self, value: f32) {
        if !value.is_finite() || value <= 0.0 { return; }
        self.preserve_aim_axes();
        self.sensitivity_y = value;
        self.yx_ratio = value / self.sensitivity;
    }

    pub fn set_global_sensitivity(&mut self, value: f32) {
        if value.is_finite() && value > 0.0 { self.global_sensitivity = value; }
    }
}

fn default_walk() -> f32 {
    0.4
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "layer", rename_all = "camelCase")]
pub enum LayerTarget {
    Next,
    Target(String),
}

impl LayerTarget {
    pub fn label(&self) -> String {
        match self {
            Self::Next => crate::i18n::t("按顺序循环切换").into(),
            Self::Target(name) => crate::i18n::format_bilingual!("切换到 {}", "Switch to {}", crate::i18n::layer_name(name)),
        }
    }
}

/// Layer commands are profile shortcuts, independent of controller buttons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerShortcut {
    pub input: String,
    pub target: LayerTarget,
    /// Only old, layer-specific shortcuts need this scope. New shortcuts are global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_layer: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// Display name of the imported/created file; never used as a save path.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file_name: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing)]
    pub builtin: bool,
    #[serde(default)]
    pub mouse: MouseSettings,
    #[serde(default = "default_walk")]
    /// Legacy profile-wide setting, retained only for old configuration compatibility.
    pub walk_magnitude: f32,
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_shortcuts: Vec<LayerShortcut>,
}

impl Profile {
    pub fn layer_shortcut(&self, layer: usize, input: &str) -> Option<&LayerShortcut> {
        let find = |input: &str| {
            let name = self.layers.get(layer).map(|l| l.name.as_str());
            if let Some(shortcut) = self.layer_shortcuts.iter().find(|s| s.input == input && s.from_layer.as_deref() == name) {
                return Some(shortcut);
            }
            if self.layers.get(layer).into_iter().chain(self.layers.first().filter(|_| layer > 0))
                .any(|l| l.bindings.iter().any(|b| b.input == input)) { return None; }
            self.layer_shortcuts.iter().find(|s| s.input == input && s.from_layer.is_none())
        };
        find(input).or_else(|| {
            // An explicit sided binding (including a None mask) overrides a generic shortcut.
            if self.layers.get(layer).into_iter().chain(self.layers.first().filter(|_| layer > 0))
                .any(|l| l.bindings.iter().any(|b| b.input == input)) { return None; }
            match input {
            "LShift" | "RShift" => find("Shift"),
            "LCtrl" | "RCtrl" => find("Ctrl"),
            "LAlt" | "RAlt" => find("Alt"),
            "LWin" | "RWin" => find("Win"),
            _ => None,
        }})
    }

    pub fn set_layer_shortcut(&mut self, input: &str, target: Option<LayerTarget>) {
        self.layer_shortcuts.retain(|s| s.input != input);
        if let Some(target) = target {
            // An explicitly assigned layer key has one purpose in every layer.
            for layer in &mut self.layers { layer.bindings.retain(|b| b.input != input); }
            self.layer_shortcuts.push(LayerShortcut { input: input.into(), target, from_layer: None });
        }
    }

    pub fn remove_layer(&mut self, index: usize) {
        if index == 0 || index >= self.layers.len() { return; }
        let name = self.layers.remove(index).name;
        self.layer_shortcuts.retain(|s| s.from_layer.as_deref() != Some(&name)
            && s.target != LayerTarget::Target(name.clone()));
    }

    pub fn display_file_name(&self) -> String {
        if self.file_name.is_empty() { format!("{}.json", self.id) } else { self.file_name.clone() }
    }

    /// Make sure the profile is usable (at least one layer, valid layer references).
    pub fn normalize(mut self) -> Self {
        if self.layers.is_empty() {
            self.layers.push(Layer {
                name: "Default".into(),
                bindings: vec![],
            });
        }
        for (i, l) in self.layers.iter_mut().enumerate() {
            if l.name.trim().is_empty() {
                l.name = format!("Layer {}", i + 1);
            }
        }
        let names: Vec<String> = self.layers.iter().map(|l| l.name.clone()).collect();
        let mut legacy: Vec<(usize, String, String)> = Vec::new();
        for (li, l) in self.layers.iter_mut().enumerate() {
            for b in &mut l.bindings {
                b.normalize_combo();
                if b.action == Action::Walk { b.walk = Some(b.walk_settings(self.walk_magnitude)); }
                if let Some(target) = b.switch_layer.take() {
                    if b.action == Action::None && !b.input.is_empty() && names.contains(&target) {
                        legacy.push((li, b.input.clone(), target));
                    }
                }
            }
        }
        let mut inputs = Vec::new();
        for (_, input, _) in &legacy { if !inputs.contains(input) { inputs.push(input.clone()); } }
        for input in inputs {
            if self.layer_shortcuts.iter().any(|s| s.input == input) { continue; }
            let entries: Vec<_> = legacy.iter().filter(|(_, key, _)| key == &input).collect();
            let cycle = self.layers.len() > 1 && entries.len() == self.layers.len()
                && entries.iter().all(|(li, _, target)| target == &names[(li + 1) % names.len()]);
            if cycle {
                self.layer_shortcuts.push(LayerShortcut { input: input.clone(), target: LayerTarget::Next, from_layer: None });
            } else {
                for (li, _, target) in entries {
                    self.layer_shortcuts.push(LayerShortcut { input: input.clone(), target: LayerTarget::Target(target.clone()),
                        from_layer: (*li != 0).then(|| names[*li].clone()) });
                }
            }
            for (li, l) in self.layers.iter_mut().enumerate() {
                if legacy.iter().any(|(source, key, _)| *source == li && key == &input) {
                    l.bindings.retain(|b| b.input != input || b.action != Action::None);
                }
            }
        }
        self.layer_shortcuts.retain(|s| !s.input.is_empty() && !matches!(s.input.as_str(), "F6" | "F7" | "F8" | "F11")
            && s.from_layer.as_ref().is_none_or(|name| names.contains(name))
            && match &s.target { LayerTarget::Next => true, LayerTarget::Target(name) => names.contains(name) });
        if self.name.trim().is_empty() {
            self.name = "Profile".into();
        }
        self
    }
}

// ---------------------------------------------------------------------------
// Built-in profiles

fn b(input: &str, action: Action) -> Binding {
    Binding {
        input: input.into(),
        action,
        extra_actions: Vec::new(), walk: (action == Action::Walk).then_some(WalkSettings::default()),
        mode: BindMode::Hold,
        switch_layer: None,
        label: String::new(),
    }
}
fn bm(input: &str, action: Action, mode: BindMode) -> Binding {
    Binding {
        input: input.into(),
        action,
        extra_actions: Vec::new(), walk: None,
        mode,
        switch_layer: None,
        label: String::new(),
    }
}
fn wasd() -> Vec<Binding> {
    vec![
        b("W", Action::LeftStickUp).named("前进"),
        b("S", Action::LeftStickDown).named("Back"),
        b("A", Action::LeftStickLeft).named("Left"),
        b("D", Action::LeftStickRight).named("Right"),
    ]
}
fn arrows_dpad() -> Vec<Binding> {
    vec![
        b("Up", Action::DPadUp),
        b("Down", Action::DPadDown),
        b("Left", Action::DPadLeft),
        b("Right", Action::DPadRight),
    ]
}



/// GTA VI on foot, with V as a simultaneous L3 + R3 shortcut.
fn gta6_on_foot() -> Vec<Binding> {
    let mut v = wasd();
    v.extend([
        b("Shift", Action::A).named("Sprint"),
        b("Space", Action::X).named("Jump"),
        b("F", Action::Y).named("上车"),
        b("Mouse2", Action::LeftTrigger).named("瞄准"),
        b("Mouse0", Action::RightTrigger).named("射击"),
        b("Mouse3", Action::LeftShoulder).named("Weapon wheel (LB)"),
        b("Mouse4", Action::RightShoulder).named("Cover (RB)"),
        b("R", Action::B).named("换弹/近战"),
        // Held: the left stick stays pressed in (L3) while Ctrl is down, for running.
        b("Ctrl", Action::LeftThumb).named("跑步L3"),
        b("C", Action::RightThumb).named("回头看"),
        Binding { extra_actions: vec![Action::RightThumb], walk: None, ..b("V", Action::LeftThumb).named("专注模式") },
        b("M", Action::View).named("地图"),
        b("Up", Action::DPadUp).named("十字键上"),
        b("Down", Action::DPadDown).named("十字键下"),
        b("Left", Action::DPadLeft).named("十字键左"),
        b("Right", Action::DPadRight).named("十字键右"),
        b("Alt", Action::Walk).named("慢慢走"),
        b("Escape", Action::Menu).named("暂停"),
        b("Home", Action::Nexus).named("Xbox导航"),
    ]);
    v
}

/// GTA VI in vehicles. Same rule; the side buttons stay LB/RB (drive-by aim / shoot), and the
/// mouse buttons are explicitly unused so they don't fall back to on-foot aim/shoot (LT/RT,
/// which W/S already use here).
fn gta6_vehicle() -> Vec<Binding> {
    vec![
        bm("W", Action::RightTrigger, BindMode::DoubleTapRamp).named("油门：单按全速 / 双击渐进"),
        b("S", Action::LeftTrigger).named("刹车/倒车"),
        b("A", Action::LeftStickLeft).named("Left"),
        b("D", Action::LeftStickRight).named("Right"),
        b("Shift", Action::A).named("A"),
        b("Space", Action::X).named("X"),
        b("Ctrl", Action::LeftStickDown).named("后仰"),
        b("F", Action::Y).named("下车"),
        b("Mouse3", Action::LeftShoulder).named("车内瞄准 (LB)"),
        b("Mouse4", Action::RightShoulder).named("手刹/车内射击 (RB)"),
        b("Mouse0", Action::None).named("车内不使用"),
        b("Mouse2", Action::None).named("车内不使用"),
        b("H", Action::LeftThumb).named("Horn"),
        b("C", Action::RightThumb).named("回头看"),
        b("M", Action::View).named("地图"),
        b("Up", Action::DPadUp).named("十字键上"),
        b("Down", Action::DPadDown).named("十字键下"),
        b("Left", Action::DPadLeft).named("十字左·电台"),
        b("Right", Action::DPadRight).named("十字右（车灯）"),
        b("R", Action::B).named("电影视角"),
    ]
}

pub fn builtin_profiles() -> Vec<Profile> {
    let gta_mouse = MouseSettings {
        sensitivity: 0.42,
        deadzone: 0.2,
        aim_multiplier: 1.65,
        ..Default::default()
    };
    // GTA VI: Shift = A, Space = X, mouse back button = LB, forward = RB.
    let gta_vi = Profile {
        id: "gta-vi".into(),
        name: "GTA VI".into(),
        file_name: String::new(),
        game: "侠盗猎车手6".into(),
        notes: "载具 W 单按并按住为 100% 油门；300 毫秒内双击并按住第二下，从 20% 用 1.5 秒线性升到 100%，松开归零。F 只发送上下车按键，不自动切图层；` 键独立循环切换图层。基础键位沿用现有 Xbox 方案，游戏内动作需实测确认。".into(),
        layers: vec![
            Layer { name: "步行".into(), bindings: gta6_on_foot() },
            Layer { name: "载具".into(), bindings: gta6_vehicle() },
        ],
        builtin: true,
        mouse: gta_mouse.clone(),
        walk_magnitude: 0.4,
        layer_shortcuts: vec![LayerShortcut { input: "Backtick".into(), target: LayerTarget::Next, from_layer: None }],
    };
    let mut menu = arrows_dpad();
    menu.extend([
        b("W", Action::DPadUp),
        b("S", Action::DPadDown),
        b("A", Action::DPadLeft),
        b("D", Action::DPadRight),
        b("Enter", Action::A).named("Select"),
        b("Space", Action::A).named("Select"),
        b("Mouse0", Action::A),
        b("Backspace", Action::B).named("Back"),
        b("Mouse2", Action::B),
        b("X", Action::X),
        b("Y", Action::Y),
        b("Q", Action::LeftShoulder).named("上一个标签"),
        b("E", Action::RightShoulder).named("下一个标签"),
        b("PageUp", Action::LeftTrigger),
        b("PageDown", Action::RightTrigger),
        bm("WheelUp", Action::DPadUp, BindMode::Tap),
        bm("WheelDown", Action::DPadDown, BindMode::Tap),
        b("Tab", Action::View).named("View"),
        b("Escape", Action::Menu).named("暂停"),
        b("M", Action::Menu).named("地图"),
        b("Home", Action::Nexus).named("Xbox导航"),
        b("G", Action::Nexus),
    ]);
    let dashboard = Profile {
        id: "xbox-dashboard".into(),
        name: "Xbox菜单".into(),
        file_name: String::new(),
        game: "Xbox主页、导航与菜单".into(),
        notes: "用键盘在游戏机里导航，滚轮滚动。".into(),
        builtin: true,
        mouse: MouseSettings {
            enabled: false,
            ..Default::default()
        },
        walk_magnitude: 0.5,
        layer_shortcuts: Vec::new(),
        layers: vec![Layer {
            name: "Default".into(),
            bindings: menu,
        }],
    };

    vec![gta_vi, dashboard].into_iter().map(Profile::normalize).collect()
}

/// Human-friendly name for an input code.
pub fn input_label(code: &str) -> String {
    let label: String = match code {
        "Mouse0" => "左键".into(),
        "Mouse1" => "中键".into(),
        "Mouse2" => "右键".into(),
        "Mouse3" => "后退键".into(),
        "Mouse4" => "前进键".into(),
        "WheelUp" => "上滚".into(),
        "WheelDown" => "滚轮下".into(),
        "Up" => "上键".into(),
        "Down" => "方向下".into(),
        "Left" => "方向左".into(),
        "Right" => "方向右".into(),
        "LShift" => "左 Shift".into(),
        "RShift" => "右 Shift".into(),
        "LCtrl" => "左 Ctrl".into(),
        "RCtrl" => "右 Ctrl".into(),
        "LAlt" => "左 Alt".into(),
        "RAlt" => "右 Alt".into(),
        "LWin" => "左 Win".into(),
        "RWin" => "右 Win".into(),
        "Backtick" => "`(1左边)".into(),
        "OpenBracket" => "[".into(),
        "CloseBracket" => "]".into(),
        "" => "—".into(),
        other => other.to_string(),
    };
    crate::i18n::t(&label).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn playstation_names_swap_only_xbox_button_names() {
        assert_eq!(playstation_label("掩体 (RB)"), "掩体 (R1)");
        assert_eq!(playstation_label("武器轮盘 (LB)"), "武器轮盘 (L1)");
        assert_eq!(playstation_label("车内瞄准 (LB)"), "车内瞄准 (L1)");
        assert_eq!(playstation_label("A"), "Cross");
        assert_eq!(playstation_label("Xbox导航"), "PS 键");
        assert_eq!(playstation_label("跑步L3"), "跑步L3", "L3/R3 are the same on both");
        assert_eq!(playstation_label("冲刺"), "冲刺");
        assert_eq!(playstation_label("Lobby"), "Lobby", "only whole tokens in brackets change");
    }

    #[test]
    fn gta_vi_one_key_per_button() {
        let p = builtin_profiles()
            .into_iter()
            .find(|p| p.id == "gta-vi")
            .unwrap();
        for layer in &p.layers {
            let mut inputs = HashSet::new();
            let mut actions = HashSet::new();
            for bnd in &layer.bindings {
                assert!(
                    inputs.insert(bnd.input.clone()),
                    "{}: key {} bound twice",
                    layer.name,
                    bnd.input
                );
                if bnd.action != Action::None && bnd.extra_actions.is_empty() {
                    assert!(
                        actions.insert(bnd.action),
                        "{}: {:?} on two keys",
                        layer.name,
                        bnd.action
                    );
                }
            }
        }
        let foot = &p.layers[0].bindings;
        let find = |k: &str| foot.iter().find(|bnd| bnd.input == k).unwrap().action;
        assert_eq!(find("Shift"), Action::A);
        assert_eq!(find("Space"), Action::X);
        assert_eq!(find("Mouse3"), Action::LeftShoulder);
        assert_eq!(find("Mouse4"), Action::RightShoulder);
        assert_eq!(find("M"), Action::View);
        // Ctrl holds the left stick in (L3) for running, for as long as it's held.
        let ctrl = foot.iter().find(|bnd| bnd.input == "Ctrl").unwrap();
        assert_eq!((ctrl.action, ctrl.mode), (Action::LeftThumb, BindMode::Hold));
        let focus = foot.iter().find(|bnd| bnd.input == "V").unwrap();
        assert_eq!(focus.actions().collect::<Vec<_>>(), vec![Action::LeftThumb, Action::RightThumb]);
        for layer in &p.layers {
            let key = |k: &str| {
                layer
                    .bindings
                    .iter()
                    .find(|bnd| bnd.input == k)
                    .map(|bnd| bnd.action)
            };
            assert_eq!(key("Up"), Some(Action::DPadUp));
            assert_eq!(key("Down"), Some(Action::DPadDown));
            assert_eq!(key("Left"), Some(Action::DPadLeft));
            assert_eq!(key("Right"), Some(Action::DPadRight));
        }
    }
}
