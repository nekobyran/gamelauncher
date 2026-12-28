use std::ffi::{c_char, CStr};

pub mod automation;
pub mod browser_state;
pub mod dynamic_core;
pub mod ecosystem;
pub mod engine_contract;
pub mod flutter_transport;
pub mod platform;
pub mod resource_catalog;
pub mod resource_search;
pub mod resource_search_settings;
pub mod resources_dispatch;
pub mod session;

pub use dynamic_core::DynamicCoreHandle;
pub use ecosystem::*;
pub use engine_contract::*;
pub use platform::*;
pub use session::*;

pub const API_VERSION: u32 = 5;

pub const MIN_DOWNLOAD_CHUNK_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_DOWNLOAD_CHUNKS: u32 = 4;

#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DistributionRegion {
    Global = 0,
    Cn = 1,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DistributionSource {
    Project = 0,
    Official = 1,
    Custom = 2,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepositoryUrlKind {
    GithubDirect = 0,
    GithubMirror = 1,
    Other = 2,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsEngineFamily {
    Unknown = 0,
    RenPy = 1,
    NwJs = 2,
    Hsp = 3,
    Rgss = 4,
    WolfRpg = 5,
    Kirikiri = 6,
    Onscripter = 7,
    Unity = 8,
    Godot = 9,
    Unreal = 10,
    Electron = 11,
    KirikiriZ = 12,
    Kirikiri2 = 13,
}

#[no_mangle]
pub extern "C" fn gamelaucher_core_api_version() -> u32 {
    API_VERSION
}

#[no_mangle]
pub extern "C" fn gamelaucher_engine_contract_version_major() -> u16 {
    ENGINE_CONTRACT_VERSION.major
}

#[no_mangle]
pub extern "C" fn gamelaucher_engine_contract_version_minor() -> u16 {
    ENGINE_CONTRACT_VERSION.minor
}

#[no_mangle]
pub extern "C" fn gamelaucher_dynamic_core_abi_version() -> u32 {
    DYNAMIC_CORE_ABI_VERSION
}

/// Returns a deterministic candidate priority. Lower values are preferred.
///
/// Project repositories always rank ahead of custom and official repositories.
/// Callers can still explicitly select official or custom candidates by
/// filtering the candidate set before sorting it.
pub fn distribution_priority(
    region: DistributionRegion,
    source: DistributionSource,
    url_kind: RepositoryUrlKind,
) -> u32 {
    let source_priority = match source {
        DistributionSource::Project => 0,
        DistributionSource::Custom => 100,
        DistributionSource::Official => 200,
    };
    let url_priority = match (region, url_kind) {
        (DistributionRegion::Cn, RepositoryUrlKind::GithubMirror) => 0,
        (DistributionRegion::Cn, RepositoryUrlKind::GithubDirect) => 10,
        (DistributionRegion::Cn, RepositoryUrlKind::Other) => 20,
        (DistributionRegion::Global, RepositoryUrlKind::GithubDirect) => 0,
        (DistributionRegion::Global, RepositoryUrlKind::Other) => 10,
        (DistributionRegion::Global, RepositoryUrlKind::GithubMirror) => 20,
    };
    source_priority + url_priority
}

pub fn validate_component_id(value: &str) -> bool {
    validate_safe_identifier(value, 64)
}

pub fn validate_repository_name(value: &str) -> bool {
    if value.len() > 100 || contains_unsafe_distribution_separator(value) {
        return false;
    }
    let suffix = value
        .strip_prefix("Gamelauncher-engine-")
        .or_else(|| value.strip_prefix("Gamelauncher-model-"))
        .or_else(|| value.strip_prefix("Gamelauncher-template-"));
    suffix.is_some_and(|suffix| validate_safe_identifier(suffix, 80))
}

pub fn validate_platform(value: &str) -> bool {
    !contains_unsafe_distribution_separator(value)
        && matches!(value, "windows" | "linux" | "android" | "macos" | "ios")
}

pub fn validate_abi(value: &str) -> bool {
    !contains_unsafe_distribution_separator(value)
        && matches!(
            value,
            "x86" | "x64" | "arm64" | "x86_64" | "armeabi-v7a" | "arm64-v8a"
        )
}

pub fn validate_distribution_target(platform: &str, abi: &str) -> bool {
    if !validate_platform(platform) || !validate_abi(abi) {
        return false;
    }
    match platform {
        "windows" => matches!(abi, "x86" | "x64" | "arm64"),
        "linux" | "macos" | "ios" => matches!(abi, "x64" | "arm64"),
        "android" => matches!(abi, "x86" | "x86_64" | "armeabi-v7a" | "arm64-v8a"),
        _ => false,
    }
}

pub fn download_chunk_count(file_size_bytes: u64) -> u32 {
    let chunks = file_size_bytes / MIN_DOWNLOAD_CHUNK_BYTES;
    chunks.clamp(1, u64::from(MAX_DOWNLOAD_CHUNKS)) as u32
}

#[no_mangle]
pub extern "C" fn gamelaucher_distribution_priority(
    region: i32,
    source: i32,
    url_kind: i32,
) -> i32 {
    let Some(region) = DistributionRegion::from_i32(region) else {
        return -1;
    };
    let Some(source) = DistributionSource::from_i32(source) else {
        return -1;
    };
    let Some(url_kind) = RepositoryUrlKind::from_i32(url_kind) else {
        return -1;
    };
    distribution_priority(region, source, url_kind) as i32
}

/// Validates a distribution component ID.
///
/// # Safety
/// `value` must be null or point to a valid, NUL-terminated byte string for the
/// duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_distribution_validate_component_id(
    value: *const c_char,
) -> i32 {
    bool_to_c(validate_component_id(&read_c_string(value)))
}

/// Validates a project or model repository name.
///
/// # Safety
/// `value` must be null or point to a valid, NUL-terminated byte string for the
/// duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_distribution_validate_repository_name(
    value: *const c_char,
) -> i32 {
    bool_to_c(validate_repository_name(&read_c_string(value)))
}

