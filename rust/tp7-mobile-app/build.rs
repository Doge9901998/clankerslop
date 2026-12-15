fn main() {
    // NativeActivity dlsym's ANativeActivity_onCreate from our cdylib. That
    // symbol lives in the android-activity crate and can be GC'd as "unused"
    // when linking a cdylib. -u forces the linker to keep it.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" {
        println!("cargo:rustc-link-arg=-Wl,-u,ANativeActivity_onCreate");
    }
}
