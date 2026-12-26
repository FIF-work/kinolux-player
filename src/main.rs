//! Kinolux Player entry point.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai_interp;
mod config;
mod i18n;
mod media;
mod mpv;
mod nvidia_drs;
mod ui;
mod win_native;

use eframe::egui;
use ui::app::KinoluxApp;

fn install_panic_logger() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log_path = config::config_dir().join("crash.log");
        let bt = std::backtrace::Backtrace::force_capture();
        let entry = format!(
            "\n=== Kinolux Player Panic ===\n{}\nBacktrace:\n{}\n",
            info, bt
        );
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
        prev(info);
    }));
}

fn main() -> eframe::Result<()> {
    install_panic_logger();
    win_native::init_app_user_model_id();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    // Support opening a video/audio file via command line or OS "Open With".
    // Optional flags: --panel, --tab <video|audio|subtitle|ai|playlist|settings>, --stats
    let mut initial_file: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--tab" | "--panel" | "--stats" => {
                if arg == "--tab" {
                    let _ = args.next();
                }
            }
            other if !other.starts_with("--") && initial_file.is_none() => {
                initial_file = Some(other.to_string());
            }
            _ => {}
        }
    }

    let icon = egui::IconData {
        rgba: include_bytes!("../assets/icon_64.rgba").to_vec(),
        width: 64,
        height: 64,
    };

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("Kinolux Player")
            .with_icon(std::sync::Arc::new(icon))
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([720.0, 440.0])
            .with_decorations(false)
            .with_drag_and_drop(true),
        ..Default::default()
    };

    eframe::run_native(
        "Kinolux Player",
        options,
        Box::new(move |cc| Ok(Box::new(KinoluxApp::new(cc, initial_file)))),
    )
}
