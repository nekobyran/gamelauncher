use std::{
    fs,
    path::{Path, PathBuf},
};

use rustui::core::{Command, MaterialIcon};
use serde::{Deserialize, Serialize};

use crate::pc_engine_settings::PcEngineSettings;
use crate::resource_settings::{ResourceSettingsController, default_storage_root};
use crate::screen_translation_settings::ScreenTranslationSettings;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Home,
    Projects,
    Resources,
    Settings,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GameEntry {
    pub title: String,
    pub path: String,
    pub engine: Option<String>,
    pub cover_path: Option<String>,
    pub play_duration_seconds: Option<u64>,
    pub last_played: Option<i64>,
    pub launch_target: Option<String>,
    pub launch_target_is_file: bool,
    pub developer: Option<String>,
    #[serde(rename = "platformLaunchTarget", skip_serializing_if = "Option::is_none")]
    pub platform_launch_target: Option<PlatformLaunchTarget>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PlatformLaunchTarget {
    pub kind: String,
    #[serde(rename = "launcherId", skip_serializing_if = "Option::is_none")]
    pub launcher_id: Option<String>,
    #[serde(rename = "executablePath", skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<String>,
    #[serde(rename = "packageId", skip_serializing_if = "Option::is_none")]
    pub package_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<String>,
}

impl PlatformLaunchTarget {
    pub fn is_built_in(&self) -> bool {
        self.kind.trim().is_empty() || self.kind == "builtInEngine"
    }

    pub fn normalized_launcher_id(&self) -> Option<&str> {
        self.launcher_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    pub fn normalized_package_id(&self) -> Option<&str> {
        self.package_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    pub fn is_windows_executable(&self) -> bool {
        self.kind == "windowsExecutable"
            || self.normalized_launcher_id() == Some("customExecutable")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineVisual {
    pub icon: MaterialIcon,
    pub accent: [u8; 3],
}

impl GameEntry {
    pub fn engine_label(&self) -> &str {
        let raw = self
            .engine
            .as_deref()
            .map(str::trim)
            .filter(|engine| !engine.is_empty())
            .unwrap_or("本机游戏");
        match raw.to_ascii_lowercase().as_str() {
            "kr2" | "krkr" => "KR2",
            "ons" => "ONS",
            "renpy" | "ren'py" => "Ren'Py",
            "rpg" => "RPG Maker 2000/2003",
            "rpgrgss" => "RPG Maker XP/VX/VX Ace",
            "rmmz" => "RPG Maker MV/MZ",
            "webother" => "WebOther",
            "vn" => "VN",
            "artemis" => "Artemis",
            "tyrano" => "Tyrano",
            "siglus" | "siglus / sl" => "Siglus / SL",
            "godot" => "Godot",
            "windows" | "wine" => "Wine",
            _ => raw,
        }
    }

    pub fn display_title(&self) -> String {
        let title = self.title.trim();
        if !title.is_empty() {
            return title.to_owned();
        }
        let normalized = self.path.trim_end_matches(['/', '\\']);
        normalized
            .rsplit(['/', '\\'])
            .find(|part| !part.is_empty())
            .filter(|part| !part.is_empty())
            .unwrap_or("未命名游戏")
            .to_owned()
    }

    pub fn external_launch_target(&self) -> Option<&PlatformLaunchTarget> {
        self.platform_launch_target
            .as_ref()
            .filter(|target| !target.is_built_in())
    }

    pub fn resolved_runtime_path(&self) -> String {
        let Some(raw) = self.launch_target.as_deref() else {
            return self.path.clone();
        };
        let normalized = raw.replace('\\', "/").trim().to_owned();
        if normalized.is_empty()
            || normalized.starts_with('/')
            || normalized.as_bytes().get(1) == Some(&b':')
            || normalized.split('/').any(|part| part == "..")
        {
            return self.path.clone();
        }
        let base = self.path.trim_end_matches(['/', '\\']);
        let joined = format!("{base}/{normalized}");
        if self.launch_target_is_file {
            return joined;
        }
        let lower = normalized.to_lowercase();
        if lower == "data/system/initialize.tjs" || lower == "system/initialize.tjs" {
            return self.path.clone();
        }
        if normalized.contains('/')
            && let Some((parent, _)) = joined.rsplit_once('/')
        {
            return parent.to_owned();
        }
        self.path.clone()
    }

    pub fn engine_visual(&self) -> EngineVisual {
        let raw = self
            .engine
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let (icon, accent) = match raw.as_str() {
            "kr2" | "krkr" | "kirikiri" => (MaterialIcon::AutoStoriesOutlined, [0xd7, 0xb3, 0x6a]),
            "artemis" => (MaterialIcon::ExtensionRounded, [0x9c, 0x6b, 0xff]),
            "tyrano" => (MaterialIcon::AutoAwesomeMotionRounded, [0xb2, 0x6c, 0xff]),
            "rpg" | "rpg maker 2000/2003" => (MaterialIcon::GridViewRounded, [0x3d, 0xd6, 0xa6]),
            "rpgrgss" | "rpg maker xp/vx/vx ace" => {
                (MaterialIcon::LayersOutlined, [0x7b, 0xb8, 0xff])
            }
            "rmmz" | "rpg maker mv/mz" => (MaterialIcon::WorkspacesOutline, [0xff, 0xc8, 0x57]),
            "vn" => (MaterialIcon::ArticleOutlined, [0xff, 0x7a, 0xa2]),
            "webother" => (MaterialIcon::LanguageRounded, [0x4a, 0xb3, 0xff]),
            "ons" => (MaterialIcon::CodeRounded, [0xef, 0x6f, 0x6c]),
            "renpy" | "ren'py" => (MaterialIcon::AutoStoriesOutlined, [0xf2, 0x6f, 0x8f]),
            "godot" => (MaterialIcon::ExtensionOutlined, [0x47, 0x8c, 0xbf]),
            "siglus" | "siglus / sl" => {
                (MaterialIcon::AutoAwesomeMotionRounded, [0x8d, 0x7b, 0xd8])
            }
            "windows" | "wine" => (MaterialIcon::WebAssetOutlined, [0x55, 0xc7, 0xff]),
            _ => (MaterialIcon::MovieOutlined, [0x67, 0x50, 0xa4]),
        };
        EngineVisual { icon, accent }
    }

    pub fn format_play_duration(seconds: u64) -> String {
        if seconds < 60 {
            return "0m".into();
        }
        let minutes = seconds / 60;
        if minutes < 60 {
            return format!("{minutes}m");
        }
        let hours = minutes / 60;
        let remaining = minutes % 60;
        if remaining == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h {remaining}m")
        }
    }

    pub fn subtitle(&self) -> String {
        let seconds = self.play_duration_seconds.unwrap_or(0);
        if seconds > 0 {
            format!(
                "{} · {}",
                self.engine_label(),
                Self::format_play_duration(seconds)
            )
        } else {
            self.engine_label().to_owned()
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub dark: bool,
    pub reduce_motion: bool,
    pub text_scale: f32,
    pub follow_system_theme: bool,
    pub android_material_you_enabled: bool,
    pub color_preset: String,
    pub page_switch_animation_style: String,
    pub top_route_animation_style: String,
    pub windows_acrylic_enabled: bool,
    pub screen_adaptive_enabled: bool,
    pub auto_landscape_enabled: bool,
    pub graphics_vsync_mode: String,
    pub graphics_evidence_export_enabled: bool,
    pub perf_overlay: bool,
    pub client_renderer: String,
    pub client_angle_backend: String,
    pub fps_limit_enabled: bool,
    pub target_fps: i32,
    pub render_queue_mode: String,
    pub thread_policy: String,
    pub cpu_affinity_mode: String,
    pub texture_cache_mode: String,
    pub low_latency_mode: bool,
    pub battery_saver_mode: bool,
    pub low_memory_mode: bool,
    pub package_size_optimization_enabled: bool,
    pub upscale_mode: String,
    pub upscale_sharpness_percent: i32,
    pub frame_interpolation_mode: String,
    pub frame_interpolation_target_fps: i32,
    pub frame_interpolation_synthetic_budget: i32,
    pub frame_interpolation_max_source_gap: i32,
    pub frame_interpolation_drop_late_mode: String,
    pub floating_ball_opacity: f64,
    pub floating_ball_scale: f64,
    pub runtime_menu_dock_side: String,
    pub runtime_side_bar_enabled: bool,
    pub runtime_side_bar_width: f64,
    pub runtime_side_bar_opacity: f64,
    pub floating_ball_icon_mode: String,
    pub virtual_controls_enabled: bool,
    pub virtual_controls_layout: String,
    pub virtual_controls_handedness: String,
    pub virtual_controls_opacity: f64,
    pub virtual_controls_scale: f64,
    pub virtual_controls_safe_margin: f64,
    pub virtual_controls_haptic_feedback_enabled: bool,
    pub virtual_controls_edit_mode_enabled: bool,
    pub virtual_controls_combo_keys_enabled: bool,
    pub virtual_controls_long_press_enabled: bool,
    pub virtual_controls_rapid_fire_enabled: bool,
    pub virtual_controls_joystick_mode: String,
    pub virtual_controls_key_mouse_mapping: String,
    pub virtual_controls_dpad_anchor_x: f64,
    pub virtual_controls_dpad_anchor_y: f64,
    pub virtual_controls_face_anchor_x: f64,
    pub virtual_controls_face_anchor_y: f64,
    pub virtual_controls_system_anchor_x: f64,
    pub virtual_controls_system_anchor_y: f64,
    pub touch_mode: String,
    pub touch_gesture_menu_enabled: bool,
    pub touch_haptic_feedback_enabled: bool,
    pub touch_sensitivity: f64,
    pub touch_dead_zone: f64,
    pub wine_direct_x_mode: String,
    pub wine_display_renderer: String,
    pub wine_present_mode: String,
    pub wine_extra_env: String,
    pub wine_launch_args: String,
    pub wine_dxvk_version: String,
    pub wine_vkd3d_version: String,
    pub screen_translation: ScreenTranslationSettings,
    pub pc_engine: PcEngineSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark: false,
            reduce_motion: false,
            text_scale: 1.0,
            follow_system_theme: true,
            android_material_you_enabled: true,
            color_preset: "defaultPurple".into(),
            page_switch_animation_style: "slide".into(),
            top_route_animation_style: "fade".into(),
            windows_acrylic_enabled: false,
            screen_adaptive_enabled: true,
            auto_landscape_enabled: true,
            graphics_vsync_mode: "auto".into(),
            graphics_evidence_export_enabled: false,
            perf_overlay: false,
            client_renderer: "opengl".into(),
            client_angle_backend: "gles".into(),
            fps_limit_enabled: false,
            target_fps: 60,
            render_queue_mode: "auto".into(),
            thread_policy: "auto".into(),
            cpu_affinity_mode: "auto".into(),
            texture_cache_mode: "balanced".into(),
            low_latency_mode: true,
            battery_saver_mode: false,
            low_memory_mode: false,
            package_size_optimization_enabled: true,
            upscale_mode: "off".into(),
            upscale_sharpness_percent: 45,
            frame_interpolation_mode: "off".into(),
            frame_interpolation_target_fps: 0,
            frame_interpolation_synthetic_budget: -1,
            frame_interpolation_max_source_gap: 0,
            frame_interpolation_drop_late_mode: "auto".into(),
            floating_ball_opacity: 0.72,
            floating_ball_scale: 1.0,
            runtime_menu_dock_side: "right".into(),
            runtime_side_bar_enabled: true,
            runtime_side_bar_width: 320.0,
            runtime_side_bar_opacity: 0.96,
            floating_ball_icon_mode: "app-icon".into(),
            virtual_controls_enabled: false,
            virtual_controls_layout: "moonlight".into(),
            virtual_controls_handedness: "right".into(),
            virtual_controls_opacity: 0.88,
            virtual_controls_scale: 1.0,
            virtual_controls_safe_margin: 18.0,
            virtual_controls_haptic_feedback_enabled: true,
            virtual_controls_edit_mode_enabled: false,
            virtual_controls_combo_keys_enabled: true,
            virtual_controls_long_press_enabled: true,
            virtual_controls_rapid_fire_enabled: false,
            virtual_controls_joystick_mode: "dpad".into(),
            virtual_controls_key_mouse_mapping: "keyboard-mouse".into(),
            virtual_controls_dpad_anchor_x: -1.0,
            virtual_controls_dpad_anchor_y: -1.0,
            virtual_controls_face_anchor_x: -1.0,
            virtual_controls_face_anchor_y: -1.0,
            virtual_controls_system_anchor_x: -1.0,
            virtual_controls_system_anchor_y: -1.0,
            touch_mode: "direct".into(),
            touch_gesture_menu_enabled: true,
            touch_haptic_feedback_enabled: true,
            touch_sensitivity: 1.0,
            touch_dead_zone: 0.0,
            wine_direct_x_mode: "wined3d".into(),
            wine_display_renderer: "vulkan".into(),
            wine_present_mode: "mailbox".into(),
            wine_extra_env: String::new(),
            wine_launch_args: String::new(),
            wine_dxvk_version: "default".into(),
            wine_vkd3d_version: "default".into(),
            screen_translation: ScreenTranslationSettings::default(),
            pc_engine: PcEngineSettings::default(),
        }
    }
}

impl AppSettings {
    pub fn load() -> Self {
        Self::load_from(&settings_path()).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Option<Self> {
        let raw = fs::read(path).ok()?;
        let stored: serde_json::Value = serde_json::from_slice(&raw).ok()?;
        let mut settings: Self = serde_json::from_slice(&raw).ok()?;
        let legacy = legacy_shared_preferences();
        let missing = |key: &str| stored.get(key).is_none();
        if missing("perf_overlay")
            && let Some(value) = legacy_bool(legacy.as_ref(), "gamelaucher_perf_overlay")
        {
            settings.perf_overlay = value;
        }
        if missing("wine_direct_x_mode")
            && let Some(value) = legacy_string(legacy.as_ref(), "gamelaucher_wine_directx_mode")
        {
            settings.wine_direct_x_mode = value;
        }
        if missing("wine_display_renderer")
            && let Some(value) = legacy_string(legacy.as_ref(), "gamelaucher_wine_display_renderer")
        {
            settings.wine_display_renderer = value;
        }
        if missing("wine_present_mode")
            && let Some(value) = legacy_string(legacy.as_ref(), "gamelaucher_wine_present_mode")
        {
            settings.wine_present_mode = value;
        }
        if missing("wine_extra_env")
            && let Some(value) = legacy_string(legacy.as_ref(), "gamelaucher_wine_extra_env")
        {
            settings.wine_extra_env = value;
        }
        if missing("wine_launch_args")
            && let Some(value) = legacy_string(legacy.as_ref(), "gamelaucher_wine_launch_args")
        {
            settings.wine_launch_args = value;
        }
        if missing("wine_dxvk_version")
            && let Some(value) = legacy_string(legacy.as_ref(), "gamelaucher_wine_dxvk_version")
        {
            settings.wine_dxvk_version = value;
        }
        if missing("wine_vkd3d_version")
            && let Some(value) = legacy_string(legacy.as_ref(), "gamelaucher_wine_vkd3d_version")
        {
            settings.wine_vkd3d_version = value;
        }
        settings.normalize();
        Some(settings)
    }

    pub fn save(&self) {
        let _ = self.save_to(&settings_path());
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        write_json(path, self)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
struct LibraryFile {
    games: Vec<GameEntry>,
}

pub struct AppState {
    pub section: Section,
    pub search: String,
    pub game_path: String,
    pub games: Vec<GameEntry>,
    pub selected_game_path: Option<String>,
    pub resource_query: String,
    pub resource_category: usize,
    pub settings: AppSettings,
    pub resource_settings: ResourceSettingsController,
    pub status: String,
    pub launch_notice: Option<String>,
    pub library_path: PathBuf,
}

impl AppState {
    pub fn new(settings: AppSettings) -> Self {
        let library_path = default_library_path();
        let library: LibraryFile = read_json(&library_path).unwrap_or_default();
        let count = library.games.len();
        Self {
            section: Section::Home,
            search: String::new(),
            game_path: String::new(),
            games: library.games,
            selected_game_path: None,
            resource_query: String::new(),
            resource_category: 0,
            settings,
            resource_settings: ResourceSettingsController::new(default_storage_root()),
            status: format!("本机游戏库已载入 {count} 项"),
            launch_notice: None,
            library_path,
        }
    }

    pub fn apply(&mut self, command: Command) -> bool {
        match command {
            Command::Click { key } => self.click(&key),
            Command::ChangeText { key, value } => {
                match key.as_str() {
                    "home.search" => self.search = value,
                    "home.path" => self.game_path = value,
                    "resources.query" => self.resource_query = value,
                    _ => return false,
                }
                true
            }
            Command::ChangeBool { key, value } => {
                match key.as_str() {
                    "settings.dark" => self.settings.dark = value,
                    "settings.reduce_motion" => self.settings.reduce_motion = value,
                    _ => return false,
                }
                self.settings.save();
                self.status = "外观设置已保存，下次启动生效".into();
                true
            }
            Command::ChangeNumber { key, value } => {
                if key != "settings.text_scale" {
                    return false;
                }
                self.settings.text_scale = value.clamp(0.8, 1.5);
                self.settings.save();
                self.status = format!(
                    "界面文字缩放已保存为 {:.0}%",
                    self.settings.text_scale * 100.0
                );
                true
            }
            _ => false,
        }
    }

    fn click(&mut self, key: &str) -> bool {
        match key {
            "nav.home" => self.section = Section::Home,
            "nav.projects" => self.section = Section::Projects,
            "nav.resources" => self.section = Section::Resources,
            "nav.settings" => self.section = Section::Settings,
            "home.add" => return self.add_game(),
            "top-add-game" => {}
            "top-launch-game" => {}
            "top-settings" => self.section = Section::Settings,
            "home.clear" => {
                self.game_path.clear();
                self.status = "已清空路径输入".into();
            }
            "settings.reset" => {
                self.settings = AppSettings::default();
                self.settings.save();
                self.status = "外观设置已恢复默认，下次启动生效".into();
            }
            "resources.filter.0" => self.resource_category = 0,
            "resources.filter.1" => self.resource_category = 1,
            "resources.filter.2" => self.resource_category = 2,
            "resources.filter.3" => self.resource_category = 3,
            "resources.filter.4" => self.resource_category = 4,
            "resources.clear" => {
                self.resource_query.clear();
                self.resource_category = 0;
            }
            _ if key.starts_with("home.launch.") => {
                // Launcher-owned sessions intercept this legacy key before state.apply.
            }
            _ if key.starts_with("home.select.") || key.starts_with("projects-game-") => {
                let path = key
                    .strip_prefix("home.select.")
                    .or_else(|| key.strip_prefix("projects-game-"))
                    .unwrap_or_default();
                if self.games.iter().any(|game| game.path == path) {
                    self.selected_game_path = Some(path.to_string());
                }
            }
            _ if key.starts_with("home.remove.") => {
                if let Some(index) = parse_index(key, "home.remove.")
                    && index < self.games.len()
                {
                    let path = self.games[index].path.clone();
                    self.remove_game_by_path(&path);
                }
            }
            _ => return false,
        }
        true
    }

    fn add_game(&mut self) -> bool {
        let raw = self.game_path.trim().trim_matches('"');
        if raw.is_empty() {
            self.status = "请先填写游戏可执行文件路径".into();
            return true;
        }
        let path = PathBuf::from(raw);
        if !path.is_file() {
            self.status = format!("未找到可执行文件：{raw}");
            return true;
        }
        let normalized = path.to_string_lossy().into_owned();
        if self
            .games
            .iter()
            .any(|game| game.path.eq_ignore_ascii_case(&normalized))
        {
            self.status = "该文件已在游戏库中".into();
            return true;
        }
        let title = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .unwrap_or("未命名游戏")
            .to_owned();
        self.selected_game_path = Some(normalized.clone());
        self.games.push(GameEntry {
            title: title.clone(),
            path: normalized,
            ..GameEntry::default()
        });
        self.game_path.clear();
        self.save_library();
        self.status = format!("已加入游戏库：{title}");
        true
    }

    fn save_library(&self) {
        let value = LibraryFile {
            games: self.games.clone(),
        };
        if let Err(error) = write_json(&self.library_path, &value) {
            eprintln!("failed to save game library: {error}");
        }
    }

    pub fn add_game_from_source(
        &mut self,
        path: &str,
        engine: crate::package_editor::GameEngineType,
        title: Option<&str>,
        platform_launch_target: Option<PlatformLaunchTarget>,
        cover_path: Option<&str>,
    ) -> Result<bool, String> {
        let path_buf = PathBuf::from(path);
        if !path_buf.exists() {
            return Err(format!("未找到所选游戏来源：{path}"));
        }
        let normalized = if path_buf.is_file() {
            path_buf.to_string_lossy().into_owned()
        } else {
            path_buf
                .to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_owned()
        };
        let scanned = if path_buf.is_dir() {
            crate::game_scanner::inspect_game_directory(&path_buf)
        } else {
            None
        };
        let title = title
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .or_else(|| scanned.as_ref().map(|game| game.title.clone()))
            .unwrap_or_else(|| {
                path_buf
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .filter(|stem| !stem.is_empty())
                    .unwrap_or("未命名游戏")
                    .to_owned()
            });
        let cover_path = cover_path.map(str::trim).filter(|value| !value.is_empty());
        let launch_target = scanned.and_then(|game| game.launch_target);
        if let Some(existing) = self.games.iter_mut().find(|game| {
            game.path.replace('\\', "/").trim_end_matches('/')
                == normalized.replace('\\', "/").trim_end_matches('/')
        }) {
            let existing_path = existing.path.clone();
            existing.title.clone_from(&title);
            existing.engine = Some(engine.id().to_owned());
            if existing.launch_target.is_none() {
                existing.launch_target = launch_target;
            }
            existing.platform_launch_target = platform_launch_target;
            if let Some(cover) = cover_path {
                existing.cover_path = Some(cover.to_owned());
            }
            self.selected_game_path = Some(existing_path);
            self.status = format!("游戏条目已更新为 {}", engine.label());
            self.save_library();
            return Ok(false);
        } else {
            self.games.push(GameEntry {
                title: title.clone(),
                path: normalized.clone(),
                engine: Some(engine.id().to_owned()),
                launch_target,
                platform_launch_target,
                cover_path: cover_path.map(str::to_owned),
                developer: Some("Manual".into()),
                ..GameEntry::default()
            });
        }
        self.selected_game_path = Some(normalized);
        self.status = format!("已使用 {} 加入游戏库：{title}", engine.label());
        self.save_library();
        Ok(true)
    }

    pub fn rename_game(&mut self, path: &str, title: &str) -> bool {
        let title = title.trim();
        if title.is_empty() {
            return false;
        }
        let Some(game) = self.games.iter_mut().find(|game| game.path == path) else {
            return false;
        };
        game.title = title.to_owned();
        self.status = format!("已重命名为 {title}");
        self.save_library();
        true
    }

    pub fn apply_game_metadata(
        &mut self,
        path: &str,
        title: &str,
        developer: Option<&str>,
        cover_path: Option<&str>,
    ) -> bool {
        let Some(game) = self.games.iter_mut().find(|game| game.path == path) else {
            return false;
        };
        let title = title.trim();
        if !title.is_empty() {
            game.title = title.to_owned();
        }
        if let Some(developer) = developer.map(str::trim).filter(|name| !name.is_empty()) {
            game.developer = Some(developer.to_owned());
        }
        if let Some(cover_path) = cover_path.map(str::trim).filter(|path| !path.is_empty()) {
            game.cover_path = Some(cover_path.to_owned());
        }
        self.status = if cover_path.is_some() {
            "已更新名称与封面。".into()
        } else {
            "名称已更新，封面获取失败可手动设置。".into()
        };
        self.save_library();
        true
    }

    pub fn set_game_cover(&mut self, path: &str, cover_path: Option<&str>) -> bool {
        let Some(game) = self.games.iter_mut().find(|game| game.path == path) else {
            return false;
        };
        game.cover_path = cover_path
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        self.status = if game.cover_path.is_some() {
            "已设置游戏封面".into()
        } else {
            "已恢复游戏默认封面".into()
        };
        self.save_library();
        true
    }

    pub fn remove_game_by_path(&mut self, path: &str) -> bool {
        let Some(index) = self.games.iter().position(|game| game.path == path) else {
            return false;
        };
        let removed = self.games.remove(index);
        self.selected_game_path = self
            .sorted_game_indices()
            .first()
            .map(|index| self.games[*index].path.clone());
        self.status = format!("已从游戏库移除 {}", removed.display_title());
        self.save_library();
        true
    }

    pub fn upsert_official_game(
        &mut self,
        game: &crate::official_game_download::ImportedOfficialGame,
    ) {
        let normalized = game.path.to_string_lossy().into_owned();
        let launch_target = game.launch_target.clone();
        let engine = game.engine_id.clone();
        if let Some(existing) = self
            .games
            .iter_mut()
            .find(|candidate| candidate.path == normalized)
        {
            existing.title = game.title.clone();
            existing.engine = Some(engine);
            existing.launch_target = launch_target;
            existing.developer = Some(game.developer.clone());
        } else {
            self.games.push(GameEntry {
                title: game.title.clone(),
                path: normalized.clone(),
                engine: Some(engine),
                launch_target,
                developer: Some(game.developer.clone()),
                ..GameEntry::default()
            });
        }
        self.selected_game_path = Some(normalized);
        self.status = format!(
            "已导入游戏库：{} · 引擎 {} · 启动入口 {} · 启动验证状态：{}",
            game.title,
            game.engine_label,
            game.launch_target.as_deref().unwrap_or("未确定"),
            crate::official_game_download::LAUNCH_VERIFICATION_STATE
        );
        self.save_library();
    }

    pub fn import_scanned_games(&mut self, scanned: &[crate::game_scanner::ScannedGame]) -> usize {
        let mut added = 0usize;
        let mut first_path: Option<String> = None;
        for game in scanned {
            let path_text = game.path.to_string_lossy().into_owned();
            let normalized = path_text
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_ascii_lowercase();
            let exists = self.games.iter().any(|existing| {
                existing
                    .path
                    .replace('\\', "/")
                    .trim_end_matches('/')
                    .to_ascii_lowercase()
                    == normalized
            });
            if exists {
                continue;
            }
            if first_path.is_none() {
                first_path = Some(path_text.clone());
            }
            self.games.push(GameEntry {
                title: game.title.clone(),
                path: path_text,
                engine: Some(game.engine_id.clone()),
                launch_target: game.launch_target.clone(),
                developer: Some(game.developer.clone()),
                ..GameEntry::default()
            });
            added += 1;
        }
        if added > 0 {
            if let Some(path) = first_path {
                self.selected_game_path = Some(path);
            }
            self.status = format!("已自动识别并加入 {added} 个本地游戏");
            self.save_library();
        } else {
            self.status = "未发现尚未加入的游戏".into();
        }
        added
    }

    pub fn update_launch_target(&mut self, path: &str, launch_target: &str) -> bool {
        let Some(game) = self
            .games
            .iter_mut()
            .find(|candidate| candidate.path == path)
        else {
            return false;
        };
        game.launch_target = Some(launch_target.to_owned());
        self.status = format!("已更新启动入口：{launch_target}");
        self.save_library();
        true
    }

    pub fn sorted_game_indices(&self) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..self.games.len()).collect();
        indices.sort_by(|left, right| {
            let left_game = &self.games[*left];
            let right_game = &self.games[*right];
            match (left_game.last_played, right_game.last_played) {
                (Some(a), Some(b)) => b
                    .cmp(&a)
                    .then_with(|| left_game.title.cmp(&right_game.title)),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => left_game.title.cmp(&right_game.title),
            }
        });
        indices
    }

    pub fn selected_game(&self) -> Option<&GameEntry> {
        if let Some(path) = self.selected_game_path.as_deref()
            && let Some(game) = self.games.iter().find(|game| game.path == path)
        {
            return Some(game);
        }
        self.sorted_game_indices()
            .first()
            .and_then(|index| self.games.get(*index))
    }
}

fn parse_index(key: &str, prefix: &str) -> Option<usize> {
    key.strip_prefix(prefix)?.parse().ok()
}

pub(crate) fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Ok(root) = crate::android_host::files_dir() {
        return root.join("GameLauncher").join("mustyou");
    }
    if let Some(root) = std::env::var_os("APPDATA").filter(|value| !value.is_empty()) {
        return Path::new(&root).join("GameLauncher").join("mustyou");
    }
    PathBuf::from(".gamelauncher-native")
}

pub(crate) fn settings_path() -> PathBuf {
    app_data_dir().join("appearance.json")
}

const RUNTIME_ONBOARDING: &str = "gamelaucher_runtime_download_onboarding_v1";

pub(crate) fn runtime_setup_complete() -> bool {
    read_json(&app_data_dir().join(RUNTIME_ONBOARDING))
        .or_else(|| legacy_bool(legacy_shared_preferences().as_ref(), RUNTIME_ONBOARDING))
        .unwrap_or(false)
}

pub(crate) fn complete_runtime_setup() -> std::io::Result<()> {
    write_json(&app_data_dir().join(RUNTIME_ONBOARDING), &true)
}

fn legacy_shared_preferences() -> Option<serde_json::Value> {
    let root = std::env::var_os("APPDATA")?;
    let path = Path::new(&root)
        .join("org.github.gamelauncher")
        .join("Game Launcher")
        .join("shared_preferences.json");
    let raw = fs::read(path).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn legacy_bool(prefs: Option<&serde_json::Value>, key: &str) -> Option<bool> {
    prefs?.get(format!("flutter.{key}"))?.as_bool()
}

fn legacy_string(prefs: Option<&serde_json::Value>, key: &str) -> Option<String> {
    prefs?
        .get(format!("flutter.{key}"))?
        .as_str()
        .map(str::to_owned)
}

fn default_library_path() -> PathBuf {
    app_data_dir().join("library.json")
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(value)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, bytes)?;
    fs::rename(temporary, path)
}
