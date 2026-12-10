//! Runtime mouse geometry and renderer. Coordinates are fractions of a 894×1255 canvas.
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::{Mutex, OnceLock}};

const NAMES: [&str; 7] = ["机身", "掌托", "左键", "右键", "中键", "辅助键 2", "辅助键 1"];
// The front (upper) side button is XBUTTON2/Forward; the rear is XBUTTON1/Back.
const CODES: [&str; 5] = ["Mouse0", "Mouse2", "Mouse1", "Mouse4", "Mouse3"];
const SHELL: Color32 = Color32::from_rgb(250, 248, 244);
const EDGE: Color32 = Color32::from_rgb(197, 192, 180);
const INK: Color32 = Color32::from_rgb(51, 49, 46);
const ASPECT: f32 = 894.0 / 1255.0;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Part {
    rect: [f32; 4],
    /// NW, NE, SW, SE, relative to the shorter side. Each corner is independent.
    radii: [f32; 4],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct MouseLayout {
    version: u32,
    parts: [Part; 7],
    split: f32,
    outlines: bool,
    gradient: bool,
    labels: bool,
    extras: Vec<(u8, [f32; 4], [f32; 4])>,
    paths: Vec<Vec<[f32; 2]>>,
}

impl Default for MouseLayout {
    fn default() -> Self {
        let part = |rect, radii| Part { rect, radii };
        Self {
            version: 2,
            parts: [
                part([0.154, 0.019, 0.916, 0.985], [0.5; 4]),
                part([0.200, 0.449, 0.872, 0.933], [0.0, 0.0, 0.45, 0.45]),
                part([0.200, 0.060, 0.484, 0.404], [0.90, 0.0, 0.0, 0.0]),
                part([0.586, 0.060, 0.870, 0.404], [0.0, 0.90, 0.0, 0.0]),
                part([0.495, 0.170, 0.571, 0.311], [0.5; 4]),
                part([0.112, 0.284, 0.181, 0.421], [0.25; 4]),
                part([0.112, 0.455, 0.181, 0.592], [0.25; 4]),
            ],
            split: 0.426,
            outlines: true,
            gradient: true,
            labels: true,
            extras: Vec::new(),
            paths: Vec::new(),
        }
    }
}

fn layout() -> &'static Mutex<MouseLayout> {
    static DATA: OnceLock<Mutex<MouseLayout>> = OnceLock::new();
    DATA.get_or_init(|| Mutex::new(MouseLayout::default()))
}

fn layout_path() -> PathBuf {
    if let Some(path) = std::env::var_os("XSTREAM_LAYOUT_PATH") {
        return path.into();
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("mouse_layout.json")))
        .unwrap_or_else(|| PathBuf::from("mouse_layout.json"))
}

/// The old exporter wrote trailing commas. Accept those without modifying strings.
fn legacy_json(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let (mut quoted, mut escaped) = (false, false);
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if quoted {
            out.push(c);
            if escaped { escaped = false; }
            else if c == '\\' { escaped = true; }
            else if c == '"' { quoted = false; }
        } else {
            if c == '"' { quoted = true; }
            if c == ',' && chars[i + 1..].iter().find(|c| !c.is_whitespace()).is_some_and(|c| *c == '}' || *c == ']') {
                continue;
            }
            out.push(c);
        }
    }
    out
}

fn validate(l: &MouseLayout) -> Result<(), String> {
    let valid_rect = |r: &[f32; 4]| r.iter().all(|v| v.is_finite() && (-0.5..=1.5).contains(v))
        && r[2] - r[0] >= 0.008 && r[3] - r[1] >= 0.008;
    let valid_radius = |r: &[f32; 4]| r.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v));
    if l.version != 2 { return Err(crate::i18n::t("不支持这个布局版本").into()); }
    if !l.split.is_finite() || !(0.0..=1.0).contains(&l.split) { return Err(crate::i18n::t("分界线位置应在 0–100% 之间").into()); }
    for (i, p) in l.parts.iter().enumerate() {
        if !valid_rect(&p.rect) || !valid_radius(&p.radii) { return Err(crate::i18n::format_bilingual!("{} 的尺寸或圆角无效", "Invalid size or corner radius for {}", crate::i18n::t(NAMES[i]))); }
    }
    for (kind, r, radii) in &l.extras {
        if *kind > 3 || !valid_rect(r) || !valid_radius(radii) { return Err(crate::i18n::t("额外形状参数无效").into()); }
    }
    for pts in &l.paths {
        if pts.len() < 2 || pts.iter().flatten().any(|v| !v.is_finite() || !(-0.5..=1.5).contains(v)) {
            return Err(crate::i18n::t("曲线坐标无效").into());
        }
    }
    Ok(())
}

