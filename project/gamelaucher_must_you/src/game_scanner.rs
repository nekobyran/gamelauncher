//! Generic local directory inspection used by official ZIP imports.
//!
//! Start-file selection and Windows engine-family classification are delegated
//! to the shared launcher core. No official-game identity participates in these
//! decisions.

use std::{
    fs,
    path::{Path, PathBuf},
};

use gamelaucher_core::{
    WindowsEngineFamily, classify_windows_engine, score_windows_start_candidate,
    select_windows_start_index,
};

const MAX_DEPTH: usize = 3;
const MAX_INVENTORY_ENTRIES: usize = 8192;
const MAX_SCAN_CANDIDATES: usize = 320;
const COMMON_ROOT_NAMES: [&str; 35] = [
    "Games",
    "Game",
    "Download",
    "Downloads",
    "KRKR",
    "Krkr",
    "Kirikiroid",
    "Kirikiroid2",
    "YukiHub",
    "yukihub",
    "JoiPlay",
    "joiplay",
    "PPSSPP",
    "PSP",
    "Winlator",
    "GameHub",
    "Azahar",
    "AzaharPlus",
    "3DS",
    "ONS",
    "ONScripter",
    "RPG",
    "RPGMaker",
    "RMMZ",
    "Tyrano",
    "VN",
    "Galgame",
    "galgame",
    "Windows",
    "WindowsGames",
    "ExeGames",
    "PCGames",
    "ExaGear",
    "Wine",
    "wine",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScannedGame {
    pub path: PathBuf,
    pub title: String,
    pub engine_id: String,
    pub engine_label: String,
    pub launch_target: Option<String>,
    pub developer: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScannedStartFile {
    pub relative_path: String,
    pub kind: String,
    pub score: i32,
    pub engine_id: Option<String>,
    pub engine_label: Option<String>,
}

pub fn inspect_game_directory(path: &Path) -> Option<ScannedGame> {
    if !path.is_dir() {
        return None;
    }
    let root = path.canonicalize().ok()?;
    let inventory = collect_inventory(&root);
    let normalized: Vec<String> = inventory.iter().map(|path| normalize_entry(path)).collect();
    let start_index = select_windows_start_index(normalized.iter().map(String::as_str));
    let (launch_target, title, engine_id) = if let Some(index) = start_index {
        let start = &normalized[index];
        let family = classify_windows_engine(start, normalized.iter().map(String::as_str));
        let (engine_id, _) = engine_identity(family);
        let original = &inventory[index];
        let stem = Path::new(original)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .unwrap_or("未命名游戏");
        (Some(original.clone()), stem.to_owned(), engine_id)
    } else {
        return None;
    };
    let (_, engine_label) = engine_identity_from_id(&engine_id);
    Some(ScannedGame {
        path: root,
        title,
        engine_id,
        engine_label,
        launch_target,
        developer: "Auto scan".into(),
    })
}

pub fn inspect_start_file_candidates(path: &Path) -> Vec<ScannedStartFile> {
    if !path.is_dir() {
        return Vec::new();
    }
    let Ok(root) = path.canonicalize() else {
        return Vec::new();
    };
    let inventory = collect_inventory(&root);
    let normalized: Vec<String> = inventory.iter().map(|path| normalize_entry(path)).collect();
    let start_index = select_windows_start_index(normalized.iter().map(String::as_str));
    let selected_engine = start_index.map(|index| {
        let family =
            classify_windows_engine(&normalized[index], normalized.iter().map(String::as_str));
        engine_identity(family).0
    });
    let mut candidates = Vec::new();
    for (original, normalized_path) in inventory.iter().zip(normalized.iter()) {
        let score = score_windows_start_candidate(normalized_path, &normalized);
        if score >= i32::MAX / 8 {
            continue;
        }
        let engine_id = selected_engine.clone();
        let engine_label = engine_id.as_deref().map(|id| engine_identity_from_id(id).1);
        candidates.push(ScannedStartFile {
            relative_path: original.clone(),
            kind: "executable".into(),
            score,
            engine_id,
            engine_label,
        });
    }
    candidates.sort_by(|left, right| {
        left.score
            .cmp(&right.score)
            .then_with(|| left.relative_path.cmp(&right.relative_path))
    });
    candidates
}

/// Flutter `GameDirectoryScanner.scanCommonGameDirectories` breadth-first
/// discovery over the current directory and common sibling game roots.
pub fn scan_common_game_directories() -> Vec<ScannedGame> {
    let Ok(current) = std::env::current_dir() else {
        return Vec::new();
    };
    scan_common_game_directories_in(&current)
}

pub fn scan_common_game_directories_in(current: &Path) -> Vec<ScannedGame> {
    let mut roots = Vec::new();
    roots.push(current.to_path_buf());
    for name in COMMON_ROOT_NAMES {
        let candidate = current.join(name);
        if candidate.is_dir()
            && !roots
                .iter()
                .any(|existing: &PathBuf| existing == &candidate)
        {
            roots.push(candidate);
        }
    }
    let mut results: Vec<ScannedGame> = Vec::new();
    let mut seen_roots = std::collections::HashSet::new();
    for root in roots {
        if results.len() >= MAX_SCAN_CANDIDATES {
            break;
        }
        scan_directory(&root, 0, &mut seen_roots, &mut results);
    }
    results.sort_by(|left, right| left.title.cmp(&right.title));
    results
}

fn scan_directory(
    directory: &Path,
    depth: usize,
    seen_roots: &mut std::collections::HashSet<String>,
    results: &mut Vec<ScannedGame>,
) {
    if results.len() >= MAX_SCAN_CANDIDATES {
        return;
    }
    let key = directory
        .canonicalize()
        .unwrap_or_else(|_| directory.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    if !seen_roots.insert(key) {
        return;
    }
    if depth < 2 && !has_direct_launch_candidate(directory) {
        let before = results.len();
        scan_child_directories(directory, depth + 1, seen_roots, results);
        if results.len() > before {
            return;
        }
    }
    if let Some(game) = inspect_game_directory(directory) {
        results.push(game);
        return;
    }
}

fn scan_child_directories(
    directory: &Path,
    next_depth: usize,
    seen_roots: &mut std::collections::HashSet<String>,
    results: &mut Vec<ScannedGame>,
) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut directories: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .map(|entry| entry.path())
        .filter(|path| !should_skip_directory(path))
        .collect();
    directories.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    });
    for child in directories {
        if results.len() >= MAX_SCAN_CANDIDATES {
            break;
        }
        scan_directory(&child, next_depth, seen_roots, results);
    }
}