/// Validates a supported platform name.
///
/// # Safety
/// `value` must be null or point to a valid, NUL-terminated byte string for the
/// duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_distribution_validate_platform(value: *const c_char) -> i32 {
    bool_to_c(validate_platform(&read_c_string(value)))
}

/// Validates a supported ABI name.
///
/// # Safety
/// `value` must be null or point to a valid, NUL-terminated byte string for the
/// duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_distribution_validate_abi(value: *const c_char) -> i32 {
    bool_to_c(validate_abi(&read_c_string(value)))
}

/// Validates a supported platform and ABI pair.
///
/// # Safety
/// Both pointers must be null or point to valid, NUL-terminated byte strings
/// for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_distribution_validate_target(
    platform: *const c_char,
    abi: *const c_char,
) -> i32 {
    bool_to_c(validate_distribution_target(
        &read_c_string(platform),
        &read_c_string(abi),
    ))
}

#[no_mangle]
pub extern "C" fn gamelaucher_distribution_download_chunk_count(file_size_bytes: u64) -> u32 {
    download_chunk_count(file_size_bytes)
}

impl DistributionRegion {
    fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Global),
            1 => Some(Self::Cn),
            _ => None,
        }
    }
}

impl DistributionSource {
    fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Project),
            1 => Some(Self::Official),
            2 => Some(Self::Custom),
            _ => None,
        }
    }
}

impl RepositoryUrlKind {
    fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::GithubDirect),
            1 => Some(Self::GithubMirror),
            2 => Some(Self::Other),
            _ => None,
        }
    }
}

fn bool_to_c(value: bool) -> i32 {
    i32::from(value)
}

fn contains_unsafe_distribution_separator(value: &str) -> bool {
    value.contains(['/', '\\', '\0', ':'])
}

fn validate_safe_identifier(value: &str, max_length: usize) -> bool {
    if value.is_empty()
        || value.len() > max_length
        || contains_unsafe_distribution_separator(value)
        || value.contains("..")
    {
        return false;
    }
    let mut characters = value.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    let last = value.chars().next_back().unwrap_or(first);
    first.is_ascii_alphanumeric()
        && last.is_ascii_alphanumeric()
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

/// Classifies a Windows game inventory by engine-family file signatures.
///
/// # Safety
/// `start_path` and `newline_separated_paths` must be null or point to valid,
/// NUL-terminated UTF-8-compatible byte strings for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_windows_engine_family(
    start_path: *const c_char,
    newline_separated_paths: *const c_char,
) -> i32 {
    let start_path = read_c_string(start_path);
    let paths = read_c_string(newline_separated_paths);
    classify_windows_engine(&start_path, paths.lines()) as i32
}

