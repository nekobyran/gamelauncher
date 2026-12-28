//! Bind the selected GameNative shell to a new application without changing
//! unrelated engine code or bundled archives. See DirectGameGlibcBox64.ps1.
use super::payload::Payload;
use crate::apk_binary::Identity;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

// android_direct_package_parameter_schema.dart, shared with the package editor.
pub(crate) const CONSUMED_FIELDS: &[&str] = &[
    "runtimeFrameInterpolationMode",
    "runtimeUpscaleMode",
    "runtimeUpscaleSharpnessLevel",
    "runtimeWineScreenSize",
    "runtimeWineDisplayRenderer",
    "runtimeWinePresentMode",
    "runtimeAutoLandscapeEnabled",
    "runtimeFpsLimitEnabled",
    "runtimeFpsLimitValue",
    "runtimeCpuAffinityMode",
    "runtimeWineDirectXMode",
    "runtimeWineGraphicsDriver",
    "runtimeWineCpuTranslator",
    "runtimeWineDxvkVersion",
    "runtimeWineVkd3dVersion",
    "runtimeWineAudioDriver",
    "runtimeWineExtraEnv",
    "runtimeWineLaunchArgs",
    "runtimeWineDinputDllMode",
    "runtimeTouchMode",
    "runtimeFloatingBallOpacity",
    "runtimeFloatingBallScale",
    "runtimeMenuDockSide",
    "runtimeMenuDockRight",
    "runtimeVirtualControlsEnabled",
    "runtimeVirtualControlsOpacity",
    "runtimeVirtualControlsScale",
];

pub(super) fn bind_loader(bytes: &mut [u8], id: &str) -> Result<()> {
    ensure!(
        bytes.get(..7) == Some(b"\x7fELF\x02\x01\x01")
            && bytes.get(16..20) == Some(&[3, 0, 183, 0]),
        "Box64 不是 ARM64 PIE 可执行文件"
    );
    let read64 = |p| -> Result<usize> {
        Ok(u64::from_le_bytes(
            bytes
                .get(p..p + 8)
                .context("Box64 ELF 字段缺失")?
                .try_into()?,
        )
        .try_into()?)
    };
    let read16 = |p| -> Result<usize> {
        Ok(u16::from_le_bytes(
            bytes
                .get(p..p + 2)
                .context("Box64 ELF 字段缺失")?
                .try_into()?,
        ) as usize)
    };
    let table = read64(32)?;
    let stride = read16(54)?;
    let rows = read16(56)?;
    ensure!(
        stride >= 56 && table <= bytes.len() && rows * stride <= bytes.len() - table,
        "Box64 程序头无效"
    );
    let mut location = None;
    for i in 0..rows {
        let p = table + i * stride;
        if bytes[p..p + 4] == 3u32.to_le_bytes() {
            ensure!(location.is_none(), "Box64 解释器段重复");
            location = Some((read64(p + 8)?, read64(p + 32)?));
        }
    }
    let (offset, size) = location.context("Box64 缺少解释器段")?;
    let interpreter = format!("/data/data/{id}/files/ld.so");
    ensure!(
        interpreter.len() < size && offset <= bytes.len() && size <= bytes.len() - offset,
        "包名超过 Box64 解释器路径容量"
    );
    let field = &mut bytes[offset..offset + size];
    field.fill(0);
    field[..interpreter.len()].copy_from_slice(interpreter.as_bytes());
    Ok(())
}

