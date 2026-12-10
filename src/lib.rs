//! X流柄 / XStreamPad — XBOX Streaming & Mapping Control Pad.
//! Xbox 串流 + 键鼠映射手柄。

pub mod i18n;
pub mod keys;
mod native_input;
mod native_cursor;
mod input_timing;
mod local_controller;
pub mod vigem;
pub mod audio;
pub mod auth;
mod credential_store;
pub mod chime;
pub mod mapper;
pub mod packet;
pub mod profile;
pub mod storage;
pub mod stream;
pub mod glpipe;
pub mod pacing;
pub mod testvideo;
pub mod video;
#[cfg(windows)]
pub mod hwdecode;
pub mod xhome;
pub mod ps_discovery;
pub mod ps;

/// Pick the TLS crypto backend once (several dependencies enable different ones).
pub fn init_crypto() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

mod mouse_layout;
mod support;
pub mod app;
pub mod keyboard;
pub mod padview;
pub mod theme;

pub mod branding;

mod desktop_cn;
mod tutorial;
mod feature_guide;
pub use desktop_cn::tray::primary_instance;
pub use desktop_cn::uninstall_test as uninstall_test_cn;

/// Headless tests inspect widget output without installing a texture renderer.
#[cfg(test)]
fn test_frame(ctx: &egui::Context, input: egui::RawInput, draw: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
    let mut out = ctx.run_ui(input, draw);
    out.textures_delta.clear();
    out
}