/// Scores one Windows start candidate against the complete package inventory.
/// Lower scores are preferred.
///
/// # Safety
/// `candidate_path` and `newline_separated_paths` must be null or point to valid,
/// NUL-terminated UTF-8-compatible byte strings for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_windows_start_score(
    candidate_path: *const c_char,
    newline_separated_paths: *const c_char,
) -> i32 {
    let candidate_path = read_c_string(candidate_path);
    let paths = read_c_string(newline_separated_paths);
    let inventory = normalized_inventory(paths.lines());
    score_windows_start_candidate(&candidate_path, &inventory)
}

/// Selects the preferred Windows start-file index from a newline-delimited inventory.
/// Returns `-1` when no launchable entry exists.
///
/// # Safety
/// `newline_separated_paths` must be null or point to a valid, NUL-terminated
/// UTF-8-compatible byte string for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn gamelaucher_windows_select_start(
    newline_separated_paths: *const c_char,
) -> i32 {
    let paths = read_c_string(newline_separated_paths);
    select_windows_start_index(paths.lines())
        .map(|index| index as i32)
        .unwrap_or(-1)
}

pub fn classify_windows_engine<'a>(
    start_path: &str,
    paths: impl IntoIterator<Item = &'a str>,
) -> WindowsEngineFamily {
    let mut inventory = normalized_inventory(paths);
    let start_path = normalize_path(start_path);
    if !start_path.is_empty() && !inventory.iter().any(|path| path == &start_path) {
        inventory.push(start_path.clone());
    }
    let family = classify_windows_engine_from_inventory(&inventory);
    if family != WindowsEngineFamily::Kirikiri {
        return family;
    }
    match basename(&start_path) {
        "krkrz.exe" => WindowsEngineFamily::KirikiriZ,
        "krkr.exe" | "krkr2.exe" | "kag3.exe" | "tvpwin32.exe" => WindowsEngineFamily::Kirikiri2,
        _ => family,
    }
}

pub fn select_windows_start_index<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<usize> {
    let original: Vec<&str> = paths.into_iter().collect();
    let inventory = normalized_inventory(original.iter().copied());
    original
        .iter()
        .enumerate()
        .filter(|(_, path)| is_windows_start_path(&normalize_path(path)))
        .min_by(|(left_index, left), (right_index, right)| {
            let left_score = score_windows_start_candidate(left, &inventory);
            let right_score = score_windows_start_candidate(right, &inventory);
            left_score
                .cmp(&right_score)
                .then_with(|| normalize_path(left).cmp(&normalize_path(right)))
                .then_with(|| left_index.cmp(right_index))
        })
        .map(|(index, _)| index)
}

pub fn score_windows_start_candidate(candidate_path: &str, inventory: &[String]) -> i32 {
    let candidate = normalize_path(candidate_path);
    if candidate.is_empty() || !is_windows_start_path(&candidate) {
        return i32::MAX / 4;
    }
    let name = basename(&candidate);
    let extension = extension(name);
    let depth_penalty = candidate.split('/').filter(|part| !part.is_empty()).count() as i32 * 6;
    let mut score = match extension {
        "exe" => 20,
        "bat" | "cmd" | "com" => 42,
        "msi" => 70,
        _ => 120,
    } + depth_penalty;

    if is_in_utility_directory(&candidate) {
        score += 55;
    }
    if BLOCKED_NAME_TOKENS.iter().any(|token| name.contains(token)) {
        score += 90;
    }
    if name.contains("console") {
        score += 20;
    }
    if name == "electron.exe" {
        score += 18;
    }
    if is_generic_payload_launcher_name(name) {
        score += 24;
    } else if GENERIC_LAUNCH_TOKENS
        .iter()
        .any(|token| name.contains(token))
    {
        score += 6;
    }
    if PREFERRED_ENGINE_LAUNCHERS.contains(&name) {
        score -= 18;
    }

    let family = classify_windows_engine_from_inventory(inventory);
    if candidate_matches_engine_family(&candidate, inventory, family) {
        score -= 28;
    }
    if candidate_matches_parent_directory(&candidate) {
        score -= 12;
    }
    if is_runtime_helper(&candidate, inventory, family) {
        score += 80;
    }

    score
}