pub(super) fn check_shell(
    direct: &Value,
    marker: &Value,
    abi: &str,
    names: &HashSet<String>,
) -> Result<()> {
    let runtime = &direct["runtime"];
    ensure!(
        marker["schema"] == "gamelaucher.launcher-owned-windows-template/v1"
            && marker["templateGamePayload"] == "empty"
            && marker["result"] == "pass"
            && marker["androidAbi"] == abi
            && runtime["androidAbi"] == abi
            && marker["runtimeWineVersion"] == runtime["wineVersion"]
            && marker["runtimeEmulator"] == runtime["emulator"]
            && marker["runtimeDelivery"] == "bundled"
            && runtime["runtimeDelivery"] == "bundled"
            && direct["totalSizeBytes"] == 0
            && direct["files"].as_array().is_some_and(|v| v.is_empty()),
        "Wine 打包壳信息与运行清单不一致，或模板已包含游戏"
    );
    ensure!(
        names.contains("assets/offline-runtime-authority.json"),
        "Wine 打包壳缺少离线运行环境清单"
    );
    let required = match (abi, runtime["containerVariant"].as_str()) {
        ("arm64-v8a", Some("glibc")) => {
            ensure!(
                runtime["emulator"] == "Box64"
                    && runtime["wineVersion"] == "wine-9.2-x86_64"
                    && marker["modernRuntimeKind"] == "Box64X86_64Glibc",
                "ARM64 glibc 模板的运行环境不符"
            );
            &[
                "assets/imagefs_gamenative.txz",
                "assets/container_pattern_gamenative.tzst",
                "lib/arm64-v8a/libgamenative_glibc_loader.so",
                "lib/arm64-v8a/libbox64.so",
            ][..]
        }
        ("arm64-v8a", Some("bionic")) => &[
            "assets/imagefs_bionic.txz",
            "assets/proton-10.0-gamelauncher-modern-x86_64.txz",
        ][..],
        ("armeabi-v7a", Some("glibc")) => &[
            "assets/imagefs_gamenative.txz",
            "assets/wine/wine-9.2-x86.txz",
        ][..],
        _ => bail!("不支持该 Wine 打包壳的运行架构 {abi}"),
    };
    for &name in required {
        ensure!(names.contains(name), "Wine 打包壳缺少 {name}");
    }
    Ok(())
}

pub(super) fn configure_wrapper(
    direct: &mut Value,
    snapshot: &Value,
    names: &HashSet<String>,
) -> Result<()> {
    let runtime = &mut direct["runtime"];
    let mode = snapshot["runtimeWineDirectXMode"]
        .as_str()
        .unwrap_or("wined3d");
    if runtime["graphicsDriver"] == "virgl" {
        ensure!(
            mode == "wined3d",
            "当前 VirGL 打包壳仅支持 WineD3D，请选择匹配的图形驱动"
        );
    }
    ensure!(
        snapshot["runtimeScreenAdaptiveEnabled"] != "0",
        "Wine 直装模板要求开启屏幕自适应"
    );
    ensure!(
        snapshot["runtimeFloatingBallUsesAppIcon"] != "0",
        "Wine 直装悬浮球要求使用打包应用图标"
    );
    let cfg = runtime["dxwrapperConfig"].as_str().unwrap_or("");
    let mut fields = Vec::new();
    for raw in cfg.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (key, value) = raw
            .split_once('=')
            .context("打包壳中的 DirectX 配置格式错误")?;
        let (key, value) = (key.trim(), value.trim());
        ensure!(
            key.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && key.bytes().all(|v| v.is_ascii_alphanumeric() || v == b'_')
                && !value.is_empty()
                && !fields.iter().any(|&(k, _)| k == key),
            "打包壳中的 DirectX 配置键无效或重复 {key}"
        );
        fields.push((key, value));
    }
    for (target, field, key) in [
        ("dxvk", "runtimeWineDxvkVersion", "version"),
        ("vkd3d", "runtimeWineVkd3dVersion", "vkd3dVersion"),
    ] {
        let version = snapshot[field].as_str().unwrap_or("default").trim();
        if matches!(version, "" | "default") {
            continue;
        }
        if target == mode {
            let asset = format!("assets/dxwrapper/{target}-{version}.tzst");
            ensure!(
                names.contains(&asset),
                "当前打包壳未包含 {target} {version}"
            );
        }
        if let Some(v) = fields.iter_mut().find(|(k, _)| *k == key) {
            v.1 = version;
        } else {
            fields.push((key, version));
        }
    }
    ensure!(
        mode == "wined3d" || !fields.is_empty(),
        "打包壳缺少 {mode} 的版本配置"
    );
    let updated = fields
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(",");
    runtime["dxwrapperConfig"] = Value::String(updated);
    Ok(())
}

