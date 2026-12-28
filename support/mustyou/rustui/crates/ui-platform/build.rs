// A GPU build presents directly on every supported native surface. Other
// targets keep their existing offscreen fallback.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(gpu_surface)");
    if std::env::var_os("CARGO_FEATURE_GPU").is_some()
        && matches!(
            std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
            Ok("windows" | "linux" | "macos" | "android")
        )
    {
        println!("cargo::rustc-cfg=gpu_surface");
    }
}
