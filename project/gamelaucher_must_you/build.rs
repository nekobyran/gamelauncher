//! Keep the Windows 10+ system UCRT, link the compiler-specific runtime locally.
//! Link strategy based on static_vcruntime 3.0.0 (MIT OR Apache-2.0 OR Zlib).
//! https://github.com/ChrisDenton/static_vcruntime

use std::env;

pub fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    compile_graphics_pipeline();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
        || env::var("PROFILE").as_deref() != Ok("release")
    {
        return;
    }
    println!("cargo::rerun-if-env-changed=MUST_YOU_WINDOWS_CRT");
    let flags = env::var("CARGO_ENCODED_RUSTFLAGS").unwrap_or_default();
    if flags.contains("crt-static")
        || env::var("CARGO_CFG_TARGET_FEATURE")
            .is_ok_and(|s| s.split(',').any(|feature| feature == "crt-static"))
    {
        return;
    }
    match env::var("MUST_YOU_WINDOWS_CRT").as_deref() {
        Ok("system") => return,
        Err(env::VarError::NotPresent) | Ok("portable") => {}
        _ => panic!("MUST_YOU_WINDOWS_CRT must be portable or system"),
    }
    for library in ["msvcrt", "vcruntime", "libucrt"] {
        println!("cargo::rustc-link-arg-bins=/NODEFAULTLIB:{library}.lib");
    }
    for library in ["libcmt", "libvcruntime", "ucrt"] {
        println!("cargo::rustc-link-arg-bins=/DEFAULTLIB:{library}.lib");
    }
}

fn compile_graphics_pipeline() {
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
    if env::var("PROFILE").as_deref() == Ok("release") {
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