fn windows_locale(files: &[Value], environment: &str) -> &'static str {
    for v in environment
        .split_ascii_whitespace()
        .rev()
        .filter_map(|item| item.split_once('='))
        .filter(|(k, _)| k.eq_ignore_ascii_case("LC_ALL") || k.eq_ignore_ascii_case("LANG"))
        .map(|(_, value)| value.to_ascii_lowercase().replace('-', "_"))
    {
        if v.starts_with("ja") {
            return "japanese";
        }
        if v.starts_with("zh_cn") || v.starts_with("zh_hans") {
            return "schinese";
        }
        if v.starts_with("en") || v == "c" || v == "posix" {
            return "english";
        }
    }
    let mut han = false;
    for c in files
        .iter()
        .filter_map(|f| f["path"].as_str())
        .flat_map(str::chars)
    {
        match c as u32 {
            0x3040..=0x30ff | 0x31f0..=0x31ff | 0xff66..=0xff9f | 0x1b000..=0x1b16f => {
                return "japanese";
            }
            0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x3134f => han = true,
            _ => {}
        }
    }
    if han { "schinese" } else { "english" }
}

fn box64_defaults(path: &Path, virgl: bool) -> Result<String> {
    let mut file = File::open(path)?;
    let mut h = [0u8; 64];
    file.read_exact(&mut h)?;
    let pe = u32::from_le_bytes(h[60..64].try_into()?);
    file.seek(SeekFrom::Start(u64::from(pe)))?;
    let mut signature = [0u8; 6];
    file.read_exact(&mut signature)?;
    if signature != *b"PE\0\0\x64\x86" {
        return Ok(String::new());
    }
    file.rewind()?;
    let mut chunk = vec![0u8; 1024 * 1024 + 16];
    let (mut go, mut gl) = (false, false);
    let mut carry = 0;
    loop {
        let count = file.read(&mut chunk[carry..])?;
        if count == 0 {
            break;
        }
        let end = carry + count;
        let text = &chunk[..end];
        go |= text.windows(14).any(|s| s == b"\xff Go buildinf:")
            || text.windows(12).any(|s| s == b"Go build ID:");
        gl |= virgl
            && text
                .windows(12)
                .any(|s| s.eq_ignore_ascii_case(b"opengl32.dll"));
        if go && (!virgl || gl) {
            break;
        }
        carry = end.min(16);
        chunk.copy_within(end - carry..end, 0);
    }
    if !go {
        return Ok(String::new());
    }
    let mut result="BOX64_DYNAREC_NATIVEFLAGS=0 BOX64_DYNAREC_SAFEFLAGS=2 BOX64_DYNAREC_BIGBLOCK=3 BOX64_DYNAREC_CALLRET=1 BOX64_DYNAREC_STRONGMEM=0 BOX64_DYNAREC_DF=1 BOX64_DYNAREC_PAUSE=0 GOMAXPROCS=4 GODEBUG=asyncpreemptoff=1 BOX64_AVX=0 BOX64_MMAP32=1".to_owned();
    if gl {
        result.push_str(" MESA_GL_VERSION_OVERRIDE=3.3 MESA_GLSL_VERSION_OVERRIDE=330");
    }
    Ok(result)
}

fn merge_env(inputs: &[&str]) -> Result<String> {
    let mut result: Vec<(&str, &str)> = Vec::new();
    for pair in inputs.iter().flat_map(|v| v.split_ascii_whitespace()) {
        let (key, value) = pair
            .split_once('=')
            .context("Wine 环境变量应使用 KEY=value 格式")?;
        ensure!(
            key.as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "Wine 环境变量名称无效 {key}"
        );
        if let Some(item) = result.iter_mut().find(|(k, _)| *k == key) {
            item.1 = value;
        } else {
            result.push((key, value));
        }
    }
    Ok(result
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" "))
}

