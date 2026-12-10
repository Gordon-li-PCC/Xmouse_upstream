//! Shared, embedded release artwork. Regenerate with tools/make-icons.py.
const RGBA: &[u8] = include_bytes!("../assets/branding/logo-256.rgba");

pub fn window_icon() -> egui::IconData {
    egui::IconData { rgba: RGBA.to_vec(), width: 256, height: 256 }
}

pub fn logo_image() -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([256, 256], RGBA)
}
