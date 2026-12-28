//! This distribution contains the RustUI library, without a CLI or showcase.
//! The application owns its executable-only CRT flags.
fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(showcase_live)");
}
