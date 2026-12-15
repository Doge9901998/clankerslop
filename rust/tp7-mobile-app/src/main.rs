//! TP-7 mobile: streaming decode + compact device UI (portrait).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod ui;

use eframe::egui;

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TP-7 Mobile")
            .with_inner_size([390.0, 844.0])
            .with_min_inner_size([320.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "TP-7 Mobile",
        opts,
        Box::new(|cc| Ok(Box::new(ui::MobileApp::new(cc)))),
    )
}
