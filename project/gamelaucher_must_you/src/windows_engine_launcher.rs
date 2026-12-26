//! Windows engine launch planning ported from Flutter
//! `lib/services/windows_engine_launcher.dart`.
//!
//! Resolves KRKR, ONS, EasyRPG and local Web games to the same executables,
//! arguments and working directories as the Flutter Windows launcher. The
//! per-game `.exe`/script is preferred when present, then the installed
//! downloaded runtime under `engines/windows/<engine>` or
//! `components/engine/<engine>/.../windows/...`.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use crate::package_editor::GameEngineType;
use crate::state::GameEntry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineLaunchPlan {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    pub working_directory: PathBuf,
}

pub fn resolve_runtime_path(game: &GameEntry, engine: GameEngineType) -> PathBuf {
    let base = PathBuf::from(&game.path);
    let Some(target) = normalized_launch_target(game.launch_target.as_deref()) else {
        return base;
    };
    let launch_path = base.join(&target);
    if engine.uses_wine_compatibility_runtime() {
        return launch_path;
    }
    if game.launch_target_is_file {
        return launch_path;
    }
    let lower = target.to_ascii_lowercase();
    if engine == GameEngineType::Kr2
        && (lower == "data/system/initialize.tjs" || lower == "system/initialize.tjs")
    {
        return base;
    }
    if target.contains('/') {
        return launch_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or(launch_path);
    }
    base
}

pub fn resolve(
    runtime_path: &Path,
    engine: GameEngineType,
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Result<EngineLaunchPlan, String> {
    match engine {
        GameEngineType::Kr2 => resolve_krkr(
            runtime_path,
            additional_search_roots,
            include_default_search_roots,
        ),
        GameEngineType::Ons => resolve_ons(
            runtime_path,
            additional_search_roots,
            include_default_search_roots,
        ),
        GameEngineType::Rpg => resolve_rpg(
            runtime_path,
            additional_search_roots,
            include_default_search_roots,
        ),
        GameEngineType::Artemis
        | GameEngineType::Tyrano
        | GameEngineType::Rmmz
        | GameEngineType::Vn
        | GameEngineType::WebOther => resolve_web(runtime_path),
        _ => Err(format!("{} 引擎不使用原生引擎启动计划", engine.label())),
    }
}

pub fn resolve_krkr_project_input(path: &Path, launch_target_is_file: bool) -> PathBuf {
    if path.is_dir() {
        if has_loose_startup(path) {
            return absolute_path(path);
        }
        let data = path.join("data.xp3");
        return if data.is_file() {
            absolute_path(&data)
        } else {
            absolute_path(path)
        };
    }
    if !path.is_file() {
        return path.to_path_buf();
    }
    let name = file_name_lower(path);
    let extension = name.rsplit_once('.').map(|(_, ext)| ext.to_owned());
    if extension.as_deref() == Some("xp3") {
        if launch_target_is_file {
            return absolute_path(path);
        }
        let data = path.parent().map(|parent| parent.join("data.xp3"));
        return match data {
            Some(data) if data.is_file() => absolute_path(&data),
            _ => absolute_path(path),
        };
    }
    if name == "initialize.tjs" {
        let mut project_directory = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf());
        if file_name_lower(&project_directory) == "system" {
            project_directory = parent_or_self(&project_directory);
        }
        if file_name_lower(&project_directory) == "data" {
            project_directory = parent_or_self(&project_directory);
        }
        return absolute_path(&project_directory);
    }
    if name.ends_with(".tjs") {
        return path
            .parent()
            .map(absolute_path)
            .unwrap_or_else(|| absolute_path(path));
    }
    absolute_path(path)
}

fn has_loose_startup(directory: &Path) -> bool {
    [
        "startup.tjs",
        "data/system/initialize.tjs",
        "data/system/Initialize.tjs",
        "system/initialize.tjs",
        "system/Initialize.tjs",
    ]
    .iter()
    .any(|relative| join_relative(directory, relative).is_file())
}

