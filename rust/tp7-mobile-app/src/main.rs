//! TP-7 mobile: streaming decode + compact device UI.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod ui;

use eframe::egui;

#[cfg(not(target_os = "android"))]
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

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(android_app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );

    let mut opts = eframe::NativeOptions::default();
    opts.viewport = egui::ViewportBuilder::default().with_title("TP-7");
    // eframe 0.31 android: pass the app via event loop builder hook
    opts.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_android_app(android_app);
    }));

    let _ = eframe::run_native(
        "TP-7",
        opts,
        Box::new(|cc| Ok(Box::new(ui::MobileApp::new(cc)))),
    );
}
