#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
use eframe::egui;

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("TP-7").with_inner_size([440.0, 1000.0]).with_min_inner_size([380.0, 560.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("TP-7", opts, Box::new(|cc| {
        tp7::fonts::install(&cc.egui_ctx);
        Ok(Box::new(tp7::App::new(cc, tp7::Config { low_memory: false })))
    }))
}
