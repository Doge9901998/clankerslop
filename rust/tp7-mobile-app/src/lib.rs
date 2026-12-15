//! Shared library: desktop helper + Android cdylib entry for cargo-apk.
mod audio;
mod ui;

use eframe::egui;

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

/// Entry point used by android-activity / cargo-apk.
/// Must use the Rust ABI (not extern "C") — see android-activity docs.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("tp7"),
    );
    log::info!("tp7 android_main start");

    // Official eframe 0.31 pattern (hello_android example).
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("TP-7"),
        android_app: Some(app),
        ..Default::default()
    };

    // Never let a panic escape android_main (hard process kill).
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        eframe::run_native(
            "TP-7",
            options,
            Box::new(|cc| Ok(Box::new(ui::MobileApp::new(cc)))),
        )
    }));

    match result {
        Ok(Ok(())) => log::info!("tp7 exit ok"),
        Ok(Err(e)) => log::error!("tp7 eframe error: {e}"),
        Err(payload) => {
            if let Some(s) = payload.downcast_ref::<&str>() {
                log::error!("tp7 panic: {s}");
            } else if let Some(s) = payload.downcast_ref::<String>() {
                log::error!("tp7 panic: {s}");
            } else {
                log::error!("tp7 panic: unknown");
            }
        }
    }
}
