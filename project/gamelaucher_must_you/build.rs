//! The executable owns the MSVC linker flags, not its library dependencies.

use std::env;

#[path = "../../../material-design/project/rustui-rust/src/cli/templates/windows_link.rs"]
mod windows_link;

fn main() {
    println!(
        "cargo::rerun-if-changed=../../../material-design/project/rustui-rust/src/cli/templates/windows_link.rs"
    );
    // The official Win64 rust-skia archives use /MD. Keep the C++ bridge
    // and the executable on that runtime rather than mixing it with /MT.
    let skia = env::var_os("CARGO_FEATURE_FLUTTER_SKIA").is_some();
    let portable = !skia && env::var("MUST_YOU_WINDOWS_CRT").as_deref() != Ok("system");
    if !skia {
        windows_link::main();
    }
    compile_graphics_pipeline(portable);
}

fn compile_graphics_pipeline(portable: bool) {
    use std::path::PathBuf;

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let runner = manifest.join("../gamelaucher_flutter/windows/runner");
    let pipeline = runner.join("runtime_graphics_pipeline.cpp");
    let header = runner.join("runtime_graphics_pipeline.h");
    let bridge = manifest.join("native/runtime_graphics_pipeline_bridge.cpp");
    for path in [&pipeline, &header, &bridge] {
        println!("cargo::rerun-if-changed={}", path.display());
    }
    assert!(
        pipeline.is_file(),
        "missing Flutter graphics pipeline source: {}",
        pipeline.display()
    );
    assert!(
        bridge.is_file(),
        "missing graphics pipeline bridge: {}",
        bridge.display()
    );
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .flag("/std:c++17")
        .flag("/EHsc")
        .define("_HAS_EXCEPTIONS", "0")
        .define("UNICODE", None)
        .define("_UNICODE", None)
        .define("NOMINMAX", None)
        .include(&runner)
        .file(&pipeline)
        .file(&bridge);
    if portable && env::var("PROFILE").as_deref() == Ok("release") {
        build.static_crt(true);
    }
    build.compile("runtime_graphics_pipeline_cpp");
    for library in [
        "d3d11",
        "d3dcompiler",
        "dxgi",
        "windowsapp",
        "ole32",
        "dwmapi",
        "user32",
        "gdi32",
    ] {
        println!("cargo::rustc-link-lib=dylib={library}");
    }
}