fn resolve_krkr(
    runtime_path: &Path,
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Result<EngineLaunchPlan, String> {
    if let Some(plan) = resolve_preferred_external_krkr(
        runtime_path,
        additional_search_roots,
        include_default_search_roots,
    ) {
        return Ok(plan);
    }
    let game_dir = absolute_path(&directory_for(runtime_path));
    let game_input = resolve_krkr_project_input(runtime_path, runtime_path.is_file());
    let Some(interpreter) = find_runtime(
        "krkr",
        &["krkrsdl2.exe", "krkrz.exe", "krkr2.exe", "krkr.exe"],
        additional_search_roots,
        include_default_search_roots,
    ) else {
        return Err(
            "Windows KRKR 运行组件未安装，请先在下载管理中安装当前平台与 ABI 的组件。".into(),
        );
    };
    Ok(EngineLaunchPlan {
        executable: interpreter,
        arguments: vec!["-nosel".into(), game_input.to_string_lossy().into_owned()],
        working_directory: game_dir,
    })
}

/// Returns only the external routes that take precedence over the installed
/// in-process `engine_api.dll` in Flutter's `HomePage` launch flow. A bundled
/// game launcher or installed standalone runtime stays external; a downloaded
/// `krkrsdl2.exe` is used only when no in-process engine is installed.
pub fn resolve_preferred_external_krkr(
    runtime_path: &Path,
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Option<EngineLaunchPlan> {
    if let Some(launcher) = find_first_existing(
        runtime_path,
        &["krkr.exe", "krkr2.exe", "krkrz.exe", "krkrsdl2.exe"],
    ) {
        return Some(build_command_plan(&launcher));
    }
    let game_dir = absolute_path(&directory_for(runtime_path));
    let game_input = resolve_krkr_project_input(runtime_path, runtime_path.is_file());
    if let Some(standalone) =
        find_standalone_krkr_runtime(additional_search_roots, include_default_search_roots)
    {
        return Some(EngineLaunchPlan {
            executable: standalone,
            arguments: vec!["--game".into(), game_input.to_string_lossy().into_owned()],
            working_directory: game_dir,
        });
    }
    None
}

fn resolve_ons(
    runtime_path: &Path,
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Result<EngineLaunchPlan, String> {
    if let Some(launcher) = find_first_existing(
        runtime_path,
        &["onscripter.exe", "ponscripter.exe", "nscript.exe"],
    )
    .or_else(|| find_generic_windows_launcher(runtime_path))
    {
        return Ok(build_command_plan(&launcher));
    }
    let game_dir = absolute_path(&directory_for(runtime_path));
    let Some(interpreter) = find_runtime(
        "ons",
        &["onscripter.exe", "ponscripter.exe"],
        additional_search_roots,
        include_default_search_roots,
    ) else {
        return Err(
            "Windows ONS 运行组件未安装，请先在下载管理中安装当前平台与 ABI 的组件。".into(),
        );
    };
    Ok(EngineLaunchPlan {
        executable: interpreter,
        arguments: vec!["-r".into(), game_dir.to_string_lossy().into_owned()],
        working_directory: game_dir,
    })
}

fn resolve_rpg(
    runtime_path: &Path,
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Result<EngineLaunchPlan, String> {
    if let Some(launcher) = find_first_existing(runtime_path, &["RPG_RT.exe"])
        .or_else(|| find_generic_windows_launcher(runtime_path))
    {
        return Ok(build_command_plan(&launcher));
    }
    let game_dir = absolute_path(&directory_for(runtime_path));
    let Some(interpreter) = find_runtime(
        "rpg",
        &["easyrpg-player.exe", "Player.exe"],
        additional_search_roots,
        include_default_search_roots,
    ) else {
        return Err(
            "Windows EasyRPG 运行组件未安装，请先在下载管理中安装当前平台与 ABI 的组件。".into(),
        );
    };
    Ok(EngineLaunchPlan {
        executable: interpreter,
        arguments: vec![game_dir.to_string_lossy().into_owned()],
        working_directory: game_dir,
    })
}

fn resolve_web(runtime_path: &Path) -> Result<EngineLaunchPlan, String> {
    let Some(entry) = find_web_entry(runtime_path) else {
        return Err("未找到可运行的 Web 入口：index.html".into());
    };
    let working_directory = entry
        .parent()
        .map(absolute_path)
        .unwrap_or_else(|| absolute_path(&entry));
    Ok(EngineLaunchPlan {
        executable: PathBuf::from("rundll32.exe"),
        arguments: vec![
            "url.dll,FileProtocolHandler".into(),
            entry.to_string_lossy().into_owned(),
        ],
        working_directory,
    })
}

fn find_web_entry(runtime_path: &Path) -> Option<PathBuf> {
    if runtime_path.is_file() {
        let name = file_name_lower(runtime_path);
        if name == "index.html" || name == "index.htm" {
            return Some(absolute_path(runtime_path));
        }
        return None;
    }
    find_first_existing(
        runtime_path,
        &["index.html", "index.htm", "www/index.html", "www/index.htm"],
    )
}

fn build_command_plan(file: &Path) -> EngineLaunchPlan {
    let absolute = absolute_path(file);
    let working_directory = absolute
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| absolute.clone());
    let (executable, arguments) =
        crate::game_launch::resolve_windows_launch_command(&absolute, Vec::new());
    EngineLaunchPlan {
        executable,
        arguments,
        working_directory,
    }
}

fn find_first_existing(game_path: &Path, relative_paths: &[&str]) -> Option<PathBuf> {
    if game_path.is_file() {
        let name = file_name_lower(game_path);
        for relative_path in relative_paths {
            let relative_name = relative_path
                .rsplit('/')
                .next()
                .unwrap_or(relative_path)
                .to_ascii_lowercase();
            if name == relative_name {
                return Some(absolute_path(game_path));
            }
        }
        return None;
    }
    if !game_path.is_dir() {
        return None;
    }
    for relative_path in relative_paths {
        let candidate = join_relative(game_path, relative_path);
        if candidate.is_file() {
            return Some(absolute_path(&candidate));
        }
    }
    None
}

fn find_generic_windows_launcher(game_path: &Path) -> Option<PathBuf> {
    if game_path.is_file() {
        return is_windows_start_path(game_path).then(|| absolute_path(game_path));
    }
    if !game_path.is_dir() {
        return None;
    }
    let scanned = crate::game_scanner::inspect_game_directory(game_path)?;
    let relative = scanned.launch_target?;
    Some(absolute_path(game_path).join(relative))
}

fn is_windows_start_path(path: &Path) -> bool {
    let name = file_name_lower(path);
    [".exe", ".bat", ".cmd", ".com", ".msi"]
        .iter()
        .any(|extension| name.ends_with(extension))
}

fn find_standalone_krkr_runtime(
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Option<PathBuf> {
    for root in runtime_search_roots(additional_search_roots, include_default_search_roots) {
        for relative in [
            "release/engines/windows/krkr/standalone/krkr2.exe",
            "engines/windows/krkr/standalone/krkr2.exe",
        ] {
            let candidate = join_relative(&root, relative);
            if candidate.is_file() {
                return Some(absolute_path(&candidate));
            }
        }
    }
    None
}

fn find_runtime(
    engine_id: &str,
    names: &[&str],
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Option<PathBuf> {
    for root in runtime_search_roots(additional_search_roots, include_default_search_roots) {
        for name in names {
            for relative in [
                format!("release/engines/windows/{engine_id}/{name}"),
                format!("engines/windows/{engine_id}/{name}"),
            ] {
                let candidate = join_relative(&root, &relative);
                if candidate.is_file() {
                    return Some(absolute_path(&candidate));
                }
            }
        }
        let downloaded = root.join("components").join("engine").join(engine_id);
        if downloaded.is_dir()
            && let Some(found) = find_downloaded_runtime(&downloaded, names)
        {
            return Some(found);
        }
    }
    None
}

fn find_downloaded_runtime(root: &Path, names: &[&str]) -> Option<PathBuf> {
    let accepted: Vec<String> = names.iter().map(|name| name.to_ascii_lowercase()).collect();
    let mut stack = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = stack.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
        .into_iter()
        .find(|path| {
            accepted.contains(&file_name_lower(path))
                && path.components().any(|component| {
                    component
                        .as_os_str()
                        .to_string_lossy()
                        .eq_ignore_ascii_case("windows")
                })
        })
        .map(|path| absolute_path(&path))
}

pub fn runtime_search_roots(
    additional_search_roots: &[PathBuf],
    include_default_search_roots: bool,
) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for root in additional_search_roots {
        push_unique_root(&mut roots, root);
    }
    if include_default_search_roots {
        if let Ok(current) = env::current_dir() {
            push_unique_root(&mut roots, &current);
        }
        if let Ok(executable) = env::current_exe()
            && let Some(parent) = executable.parent()
        {
            push_unique_root(&mut roots, parent);
        }
        for key in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(value) = env::var_os(key).filter(|value| !value.is_empty()) {
                push_unique_root(&mut roots, Path::new(&value));
            }
        }
    }
    let initial = roots.clone();
    for root in initial {
        let mut current = root.clone();
        while let Some(parent) = current.parent() {
            if parent.as_os_str().is_empty() || parent == current {
                break;
            }
            push_unique_root(&mut roots, parent);
            current = parent.to_path_buf();
        }
    }
    roots
}

fn push_unique_root(roots: &mut Vec<PathBuf>, root: &Path) {
    if root.as_os_str().is_empty() {
        return;
    }
    let key = root
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    if roots.iter().any(|existing| {
        existing
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase()
            == key
    }) {
        return;
    }
    roots.push(root.to_path_buf());
}

fn normalized_launch_target(raw: Option<&str>) -> Option<String> {
    let raw = raw?.replace('\\', "/").trim().to_owned();
    if raw.is_empty() || raw.starts_with('/') {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return None;
    }
    let parts: Vec<&str> = raw.split('/').filter(|part| !part.is_empty()).collect();
    if parts.is_empty() || parts.iter().any(|part| *part == "..") {
        return None;
    }
    Some(parts.join("/"))
}

pub fn absolute_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn directory_for(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    }
}

fn parent_or_self(path: &Path) -> PathBuf {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| path.to_path_buf())
}

fn join_relative(root: &Path, relative: &str) -> PathBuf {
    let mut result = root.to_path_buf();
    for part in relative.split('/').filter(|part| !part.is_empty()) {
        result.push(part);
    }
    result
}

fn file_name_lower(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_root(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let root = env::temp_dir().join(format!(
            "must-you-engine-launcher-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&root).expect("create temp fixture root");
        root
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture directory");
        }
        fs::write(path, b"fixture").expect("write fixture file");
    }

    fn same_path(left: &Path, right: &Path) -> bool {
        left.to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase()
            == right
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase()
    }

    #[test]
    fn krkr_prefers_installed_standalone_runtime_with_project_data_xp3() {
        let root = temp_root("krkr-standalone");
        let runtime_root = root.join("sdk");
        let standalone = runtime_root.join("release/engines/windows/krkr/standalone/krkr2.exe");
        touch(&standalone);
        let game_dir = root.join("Game");
        touch(&game_dir.join("startup.tjs"));
        touch(&game_dir.join("data.xp3"));
        let plan = resolve(&game_dir, GameEngineType::Kr2, &[runtime_root], false)
            .expect("standalone plan");
        assert!(same_path(&plan.executable, &absolute_path(&standalone)));
        assert_eq!(plan.arguments[0], "--game");
        assert!(same_path(
            Path::new(&plan.arguments[1]),
            &absolute_path(&game_dir)
        ));
        assert!(same_path(
            &plan.working_directory,
            &absolute_path(&game_dir)
        ));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn krkr_uses_downloaded_interpreter_and_data_xp3_when_no_loose_startup() {
        let root = temp_root("krkr-downloaded");
        let runtime_root = root.join("appdata");
        let interpreter = runtime_root.join("components/engine/krkr/1.0/windows/krkrsdl2.exe");
        touch(&interpreter);
        let game_dir = root.join("Game");
        touch(&game_dir.join("data.xp3"));
        touch(&game_dir.join("adult.xp3"));
        let plan = resolve(&game_dir, GameEngineType::Kr2, &[runtime_root], false)
            .expect("interpreter plan");
        assert!(same_path(&plan.executable, &absolute_path(&interpreter)));
        assert_eq!(plan.arguments[0], "-nosel");
        assert!(same_path(
            Path::new(&plan.arguments[1]),
            &absolute_path(&game_dir.join("data.xp3"))
        ));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn krkr_project_input_keeps_explicit_xp3_and_normalizes_initialize_tjs() {
        let root = temp_root("krkr-input");
        let game_dir = root.join("Game");
        let data = game_dir.join("data.xp3");
        touch(&data);
        touch(&game_dir.join("adult.xp3"));
        assert!(same_path(
            &resolve_krkr_project_input(&data, true),
            &absolute_path(&data)
        ));
        assert!(same_path(
            &resolve_krkr_project_input(&data, false),
            &absolute_path(&data)
        ));
        let init = game_dir.join("data/system/initialize.tjs");
        touch(&init);
        assert!(same_path(
            &resolve_krkr_project_input(&init, true),
            &absolute_path(&game_dir)
        ));
        let loose = root.join("Loose");
        touch(&loose.join("startup.tjs"));
        assert!(same_path(
            &resolve_krkr_project_input(&loose, false),
            &absolute_path(&loose)
        ));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn krkr_prefers_bundled_launcher_then_reports_missing_runtime() {
        let root = temp_root("krkr-bundled");
        let game_dir = root.join("Game");
        let bundled = game_dir.join("krkr.exe");
        touch(&bundled);
        let plan = resolve(&game_dir, GameEngineType::Kr2, &[], false).expect("bundled plan");
        assert!(same_path(&plan.executable, &absolute_path(&bundled)));
        assert!(plan.arguments.is_empty());
        let missing = root.join("Missing");
        fs::create_dir_all(&missing).expect("missing game dir");
        let error = resolve(&missing, GameEngineType::Kr2, &[], false)
            .expect_err("missing runtime must fail");
        assert!(error.contains("Windows KRKR 运行组件未安装"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn ons_prefers_game_launcher_then_downloaded_interpreter() {
        let root = temp_root("ons");
        let game_dir = root.join("Game");
        let launcher = game_dir.join("onscripter.exe");
        touch(&launcher);
        let plan = resolve(&game_dir, GameEngineType::Ons, &[], false).expect("ons launcher");
        assert!(same_path(&plan.executable, &absolute_path(&launcher)));
        let downloaded_dir = root.join("Game2");
        fs::create_dir_all(&downloaded_dir).expect("ons game dir");
        let runtime_root = root.join("runtime");
        let interpreter = runtime_root.join("engines/windows/ons/onscripter.exe");
        touch(&interpreter);
        let plan = resolve(&downloaded_dir, GameEngineType::Ons, &[runtime_root], false)
            .expect("ons interpreter");
        assert!(same_path(&plan.executable, &absolute_path(&interpreter)));
        assert_eq!(plan.arguments[0], "-r");
        assert!(same_path(
            Path::new(&plan.arguments[1]),
            &absolute_path(&downloaded_dir)
        ));
        let error = resolve(&root.join("Missing"), GameEngineType::Ons, &[], false)
            .expect_err("missing ons runtime");
        assert!(error.contains("Windows ONS 运行组件未安装"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn rpg_prefers_rpg_rt_then_generic_launcher_then_easyrpg() {
        let root = temp_root("rpg");
        let game_dir = root.join("RpgGame");
        let rpg_rt = game_dir.join("RPG_RT.exe");
        touch(&rpg_rt);
        let plan = resolve(&game_dir, GameEngineType::Rpg, &[], false).expect("rpg rt");
        assert!(same_path(&plan.executable, &absolute_path(&rpg_rt)));

        let generic_dir = root.join("GenericRpg");
        let generic = generic_dir.join("Adventure.exe");
        touch(&generic);
        let plan =
            resolve(&generic_dir, GameEngineType::Rpg, &[], false).expect("generic launcher");
        assert!(same_path(&plan.executable, &absolute_path(&generic)));

        let easy_dir = root.join("EasyGame");
        fs::create_dir_all(&easy_dir).expect("easyrpg game dir");
        let runtime_root = root.join("runtime");
        let player = runtime_root.join("engines/windows/rpg/easyrpg-player.exe");
        touch(&player);
        let plan =
            resolve(&easy_dir, GameEngineType::Rpg, &[runtime_root], false).expect("easyrpg plan");
        assert!(same_path(&plan.executable, &absolute_path(&player)));
        assert!(same_path(
            Path::new(&plan.arguments[0]),
            &absolute_path(&easy_dir)
        ));
        let error = resolve(&root.join("Missing"), GameEngineType::Rpg, &[], false)
            .expect_err("missing rpg runtime");
        assert!(error.contains("Windows EasyRPG 运行组件未安装"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn web_engines_open_index_html_through_the_protocol_handler() {
        let root = temp_root("web");
        let game_dir = root.join("WebGame");
        let entry = game_dir.join("www/index.html");
        touch(&entry);
        for engine in [
            GameEngineType::Artemis,
            GameEngineType::Tyrano,
            GameEngineType::Rmmz,
            GameEngineType::Vn,
            GameEngineType::WebOther,
        ] {
            let plan = resolve(&game_dir, engine, &[], false).expect("web plan");
            assert_eq!(plan.executable, PathBuf::from("rundll32.exe"));
            assert_eq!(plan.arguments[0], "url.dll,FileProtocolHandler");
            assert!(same_path(
                Path::new(&plan.arguments[1]),
                &absolute_path(&entry)
            ));
            assert!(same_path(
                &plan.working_directory,
                &absolute_path(&game_dir.join("www"))
            ));
        }
        let error = resolve(&root.join("Empty"), GameEngineType::Tyrano, &[], false)
            .expect_err("missing web entry");
        assert!(error.contains("未找到可运行的 Web 入口"));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn runtime_path_resolution_matches_game_info_rules() {
        let root = temp_root("runtime-path");
        let game_dir = root.join("Game");
        let entry = GameEntry {
            path: game_dir.to_string_lossy().into_owned(),
            launch_target: Some("data/system/initialize.tjs".into()),
            engine: Some("kr2".into()),
            ..GameEntry::default()
        };
        assert!(same_path(
            &resolve_runtime_path(&entry, GameEngineType::Kr2),
            &game_dir
        ));
        let nested = GameEntry {
            launch_target: Some("sub/data.xp3".into()),
            ..entry.clone()
        };
        assert!(same_path(
            &resolve_runtime_path(&nested, GameEngineType::Kr2),
            &game_dir.join("sub")
        ));
        let file_target = GameEntry {
            launch_target: Some("data.xp3".into()),
            launch_target_is_file: true,
            ..entry.clone()
        };
        assert!(same_path(
            &resolve_runtime_path(&file_target, GameEngineType::Kr2),
            &game_dir.join("data.xp3")
        ));
        let wine = GameEntry {
            launch_target: Some("bin/game.exe".into()),
            ..entry.clone()
        };
        assert!(same_path(
            &resolve_runtime_path(&wine, GameEngineType::Windows),
            &game_dir.join("bin/game.exe")
        ));
        let absolute = GameEntry {
            launch_target: Some(r"C:\Games\elsewhere.exe".into()),
            ..entry.clone()
        };
        assert!(same_path(
            &resolve_runtime_path(&absolute, GameEngineType::Kr2),
            &game_dir
        ));
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn default_search_roots_include_ancestors_of_additional_roots() {
        let root = temp_root("roots");
        let nested = root.join("a/b");
        fs::create_dir_all(&nested).expect("nested root");
        let roots = runtime_search_roots(&[nested.clone()], false);
        assert!(roots.iter().any(|entry| same_path(entry, &nested)));
        assert!(roots.iter().any(|entry| same_path(entry, &root.join("a"))));
        assert!(roots.iter().any(|entry| same_path(entry, &root)));
        fs::remove_dir_all(&root).ok();
    }
}
