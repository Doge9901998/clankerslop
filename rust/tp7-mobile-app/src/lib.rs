//! Shared library: desktop helper + Android cdylib entry for cargo-apk.
mod audio;
mod fonts;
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
        Box::new(|cc| {
            fonts::install(&cc.egui_ctx);
            {
            fonts::install(&cc.egui_ctx);
            Ok(Box::new(ui::MobileApp::new(cc)))
        }
        }),
    )
}

/// NativeActivity loads this .so, calls `ANativeActivity_onCreate` (android-activity),
/// which then calls this `android_main`.
///
/// Must NOT return until the activity is truly finished — returning drops AndroidApp
/// and produces "spurious JVM callback after last activity reference was dropped".
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Debug)
            .with_tag("tp7"),
    );
    log::info!("tp7 android_main enter");

    // Official eframe 0.31 / hello_android pattern: give the app to NativeOptions.
    // Do not clone/drop the AndroidApp before run_native finishes.
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("TP-7"),
        android_app: Some(app),
        run_and_return: false,
        ..Default::default()
    };

    log::info!("tp7 calling eframe::run_native");
    match eframe::run_native(
        "TP-7",
        options,
        Box::new(|cc| {
            log::info!("tp7 CreationContext ok");
            {
            fonts::install(&cc.egui_ctx);
            {
            fonts::install(&cc.egui_ctx);
            Ok(Box::new(ui::MobileApp::new(cc)))
        }
        }
        }),
    ) {
        Ok(()) => log::info!("tp7 run_native returned Ok"),
        Err(e) => log::error!("tp7 run_native error: {e:?}"),
    }
    log::info!("tp7 android_main leave");
}
