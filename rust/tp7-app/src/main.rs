#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod audio;
mod lyric;
mod rec;
mod store;
mod ui;
mod update;
mod fonts;

use eframe::egui;

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("TP-7").with_inner_size([440.0, 1000.0]).with_min_inner_size([380.0, 560.0]).with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("TP-7", opts, Box::new(|cc| {
        fonts::install(&cc.egui_ctx);
        Ok(Box::new(ui::App::new(cc)))
    }))
}
