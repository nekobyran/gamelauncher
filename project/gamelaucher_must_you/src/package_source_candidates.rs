use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
};

use gamelaucher_core::score_windows_start_candidate;
use walkdir::WalkDir;

use super::{GameEngineType, IGNORED_DIRECTORIES, is_relevant_game_file};
use crate::package_editor::GameRuntimeVariant;

// WindowsStartFileResolver excludes these entirely, even when the native
// launch score only demotes a utility relative to other executables.
const BLOCKED_UTILITIES: &[&str] = &[
    "setup",
    "autorun",
    "install",
    "unins",
    "config",
    "editor",
    "setting",
    "option",
    "crash",
    "update",
    "patch",
    "repair",
    "restore",
    "support",
    "manual",
    "readme",
    "vcredist",
    "vc_redist",
    "vc-redist",
    "vc_runtime",
    "vcruntime",
    "dxsetup",
    "dxwebsetup",
    "directx",
    "netfx",
    "oalinst",
    "openal",
    "physx",
    "prereq",
    "squirrel",
    "7-zip",
    "7zip",
    "winrar",
    "unrar",
    "unzip",
    "extractor",
    "archiver",
];

const ONS_SCRIPTS: &[&str] = &[
    "0.txt",
    "00.txt",
    "0.utf",
    "00.utf",
    "0.utf.txt",
    "00.utf.txt",
    "nscript.dat",
    "nscr_sec.dat",
    "onscript.nt2",
    "onscript.nt3",
];
const KRKR_SCRIPTS: &[&str] = &["startup.tjs", "config.tjs", "initialize.tjs", "first.iet"];

pub(super) fn matches_engine(name: &str, engine: GameEngineType) -> bool {
    use GameEngineType::*;
    match engine {
        Windows | RpgRgss | Renpy | Godot | Siglus => {
            matches!(name.rsplit('.').next(), Some("exe" | "bat" | "cmd" | "com"))
                && !BLOCKED_UTILITIES.iter().any(|token| name.contains(token))
        }
        Kr2 => name.ends_with(".xp3") || KRKR_SCRIPTS.contains(&name),
        Ons => name.ends_with(".nsa") || name.ends_with(".sar") || ONS_SCRIPTS.contains(&name),
        Rpg => {
            matches!(name, "rpg_rt.ldb" | "rpg_rt.lmt" | "game.ini")
                || (name.starts_with("map") && name.ends_with(".lmu"))
        }
        Artemis | Tyrano | Rmmz | Vn | WebOther => matches!(name, "index.html" | "index.htm"),
    }
}

pub(crate) struct PackageSourceScan {
    pub files: Vec<String>,
    pub variant: Option<GameRuntimeVariant>,
}