fn classify_windows_engine_from_inventory(inventory: &[String]) -> WindowsEngineFamily {
    let basenames: Vec<&str> = inventory.iter().map(|path| basename(path)).collect();
    let has = |needle: &str| inventory.iter().any(|path| path == needle);
    let has_suffix = |suffix: &str| inventory.iter().any(|path| path.ends_with(suffix));
    let has_segment = |segment: &str| {
        inventory.iter().any(|path| {
            path == segment
                || path.starts_with(&format!("{segment}/"))
                || path.contains(&format!("/{segment}/"))
        })
    };
    let basename_matches =
        |predicate: &dyn Fn(&str) -> bool| basenames.iter().any(|name| predicate(name));

    let renpy_runtime = has_segment("renpy/common")
        || has_segment("lib/windows-i686")
        || has_segment("lib/windows-x86_64")
        || basename_matches(&|name| matches!(name, "renpy.exe" | "python.exe" | "pythonw.exe"));
    let renpy_game = inventory.iter().any(|path| {
        let in_game = path.starts_with("game/") || path.contains("/game/");
        in_game
            && (path.ends_with(".rpa")
                || path.ends_with(".rpy")
                || path.ends_with(".rpyc")
                || path.ends_with("/script.py"))
    });
    let packaged_renpy_runtime = basename_matches(&|name| name == "renpy.exe")
        && inventory.iter().any(|path| {
            (path.contains("/lib/windows-i686/") || path.contains("/lib/windows-x86_64/"))
                && matches!(basename(path), "python.exe" | "pythonw.exe")
        });
    if renpy_runtime && (renpy_game || packaged_renpy_runtime) {
        return WindowsEngineFamily::RenPy;
    }

    let nw_runtime = basename_matches(&|name| name == "nw.dll" || name == "node.dll");
    let nw_manifest = has("package.json")
        || has_suffix("/package.json")
        || has("www/package.json")
        || has_suffix("/www/package.json");
    let nw_content = has_segment("www")
        || has_suffix("/rpg_core.js")
        || has_suffix("/rpg_managers.js")
        || has_suffix("/index.html");
    if nw_runtime && nw_manifest && nw_content {
        return WindowsEngineFamily::NwJs;
    }

    if basename_matches(&|name| {
        (name.starts_with("hsp") && name.ends_with(".dll"))
            || name == "hsp3.exe"
            || name == "hsp3dish.exe"
    }) {
        return WindowsEngineFamily::Hsp;
    }

    let rgss_runtime = basename_matches(&|name| name.starts_with("rgss") && name.ends_with(".dll"));
    let rgss_archive = inventory.iter().any(|path| {
        path.ends_with(".rgssad") || path.ends_with(".rgss2a") || path.ends_with(".rgss3a")
    });
    if (rgss_runtime || rgss_archive) && basename_matches(&|name| name == "game.ini") {
        return WindowsEngineFamily::Rgss;
    }

    if inventory.iter().any(|path| path.ends_with(".wolf"))
        || has("basicdata/game.dat")
        || has_suffix("/basicdata/game.dat")
    {
        return WindowsEngineFamily::WolfRpg;
    }

    let kirikiri_content = basename_matches(&|name| {
        name == "startup.tjs" || name == "config.tjs" || name.ends_with(".xp3")
    }) || inventory.iter().any(|path| path.ends_with(".ks"));
    if kirikiri_content {
        return WindowsEngineFamily::Kirikiri;
    }

    let ons_content = basename_matches(&|name| {
        matches!(name, "0.txt" | "00.txt" | "nscript.dat" | "nscr_sec.dat")
            || name.ends_with(".nsa")
            || name.ends_with(".sar")
    });
    if ons_content {
        return WindowsEngineFamily::Onscripter;
    }

    if has_suffix("/unityplayer.dll")
        || basename_matches(&|name| name == "unityplayer.dll")
        || inventory
            .iter()
            .any(|path| path.ends_with("_data/globalgamemanagers"))
    {
        return WindowsEngineFamily::Unity;
    }

    if inventory.iter().any(|path| path.ends_with(".pck"))
        || basename_matches(&|name| name == "godot.windows.opt.tools.64.exe")
    {
        return WindowsEngineFamily::Godot;
    }

    if has_segment("engine/binaries/win64")
        || inventory
            .iter()
            .any(|path| path.ends_with("-win64-shipping.exe"))
    {
        return WindowsEngineFamily::Unreal;
    }

    if basename_matches(&|name| name == "chrome_elf.dll")
        && (basename_matches(&|name| name == "resources.pak")
            || basename_matches(&|name| name == "icudtl.dat"))
    {
        return WindowsEngineFamily::Electron;
    }

    WindowsEngineFamily::Unknown
}