fn decode(text: &str) -> Result<MouseLayout, String> {
    let v: serde_json::Value = serde_json::from_str(&legacy_json(text.trim_start_matches('\u{feff}'))).map_err(|e| e.to_string())?;
    let l = if v.get("version").is_some() {
        serde_json::from_value(v).map_err(|e| crate::i18n::format_bilingual!("布局格式错误：{e}", "Invalid layout format: {e}"))?
    } else {
        let mut l = MouseLayout::default();
        let keys = ["机身(形状)", "掌托(形状)", "左键", "右键", "中键(形状)", "辅2", "辅1"];
        let mut known = false;
        for (i, key) in keys.iter().enumerate() {
            if let Some(a) = v.get(key) {
                l.parts[i].rect = serde_json::from_value(a.clone()).map_err(|e| format!("{key}: {e}"))?;
                known = true;
            }
        }
        if !known { return Err(crate::i18n::t("没有找到鼠标布局数据").into()); }
        if v.get("中键(形状)").is_none() {
            if let Some(a) = v.get("中键") { l.parts[4].rect = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?; }
        }
        if let Some(r) = v.get("圆角") {
            for (key, ids) in [("body", &[0][..]), ("palm", &[1][..]), ("btn", &[2, 3][..]), ("mid", &[4][..]), ("side", &[5, 6][..])] {
                if let Some(value) = r.get(key).and_then(|v| v.as_f64()) {
                    for &i in ids { l.parts[i].radii = [value.clamp(0.0, 1.0) as f32; 4]; }
                }
            }
        }
        for i in 1..=100 {
            if let Some(v) = v.get(format!("形状{i}")) {
                let kind = v.get("kind").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
                let rect = serde_json::from_value(v["rect"].clone()).map_err(|e| e.to_string())?;
                let radius = match v.get("radius") {
                    Some(serde_json::Value::Array(_)) => serde_json::from_value(v["radius"].clone()).map_err(|e| e.to_string())?,
                    Some(v) => [v.as_f64().unwrap_or(0.0) as f32; 4],
                    None => [0.0; 4],
                };
                l.extras.push((kind, rect, radius));
            }
            if let Some(v) = v.get(format!("曲线{i}")) {
                l.paths.push(serde_json::from_value(v.clone()).map_err(|e| e.to_string())?);
            }
        }
        l
    };
    validate(&l)?;
    Ok(l)
}

fn read_layout() -> Result<MouseLayout, String> {
    let path = layout_path();
    decode(&std::fs::read_to_string(&path).map_err(|e| crate::i18n::format_bilingual!("读取 {} 失败：{e}", "Could not read {}: {e}", path.display()))?)
}

pub(crate) fn load_mouse_layout() {
    let path = layout_path();
    if path.exists() {
        match read_layout() {
            Ok(l) => *layout().lock().unwrap() = l,
            Err(e) => {
                log::warn!("{e}");
            }
        }
    }
}

fn mapped(canvas: Rect, f: [f32; 4]) -> Rect {
    Rect::from_min_max(pos2(canvas.left() + canvas.width() * f[0], canvas.top() + canvas.height() * f[1]),
        pos2(canvas.left() + canvas.width() * f[2], canvas.top() + canvas.height() * f[3]))
}

