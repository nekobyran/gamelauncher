//! Exercises the actual offline import/install and inference path on Windows x64.
//! Supply the original model archives. Do not contact a provider or launch user files.
use crate::{
    local_vision::run_local_model, runtime_component_manager::import_local_component,
    runtime_components::component,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::atomic::AtomicBool};

fn accept(id: &str) -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(
        std::env::var_os("MUSTYOU_ACCEPTANCE_ROOT").ok_or("Missing isolated directory")?,
    )
    .join(id);
    let inputs =
        PathBuf::from(std::env::var_os("MUSTYOU_MODEL_ARCHIVES").ok_or("No suite archives")?);
    let descriptor = component(id).ok_or("Component is missing")?;
    let release = descriptor.trusted_release.ok_or("No pinned suite")?;
    let manifest = json!({
        "schemaVersion":2,"id":id,"kind":"model","version":release.version,
        "payloadClass":"suite","requires":[],"runnerApi":descriptor.runner_api,
        "testedTargets":[{"platform":"windows","abi":"x64"}],
        "artifacts":[{
            "platform":"windows","abi":"x64","format":"zip","url":release.artifact_url,
            "sha256":release.sha256,"sizeBytes":release.size_bytes,
            "maxInstalledBytes":release.max_installed_bytes,"fileName":release.file_name
        }]
    });
    fs::create_dir_all(&root)?;
    let path = root.join("runtime-component-manifest.json");
    serde_json::to_writer_pretty(fs::File::create_new(&path)?, &manifest)?;
    let cancel = AtomicBool::new(false);
    let install = import_local_component(
        &root,
        id,
        &path,
        &inputs.join(release.file_name),
        &cancel,
        |_| {},
    )?;
    assert_eq!(install.version, release.version);
    let message = run_local_model(&root, id, &[], None, &cancel, |_| {})?;
    let folder = root.join("components").join(".e2e-evidence").join(id);
    let entry = fs::read_dir(&folder)?
        .next()
        .ok_or("Missing report directory")??;
    let report = entry.path().join("report.json");
    let data: Value = serde_json::from_slice(&fs::read(report)?)?;
    let evidence = &data["inference"];
    assert_eq!(evidence["exitCode"], 0);
    assert_eq!(evidence["inputWidth"], 64);
    let side = if id == "rife" { 64 } else { 128 };
    assert_eq!(evidence["outputWidth"], side);
    assert_eq!(evidence["outputHeight"], side);
    assert_ne!(evidence["inputPixelSha256"], evidence["outputPixelSha256"]);
    assert_ne!(
        evidence["secondaryInputPixelSha256"],
        evidence["outputPixelSha256"]
    );
    println!("{id} {message}");
    Ok(())
}

#[test]
#[ignore = "Requires the original Windows Vulkan suite and device"]
fn realesrgan_local_import_and_scale() -> Result<(), Box<dyn std::error::Error>> {
    accept("realesrgan")
}

#[test]
#[ignore = "Requires the original Windows Vulkan suite and device"]
fn rife_local_import_and_interpolation() -> Result<(), Box<dyn std::error::Error>> {
    accept("rife")
}
