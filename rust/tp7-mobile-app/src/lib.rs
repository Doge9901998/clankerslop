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

/// cargo-apk / NativeActivity entry.
///
/// Android loads this .so and looks for `ANativeActivity_onCreate` (provided by
/// the `android-activity` crate with the `native-activity` feature). That glue
/// then calls our `android_main`.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("tp7"),
    );
    log::info!("tp7 android_main");

    // Force the android-activity crate into the link so ANativeActivity_onCreate
    // is not dropped as unused from the cdylib.
    let _keep: android_activity::AndroidApp = app.clone();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("TP-7"),
        event_loop_builder: Some(Box::new(move |builder| {
            builder.with_android_app(app);
        })),
        renderer: eframe::Renderer::Glow,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        shader_version: Some(eframe::egui_glow::ShaderVersion::Es100),
        ..Default::default()
    };

    match eframe::run_native(
        "TP-7",
        options,
        Box::new(|cc| {
            log::info!("tp7 CreationContext ok");
            Ok(Box::new(ui::MobileApp::new(cc)))
        }),
    ) {
        Ok(()) => log::info!("tp7 exit ok"),
        Err(e) => log::error!("tp7 eframe error: {e}"),
    }

    // Silence unused warning if clone path changes
    let _ = _keep;
}