fn has_direct_launch_candidate(directory: &Path) -> bool {
    let Ok(entries) = fs::read_dir(directory) else {
        return false;
    };
    let names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        .map(|name| name.to_ascii_lowercase())
        .collect();
    select_windows_start_index(names.iter().map(String::as_str)).is_some()
}

fn should_skip_directory(path: &Path) -> bool {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    name.is_empty()
        || name.starts_with('.')
        || matches!(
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
}

fn collect_inventory(root: &Path) -> Vec<String> {
    let mut inventory = Vec::new();
    collect_directory(root, root, 0, &mut inventory);
    inventory.sort();
    inventory
}

fn collect_directory(root: &Path, current: &Path, depth: usize, output: &mut Vec<String>) {
    if depth > MAX_DEPTH || output.len() >= MAX_INVENTORY_ENTRIES {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if output.len() >= MAX_INVENTORY_ENTRIES {
            break;
        }
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_directory(root, &path, depth + 1, output);
        } else if file_type.is_file()
            && let Ok(relative) = path.strip_prefix(root)
        {
            let value = relative
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches("./")
                .trim_start_matches('/')
                .to_owned();
            if !value.is_empty() {
                output.push(value);
            }
        }
    }
}

fn normalize_entry(value: &str) -> String {
    value
        .trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_ascii_lowercase()
}

fn engine_identity(family: WindowsEngineFamily) -> (String, String) {
    let id = match family {
        WindowsEngineFamily::RenPy => "renpy",
        WindowsEngineFamily::NwJs | WindowsEngineFamily::Electron => "webOther",
        WindowsEngineFamily::Kirikiri
        | WindowsEngineFamily::KirikiriZ
        | WindowsEngineFamily::Kirikiri2 => "kr2",
        WindowsEngineFamily::Onscripter => "ons",
        WindowsEngineFamily::Rgss => "rpgRgss",
        WindowsEngineFamily::Godot => "godot",
        WindowsEngineFamily::Unknown
        | WindowsEngineFamily::Hsp
        | WindowsEngineFamily::WolfRpg
        | WindowsEngineFamily::Unity
        | WindowsEngineFamily::Unreal => "windows",
    };
    engine_identity_from_id(id)
}

fn engine_identity_from_id(id: &str) -> (String, String) {
    let label = match id {
        "kr2" => "KR2",
        "ons" => "ONS",
        "renpy" => "Ren'Py",
        "rpgRgss" => "RPG Maker XP/VX/VX Ace",
        "webOther" => "WebOther",
        "godot" => "Godot",
        _ => "Wine",
    };
    (id.to_owned(), label.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "must-you-scanner-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn selects_windows_entry_without_game_identity_metadata() {
        let root = temp_root("select");
        fs::create_dir_all(root.join("data")).unwrap();
        fs::write(root.join("launcher.exe"), b"MZ").unwrap();
        fs::write(root.join("uninstall.exe"), b"MZ").unwrap();
        fs::write(root.join("data/game.dat"), b"data").unwrap();
        let scanned = inspect_game_directory(&root).expect("game detected");
        assert_eq!(scanned.launch_target.as_deref(), Some("launcher.exe"));
        assert_eq!(scanned.engine_id, "windows");
        assert_eq!(scanned.title, "launcher");
        let candidates = inspect_start_file_candidates(&root);
        assert_eq!(candidates[0].relative_path, "launcher.exe");
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.score < i32::MAX / 8)
        );
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn directory_without_launchable_file_is_not_imported() {
        let root = temp_root("empty");
        fs::write(root.join("readme.txt"), b"hello").unwrap();
        assert!(inspect_game_directory(&root).is_none());
        assert!(inspect_start_file_candidates(&root).is_empty());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn common_directory_scan_finds_nested_games_and_skips_hidden_directories() {
        let root = temp_root("scan");
        let games = root.join("Games");
        let alpha = games.join("Alpha");
        let beta = games.join("Beta");
        let hidden = games.join(".hidden");
        for directory in [&alpha, &beta, &hidden] {
            fs::create_dir_all(directory).unwrap();
        }
        fs::write(alpha.join("Alpha.exe"), b"fixture").unwrap();
        fs::write(beta.join("Beta.exe"), b"fixture").unwrap();
        fs::write(hidden.join("Hidden.exe"), b"fixture").unwrap();
        let found = scan_common_game_directories_in(&root);
        let paths: Vec<String> = found
            .iter()
            .map(|game| game.path.to_string_lossy().into_owned())
            .collect();
        assert!(paths.iter().any(|path| path.ends_with("Alpha")));
        assert!(paths.iter().any(|path| path.ends_with("Beta")));
        assert!(paths.iter().all(|path| !path.contains(".hidden")));
        fs::remove_dir_all(root).unwrap();
    }
}
