//! Shared app entry for desktop bin and Android cdylib (cargo-apk).
mod audio;
mod ui;

use eframe::egui;

/// Desktop / tests entry used by `src/main.rs`.
pub fn run_desktop() -> eframe::Result {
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
pub extern "C" fn android_main(android_app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    let _ = android_logger::init_once(
        android_logger::Config::default().with_max_level(log::LevelFilter::Info),
    );

    let mut opts = eframe::NativeOptions::default();
    opts.viewport = egui::ViewportBuilder::default().with_title("TP-7");
    opts.event_loop_builder = Some(Box::new(move |builder| {
        builder.with_android_app(android_app);
    }));

    let _ = eframe::run_native(
        "TP-7",
        opts,
        Box::new(|cc| Ok(Box::new(ui::MobileApp::new(cc)))),
    );
}