pub(crate) fn scan_package_source(
    root: &Path,
    engine: GameEngineType,
) -> Result<PackageSourceScan, String> {
    let mut inventory = Vec::new();
    let mut candidates = Vec::new();
    let mut shortcuts = Vec::new();
    // Flutter scans files in the root and up to three nested directories.
    let entries = WalkDir::new(root)
        .max_depth(4)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                return true;
            }
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            !name.starts_with('.')
                && !IGNORED_DIRECTORIES.contains(&name.as_str())
                && !matches!(
                    name.as_str(),
                    "android"
                        | "dcim"
                        | "pictures"
                        | "movies"
                        | "music"
                        | "notifications"
                        | "ringtones"
                        | "alarms"
                )
        });
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if engine.uses_wine_compatibility_runtime() && name.ends_with(".lnk") {
            shortcuts.push(entry.into_path());
            continue;
        }
        let eligible = is_relevant_game_file(&name) && matches_engine(&name, engine);
        if !eligible && !engine.uses_wine_compatibility_runtime() {
            continue;
        }
        let relative = if entry.depth() == 0 {
            entry.file_name().to_string_lossy().into_owned()
        } else {
            entry
                .path()
                .strip_prefix(root)
                .map_err(|error| error.to_string())?
                .to_string_lossy()
                .replace('\\', "/")
        };
        if engine.uses_wine_compatibility_runtime() {
            inventory.push(relative.to_ascii_lowercase());
        }
        if eligible {
            let mut score = entry.depth() as i32 * 4;
            if engine.uses_android_web_runtime() {
                let directory = entry.path().parent().unwrap_or(root);
                let Some(base) = web_export_score(directory)? else {
                    continue;
                };
                score += base;
            }
            if name == "data.xp3" {
                score -= 24;
            } else if KRKR_SCRIPTS.contains(&name.as_str())
                || ONS_SCRIPTS.contains(&name.as_str())
                || matches!(name.as_str(), "rpg_rt.ldb" | "index.html")
            {
                score -= 6;
            }
            candidates.push((score, relative));
        }
    }
    if !shortcuts.is_empty() {
        let directory = if root.is_file() {
            root.parent().unwrap_or(root)
        } else {
            root
        };
        let absolute = std::path::absolute(directory).map_err(|error| error.to_string())?;
        let canonical = directory
            .canonicalize()
            .map_err(|error| error.to_string())?;
        for shortcut in shortcuts {
            let shortcut = std::path::absolute(shortcut).map_err(|error| error.to_string())?;
            let targets = shortcut_targets(&shortcut, &absolute, &canonical, engine)?;
            if let Some(target) = targets.into_iter().min_by_key(|path| {
                (
                    score_windows_start_candidate(path, &inventory),
                    path.clone(),
                )
            }) {
                candidates.push((0, target));
            }
        }
    }
    if engine.uses_wine_compatibility_runtime() && candidates.len() > 1 {
        for (score, path) in &mut candidates {
            *score = score_windows_start_candidate(path, &inventory);
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    let variant = match engine {
        GameEngineType::Renpy => renpy_variant(root).map_err(|error| error.to_string())?,
        GameEngineType::RpgRgss => rgss_variant(&inventory),
        _ => None,
    };
    Ok(PackageSourceScan {
        files: candidates.into_iter().map(|(_, path)| path).collect(),
        variant,
    })
}

// GameDirectoryScanner.detectRuntimeVariant only refines the user's chosen
// engine. Use the same evidence order as the original package picker.
fn renpy_variant(root: &Path) -> std::io::Result<Option<GameRuntimeVariant>> {
    let script = root.join("game/script_version.txt");
    if script.try_exists()? {
        let version = fs::read_to_string(script)?;
        let major = version
            .split(|c: char| !c.is_ascii_digit())
            .find(|part| !part.is_empty())
            .and_then(|part| part.parse::<u32>().ok());
        match major {
            Some(7) => return Ok(Some(GameRuntimeVariant::Renpy7)),
            Some(8..) => return Ok(Some(GameRuntimeVariant::Renpy8)),
            _ => {}
        }
    }
    let lib = root.join("lib");
    if !lib.is_dir() {
        return Ok(None);
    }
    let (mut py2, mut py3) = (false, false);
    for item in fs::read_dir(lib)? {
        let item = item?;
        if item.file_type()?.is_dir() {
            let name = item.file_name().to_string_lossy().to_ascii_lowercase();
            py2 |= name.starts_with("py2-");
            py3 |= name.starts_with("py3-");
        }
    }
    Ok(match (py2, py3) {
        (true, false) => Some(GameRuntimeVariant::Renpy7),
        (false, true) => Some(GameRuntimeVariant::Renpy8),
        _ => None,
    })
}

fn rgss_variant(files: &[String]) -> Option<GameRuntimeVariant> {
    if files.iter().any(|file| file == "mkxp.json") {
        return Some(GameRuntimeVariant::MkxpZ);
    }
    [
        (".rgss3a", GameRuntimeVariant::RgssVxAce),
        (".rgss2a", GameRuntimeVariant::RgssVx),
        (".rgssad", GameRuntimeVariant::RgssXp),
    ]
    .into_iter()
    .find_map(|(suffix, variant)| {
        files
            .iter()
            .any(|file| !file.contains('/') && file.ends_with(suffix))
            .then_some(variant)
    })
}

// GameDirectoryScanner gives recognized narrative exports and complete RPG Maker
// projects priority over generic Web exports. Unmarked HTML remains selectable.
fn web_export_score(root: &Path) -> Result<Option<i32>, String> {
    let mut files = HashSet::new();
    let mut dirs = HashSet::new();
    for child in fs::read_dir(root).map_err(|error| error.to_string())? {
        let child = child.map_err(|error| error.to_string())?;
        let name = child.file_name().to_string_lossy().to_ascii_lowercase();
        let kind = child.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir() {
            dirs.insert(name);
        } else if kind.is_file() {
            files.insert(name);
        }
    }
    let file = |path: &str| {
        if path.contains('/') {
            root.join(path).is_file()
        } else {
            files.contains(path)
        }
    };
    let any = |paths: &[&str]| paths.iter().any(|path| file(path));
    let all = |paths: &[&str]| paths.iter().all(|path| file(path));
    if dirs.contains("tyrano") || files.iter().any(|name| name.contains("tyrano")) {
        return Ok(Some(40));
    }
    let rpg_core = any(&["js/rmmz_core.js", "js/rpg_core.js"])
        || all(&["js/rpg_managers.js", "js/rpg_objects.js"]);
    if rpg_core && any(&["data/System.json", "data/system.json"]) {
        return Ok(Some(40));
    }
    let narrative = [
        "monogatari",
        "tuesday",
        "tuesdayjs",
        "tuesday-js",
        "renjs",
        "narrat",
        "twine",
        "ink",
        "yarn",
        "yarnspinner",
        "scenario",
    ]
    .iter()
    .any(|name| dirs.contains(*name))
        || any(&[
            "monogatari.json",
            "monogatari.js",
            "js/monogatari.js",
            "engine/monogatari.js",
            "tuesday.js",
            "tuesday.min.js",
            "js/tuesday.js",
            "engine/tuesday.js",
            "renjs.js",
            "renjs.min.js",
            "js/renjs.js",
            "js/renjs.min.js",
            "lib/renjs.js",
            "libs/renjs.js",
            "renpy-pre.js",
            "renpyweb.js",
            "renpy.js",
            "narrat.js",
            "narrat.min.js",
            "js/narrat.js",
            "js/narrat.min.js",
            "storydata.tw",
            "storydata.json",
            "storydata.js",
            "twine.js",
            "sugarcube.js",
            "harlowe.js",
            "snowman.js",
            "js/twine.js",
            "js/sugarcube.js",
            "js/harlowe.js",
            "js/snowman.js",
            "ink.js",
            "ink.min.js",
            "ink.json",
            "story.ink.json",
            "js/ink.js",
            "js/ink.min.js",
            "yarn-spinner.js",
            "yarnspinner.js",
            "yarn.json",
            "dialogue.yarn.json",
            "js/yarn-spinner.js",
            "js/yarnspinner.js",
            "data.json",
        ])
        || all(&["setup.yaml", "gui.yaml", "story.yaml"])
        || all(&["pythonhome-data.js", "pyapp-data.js"])
        || (any(&["game.zip", "game.data"])
            && any(&[
                "web-presplash-default.png",
                "web-presplash-default.jpg",
                "progressive_download.txt",
            ]))
        || all(&["game/config.txt", "game/start.txt"])
        || all(&["config.txt", "start.txt"])
        || all(&["src/config/common.yaml", "src/config/characters.yaml"])
        || all(&["config/common.yaml", "config/characters.yaml"])
        || (file("index.html")
            && dirs.contains("data")
            && dirs.contains("resources")
            && any(&["signature", "package.json"]));
    if narrative {
        return Ok(Some(40));
    }
    if rpg_core {
        return Ok(None);
    }
    let cocos = any(&["src/settings.js", "src/settings.json"])
        && (any(&["main.js", "project.json"])
            || dirs.contains("cocos-js")
            || root.join("assets/main").is_dir());
    let laya = any(&[
        "libs/laya.core.js",
        "libs/laya.webgl.js",
        "libs/min/laya.core.min.js",
        "libs/min/laya.webgl.min.js",
    ]);
    let egret = file("manifest.json")
        && any(&[
            "egret.web.js",
            "libs/modules/egret/egret.web.js",
            "resource/default.res.json",
        ]);
    Ok(Some(if cocos || laya || egret { 45 } else { 55 }))
}

// Port of WindowsStartFileResolver.shortcutLaunchPathHints. Never activate a
// Shell Link or interpret its arguments. Only local launch files are candidates.
fn shortcut_targets(
    shortcut: &Path,
    root: &Path,
    canonical_root: &Path,
    engine: GameEngineType,
) -> Result<HashSet<String>, String> {
    const HEADER: &[u8] = &[
        0x4c, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46,
    ];
    let data = fs::read(shortcut).map_err(|error| error.to_string())?;
    let mut targets = HashSet::new();
    if data.len() < 0x4c || !data.starts_with(HEADER) {
        return Ok(targets);
    }
    let payload = &data[0x4c..];
    let mut collect = |text: &str| {
        for part in text.split(['"', '<', '>', '|', '?', '*']) {
            let path = part.trim().replace('\\', "/");
            let lower = path.to_ascii_lowercase();
            let Some(end) = [".exe", ".bat", ".cmd", ".com"]
                .iter()
                .filter_map(|&ext| lower.rfind(ext).map(|pos| pos + ext.len()))
                .max()
            else {
                continue;
            };
            let path = &path[..end];
            let start = path
                .as_bytes()
                .windows(3)
                .position(|bytes| bytes[0].is_ascii_alphabetic() && &bytes[1..] == b":/")
                .unwrap_or(0);
            if let Some(target) = local_target(
                Path::new(&path[start..]),
                shortcut,
                root,
                canonical_root,
                engine,
            ) {
                targets.insert(target);
            }
        }
    };
    for chunk in payload.split(|byte| !(0x20..=0x7e).contains(byte)) {
        if chunk.len() >= 4 {
            collect(&String::from_utf8_lossy(chunk));
        }
    }
    for offset in 0..payload.len().min(2) {
        let mut units = Vec::new();
        for pair in payload[offset..].chunks_exact(2) {
            let unit = u16::from_le_bytes([pair[0], pair[1]]);
            if unit >= 0x20 && unit != 0x7f {
                units.push(unit);
            } else {
                if units.len() >= 4 {
                    collect(&String::from_utf16_lossy(&units));
                }
                units.clear();
            }
        }
        if units.len() >= 4 {
            collect(&String::from_utf16_lossy(&units));
        }
    }
    Ok(targets)
}

fn local_target(
    hint: &Path,
    shortcut: &Path,
    root: &Path,
    canonical_root: &Path,
    engine: GameEngineType,
) -> Option<String> {
    let mut relative = PathBuf::new();
    let candidate = shortcut.parent()?.join(hint);
    for component in candidate.strip_prefix(root).ok()?.components() {
        match component {
            Component::Normal(name) => relative.push(name),
            Component::CurDir => {}
            Component::ParentDir if relative.pop() => {}
            _ => return None,
        }
    }
    let target = root.join(relative).canonicalize().ok()?;
    let relative = target.strip_prefix(canonical_root).ok()?;
    let name = relative.file_name()?.to_str()?.to_ascii_lowercase();
    if !is_relevant_game_file(&name) || !matches_engine(&name, engine) || !target.is_file() {
        return None;
    }
    for directory in relative.parent()?.iter() {
        let name = directory.to_str()?.to_ascii_lowercase();
        if name.starts_with('.') || IGNORED_DIRECTORIES.contains(&name.as_str()) {
            return None;
        }
    }
    Some(relative.to_str()?.replace('\\', "/"))
}
