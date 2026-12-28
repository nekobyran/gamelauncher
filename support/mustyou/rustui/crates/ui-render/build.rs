//! Prepare lossless text resources for native, embedded and standalone Web builds.
use icu_provider::prelude::*;
use icu_segmenter::provider::{
    Baked, DictionaryBreakData, SegmenterDictionaryAutoV2, SegmenterDictionaryExtendedV2,
};
use std::{env, fs, path::Path};

// Shared dictionaries are also Cargo inputs so that a missing distribution
// cache is repaired automatically. Rewriting identical bytes makes the input
// newer than Cargo's invocation stamp, triggering another build indefinitely.
fn write_changed(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> std::io::Result<()> {
    let path = path.as_ref();
    let data = data.as_ref();
    match fs::read(path) {
        Ok(previous) if previous == data => return Ok(()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::write(path, data)
}

fn pack(output: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let mut data = (bytes.len() as u32).to_le_bytes().to_vec();
    data.extend(miniz_oxide::deflate::compress_to_vec(bytes, 6));
    write_changed(output.join(name), data)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(packed_text)");
    println!("cargo::rustc-check-cfg=cfg(shared_web_text)");
    println!("cargo::rustc-check-cfg=cfg(combined_web_fonts)");
    println!("cargo::rustc-check-cfg=cfg(web_text_assets)");
    let wasm = env::var("CARGO_CFG_TARGET_ARCH")? == "wasm32";
    let output = env::var_os("OUT_DIR").unwrap();
    let output = Path::new(&output);
    if wasm && cfg!(feature = "web-text-assets") {
        println!("cargo::rerun-if-env-changed=RUSTUI_WEB_ASSETS_DIR");
        println!("cargo::rustc-cfg=web_text_assets");
        let assets = env::var_os("RUSTUI_WEB_ASSETS_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| output.join("text"));
        fs::create_dir_all(&assets)?;
        if cfg!(feature = "web-dom-metrics") {
            for weight in ["Regular", "Medium", "Bold"] {
                let name = format!("Roboto-{weight}.ttf");
                let path = assets.join("dom-metrics").join(&name);
                println!("cargo::rerun-if-changed={}", path.display());
                write_changed(output.join(&name), fs::read(path)?)?;
            }
        }
        return dictionaries(output, Some(&assets));
    }
    if env::var("PROFILE")? == "debug" {
        return Ok(());
    }
    if wasm {
        println!("cargo::rerun-if-env-changed=RUSTUI_WEB_TEXT_DIR");
        if env::var_os("RUSTUI_WEB_TEXT_DIR").is_none() {
            return Ok(());
        }
    }
    let mut shared = None;
    if !wasm && env::var_os("CARGO_FEATURE_SHARED_WEB_TEXT").is_some() {
        println!("cargo::rerun-if-env-changed=RUSTUI_WEB_TEXT_DIR");
        if let Some(dir) = env::var_os("RUSTUI_WEB_TEXT_DIR") {
            fs::create_dir_all(&dir)?;
            shared = Some(dir);
            println!("cargo::rustc-cfg=shared_web_text");
        }
    }
    let mut block = Vec::new();
    let mut sizes = Vec::new();
    for weight in ["Regular", "Medium", "Bold"] {
        let font = format!("Roboto-{weight}.ttf");
        println!("cargo::rerun-if-changed=assets/{font}");
        let face = fs::read(format!("assets/{font}"))?;
        if wasm || shared.is_some() {
            sizes.push(face.len());
            // Complementing this TTF sequence avoids Brotli's position-dependent
            // static dictionary matches. Native startup then needs no 4 MiB prefix.
            block.extend(face.iter().map(|byte| !*byte));
        } else {
            pack(output, &font, &face)?;
        }
    }
    if !block.is_empty() {
        write_changed(output.join("face_sizes.rs"), format!("{sizes:?}"))?;
        if wasm {
            println!("cargo::rustc-cfg=combined_web_fonts");
            write_changed(output.join("roboto.len"), block.len().to_string())?;
            write_changed(output.join("roboto"), &block)?;
            return Ok(());
        }
    }
    println!("cargo::rustc-cfg=packed_text");
    if let Some(dir) = &shared {
        write_resource(output, Path::new(dir), "roboto", &block)?;
    }
    dictionaries(output, shared.as_deref().map(Path::new))
}

fn write_resource(output: &Path, dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let file = dir.join(name);
    write_changed(&file, bytes)?;
    println!("cargo::rerun-if-changed={}", file.display());
    write_changed(output.join(format!("{name}.len")), bytes.len().to_string())
}

fn dictionaries(output: &Path, shared: Option<&Path>) -> Result<(), Box<dyn std::error::Error>> {
    let dictionary = |name: &str, bytes: &[u8]| {
        if let Some(dir) = shared {
            write_resource(output, dir, name, bytes)
        } else {
            pack(output, name, bytes)
        }
    };
    let attributes = DataMarkerAttributes::from_str_or_panic("cjdict");
    let response: DataResponse<SegmenterDictionaryAutoV2> = Baked.load(DataRequest {
        id: DataIdentifierBorrowed::for_marker_attributes(attributes),
        ..Default::default()
    })?;
    let DictionaryBreakData::Char16Trie(trie) = response.payload.get() else {
        return Err("unexpected ICU4X cjdict representation".into());
    };
    dictionary("cjdict", trie.data.as_bytes())?;
    for id in ["thaidict", "laodict", "burmesedict", "khmerdict"] {
        let response: DataResponse<SegmenterDictionaryExtendedV2> = Baked.load(DataRequest {
            id: DataIdentifierBorrowed::for_marker_attributes(
                DataMarkerAttributes::from_str_or_panic(id),
            ),
            ..Default::default()
        })?;
        let DictionaryBreakData::ZeroTrie { alphabet, trie } = response.payload.get() else {
            return Err(format!("unexpected ICU4X {id} representation").into());
        };
        let boundaries: Vec<_> = alphabet
            .iter_ranges()
            .flat_map(|range| [*range.start(), range.end() + 1])
            .collect();
        write_changed(output.join(format!("{id}.rs")), format!("&{boundaries:?}"))?;
        dictionary(id, trie.as_bytes())?;
    }
    Ok(())
}