fn candidate_matches_engine_family(
    candidate: &str,
    inventory: &[String],
    family: WindowsEngineFamily,
) -> bool {
    let name = basename(candidate);
    let directory = parent_path(candidate);
    match family {
        WindowsEngineFamily::Unknown => false,
        WindowsEngineFamily::RenPy => {
            !matches!(
                name,
                "renpy.exe" | "python.exe" | "pythonw.exe" | "zsync.exe"
            ) && same_directory_has(candidate, inventory, |path| {
                path.ends_with(".rpa") || path.ends_with(".rpyc") || path.ends_with(".rpy")
            })
        }
        WindowsEngineFamily::NwJs => same_directory_has(candidate, inventory, |path| {
            matches!(basename(path), "nw.dll" | "node.dll" | "package.json")
        }),
        WindowsEngineFamily::Hsp => same_directory_has(candidate, inventory, |path| {
            let sibling = basename(path);
            sibling.starts_with("hsp") && sibling.ends_with(".dll")
        }),
        WindowsEngineFamily::Rgss => same_directory_has(candidate, inventory, |path| {
            basename(path) == "game.ini"
                || (basename(path).starts_with("rgss") && basename(path).ends_with(".dll"))
        }),
        WindowsEngineFamily::WolfRpg => inventory.iter().any(|path| {
            parent_path(path) == directory
                && (path.ends_with(".wolf") || path.ends_with("basicdata/game.dat"))
        }),
        WindowsEngineFamily::Kirikiri
        | WindowsEngineFamily::KirikiriZ
        | WindowsEngineFamily::Kirikiri2 => {
            PREFERRED_KIRIKIRI_LAUNCHERS.contains(&name)
                || same_directory_has(candidate, inventory, |path| {
                    let sibling = basename(path);
                    sibling == "startup.tjs" || sibling.ends_with(".xp3")
                })
        }
        WindowsEngineFamily::Onscripter => {
            PREFERRED_ONS_LAUNCHERS.contains(&name)
                || same_directory_has(candidate, inventory, |path| {
                    let sibling = basename(path);
                    matches!(sibling, "0.txt" | "00.txt" | "nscript.dat" | "nscr_sec.dat")
                        || sibling.ends_with(".nsa")
                        || sibling.ends_with(".sar")
                })
        }
        WindowsEngineFamily::Unity => {
            let stem = file_stem(name);
            let data_directory = join_relative(directory, &format!("{stem}_data"));
            inventory.iter().any(|path| {
                path == &join_relative(&data_directory, "globalgamemanagers")
                    || path.starts_with(&format!("{data_directory}/"))
            })
        }
        WindowsEngineFamily::Godot => {
            let stem = file_stem(name);
            let pack = join_relative(directory, &format!("{stem}.pck"));
            inventory
                .iter()
                .any(|path| parent_path(path) == directory && path == &pack)
        }
        WindowsEngineFamily::Unreal => {
            if name.ends_with("-win64-shipping.exe") || candidate.contains("/binaries/win64/") {
                return true;
            }
            let stem = file_stem(name);
            let project_binary_directory =
                join_relative(directory, &format!("{stem}/binaries/win64"));
            inventory.iter().any(|path| {
                path.starts_with(&format!("{project_binary_directory}/"))
                    && path.ends_with("-win64-shipping.exe")
            })
        }
        WindowsEngineFamily::Electron => same_directory_has(candidate, inventory, |path| {
            matches!(
                basename(path),
                "chrome_elf.dll" | "resources.pak" | "icudtl.dat"
            )
        }),
    }
}

fn is_runtime_helper(candidate: &str, inventory: &[String], family: WindowsEngineFamily) -> bool {
    let name = basename(candidate);
    match family {
        WindowsEngineFamily::RenPy => {
            matches!(
                name,
                "renpy.exe" | "python.exe" | "pythonw.exe" | "zsync.exe"
            )
        }
        WindowsEngineFamily::Unity => name.contains("crashhandler"),
        WindowsEngineFamily::Electron => name == "electron.exe",
        _ => {
            is_in_utility_directory(candidate)
                || inventory.iter().any(|path| {
                    parent_path(path) == parent_path(candidate)
                        && BLOCKED_NAME_TOKENS
                            .iter()
                            .any(|token| basename(candidate).contains(token))
                })
        }
    }
}

fn same_directory_has(
    candidate: &str,
    inventory: &[String],
    predicate: impl Fn(&str) -> bool,
) -> bool {
    let directory = parent_path(candidate);
    inventory
        .iter()
        .any(|path| parent_path(path) == directory && predicate(path))
}

fn candidate_matches_parent_directory(candidate: &str) -> bool {
    let parent = parent_path(candidate);
    let directory_name = basename(parent);
    let stem = file_stem(basename(candidate));
    !directory_name.is_empty()
        && !stem.is_empty()
        && normalize_identity(directory_name) == normalize_identity(stem)
}