/// Float paths avoid the u8 radius cap when the preview is enlarged.
fn outline(rect: Rect, radii: [f32; 4]) -> Vec<Pos2> {
    let u = rect.width().min(rect.height());
    let mut r = radii.map(|r| r * u);
    let scale = [
        rect.width() / (r[0] + r[1]).max(0.001), rect.width() / (r[2] + r[3]).max(0.001),
        rect.height() / (r[0] + r[2]).max(0.001), rect.height() / (r[1] + r[3]).max(0.001),
    ].into_iter().fold(1.0f32, f32::min);
    for r in &mut r { *r *= scale; }
    let mut points = Vec::new();
    for (center, radius, start) in [
        (pos2(rect.left() + r[0], rect.top() + r[0]), r[0], std::f32::consts::PI),
        (pos2(rect.right() - r[1], rect.top() + r[1]), r[1], -std::f32::consts::FRAC_PI_2),
        (pos2(rect.right() - r[3], rect.bottom() - r[3]), r[3], 0.0),
        (pos2(rect.left() + r[2], rect.bottom() - r[2]), r[2], std::f32::consts::FRAC_PI_2),
    ] {
        for j in 0..=24 {
            let a = start + j as f32 / 24.0 * std::f32::consts::FRAC_PI_2;
            points.push(center + vec2(a.cos(), a.sin()) * radius);
        }
    }
    points
}

fn point_inside(point: Pos2, polygon: &[Pos2]) -> bool {
    let mut inside = false;
    let mut prev = polygon[polygon.len() - 1];
    for &next in polygon {
        if (prev.y > point.y) != (next.y > point.y)
            && point.x < (next.x - prev.x) * (point.y - prev.y) / (next.y - prev.y) + prev.x { inside = !inside; }
        prev = next;
    }
    inside
}

fn shade(p: &Painter, rect: Rect, radii: [f32; 4], amount: f32) {
    // A fan with concentric rings gives a continuous pale red edge fading into the shell.
    let points = outline(rect, radii);
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), Color32::TRANSPARENT);
    let n = points.len();
    for ring in 1..=12 {
        let t = ring as f32 / 12.0;
        let alpha = (48.0 * t.powi(4) * amount) as u8;
        for &pt in &points {
            mesh.colored_vertex(rect.center() + (pt - rect.center()) * t,
                Color32::from_rgba_unmultiplied(215, 105, 86, alpha));
        }
        let start = 1 + (ring - 1) * n;
        for i in 0..n {
            let j = (i + 1) % n;
            if ring == 1 { mesh.add_triangle(0, (start + i) as u32, (start + j) as u32); }
            else {
                let prev = start - n;
                mesh.add_triangle((prev + i) as u32, (start + i) as u32, (start + j) as u32);
                mesh.add_triangle((prev + i) as u32, (start + j) as u32, (prev + j) as u32);
            }
        }
    }
    p.add(Shape::mesh(mesh));
}

fn draw(p: &Painter, canvas: Rect, l: &MouseLayout) {
    let body = mapped(canvas, l.parts[0].rect);
    p.add(Shape::convex_polygon(outline(body, l.parts[0].radii), SHELL, Stroke::new(1.3, EDGE)));
    if l.outlines {
        for i in [1, 2, 3] {
            let part = &l.parts[i];
            let r = mapped(canvas, part.rect);
            if l.gradient { shade(p, r, part.radii, 1.0); }
            p.add(Shape::closed_line(outline(r, part.radii), Stroke::new(1.05, INK)));
        }
    }
    let sy = canvas.top() + l.split * canvas.height();
    p.line_segment([pos2(body.left() + body.width() * 0.12, sy), pos2(body.right() - body.width() * 0.12, sy)], Stroke::new(1.4, EDGE));
    let mx = mapped(canvas, l.parts[4].rect).center().x;
    p.line_segment([pos2(mx, body.top() + body.height() * 0.05), pos2(mx, sy)], Stroke::new(1.4, EDGE));
    for i in [4, 5, 6] {
        let part = &l.parts[i];
        let r = mapped(canvas, part.rect);
        p.add(Shape::convex_polygon(outline(r.expand(1.1), part.radii), Color32::from_rgb(222, 217, 205), Stroke::new(1.3, EDGE)));
        if l.outlines { p.add(Shape::closed_line(outline(r.shrink(1.0), part.radii), Stroke::new(0.95, INK))); }
    }
    for &(kind, f, radii) in &l.extras {
        let r = mapped(canvas, f);
        match kind {
            1 => {
                let pts = (0..=80).map(|i| { let a = i as f32 / 80.0 * std::f32::consts::TAU;
                    r.center() + vec2(a.cos() * r.width() * 0.5, a.sin() * r.height() * 0.5) }).collect();
                p.add(Shape::closed_line(pts, Stroke::new(1.0, INK)));
            }
            3 => { p.line_segment([r.min, r.max], Stroke::new(1.0, INK)); }
            _ => { p.add(Shape::closed_line(outline(r, radii), Stroke::new(1.0, INK))); }
        }
    }
    for pts in &l.paths {
        let pts = pts.iter().map(|q| pos2(canvas.left() + canvas.width() * q[0], canvas.top() + canvas.height() * q[1])).collect();
        p.add(Shape::line(pts, Stroke::new(1.1, INK)));
    }
}

