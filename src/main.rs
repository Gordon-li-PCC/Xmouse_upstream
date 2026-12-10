#![cfg_attr(
    target_os = "windows",
    windows_subsystem = "windows"
)]

use xstreampad::app::{Options, XStreamPadApp};

fn main() -> eframe::Result {
    if std::env::args().any(|a|a=="--uninstall-cn"){xstreampad::uninstall_test_cn();return Ok(());}
    let mut logger=env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("info,webrtc=warn,webrtc_ice=warn,webrtc_sctp=warn"),
    );
    if std::env::args().any(|a|a=="--diagnose-background") {
        if let Some(file)=std::env::current_exe().ok().and_then(|p|std::fs::OpenOptions::new()
            .create(true).append(true).open(p.with_file_name("后台诊断.log")).ok()) {
            logger.target(env_logger::Target::Pipe(Box::new(file)));
            logger.filter_module("xstreampad",log::LevelFilter::Debug);
        }
    }
    logger.init();
    log::debug!("network test desktop starting");
    let Some(_instance)=xstreampad::primary_instance() else{return Ok(());};
    // Windows wakes timers every ~15.6 ms by default, so a "120 Hz" input loop really ran at
    // ~64 Hz with uneven gaps. Ask for 1 ms resolution for as long as X流柄 runs.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
    let args: Vec<String> = std::env::args().collect();
    let opts = Options {
        play: args.iter().any(|a| a == "--play"),
    };

    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("X流柄")
            .with_icon(xstreampad::branding::window_icon())
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([360.0, 220.0]),
        // Process input as soon as it arrives instead of waiting for the next display refresh.
        glow_options: egui_glow::GlowConfiguration {
            vsync: false,
            ..Default::default()
        },
        persistence_path: Some(xstreampad::storage::Storage::default_dir().join("app.ron")),
        // Always open at the normal size on screen: a remembered position can point off-screen
        // (another monitor, or Windows' -32000 "minimised" spot) and the window seems gone.
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "X流柄",
        native,
        Box::new(move |cc| Ok(Box::new(XStreamPadApp::new(cc, opts)))),
    )
}