fn is_generic_payload_launcher_name(name: &str) -> bool {
    let stem = normalize_identity(file_stem(name));
    matches!(
        stem.as_str(),
        "launcher"
            | "start"
            | "play"
            | "gamelauncher"
            | "startgame"
            | "gamestart"
            | "playgame"
            | "gameplay"
            | "launchgame"
            | "gamelaunch"
            | "bootstrap"
            | "bootstrapper"
    )
}

fn is_windows_start_path(path: &str) -> bool {
    matches!(
        extension(basename(path)),
        "exe" | "bat" | "cmd" | "com" | "msi"
    )
}

fn is_in_utility_directory(path: &str) -> bool {
    path.split('/')
        .any(|segment| UTILITY_DIRECTORY_NAMES.contains(&segment))
}

fn normalized_inventory<'a>(paths: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    paths
        .into_iter()
        .map(normalize_path)
        .filter(|path| !path.is_empty())
        .collect()
}

unsafe fn read_c_string(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    CStr::from_ptr(pointer).to_string_lossy().into_owned()
}

fn normalize_path(path: &str) -> String {
    path.trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_lowercase()
}

fn normalize_identity(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn parent_path(path: &str) -> &str {
    path.rsplit_once('/')
        .map(|(parent, _)| parent)
        .unwrap_or("")
}

fn join_relative(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        child.to_owned()
    } else {
        format!("{parent}/{child}")
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.')
        .map(|(_, extension)| extension)
        .unwrap_or("")
}

fn file_stem(name: &str) -> &str {
    name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name)
}

const GENERIC_LAUNCH_TOKENS: &[&str] = &["start", "launcher", "play"];

const BLOCKED_NAME_TOKENS: &[&str] = &[
    "setup",
    "autorun",
    "install",
    "unins",
    "uninstall",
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
    "vcruntime",
    "dxsetup",
    "directx",
    "dotnetfx",
    "openal",
    "physx",
    "prereq",
    "squirrel",
    "extractor",
    "archiver",
    "7-zip",
    "7zip",
];

const UTILITY_DIRECTORY_NAMES: &[&str] = &[
    "_commonredist",
    "commonredist",
    "redist",
    "redistributable",
    "redistributables",
    "support",
    "supports",
    "tool",
    "tools",
    "helper",
    "helpers",
    "extras",
    "extra",
    "thirdparty",
    "third_party",
    "installer",
    "installers",
    "prereq",
    "prereqs",
    "prerequisites",
    "directx",
    "vcredist",
    "vc_redist",
    "dotnet",
];

const PREFERRED_ENGINE_LAUNCHERS: &[&str] = &[
    "rpg_rt.exe",
    "godot.exe",
    "suika.exe",
    "suika2.exe",
    "suika3.exe",
    "nvlist.exe",
    "novelrt.exe",
    "light.vn.exe",
    "lightvn.exe",
    "lightvnplayer.exe",
    "wolf.exe",
    "wolfplayer.exe",
    "siglusengine.exe",
    "krkr.exe",
    "krkr2.exe",
    "krkrz.exe",
    "kag.exe",
    "kag3.exe",
    "tvpwin32.exe",
    "nscripter.exe",
    "onscripter.exe",
    "onscripter-en.exe",
    "ponscripter.exe",
    "pnscripter.exe",
    "reallive.exe",
    "kinetic.exe",
    "kineticnovel.exe",
    "advhd.exe",
    "bgi.exe",
    "buriko.exe",
    "artemis.exe",
    "tyranoplayer.exe",
    "renpy.exe",
    "malie.exe",
    "lcsebody.exe",
    "cmvs32.exe",
    "qlie.exe",
    "rugp.exe",
    "majiro.exe",
    "livemaker.exe",
    "livenovel.exe",
    "catsystem2.exe",
    "cs2.exe",
    "yu-ris.exe",
    "yuris.exe",
    "lucifen.exe",
    "entisgls.exe",
];

const PREFERRED_KIRIKIRI_LAUNCHERS: &[&str] = &[
    "krkr.exe",
    "krkr2.exe",
    "krkrz.exe",
    "kag.exe",
    "kag3.exe",
    "tvpwin32.exe",
];

const PREFERRED_ONS_LAUNCHERS: &[&str] = &[
    "nscripter.exe",
    "onscripter.exe",
    "onscripter-en.exe",
    "ponscripter.exe",
    "pnscripter.exe",
];