fn label_anchor(canvas: Rect, l: &MouseLayout, i: usize) -> (Pos2, Align2) {
    let r = mapped(canvas, l.parts[i].rect);
    match i {
        5 | 6 => (pos2(r.left() - canvas.width() * 0.018, r.center().y), Align2::RIGHT_CENTER),
        2 | 3 => (pos2(r.center().x, r.top() + r.height() * 0.27), Align2::CENTER_CENTER),
        _ => (r.center(), Align2::CENTER_CENTER),
    }
}

pub(crate) fn mouse_picture_sized(ui: &mut Ui, width: f32, look: &dyn Fn(&str) -> (bool, String, String), sel: Option<&str>) -> (Option<&'static str>, Rect) {
    let w = width * 0.80;
    let h = w / ASPECT;
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let canvas = r.translate(vec2(1.0, -19.0));
    let l = layout().lock().unwrap().clone();
    let p = ui.painter();
    draw(p, canvas, &l);
    let mut hit = None;
    for (z, code) in CODES.iter().enumerate() {
        let i = z + 2;
        let part = &l.parts[i];
        let r = mapped(canvas, part.rect);
        let resp = ui.interact(r, ui.scope_id().with(("mouse-region", code)), Sense::click());
        let inside = resp.hover_pos().is_some_and(|pt| point_inside(pt, &outline(r, part.radii)));
        if resp.clicked() && ui.ctx().pointer_interact_pos().is_some_and(|pt| point_inside(pt, &outline(r, part.radii))) { hit = Some(*code); }
        if inside {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            shade(p, r, part.radii, 1.7);
        }
        if sel == Some(*code) { p.add(Shape::closed_line(outline(r.expand(1.7), part.radii), Stroke::new(1.6, crate::theme::SIGNAL))); }
        if l.labels {
            let (pt, align) = label_anchor(canvas, &l, i);
            let (bound, chip, note) = look(code);
            let fs = if i >= 5 { 10.5 } else if i == 4 { 9.0 } else { 12.0 };
            // The narrow wheel uses a short name; side labels sit outside their capsules.
            p.text(pt - vec2(0.0, if bound { 10.0 } else { 0.0 }), align, if i == 4 && crate::i18n::is_en() { "Mid" } else { crate::i18n::t(NAMES[i]) }, FontId::proportional(fs), INK);
            if bound {
                p.text(pt + vec2(0.0, 4.0), align, chip, FontId::proportional(10.0), crate::theme::SIGNAL_TEXT);
                if i != 4 { p.text(pt + vec2(0.0, 17.0), align, note, FontId::proportional(9.0), crate::theme::LABEL); }
            }
        }
    }
    if l.labels {
        let (pt, _) = label_anchor(canvas, &l, 1);
        let (bound, chip, note) = look("__stick__");
        ui.painter().text(pt, Align2::CENTER_CENTER, crate::i18n::t("鼠标"), FontId::proportional(12.0), INK);
        if bound {
            ui.painter().text(pt + vec2(0.0, 16.0), Align2::CENTER_CENTER, chip, FontId::proportional(11.0), crate::theme::SIGNAL_TEXT);
            ui.painter().text(pt + vec2(0.0, 30.0), Align2::CENTER_CENTER, note, FontId::proportional(10.0), crate::theme::LABEL);
        }
    }
    (hit, canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn layout_roundtrip_keeps_all_geometry_and_styles() {
        let mut l = MouseLayout::default();
        l.parts[2].rect[0] += 0.015;
        l.parts[1].radii = [0.0, 0.0, 0.42, 0.47];
        l.extras.push((1, [0.3, 0.6, 0.7, 0.8], [0.0; 4]));
        l.paths.push(vec![[0.2, 0.3], [0.4, 0.6]]);
        l.labels = false;
        assert_eq!(decode(&serde_json::to_string_pretty(&l).unwrap()).unwrap(), l);
    }
    #[test]
    fn legacy_trailing_commas_and_geometry_are_imported() {
        let l = decode(r#"{"左键":[0.2,0.06,0.48,0.4],"中键":[0.49,0.17,0.57,0.31],"掌托(形状)":[0.2,0.45,0.87,0.93],}"#).unwrap();
        assert_eq!(l.parts[2].rect, [0.2,0.06,0.48,0.4]);
        assert_eq!(l.parts[4].rect, [0.49,0.17,0.57,0.31]);
        assert_eq!(legacy_json(r#"{"s":"a,}",}"#), r#"{"s":"a,}"}"#);
    }
    #[test]
    fn invalid_geometry_is_rejected_instead_of_reaching_painter() {
        let mut l = MouseLayout::default();
        l.parts[0].rect[2] = l.parts[0].rect[0];
        assert!(decode(&serde_json::to_string(&l).unwrap()).is_err());
        assert!(decode(r#"{"unknown":2}"#).is_err());
    }
    #[test]
    fn imported_old_layout_file_remains_readable() {
        let text = r#"{"机身(形状)":[0.1273,-0.0515,1.0056,0.8348],"左键":[0.2520,0.0269,0.5114,0.3777],}"#;
        let l = decode(text).unwrap();
        assert!((l.parts[0].rect[0] - 0.1273).abs() < 0.00001);
    }
    #[test]
    fn curved_hit_testing_excludes_outside_corners() {
        let r = Rect::from_min_max(pos2(0.0, 0.0), pos2(200.0, 300.0));
        let polygon = outline(r, [0.9, 0.0, 0.0, 0.0]);
        assert!(!point_inside(pos2(1.0, 1.0), &polygon));
        assert!(point_inside(pos2(100.0, 200.0), &polygon));
    }
    #[test]
    fn upper_side_region_is_forward_and_lower_is_back_for_both_paint_and_clicks() {
        let ctx = egui::Context::default();
        let mut canvas = Rect::NOTHING;
        let mut hit = None;
        let mut seen = Vec::new();
        let frame = |events: Vec<egui::Event>, canvas: &mut Rect, hit: &mut Option<&'static str>, seen: &mut Vec<String>| {
            let _ = crate::test_frame(&ctx, egui::RawInput { events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700.0, 800.0))), ..Default::default() }, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let codes = std::cell::RefCell::new(Vec::new());
                    let result = mouse_picture_sized(ui, 400.0, &|code| {
                        codes.borrow_mut().push(code.to_string()); (false, String::new(), String::new())
                    }, None);
                    *hit = result.0; *canvas = result.1; *seen = codes.into_inner();
                });
            });
        };
        frame(vec![], &mut canvas, &mut hit, &mut seen);
        assert!(seen.iter().position(|c| c == "Mouse4") < seen.iter().position(|c| c == "Mouse3"));
        let l = layout().lock().unwrap().clone();
        for (part, expected) in [(5, "Mouse4"), (6, "Mouse3")] {
            let pos = mapped(canvas, l.parts[part].rect).center();
            let event = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary,
                pressed, modifiers: Default::default() };
            frame(vec![egui::Event::PointerMoved(pos), event(true)], &mut canvas, &mut hit, &mut seen);
            frame(vec![event(false)], &mut canvas, &mut hit, &mut seen);
            assert_eq!(hit, Some(expected));
        }
    }

}
