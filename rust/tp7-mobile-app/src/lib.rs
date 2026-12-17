//! The phone app: the same `tp7::App` as the PC build, in low-memory mode.
use eframe::egui;

const CFG: tp7::Config = tp7::Config { low_memory: true };

fn create(cc: &eframe::CreationContext<'_>) -> Box<dyn eframe::App> {
    tp7::fonts::install(&cc.egui_ctx);
    Box::new(tp7::Shared::new(tp7::App::new(cc, CFG), &cc.egui_ctx))
}

/// Phone-sized preview on a PC.
pub fn run_desktop() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("TP-7 Mobile")
            .with_inner_size([390.0, 844.0])
            .with_min_inner_size([320.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("TP-7 Mobile", opts, Box::new(|cc| Ok(create(cc))))
}

/// MainActivity (a NativeActivity) loads this library, which ends up here.
/// Must not return until the activity is finished.
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("tp7"));
    let data = app.internal_data_path().unwrap_or_else(|| "/data/data/dev.tp7.player.native/files".into());
    // SAFETY: both pointers come from android-activity and stay valid while the activity lives.
    unsafe { tp7::platform::init(app.vm_as_ptr().cast(), app.activity_as_ptr().cast(), data) };
    let options = eframe::NativeOptions {
        android_app: Some(app),
        run_and_return: false,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("TP-7", options, Box::new(|cc| Ok(create(cc)))) {
        log::error!("run_native: {e:?}");
    }
}