pub(super) fn manifest(
    mut direct: Value,
    mut metadata: Value,
    id: &Identity<'_>,
    payload: Payload,
    start: &Path,
) -> Result<Value> {
    let rt = &mut direct["runtime"];
    let snap = &mut metadata["runtimeSettingsSnapshot"];
    let glibc = rt["containerVariant"] == "glibc" && rt["androidAbi"] == "arm64-v8a";
    let virgl = rt["graphicsDriver"] == "virgl";
    let mode = snap["runtimeWineDirectXMode"].as_str().unwrap_or("wined3d");
    let present = snap["runtimeWinePresentMode"].as_str().unwrap_or("mailbox");
    let extra = snap["runtimeWineExtraEnv"].as_str().unwrap_or("");
    let defaults = if rt["emulator"] == "Box64" {
        box64_defaults(start, virgl)?
    } else {
        String::new()
    };
    let env = merge_env(&[
        rt["envVars"].as_str().unwrap_or(""),
        &defaults,
        extra,
        &format!("MESA_VK_WSI_PRESENT_MODE={present}"),
    ])?;
    rt["language"] = json!(
        snap["runtimeWineLanguage"]
            .as_str()
            .unwrap_or_else(|| windows_locale(&payload.files, extra))
    );
    rt["envVars"] = json!(env);
    rt["rendererPresentMode"] = json!(present);
    if let Some(config) = rt["graphicsDriverConfig"].as_str() {
        let new = config
            .split(',')
            .map(|part| {
                if part.starts_with("presentMode=") {
                    format!("presentMode={present}")
                } else {
                    part.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        rt["graphicsDriverConfig"] = json!(new);
    }
    rt["dxwrapper"] = json!(mode);
    rt["screenSize"] = snap["runtimeWineScreenSize"].clone();
    rt["execArgs"] = snap["runtimeWineLaunchArgs"].clone();
    rt["touchscreenMode"] = json!(snap["runtimeTouchMode"] != "relative");
    rt["enableDInput"] = json!(snap["runtimeWineDinputDllMode"] != "disabled");
    match snap["runtimeWineAudioDriver"].as_str() {
        Some("pulse" | "pulseaudio" | "wineandroid-managed") => {
            rt["audioDriver"] = json!("pulseaudio")
        }
        Some("alsa" | "disabled") => rt["audioDriver"] = snap["runtimeWineAudioDriver"].clone(),
        _ => bail!("打包壳不支持所选的 Wine 音频驱动"),
    }
    if glibc {
        snap["runtimeWineCompatibilityLayer"] = json!("wine9.2-glibc");
        snap["runtimeWineCpuTranslator"] = json!("box64");
    }
    if virgl {
        snap["runtimeWineDirectXModePlatformBackendId"] = json!("launcher-owned-virgl-wined3d");
        snap["runtimeWineGraphicsDriverPlatformBackendId"] = json!("virgl");
    }
    snap["runtimeWineGraphicsDriver"] = rt["graphicsDriver"].clone();
    snap["runtimeWineDisplayRenderer"] = rt["displayRenderer"].clone();
    let caps = json!({"androidAbi":rt["androidAbi"],"compatibilityLayer":snap["runtimeWineCompatibilityLayer"],
        "cpuTranslator":snap["runtimeWineCpuTranslator"],"wineVersion":rt["wineVersion"],"containerVariant":rt["containerVariant"]});
    metadata["launcherOwnedWineCapabilities"] = caps.clone();
    metadata["androidManifestOrientation"] = json!(id.orientation);
    metadata["runtimeConsumerContract"] = json!({
        "schema":"gamelaucher.launcher-owned-runtime-consumer/v1","result":"pass",
        "selectedAndroidAbi":rt["androidAbi"],"wineCapabilities":caps,
        "consumedSnapshotFields":CONSUMED_FIELDS,
        "unsupportedNonDefaultSettingsFailFast":true,
        "fixedByAbi":{"graphicsDriver":rt["graphicsDriver"],"containerVariant":rt["containerVariant"],"emulator":rt["emulator"]},
        "runtimeMenuFunctions":["fps-limiter","performance-hud","fullscreen-toggle","screenshot","virtual-controls-toggle"]
    });
    let number = (u32::from_str_radix(&payload.fingerprint[..8], 16)? & 0x7fff_ffff).max(1);
    direct["gameId"] = json!(number);
    direct["title"] = json!(id.title);
    direct["safeName"] = metadata["safeName"].clone();
    direct["startFile"] = json!(payload.entry);
    direct["packageFormat"] = json!(if payload.aliases == 0 { 2 } else { 3 });
    direct["gameAssetRoot"] = json!("gamelaucher_packed_game/game");
    direct["files"] = Value::Array(payload.files);
    direct["totalSizeBytes"] = json!(payload.total);
    direct["launcherOwnedWineCapabilities"] = caps;
    direct["launcherPackageMetadata"] = metadata;
    Ok(direct)
}
