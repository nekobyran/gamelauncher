//! Flutter `WindowsRuntimeOverlayPage` state and shared-component view.
//!
//! The Win32 layered window owns the message loop and native actions. This
//! module owns layout, command handling and visual state so it can be tested
//! without creating a real window.

use std::{collections::HashSet, sync::Arc};

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, CornerRadii, Direction, Layout, MaterialIcon, Size,
        Snapshot, TextFormat, View, Widget,
        model::{HitTargetStyle, PhysicalShadow, TextOverflow},
    },
    flutterdesign::controls::{
        AppAnchoredDropdown, AppDropdownItem, AppSlider, AppSwitch, DropdownOutput,
        DropdownUiContent, DropdownUiOptions,
    },
    material::{
        AppButtonSize, AppConnectedButtonGroup, AppExpressiveButton, AppFabSize, AppFabVariant,
        AppFloatingActionButton, Theme, measure_styled,
    },
    render::{CpuRenderer, Rect},
};

use crate::graphics_pipeline::GraphicsPipelineState;
use crate::runtime_overlay_widgets::*;

use crate::{
    state::AppSettings,
    virtual_controls::{VirtualControlElementType, VirtualControlProfile, VirtualControlStore},
};

pub const OVERLAY_MODE_FLAG: &str = "--gamelaucher-runtime-overlay";
pub const COLLAPSED_EXTENT: f32 = 64.0;
pub const EXPANDED_HEIGHT: f32 = 540.0;
pub const HUD_COLLAPSED_WIDTH: f32 = 264.0;
pub const HUD_COLLAPSED_HEIGHT: f32 = 92.0;

const PRIORITIES: [(&str, &str); 5] = [
    ("idle", "低"),
    ("below_normal", "低于普通"),
    ("normal", "普通"),
    ("above_normal", "高于普通"),
    ("high", "高"),
];
const PRIORITY_MENU_BASE: &str = "windows-overlay-priority-dropdown";

fn initial_priority_menu_state(
    sidebar_width: f32,
) -> (AppAnchoredDropdown<String>, Vec<String>, Rect, Rect) {
    let item_ids = PRIORITIES
        .iter()
        .map(|(value, _)| (*value).to_owned())
        .collect::<Vec<_>>();
    let mut menu = AppAnchoredDropdown::new(
        PRIORITIES
            .iter()
            .map(|(value, label)| AppDropdownItem::new((*value).to_owned(), *label))
            .collect(),
    );
    menu.value = Some("normal".into());
    menu.label = Some("设置游戏进程优先级".into());
    menu.placeholder = "设置游戏进程优先级".into();
    let inner_width = (sidebar_width - 16.0).max(1.0);
    let trigger = Rect::new(8.0, 335.0, f64::from(8.0 + inner_width), 381.0);
    let viewport = Rect::new(
        0.0,
        0.0,
        f64::from(sidebar_width),
        f64::from(EXPANDED_HEIGHT),
    );
    (menu, item_ids, trigger, viewport)
}

#[derive(Clone, Debug)]
pub struct RuntimeOverlayInfo {
    pub runtime_arguments_present: bool,
    pub title: String,
    pub engine_id: String,
    pub game_path: String,
    pub executable: String,
    pub working_directory: String,
    pub engine_label: String,
    pub process_id: u32,
    pub game_window: isize,
    pub launcher_process_id: u32,
    pub icon_path: Option<String>,
    pub hud_enabled: bool,
    pub hud_style: String,
    pub hud_opacity: f64,
    pub performance_label: String,
    pub display_label: String,
    pub screen_adaptive_enabled: bool,
    pub auto_landscape_enabled: bool,
    pub auto_fullscreen_enabled: bool,
    pub floating_ball_label: String,
    pub floating_ball_opacity: f64,
    pub floating_ball_scale: f64,
    pub runtime_menu_dock_side: String,
    pub runtime_sidebar_enabled: bool,
    pub runtime_sidebar_width: f64,
    pub runtime_sidebar_opacity: f64,
    pub floating_ball_icon_mode: String,
    pub virtual_controls_label: String,
    pub virtual_controls_enabled: bool,
    pub virtual_controls_layout: String,
    pub virtual_controls_opacity: f64,
    pub virtual_controls_scale: f64,
    pub virtual_controls_safe_margin: f64,
    pub virtual_controls_handedness: String,
    pub virtual_controls_haptic_feedback_enabled: bool,
    pub virtual_controls_interaction_label: String,
    pub virtual_controls_edit_mode_enabled: bool,
    pub virtual_controls_combo_keys_enabled: bool,
    pub virtual_controls_long_press_enabled: bool,
    pub virtual_controls_rapid_fire_enabled: bool,
    pub virtual_controls_dpad_anchor: String,
    pub virtual_controls_face_anchor: String,
    pub virtual_controls_system_anchor: String,
    pub virtual_controls_layout_position_label: String,
    pub virtual_controls_joystick_mode: String,
    pub virtual_controls_key_mouse_mapping: String,
    pub touch_label: String,
    pub touch_mode: String,
    pub touch_pointer_model: String,
    pub touch_sensitivity: f64,
    pub touch_dead_zone: f64,
    pub touch_gesture_menu_enabled: bool,
    pub touch_haptic_feedback_enabled: bool,
    pub upscale_mode: String,
    pub upscale_sharpness: f64,
    pub frame_interpolation_mode: String,
    pub graphics_evidence_sampling: bool,
    pub enhancement_label: String,
    pub frame_interpolation_label: String,
    pub frame_interpolation_tuning_label: String,
    pub wine_profile_label: String,
    pub wine_detail_label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeOverlayIcon {
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) rgba: Arc<[u8]>,
}

impl Default for RuntimeOverlayInfo {
    fn default() -> Self {
        Self {
            runtime_arguments_present: false,
            title: "Game Launcher Runtime".into(),
            engine_id: "windows".into(),
            game_path: String::new(),
            executable: String::new(),
            working_directory: String::new(),
            engine_label: "Windows".into(),
            process_id: 0,
            game_window: 0,
            launcher_process_id: 0,
            icon_path: None,
            hud_enabled: false,
            hud_style: "compact".into(),
            hud_opacity: 0.82,
            performance_label: "低延迟 / 全速".into(),
            display_label: "屏幕自适应 / 自动横屏".into(),
            screen_adaptive_enabled: true,
            auto_landscape_enabled: true,
            auto_fullscreen_enabled: false,
            floating_ball_label: "透明 72% / 大小 100%".into(),
            floating_ball_opacity: 0.72,
            floating_ball_scale: 1.0,
            runtime_menu_dock_side: "right".into(),
            runtime_sidebar_enabled: true,
            runtime_sidebar_width: 320.0,
            runtime_sidebar_opacity: 0.96,
            floating_ball_icon_mode: "app-icon".into(),
            virtual_controls_label: "关闭".into(),
            virtual_controls_enabled: false,
            virtual_controls_layout: "moonlight".into(),
            virtual_controls_opacity: 0.88,
            virtual_controls_scale: 1.0,
            virtual_controls_safe_margin: 18.0,
            virtual_controls_handedness: "right".into(),
            virtual_controls_haptic_feedback_enabled: true,
            virtual_controls_interaction_label: "布局锁定 / 组合键 / 十字键 / 键鼠映射".into(),
            virtual_controls_edit_mode_enabled: false,
            virtual_controls_combo_keys_enabled: true,
            virtual_controls_long_press_enabled: true,
            virtual_controls_rapid_fire_enabled: false,
            virtual_controls_dpad_anchor: "default".into(),
            virtual_controls_face_anchor: "default".into(),
            virtual_controls_system_anchor: "default".into(),
            virtual_controls_layout_position_label: "默认位置".into(),
            virtual_controls_joystick_mode: "dpad".into(),
            virtual_controls_key_mouse_mapping: "keyboard-mouse".into(),
            touch_label: "direct / 手势".into(),
            touch_mode: "direct".into(),
            touch_pointer_model: "absolute-touch".into(),
            touch_sensitivity: 1.0,
            touch_dead_zone: 0.0,
            touch_gesture_menu_enabled: true,
            touch_haptic_feedback_enabled: true,
            upscale_mode: "off".into(),
            upscale_sharpness: 0.45,
            frame_interpolation_mode: "off".into(),
            graphics_evidence_sampling: false,
            enhancement_label: "off / off".into(),
            frame_interpolation_label: "关闭".into(),
            frame_interpolation_tuning_label: "auto fps / budget auto / gap auto / auto drop"
                .into(),
            wine_profile_label: "Wine 11 native / per-ABI renderer".into(),
            wine_detail_label: "DXVK / Pulse / Auto / Auto".into(),
        }
    }
}

fn parse_overlay_anchor(value: &str, settings: &mut AppSettings, axis: char) {
    let (x, y) = if let Some((left, right)) = value.trim().split_once(',') {
        match (left.trim().parse::<f64>(), right.trim().parse::<f64>()) {
            (Ok(x), Ok(y)) if x.is_finite() && y.is_finite() => (x, y),
            _ => (-1.0, -1.0),
        }
    } else {
        (-1.0, -1.0)
    };
    let x = if x < 0.0 { -1.0 } else { x.clamp(0.0, 1.0) };
    let y = if y < 0.0 { -1.0 } else { y.clamp(0.0, 1.0) };
    match axis {
        'd' => {
            settings.virtual_controls_dpad_anchor_x = x;
            settings.virtual_controls_dpad_anchor_y = y;
        }
        'f' => {
            settings.virtual_controls_face_anchor_x = x;
            settings.virtual_controls_face_anchor_y = y;
        }
        's' => {
            settings.virtual_controls_system_anchor_x = x;
            settings.virtual_controls_system_anchor_y = y;
        }
        _ => {}
    }
}

fn apply_overlay_arguments(settings: &mut AppSettings, info: &RuntimeOverlayInfo) {
    settings.screen_adaptive_enabled = info.screen_adaptive_enabled;
    settings.auto_landscape_enabled = info.auto_landscape_enabled;
    settings.upscale_mode = info.upscale_mode.clone();
    settings.upscale_sharpness_percent = (info.upscale_sharpness * 100.0).round() as i32;
    settings.frame_interpolation_mode = info.frame_interpolation_mode.clone();
    settings.floating_ball_opacity = info.floating_ball_opacity;
    settings.floating_ball_scale = info.floating_ball_scale;
    settings.runtime_menu_dock_side = info.runtime_menu_dock_side.clone();
    settings.runtime_side_bar_enabled = info.runtime_sidebar_enabled;
    settings.runtime_side_bar_width = info.runtime_sidebar_width;
    settings.runtime_side_bar_opacity = info.runtime_sidebar_opacity;
    settings.floating_ball_icon_mode = info.floating_ball_icon_mode.clone();
    settings.virtual_controls_enabled = info.virtual_controls_enabled;
    settings.virtual_controls_layout = info.virtual_controls_layout.clone();
    settings.virtual_controls_handedness = info.virtual_controls_handedness.clone();
    settings.virtual_controls_opacity = info.virtual_controls_opacity;
    settings.virtual_controls_scale = info.virtual_controls_scale;
    settings.virtual_controls_safe_margin = info.virtual_controls_safe_margin;
    settings.virtual_controls_haptic_feedback_enabled =
        info.virtual_controls_haptic_feedback_enabled;
    settings.virtual_controls_edit_mode_enabled = info.virtual_controls_edit_mode_enabled;
    settings.virtual_controls_combo_keys_enabled = info.virtual_controls_combo_keys_enabled;
    settings.virtual_controls_long_press_enabled = info.virtual_controls_long_press_enabled;
    settings.virtual_controls_rapid_fire_enabled = info.virtual_controls_rapid_fire_enabled;
    settings.virtual_controls_joystick_mode = info.virtual_controls_joystick_mode.clone();
    settings.virtual_controls_key_mouse_mapping = info.virtual_controls_key_mouse_mapping.clone();
    parse_overlay_anchor(&info.virtual_controls_dpad_anchor, settings, 'd');
    parse_overlay_anchor(&info.virtual_controls_face_anchor, settings, 'f');
    parse_overlay_anchor(&info.virtual_controls_system_anchor, settings, 's');
    settings.touch_mode = info.touch_mode.clone();
    settings.touch_sensitivity = info.touch_sensitivity;
    settings.touch_dead_zone = info.touch_dead_zone;
    settings.touch_gesture_menu_enabled = info.touch_gesture_menu_enabled;
    settings.touch_haptic_feedback_enabled = info.touch_haptic_feedback_enabled;
}

fn load_overlay_icon(path: Option<&str>) -> Option<RuntimeOverlayIcon> {
    let image = path
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .and_then(|path| image::open(path).ok())
        .or_else(|| {
            image::load_from_memory(include_bytes!(
                "../../gamelaucher_flutter/assets/icons/app_icon.png"
            ))
            .ok()
        })?;
    let rgba = image.to_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    if width == 0 || height == 0 {
        return None;
    }
    let side = width.min(height);
    let x = (width - side) / 2;
    let y = (height - side) / 2;
    let cropped = image::imageops::crop_imm(&rgba, x, y, side, side).to_image();
    let resized = if side > 128 {
        image::imageops::resize(&cropped, 128, 128, image::imageops::FilterType::CatmullRom)
    } else {
        cropped
    };
    Some(RuntimeOverlayIcon {
        width: resized.width() as u16,
        height: resized.height() as u16,
        rgba: Arc::from(resized.into_raw()),
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuntimeOverlayMetrics {
    pub running: bool,
    pub cpu_percent: Option<f32>,
    pub working_set_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeTranslationRegion {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub source_text: String,
    pub translated_text: String,
    pub confidence: f64,
    pub coordinate_source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeTranslationResult {
    pub source_text: String,
    pub translated_text: String,
    pub image_hash: String,
    pub regions: Vec<RuntimeTranslationRegion>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeAudioState {
    pub available: bool,
    pub backend: String,
    pub reason: String,
    pub process_id: u32,
    pub session_count: i32,
    pub volume: f64,
    pub muted: bool,
    pub restorable: bool,
}

impl Default for RuntimeAudioState {
    fn default() -> Self {
        Self {
            available: false,
            backend: "core-audio-session".into(),
            reason: String::new(),
            process_id: 0,
            session_count: 0,
            volume: 0.0,
            muted: false,
            restorable: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeBrightnessState {
    pub available: bool,
    pub backend: String,
    pub reason: String,
    pub monitor_device: String,
    pub brightness: f64,
    pub minimum: f64,
    pub maximum: f64,
    pub restorable: bool,
}

impl Default for RuntimeBrightnessState {
    fn default() -> Self {
        Self {
            available: false,
            backend: "unavailable".into(),
            reason: String::new(),
            monitor_device: String::new(),
            brightness: 0.0,
            minimum: 0.0,
            maximum: 1.0,
            restorable: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RuntimeOverlayAction {
    None,
    Resize,
    FocusGame,
    ToggleFullscreen,
    SaveScreenshot,
    TranslateScreen { force: bool },
    CopyText(String),
    SetPriority(String),
    SendKeys(Vec<i32>),
    RefreshMedia,
    CommitAudioVolume(f64),
    CommitBrightness(f64),
    RestoreMedia,
    CloseSession,
    FocusLauncher,
}

pub struct RuntimeOverlayState {
    pub info: RuntimeOverlayInfo,
    pub icon: Option<RuntimeOverlayIcon>,
    pub settings: AppSettings,
    pub expanded: bool,
    pub hud_enabled: bool,
    pub hud_style: String,
    pub hud_opacity: f32,
    pub priority: String,
    pub feedback: Option<String>,
    pub error: Option<String>,
    pub metrics: Option<RuntimeOverlayMetrics>,
    pub launcher_available: bool,
    pub game_fullscreen: bool,
    pub priority_menu_open: bool,
    pub priority_menu: AppAnchoredDropdown<String>,
    pub priority_trigger: Rect,
    pub priority_viewport: Rect,
    pub priority_item_ids: Vec<String>,
    pub translation_result: Option<RuntimeTranslationResult>,
    pub translation_error: Option<String>,
    pub virtual_profile: VirtualControlProfile,
    pub virtual_profile_available: bool,
    pub audio_state: RuntimeAudioState,
    pub brightness_state: RuntimeBrightnessState,
    pub media_controls_loading: bool,
    pub running_macros: HashSet<String>,
    pub touchpad_active: bool,
    pub graphics_pipeline: Option<GraphicsPipelineState>,
}

impl RuntimeOverlayState {
    pub fn load(info: RuntimeOverlayInfo) -> Self {
        let settings = AppSettings::load();
        Self::with_settings(info, settings)
    }

    pub fn with_settings(info: RuntimeOverlayInfo, settings: AppSettings) -> Self {
        let mut settings = settings;
        if info.runtime_arguments_present {
            apply_overlay_arguments(&mut settings, &info);
        }
        let icon = load_overlay_icon(info.icon_path.as_deref());
        let virtual_profile = VirtualControlStore::new()
            .load_applied()
            .unwrap_or_else(|_| VirtualControlProfile::default_profile());
        let virtual_profile_available =
            virtual_profile.id != "default" && !virtual_profile.elements.is_empty();
        let hud_enabled = info.hud_enabled;
        let hud_opacity = if info.hud_opacity > 0.0 {
            info.hud_opacity.clamp(0.45, 1.0) as f32
        } else {
            0.82
        };
        let hud_style = if info.hud_style.is_empty() {
            "compact".to_owned()
        } else {
            info.hud_style.clone()
        };
        let sidebar_width = settings.runtime_side_bar_width.clamp(260.0, 420.0) as f32;
        let (priority_menu, priority_item_ids, priority_trigger, priority_viewport) =
            initial_priority_menu_state(sidebar_width);
        Self {
            info,
            icon,
            settings,
            expanded: false,
            hud_enabled,
            hud_style,
            hud_opacity,
            priority: "normal".into(),
            feedback: None,
            error: None,
            metrics: None,
            launcher_available: false,
            game_fullscreen: false,
            priority_menu_open: false,
            priority_menu,
            priority_trigger,
            priority_viewport,
            priority_item_ids,
            translation_result: None,
            translation_error: None,
            virtual_profile,
            virtual_profile_available,
            audio_state: RuntimeAudioState::default(),
            brightness_state: RuntimeBrightnessState::default(),
            media_controls_loading: true,
            running_macros: HashSet::new(),
            touchpad_active: false,
            graphics_pipeline: None,
        }
    }

    pub fn logical_size(&self) -> (f32, f32) {
        if self.expanded {
            (
                self.settings.runtime_side_bar_width.clamp(260.0, 420.0) as f32,
                EXPANDED_HEIGHT,
            )
        } else if self.hud_enabled
            || self.translation_result.is_some()
            || self.translation_error.is_some()
        {
            (HUD_COLLAPSED_WIDTH, HUD_COLLAPSED_HEIGHT)
        } else {
            (COLLAPSED_EXTENT, COLLAPSED_EXTENT)
        }
    }

    pub fn set_feedback(&mut self, message: impl Into<String>) {
        self.error = None;
        self.feedback = Some(message.into());
    }

    pub fn set_error(&mut self, message: impl Into<String>) {
        self.feedback = None;
        self.error = Some(message.into());
    }

    pub fn update_metrics(&mut self, metrics: RuntimeOverlayMetrics) -> bool {
        if self.metrics.as_ref() == Some(&metrics) {
            return false;
        }
        self.metrics = Some(metrics);
        true
    }

    pub fn set_launcher_available(&mut self, available: bool) -> bool {
        if self.launcher_available == available {
            return false;
        }
        self.launcher_available = available;
        true
    }

    pub fn set_game_fullscreen(&mut self, fullscreen: bool) {
        self.game_fullscreen = fullscreen;
    }

    pub fn set_translation_loading(&mut self) {
        self.translation_error = None;
        self.error = None;
        self.feedback = None;
    }

    pub fn set_translation_result(&mut self, result: RuntimeTranslationResult) {
        self.translation_result = Some(result);
        self.translation_error = None;
        self.error = None;
        self.feedback = None;
    }

    pub fn set_translation_error(&mut self, message: impl Into<String>) {
        self.translation_error = Some(message.into());
        self.error = None;
        self.feedback = None;
    }

    pub fn clear_translation(&mut self) {
        self.translation_result = None;
        self.translation_error = None;
    }

    pub fn handle_command(&mut self, command: &Command) -> RuntimeOverlayAction {
        if self.expanded || self.priority_menu.overlay_visible() {
            let item_ids = self.priority_item_ids.clone();
            let mut options = DropdownUiOptions::new(
                PRIORITY_MENU_BASE,
                self.priority_trigger,
                self.priority_viewport,
            );
            options.reduced_motion = self.settings.reduce_motion;
            options.item_ids = &item_ids;
            options.text_format = Some(TextFormat {
                weight: 400.0,
                platform_even_leading: true,
                ..TextFormat::default()
            });
            let dispatch = self.priority_menu.handle_command(options, command);
            if dispatch.handled {
                let selected = match dispatch.output {
                    Some(DropdownOutput::Selected(priority)) => Some(priority),
                    None => self.select_priority_item_mid_animation(command),
                    _ => None,
                };
                self.priority_menu_open = self.priority_menu.is_open();
                if let Some(priority) = selected {
                    self.priority = priority.clone();
                    self.priority_menu.value = Some(priority.clone());
                    return RuntimeOverlayAction::SetPriority(priority);
                }
                return RuntimeOverlayAction::None;
            }
        }
        match command {
            Command::ChangeBool { key, value }
                if matches!(
                    key.as_str(),
                    "windows-overlay-hud" | "windows-overlay-hud.switch"
                ) =>
            {
                self.hud_enabled = *value;
                self.error = None;
                self.feedback = None;
                RuntimeOverlayAction::Resize
            }
            Command::ChangeBool { key, value }
                if matches!(
                    key.as_str(),
                    "windows-overlay-auto-translate" | "windows-overlay-auto-translate.switch"
                ) =>
            {
                if self.settings.screen_translation.active_profile().is_none() {
                    self.set_error("请先在启动器设置中添加并启用屏幕翻译 API。");
                    return RuntimeOverlayAction::Resize;
                }
                self.settings.screen_translation.auto_translate_enabled = *value;
                self.settings.screen_translation.normalize();
                self.settings.save();
                self.set_feedback(if *value {
                    "已开启自动屏幕翻译"
                } else {
                    "已关闭自动屏幕翻译"
                });
                RuntimeOverlayAction::None
            }
            Command::ChangeNumber { key, value } if key == "windows-overlay-hud-opacity" => {
                self.hud_opacity = value.clamp(0.45, 1.0);
                RuntimeOverlayAction::None
            }
            Command::Click { key } if key == "windows-overlay-ball" => {
                if self.settings.runtime_side_bar_enabled && !self.expanded {
                    self.expanded = true;
                    self.error = None;
                    RuntimeOverlayAction::Resize
                } else {
                    RuntimeOverlayAction::None
                }
            }
            Command::Click { key } if key == "windows-overlay-compact-translation-hit" => {
                if !self.expanded {
                    self.expanded = true;
                    self.error = None;
                    RuntimeOverlayAction::Resize
                } else {
                    RuntimeOverlayAction::None
                }
            }
            Command::Click { key } if key == "windows-overlay-collapse" => {
                if self.expanded {
                    self.expanded = false;
                    self.error = None;
                    RuntimeOverlayAction::Resize
                } else {
                    RuntimeOverlayAction::None
                }
            }
            Command::Click { key } if key == "windows-overlay-footer-collapse" => {
                if self.expanded {
                    self.expanded = false;
                    self.error = None;
                    RuntimeOverlayAction::Resize
                } else {
                    RuntimeOverlayAction::None
                }
            }
            Command::Click { key } if key == "windows-overlay-focus-game" => {
                self.feedback = None;
                self.error = None;
                RuntimeOverlayAction::FocusGame
            }
            Command::Click { key } if key == "windows-overlay-fullscreen" => {
                RuntimeOverlayAction::ToggleFullscreen
            }
            Command::Click { key } if key == "windows-overlay-screenshot" => {
                RuntimeOverlayAction::SaveScreenshot
            }
            Command::Click { key } if key == "windows-overlay-translate" => {
                self.error = None;
                self.feedback = None;
                RuntimeOverlayAction::TranslateScreen { force: true }
            }
            Command::Click { key } if key == "windows-overlay-priority-cycle" => {
                self.priority_menu_open = !self.priority_menu_open;
                RuntimeOverlayAction::None
            }
            Command::Click { key } if key.starts_with("windows-overlay-priority-set-") => {
                let priority = key.trim_start_matches("windows-overlay-priority-set-");
                if PRIORITIES.iter().any(|(value, _)| *value == priority) {
                    self.priority = priority.to_owned();
                    self.priority_menu.value = Some(priority.to_owned());
                    self.priority_menu_open = false;
                    RuntimeOverlayAction::SetPriority(self.priority.clone())
                } else {
                    RuntimeOverlayAction::None
                }
            }
            Command::Click { key } if key == "windows-overlay-hud-style" => {
                self.hud_style = if self.hud_style == "compact" {
                    "detailed".into()
                } else {
                    "compact".into()
                };
                RuntimeOverlayAction::Resize
            }
            Command::Click { key }
                if matches!(
                    key.as_str(),
                    "windows-overlay-hud-style.compact" | "windows-overlay-hud-style-compact"
                ) =>
            {
                self.hud_style = "compact".into();
                RuntimeOverlayAction::Resize
            }
            Command::Click { key }
                if matches!(
                    key.as_str(),
                    "windows-overlay-hud-style.detailed" | "windows-overlay-hud-style-detailed"
                ) =>
            {
                self.hud_style = "detailed".into();
                RuntimeOverlayAction::Resize
            }
            Command::Click { key } if key == "windows-overlay-translation-close" => {
                self.clear_translation();
                RuntimeOverlayAction::Resize
            }
            Command::Click { key } if key == "windows-overlay-translation-copy" => {
                if let Some(result) = self.translation_result.as_ref() {
                    RuntimeOverlayAction::CopyText(result.translated_text.clone())
                } else {
                    RuntimeOverlayAction::None
                }
            }
            Command::Click { key } if key == "windows-overlay-translation-retry" => {
                RuntimeOverlayAction::TranslateScreen { force: true }
            }
            Command::Click { key }
                if matches!(
                    key.as_str(),
                    "windows-overlay-media-refresh"
                        | "windows-overlay-audio-refresh"
                        | "windows-overlay-brightness-refresh"
                ) =>
            {
                self.media_controls_loading = true;
                RuntimeOverlayAction::RefreshMedia
            }
            Command::ChangeNumber { key, value } if key == "windows-overlay-game-volume-slider" => {
                if self.audio_state.available {
                    self.audio_state.volume = f64::from(*value).clamp(0.0, 1.0);
                }
                RuntimeOverlayAction::None
            }
            Command::ChangeNumber { key, value }
                if key == "windows-overlay-game-brightness-slider" =>
            {
                if self.brightness_state.available {
                    self.brightness_state.brightness = f64::from(*value)
                        .clamp(self.brightness_state.minimum, self.brightness_state.maximum);
                }
                RuntimeOverlayAction::None
            }
            Command::Click { key } if key == "windows-overlay-restore-media" => {
                RuntimeOverlayAction::RestoreMedia
            }
            Command::Click { key } if key.starts_with("windows-overlay-key-") => {
                RuntimeOverlayAction::SendKeys(virtual_keys_from_command(key))
            }
            Command::Click { key } if key == "windows-overlay-launcher" => {
                RuntimeOverlayAction::FocusLauncher
            }
            Command::Click { key } if key == "windows-overlay-end-session" => {
                RuntimeOverlayAction::CloseSession
            }
            _ => RuntimeOverlayAction::None,
        }
    }

    pub fn view(&self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        if self.expanded {
            self.expanded_view(width, height, theme, font)
        } else {
            self.collapsed_view(width, height, theme, font)
        }
    }

    fn select_priority_item_mid_animation(&mut self, command: &Command) -> Option<String> {
        if !self.priority_menu.is_open() {
            return None;
        }
        let Command::Click { key } = command else {
            return None;
        };
        let index = self
            .priority_item_ids
            .iter()
            .position(|id| *key == format!("{PRIORITY_MENU_BASE}/item/id/{id}"))?;
        let reduce_motion = self.settings.reduce_motion;
        match self.priority_menu.select(index, reduce_motion) {
            Some(DropdownOutput::Selected(priority)) => Some(priority),
            _ => None,
        }
    }

    pub fn sync_priority_trigger(&mut self, snapshot: &Snapshot) -> bool {
        let trigger_key = format!("{PRIORITY_MENU_BASE}/trigger");
        let Some(node) = snapshot.nodes.iter().find(|node| node.key == trigger_key) else {
            return false;
        };
        let bounds = node.bounds;
        if bounds.width <= 0.0 || bounds.height <= 0.0 {
            return false;
        }
        let next = Rect::new(
            f64::from(bounds.x),
            f64::from(bounds.y),
            f64::from(bounds.x + bounds.width),
            f64::from(bounds.y + bounds.height),
        );
        if (self.priority_trigger.x0 - next.x0).abs() <= 0.25
            && (self.priority_trigger.y0 - next.y0).abs() <= 0.25
            && (self.priority_trigger.width() - next.width()).abs() <= 0.25
            && (self.priority_trigger.height() - next.height()).abs() <= 0.25
        {
            return false;
        }
        self.priority_trigger = next;
        true
    }

    pub fn advance_priority_menu(&mut self, seconds: f64) {
        let reduce_motion = self.settings.reduce_motion;
        self.priority_menu.advance(seconds, reduce_motion);
    }

    pub fn mount_priority_overlay(
        &mut self,
        host: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        self.priority_viewport = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        if !self.priority_menu.overlay_visible() {
            return host;
        }
        let item_ids = self.priority_item_ids.clone();
        let mut options = DropdownUiOptions::new(
            PRIORITY_MENU_BASE,
            self.priority_trigger,
            self.priority_viewport,
        );
        options.reduced_motion = self.settings.reduce_motion;
        options.item_ids = &item_ids;
        options.text_format = Some(priority_dropdown_text_format());
        let mut measure = |label: &str, mut style: rustui::render::TextStyle| {
            style.size = theme.text_dp(style.size);
            let metrics = font.measure_styled_text(label, style);
            rustui::render::Size::new(f64::from(metrics.width), f64::from(metrics.height))
        };
        let Some(overlay) = self.priority_menu.overlay_view_styled(
            options,
            &DropdownUiContent::default(),
            &mut measure,
        ) else {
            return host;
        };
        View::group("windows-overlay-root", [host, overlay]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        })
    }

    fn priority_trigger_view(&self, width: f32) -> View {
        let priority_label = PRIORITIES
            .iter()
            .find(|(value, _)| *value == self.priority)
            .map(|(_, label)| *label)
            .unwrap_or("普通");
        let body = priority_tile_body(
            "windows-overlay-priority-surface",
            "进程优先级",
            priority_label,
            width,
        );
        let trigger = Rect::new(0.0, 0.0, f64::from(width), 46.0);
        let mut options =
            DropdownUiOptions::new(PRIORITY_MENU_BASE, trigger, self.priority_viewport);
        options.reduced_motion = self.settings.reduce_motion;
        options.item_ids = &self.priority_item_ids;
        options.text_format = Some(priority_dropdown_text_format());
        self.priority_menu
            .custom_trigger_view(options, body)
            .with_hit_target_style(HitTargetStyle::new(
                ColorRole::OnSurface,
                0.0,
                0.08,
                0.10,
                0.10,
            ))
    }

    fn collapsed_view(
        &self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let ball = self.ball_view();
        if !self.hud_enabled
            && self.translation_result.is_none()
            && self.translation_error.is_none()
        {
            return View::group(
                "windows-overlay-collapsed",
                [centered("windows-overlay-collapsed-center", ball, width)],
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Layout::default()
            });
        }
        let panel = self.collapsed_panel(width, height, theme, font);
        let dock_left = self.settings.runtime_menu_dock_side == "left";
        let children = if dock_left {
            vec![ball, spacer("windows-overlay-dock-gap", 6.0), panel]
        } else {
            vec![panel, spacer("windows-overlay-dock-gap", 6.0), ball]
        };
        View::group("windows-overlay-collapsed", children).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            direction: Direction::Row,
            padding: 6.0,
            gap: 0.0,
            ..Layout::default()
        })
    }

    fn collapsed_panel(
        &self,
        width: f32,
        height: f32,
        _theme: &Theme,
        _font: &mut CpuRenderer,
    ) -> View {
        let panel_width = (width - 12.0 - 6.0 - COLLAPSED_EXTENT).max(1.0);
        if self.translation_result.is_some() || self.translation_error.is_some() {
            return self.compact_translation_panel(panel_width, height);
        }
        let mut children = Vec::new();
        let running = self.metrics.as_ref().is_some_and(|metrics| metrics.running);
        if let Some(metrics) = &self.metrics {
            children.push(
                View::group(
                    "windows-overlay-hud-status",
                    [
                        View::new(
                            "windows-overlay-hud-dot",
                            Widget::Icon {
                                icon: if running {
                                    MaterialIcon::Circle
                                } else {
                                    MaterialIcon::StopCircle
                                },
                                size: 10.0,
                                color: if running {
                                    ColorRole::Tertiary
                                } else {
                                    ColorRole::ErrorContainer
                                },
                            },
                        ),
                        View::new(
                            "windows-overlay-hud-state",
                            Widget::Text {
                                text: if running { "运行中" } else { "已退出" }.into(),
                                size: 11.0,
                                color: ColorRole::InverseOnSurface,
                                heading: false,
                            },
                        ),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    gap: 6.0,
                    ..Layout::default()
                }),
            );
            let mut labels = hud_labels(metrics, &self.hud_style);
            if let Some(graphics) = self.graphics_pipeline.as_ref() {
                labels.push(graphics.compact_evidence_label());
            }
            if !labels.is_empty() {
                children.push(spacer("windows-overlay-hud-line-gap", 3.0));
                children.push(View::new(
                    "windows-overlay-hud-labels",
                    Widget::Text {
                        text: labels.join(if self.hud_style == "detailed" {
                            "\n"
                        } else {
                            " · "
                        }),
                        size: 10.0,
                        color: ColorRole::InverseOnSurface,
                        heading: false,
                    },
                ));
            }
        }
        View::new(
            "windows-overlay-hud-panel",
            Widget::Surface {
                color: ColorRole::InverseSurface,
                radius: 14.0,
            },
        )
        .with_layout(Layout {
            width: Some(panel_width),
            height: Some(height - 12.0),
            padding: 10.0,
            gap: 0.0,
            ..Layout::default()
        })
        .with_opacity(self.hud_opacity)
        .with_children(children)
    }

    fn compact_translation_panel(&self, panel_width: f32, height: f32) -> View {
        let has_error = self.translation_error.is_some();
        let text = self
            .translation_error
            .clone()
            .or_else(|| {
                self.translation_result
                    .as_ref()
                    .map(|result| result.translated_text.trim().to_owned())
                    .filter(|text| !text.is_empty())
            })
            .unwrap_or_else(|| "正在等待译文…".into());
        let row = View::group(
            "windows-overlay-translation-compact-row",
            [
                View::new(
                    "windows-overlay-translation-compact-icon",
                    Widget::Icon {
                        icon: if has_error {
                            MaterialIcon::ErrorOutline
                        } else {
                            MaterialIcon::Translate
                        },
                        size: 18.0,
                        color: if has_error {
                            ColorRole::ErrorContainer
                        } else {
                            ColorRole::InverseOnSurface
                        },
                    },
                ),
                View::new(
                    "windows-overlay-translation-compact-text",
                    Widget::Text {
                        text,
                        size: 11.0,
                        color: ColorRole::InverseOnSurface,
                        heading: false,
                    },
                )
                .with_text_format(TextFormat {
                    overflow: TextOverflow::Ellipsis,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    grow: 1.0,
                    ..Layout::default()
                }),
            ],
        )
        .with_layout(Layout {
            width: Some(panel_width),
            height: Some((height - 12.0).max(1.0)),
            direction: Direction::Row,
            padding: 8.0,
            gap: 8.0,
            ..Layout::default()
        });
        View::new(
            "windows-overlay-compact-translation",
            Widget::Surface {
                color: ColorRole::InverseSurface,
                radius: 14.0,
            },
        )
        .with_layout(Layout {
            width: Some(panel_width),
            height: Some((height - 12.0).max(1.0)),
            ..Layout::default()
        })
        .with_children([View::new(
            "windows-overlay-compact-translation-hit",
            Widget::HitTarget {
                label: "打开屏幕翻译结果".into(),
            },
        )
        .with_layout(Layout {
            width: Some(panel_width),
            height: Some((height - 12.0).max(1.0)),
            padding: 8.0,
            ..Layout::default()
        })
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::InverseOnSurface,
            14.0,
            0.08,
            0.10,
            0.10,
        ))
        .with_children([row])])
        .with_opacity(self.hud_opacity)
    }

    fn ball_view(&self) -> View {
        let enabled = self.settings.runtime_side_bar_enabled;
        let gamepad_icon = self.settings.floating_ball_icon_mode == "gamepad";
        let icon = if gamepad_icon {
            MaterialIcon::SportsEsports
        } else {
            MaterialIcon::AppsRounded
        };
        let mut ball = AppFloatingActionButton::new(
            if enabled {
                "打开游戏功能菜单"
            } else {
                "运行菜单已在设置中关闭"
            },
            icon,
        )
        .variant(AppFabVariant::Primary)
        .size(AppFabSize::Medium);
        ball.disabled = !enabled;
        let scale = self.settings.floating_ball_scale.clamp(0.75, 1.35) as f32;
        let opacity = self.settings.floating_ball_opacity.clamp(0.45, 1.0) as f32;
        let pivot = (COLLAPSED_EXTENT - 56.0) * 0.5 + 28.0;
        let mut button = ball.view("windows-overlay-ball");
        if !gamepad_icon && let Some(icon) = self.icon.as_ref() {
            install_fab_game_icon(&mut button, "windows-overlay-ball", icon, 40.0);
        }
        centered("windows-overlay-ball-center", button, COLLAPSED_EXTENT)
            .with_layout(Layout {
                width: Some(COLLAPSED_EXTENT),
                height: Some(COLLAPSED_EXTENT),
                ..Layout::default()
            })
            .with_opacity(opacity)
            .with_scale(scale, scale, pivot, pivot)
    }

    fn expanded_view(
        &self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let inner_width = (width - 16.0).max(1.0);
        let header = self.drag_header(inner_width);
        let mut content = Vec::new();
        content.push(action_tile(
            "windows-overlay-focus-game",
            MaterialIcon::OpenInNew,
            "切回游戏",
            inner_width,
            false,
        ));
        content.push(action_tile(
            "windows-overlay-fullscreen",
            if self.game_fullscreen {
                MaterialIcon::FullscreenExit
            } else {
                MaterialIcon::Fullscreen
            },
            if self.game_fullscreen {
                "恢复游戏窗口"
            } else {
                "游戏全屏"
            },
            inner_width,
            false,
        ));
        content.push(action_tile(
            "windows-overlay-screenshot",
            MaterialIcon::ScreenshotMonitor,
            "保存游戏截图",
            inner_width,
            false,
        ));
        let translation_label = if self.settings.screen_translation.active_profile().is_some() {
            "翻译当前画面"
        } else {
            "配置屏幕翻译"
        };
        content.push(action_tile(
            "windows-overlay-translate",
            MaterialIcon::Translate,
            translation_label,
            inner_width,
            false,
        ));
        let has_profile = self.settings.screen_translation.active_profile().is_some();
        let auto_subtitle = if !has_profile {
            "请先在启动器设置中添加 API".to_owned()
        } else {
            format!(
                "{} 秒 · 相同画面去重",
                self.settings
                    .screen_translation
                    .auto_translate_interval_seconds
            )
        };
        content.push(runtime_switch_tile(
            "windows-overlay-auto-translate",
            MaterialIcon::Autorenew,
            "自动屏幕翻译",
            Some(&auto_subtitle),
            self.settings.screen_translation.auto_translate_enabled,
            inner_width,
            !has_profile,
        ));
        if let Some(card) = self.translation_result_view(inner_width, theme, font) {
            content.push(card);
        }
        content.push(self.priority_trigger_view(inner_width));
        content.extend(self.runtime_media_view(inner_width));
        content.push(runtime_switch_tile(
            "windows-overlay-hud",
            MaterialIcon::MonitorHeart,
            "HUD 显示",
            None,
            self.hud_enabled,
            inner_width,
            false,
        ));
        if let Some(graphics) = self.graphics_pipeline.as_ref() {
            content.push(graphics_pipeline_evidence_tile(graphics, inner_width));
        }
        if self.hud_enabled {
            let compact_selected = self.hud_style != "detailed";
            let compact_button = AppExpressiveButton::new("紧凑", ButtonStyle::Outlined)
                .icon(MaterialIcon::ViewAgendaOutlined);
            let detailed_button = AppExpressiveButton::new("详细", ButtonStyle::Outlined)
                .icon(MaterialIcon::ViewList);
            let options = [
                ("compact".to_owned(), compact_button),
                ("detailed".to_owned(), detailed_button),
            ];
            let mut selected = std::collections::BTreeSet::new();
            selected.insert(
                if compact_selected {
                    "compact"
                } else {
                    "detailed"
                }
                .to_owned(),
            );
            let segments = AppConnectedButtonGroup::segments(&options, &selected, false)
                .view("windows-overlay-hud-style");
            let segments = compact_segment_group(segments);
            content.push(
                View::group(
                    "windows-overlay-hud-style-row",
                    [
                        tile_spacer("windows-overlay-hud-style-start", 16.0),
                        segments,
                        tile_spacer("windows-overlay-hud-style-end", 16.0),
                    ],
                )
                .with_layout(Layout {
                    width: Some(inner_width),
                    direction: Direction::Row,
                    ..Layout::default()
                }),
            );
            let mut slider = AppSlider::new(f64::from(self.hud_opacity));
            slider.min = 0.45;
            slider.max = 1.0;
            slider.divisions = Some(11);
            slider.semantic_label = Some("HUD 透明度".into());
            slider.configure_flutter_design(true, theme.config.text_scale);
            content.push(hud_opacity_tile(
                &slider.view_with_display(
                    "windows-overlay-hud-opacity",
                    format!("{:.0}%", self.hud_opacity * 100.0),
                ),
                inner_width,
            ));
        }
        if let Some(message) = self.error.as_deref().or(self.feedback.as_deref()) {
            let color = if self.error.is_some() {
                ColorRole::Error
            } else {
                ColorRole::Primary
            };
            content.push(feedback_line(
                "windows-overlay-feedback",
                message,
                color,
                inner_width,
            ));
        }
        content.push(
            View::new("windows-overlay-controls-divider", Widget::Divider).with_layout(Layout {
                height: Some(16.0),
                ..Layout::default()
            }),
        );
        content.push(controls_section_title(
            "windows-overlay-controls-title",
            "键鼠与虚拟控制",
            inner_width,
        ));
        if self.settings.virtual_controls_enabled {
            content.extend(self.virtual_controls_view(theme, font, inner_width));
        } else {
            content.push(self.touchpad_view("default", inner_width, None));
        }
        let scroll = View::new("windows-overlay-scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(inner_width),
                grow: 1.0,
                ..Layout::default()
            })
            .with_children([
                View::group("windows-overlay-scroll-content", content).with_layout(Layout {
                    width: Some(inner_width),
                    gap: 0.0,
                    ..Layout::default()
                }),
            ]);
        let footer = View::group(
            "windows-overlay-footer-spaced",
            [
                View::new("windows-overlay-footer-gap", Widget::Group).with_layout(Layout {
                    height: Some(8.0),
                    ..Layout::default()
                }),
                self.footer_view(inner_width),
            ],
        )
        .with_layout(Layout {
            width: Some(inner_width),
            gap: 0.0,
            ..Layout::default()
        });
        View::new(
            "windows-overlay-expanded",
            Widget::Surface {
                color: ColorRole::SurfaceContainerHigh,
                radius: 20.0,
            },
        )
        .with_surface_alpha(self.settings.runtime_side_bar_opacity.clamp(0.72, 1.0) as f32)
        .with_physical_shadow(PhysicalShadow {
            elevation: 8.0,
            color: ColorRole::Shadow,
            alpha: 1.0,
            transparent_occluder: false,
        })
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            padding: 8.0,
            gap: 0.0,
            ..Layout::default()
        })
        .with_children([
            header,
            View::new("windows-overlay-header-divider", Widget::Divider).with_layout(Layout {
                height: Some(8.0),
                ..Layout::default()
            }),
            scroll,
            footer,
        ])
    }

    fn drag_header(&self, width: f32) -> View {
        let title = if self.info.title.trim().is_empty() {
            "运行菜单"
        } else {
            self.info.title.as_str()
        };
        let header_icon = if self.settings.floating_ball_icon_mode == "gamepad" {
            View::new(
                "windows-overlay-header-icon",
                Widget::Icon {
                    icon: MaterialIcon::SportsEsports,
                    size: 24.0,
                    color: ColorRole::OnSurface,
                },
            )
        } else {
            game_icon_view("windows-overlay-header-icon", self.icon.as_ref(), 28.0)
        };
        View::group(
            "windows-overlay-drag-header",
            [
                tile_spacer("windows-overlay-drag-header-start", 8.0),
                header_icon,
                tile_spacer("windows-overlay-drag-header-icon-gap", 10.0),
                View::new(
                    "windows-overlay-title",
                    Widget::Text {
                        text: title.to_owned(),
                        size: 13.0,
                        color: ColorRole::OnSurface,
                        heading: true,
                    },
                )
                .with_text_format(TextFormat {
                    weight: 600.0,
                    line_height: Some(18.0 / 13.0),
                    overflow: TextOverflow::Ellipsis,
                    platform_even_leading: true,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    height: Some(18.0),
                    grow: 1.0,
                    ..Layout::default()
                }),
                tile_spacer("windows-overlay-drag-header-action-gap", 10.0),
                runtime_icon_button(
                    "windows-overlay-collapse",
                    MaterialIcon::CloseFullscreen,
                    true,
                ),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(32.0),
            direction: Direction::Row,
            padding: 0.0,
            gap: 0.0,
            ..Layout::default()
        })
    }

    fn virtual_controls_view(
        &self,
        _theme: &Theme,
        _font: &mut CpuRenderer,
        width: f32,
    ) -> Vec<View> {
        let scale = self.settings.virtual_controls_scale.clamp(0.75, 1.35) as f32;
        let button_size = 46.0 * scale;
        let opacity = self.settings.virtual_controls_opacity.clamp(0.35, 1.0) as f32;
        let mut items: Vec<(View, f32, f32)> = Vec::new();
        if self.virtual_profile_available {
            for (index, element) in self.virtual_profile.elements.iter().enumerate() {
                match element.r#type {
                    VirtualControlElementType::Touchpad => {
                        let touchpad_width = (132.0 * scale).min(width);
                        let touchpad = self.touchpad_view(
                            &format!("custom-{index}"),
                            width,
                            Some(element.corner_radius_ratio),
                        );
                        items.push((touchpad, touchpad_width, 96.0));
                    }
                    VirtualControlElementType::Dpad | VirtualControlElementType::Joystick => {
                        for (direction, label, key) in [
                            ("up", "↑", 0x26),
                            ("left", "←", 0x25),
                            ("right", "→", 0x27),
                            ("down", "↓", 0x28),
                        ] {
                            items.push((
                                virtual_key_button(
                                    &format!("custom-{index}-{direction}"),
                                    label,
                                    &[key],
                                    button_size,
                                    element.corner_radius_ratio as f32,
                                ),
                                button_size,
                                button_size,
                            ));
                        }
                    }
                    VirtualControlElementType::Button | VirtualControlElementType::Group => {
                        let keys = virtual_keys_for_action(&element.action);
                        let macro_present = element
                            .r#macro
                            .as_ref()
                            .is_some_and(|control_macro| !control_macro.steps.is_empty());
                        let enabled = if element.r#macro.is_some() {
                            macro_present
                        } else {
                            !keys.is_empty()
                        };
                        let running = self.running_macros.contains(&element.id);
                        items.push((
                            virtual_action_button(
                                &format!("custom-{index}"),
                                &element.label,
                                element.icon_id.as_deref(),
                                &keys,
                                button_size,
                                element.corner_radius_ratio as f32,
                                enabled,
                                running,
                                macro_present,
                            ),
                            button_size,
                            button_size,
                        ));
                    }
                }
            }
        } else {
            let keys = [
                ("up", "↑", 0x26),
                ("left", "←", 0x25),
                ("right", "→", 0x27),
                ("down", "↓", 0x28),
                ("a", "A", 0x5A),
                ("b", "B", 0x58),
                ("menu", "MENU", 0x0D),
                ("start", "START", 0x1B),
            ];
            let mut ordered: Vec<(&str, &str, i32)> = Vec::new();
            if self.settings.virtual_controls_handedness == "left" {
                ordered.extend(keys[4..6].iter().copied());
                ordered.extend(keys[6..8].iter().copied());
                if self.settings.virtual_controls_layout == "galgame" {
                    ordered.push(("skip", "SKIP", 0x11));
                }
                ordered.extend(keys[0..4].iter().copied());
            } else {
                ordered.extend(keys[0..4].iter().copied());
                ordered.extend(keys[4..6].iter().copied());
                ordered.extend(keys[6..8].iter().copied());
                if self.settings.virtual_controls_layout == "galgame" {
                    ordered.push(("skip", "SKIP", 0x11));
                }
            }
            for (slot, label, key) in ordered {
                items.push((
                    virtual_key_button(&format!("default-{slot}"), label, &[key], button_size, 1.0),
                    button_size,
                    button_size,
                ));
            }
        }
        let buttons = virtual_wrap("windows-overlay-virtual-buttons", items, width)
            .map(|view| view.with_opacity(opacity));
        if self.virtual_profile_available {
            let name = View::new(
                "windows-overlay-virtual-profile-text",
                Widget::Text {
                    text: self.virtual_profile.name.clone(),
                    size: 13.0,
                    color: ColorRole::OnSurface,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                weight: 400.0,
                line_height: Some(18.0 / 13.0),
                overflow: TextOverflow::Ellipsis,
                platform_even_leading: true,
                ..TextFormat::default()
            })
            .with_layout(Layout {
                height: Some(18.0),
                ..Layout::default()
            });
            let name = centered("windows-overlay-virtual-profile", name, width);
            let gap = View::new("windows-overlay-virtual-profile-gap", Widget::Group).with_layout(
                Layout {
                    width: Some(width),
                    height: Some(6.0),
                    ..Layout::default()
                },
            );
            let mut block = vec![name, gap];
            if let Some(buttons) = buttons {
                block.push(buttons);
            }
            return vec![
                View::group("windows-overlay-virtual-profile-block", block).with_layout(Layout {
                    width: Some(width),
                    gap: 0.0,
                    ..Layout::default()
                }),
            ];
        }
        buttons.into_iter().collect()
    }

    fn touchpad_view(&self, slot: &str, width: f32, corner_radius_ratio: Option<f64>) -> View {
        let scale = self.settings.virtual_controls_scale.clamp(0.75, 1.35) as f32;
        let touchpad_width = (132.0 * scale).min(width);
        let height = 96.0_f32;
        let radius = match corner_radius_ratio {
            None => 12.0,
            Some(ratio) => {
                (touchpad_width.min(height) * ratio.clamp(0.0, 1.0) as f32 * 0.5).max(0.0)
            }
        };
        let active = self.touchpad_active;
        View::new(
            format!("windows-overlay-touchpad-{slot}"),
            Widget::Surface {
                color: if active {
                    ColorRole::PrimaryContainer
                } else {
                    ColorRole::SurfaceContainerLow
                },
                radius,
            },
        )
        .with_surface_border(
            if active {
                ColorRole::Primary
            } else {
                ColorRole::OutlineVariant
            },
            if active { 2.0 } else { 1.0 },
            1.0,
        )
        .with_layout(Layout {
            width: Some(touchpad_width),
            height: Some(height),
            direction: Direction::Row,
            gap: 0.0,
            ..Layout::default()
        })
        .with_children([
            View::new(
                format!("windows-overlay-touchpad-{slot}-leading"),
                Widget::Group,
            )
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            View::group(
                format!("windows-overlay-touchpad-{slot}-content"),
                [
                    View::new(
                        format!("windows-overlay-touchpad-{slot}-icon"),
                        Widget::Icon {
                            icon: MaterialIcon::TouchApp,
                            size: 24.0,
                            color: ColorRole::OnSurfaceVariant,
                        },
                    )
                    .with_semantics_excluded(),
                    View::new(
                        format!("windows-overlay-touchpad-{slot}-label"),
                        Widget::Text {
                            text: "拖动鼠标 / 点击确认".into(),
                            size: 13.0,
                            color: ColorRole::OnSurface,
                            heading: false,
                        },
                    )
                    .with_text_format(TextFormat {
                        weight: 400.0,
                        line_height: Some(18.0 / 13.0),
                        platform_even_leading: true,
                        ..TextFormat::default()
                    }),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
            View::new(
                format!("windows-overlay-touchpad-{slot}-trailing"),
                Widget::Group,
            )
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ])
    }

    fn runtime_media_view(&self, width: f32) -> Vec<View> {
        let audio = &self.audio_state;
        let audio_subtitle = if audio.available {
            format!("Core Audio · {} 个游戏会话", audio.session_count)
        } else if audio.reason.is_empty() {
            "未检测到游戏音频会话，请刷新".into()
        } else {
            "游戏尚未创建音频会话，请播放出声音后刷新".into()
        };
        let audio_trailing = if self.media_controls_loading {
            media_loading_indicator("windows-overlay-audio-refresh")
        } else {
            runtime_icon_button("windows-overlay-audio-refresh", MaterialIcon::Refresh, true)
        };
        let mut views = vec![media_tile(
            "windows-overlay-game-audio",
            if audio.muted || audio.volume <= 0.001 {
                MaterialIcon::VolumeOffOutlined
            } else {
                MaterialIcon::VolumeUpOutlined
            },
            "游戏音量",
            &audio_subtitle,
            audio_trailing,
            width,
        )];
        if audio.available {
            let mut slider = AppSlider::new(audio.volume.clamp(0.0, 1.0));
            slider.min = 0.0;
            slider.max = 1.0;
            slider.divisions = Some(20);
            slider.enabled = !self.media_controls_loading;
            slider.semantic_label = Some("游戏音量".into());
            slider.configure_flutter_design(true, 1.0);
            views.push(media_slider_row(
                "windows-overlay-game-volume-slider-row",
                slider.view_with_display(
                    "windows-overlay-game-volume-slider",
                    format!("{:.0}%", audio.volume * 100.0),
                ),
                width,
            ));
        }
        let brightness = &self.brightness_state;
        let brightness_subtitle: String = if !brightness.available {
            if brightness.reason.is_empty() {
                "当前游戏显示器不支持亮度控制".into()
            } else {
                "无法读取当前游戏显示器亮度".into()
            }
        } else {
            match brightness.backend.as_str() {
                "physical-monitor-ddc-ci" => "DDC/CI 物理显示器亮度".into(),
                "monitor-gamma-ramp" => "当前显示器 Gamma Ramp 亮度".into(),
                _ => "Windows 显示器亮度".into(),
            }
        };
        let brightness_trailing = if self.media_controls_loading {
            media_loading_indicator("windows-overlay-brightness-refresh")
        } else {
            runtime_icon_button(
                "windows-overlay-brightness-refresh",
                MaterialIcon::Refresh,
                true,
            )
        };
        views.push(media_tile(
            "windows-overlay-game-brightness",
            MaterialIcon::Brightness6Outlined,
            "显示器亮度",
            &brightness_subtitle,
            brightness_trailing,
            width,
        ));
        if brightness.available {
            let mut slider = AppSlider::new(
                brightness
                    .brightness
                    .clamp(brightness.minimum, brightness.maximum),
            );
            slider.min = brightness.minimum;
            slider.max = brightness.maximum;
            slider.divisions = Some(18);
            slider.enabled = !self.media_controls_loading;
            slider.semantic_label = Some("显示器亮度".into());
            slider.configure_flutter_design(true, 1.0);
            views.push(media_slider_row(
                "windows-overlay-game-brightness-slider-row",
                slider.view_with_display(
                    "windows-overlay-game-brightness-slider",
                    format!("{:.0}%", brightness.brightness * 100.0),
                ),
                width,
            ));
        }
        if audio.restorable || brightness.restorable {
            views.push(media_action_tile(
                "windows-overlay-restore-media",
                MaterialIcon::SettingsBackupRestore,
                "恢复会话音量与亮度",
                "恢复到本次悬浮菜单修改前的 Windows 读数",
                width,
                self.media_controls_loading,
            ));
        }
        views
    }

    fn translation_result_view(
        &self,
        width: f32,
        _theme: &Theme,
        _font: &mut CpuRenderer,
    ) -> Option<View> {
        let has_error = self.translation_error.is_some();
        let result = self.translation_result.as_ref();
        if result.is_none() && !has_error {
            return None;
        }
        let mut header_children = vec![
            View::new(
                "windows-overlay-translation-icon",
                Widget::Icon {
                    icon: if has_error {
                        MaterialIcon::ErrorOutline
                    } else {
                        MaterialIcon::Translate
                    },
                    size: 18.0,
                    color: ColorRole::OnSurface,
                },
            ),
            View::new(
                "windows-overlay-translation-title",
                Widget::Text {
                    text: if has_error {
                        "翻译失败".into()
                    } else {
                        "屏幕翻译".into()
                    },
                    size: 14.0,
                    color: ColorRole::OnSurface,
                    heading: true,
                },
            )
            .with_text_format(TextFormat {
                weight: 500.0,
                overflow: TextOverflow::Ellipsis,
                ..TextFormat::default()
            })
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ];
        if result.is_some() {
            header_children.push(
                AppExpressiveButton::new("", ButtonStyle::Text)
                    .icon(MaterialIcon::CopyOutlined)
                    .width(36.0)
                    .view("windows-overlay-translation-copy"),
            );
        }
        header_children.push(
            AppExpressiveButton::new("", ButtonStyle::Text)
                .icon(MaterialIcon::Refresh)
                .width(36.0)
                .view("windows-overlay-translation-retry"),
        );
        header_children.push(
            AppExpressiveButton::new("", ButtonStyle::Text)
                .icon(MaterialIcon::Close)
                .width(36.0)
                .view("windows-overlay-translation-close"),
        );
        let header = View::group("windows-overlay-translation-header", header_children)
            .with_layout(Layout {
                width: Some((width - 24.0).max(1.0)),
                direction: Direction::Row,
                gap: 6.0,
                ..Layout::default()
            });
        let mut body = vec![header];
        if let Some(error) = self.translation_error.as_deref() {
            body.push(View::new(
                "windows-overlay-translation-error",
                Widget::Text {
                    text: error.to_owned(),
                    size: 12.0,
                    color: ColorRole::OnErrorContainer,
                    heading: false,
                },
            ));
        } else if let Some(result) = result {
            if !result.source_text.trim().is_empty() {
                body.push(padded_text(
                    _theme,
                    _font,
                    "windows-overlay-translation-source-label",
                    "原文",
                    11.0,
                    500.0,
                    (width - 24.0).max(1.0),
                ));
                body.push(View::new(
                    "windows-overlay-translation-source",
                    Widget::Text {
                        text: result.source_text.clone(),
                        size: 12.0,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                ));
            }
            body.push(padded_text(
                _theme,
                _font,
                "windows-overlay-translation-target-label",
                "译文",
                11.0,
                500.0,
                (width - 24.0).max(1.0),
            ));
            body.push(View::new(
                "windows-overlay-translation-target",
                Widget::Text {
                    text: result.translated_text.clone(),
                    size: 13.0,
                    color: ColorRole::OnSurface,
                    heading: false,
                },
            ));
        }
        Some(
            View::new(
                "windows-overlay-translation-card",
                Widget::Surface {
                    color: if has_error {
                        ColorRole::ErrorContainer
                    } else {
                        ColorRole::SurfaceContainerLowest
                    },
                    radius: 16.0,
                },
            )
            .with_layout(Layout {
                width: Some(width),
                padding: 12.0,
                gap: 4.0,
                ..Layout::default()
            })
            .with_children(body),
        )
    }

    fn footer_view(&self, width: f32) -> View {
        let button_width = (width - 8.0) * 0.5;
        let left = if self.launcher_available {
            compact_button_view(
                AppExpressiveButton::new("返回启动器", ButtonStyle::Outlined)
                    .icon(MaterialIcon::Home)
                    .width(button_width)
                    .size(AppButtonSize::ExtraSmall)
                    .view("windows-overlay-launcher"),
            )
        } else {
            compact_button_view(
                AppExpressiveButton::new("收起菜单", ButtonStyle::Outlined)
                    .icon(MaterialIcon::CloseFullscreen)
                    .width(button_width)
                    .size(AppButtonSize::ExtraSmall)
                    .view("windows-overlay-footer-collapse"),
            )
        };
        let right = compact_button_view(
            AppExpressiveButton::new("结束会话", ButtonStyle::Filled)
                .icon(MaterialIcon::StopCircle)
                .width(button_width)
                .size(AppButtonSize::ExtraSmall)
                .view("windows-overlay-end-session"),
        );
        View::group("windows-overlay-footer", [left, right]).with_layout(Layout {
            width: Some(width),
            height: Some(32.0),
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        })
    }
}

pub fn virtual_keys_for_action(action: &str) -> Vec<i32> {
    action
        .split(|character: char| character == '+' || character == ',' || character.is_whitespace())
        .filter(|part| !part.trim().is_empty())
        .filter_map(virtual_key_for_name)
        .collect()
}

fn virtual_key_for_name(raw: &str) -> Option<i32> {
    let normalized = raw.trim().to_ascii_lowercase();
    let known = match normalized.as_str() {
        "enter" => 0x0D,
        "escape" | "esc" => 0x1B,
        "space" => 0x20,
        "tab" => 0x09,
        "backspace" => 0x08,
        "delete" => 0x2E,
        "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "shift" => 0x10,
        "ctrl" | "control" => 0x11,
        "alt" => 0x12,
        "meta" | "win" => 0x5B,
        "capslock" => 0x14,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "backquote" => 0xC0,
        "minus" => 0xBD,
        "equal" => 0xBB,
        "bracketleft" => 0xDB,
        "bracketright" => 0xDD,
        "backslash" => 0xDC,
        "semicolon" => 0xBA,
        "quote" => 0xDE,
        "comma" => 0xBC,
        "period" => 0xBE,
        "slash" => 0xBF,
        "printscreen" => 0x2C,
        "scrolllock" => 0x91,
        "pause" => 0x13,
        "numpad1" | "kp1" => 0x61,
        "numpad2" | "kp2" => 0x62,
        "numpad3" | "kp3" => 0x63,
        "numpad4" | "kp4" => 0x64,
        "numpad5" | "kp5" => 0x65,
        "numpad6" | "kp6" => 0x66,
        "numpad7" | "kp7" => 0x67,
        _ => {
            if normalized.len() == 1 {
                let unit = normalized.chars().next()?.to_ascii_uppercase();
                if unit.is_ascii_uppercase() || unit.is_ascii_digit() {
                    return Some(unit as i32);
                }
            }
            if let Some(number) = normalized
                .strip_prefix('f')
                .and_then(|value| value.parse::<i32>().ok())
                .filter(|number| (1..=12).contains(number))
            {
                return Some(0x6F + number);
            }
            return None;
        }
    };
    Some(known)
}

pub fn virtual_keys_for_label(label: &str) -> Vec<i32> {
    match label {
        "UP" => vec![0x26],
        "LEFT" => vec![0x25],
        "RIGHT" => vec![0x27],
        "DOWN" => vec![0x28],
        "A" => vec![0x5A],
        "B" => vec![0x58],
        "MENU" => vec![0x0D],
        "START" => vec![0x1B],
        "SKIP" => vec![0x11],
        value => virtual_keys_for_action(value),
    }
}

pub fn virtual_keys_from_command(key: &str) -> Vec<i32> {
    key.strip_prefix("windows-overlay-key-")
        .and_then(|rest| rest.split('/').next())
        .map(|codes| {
            codes
                .split('-')
                .filter(|code| !code.is_empty())
                .filter_map(|code| i32::from_str_radix(code, 16).ok())
                .collect()
        })
        .unwrap_or_default()
}

pub fn hud_labels(metrics: &RuntimeOverlayMetrics, style: &str) -> Vec<String> {
    let mut labels = Vec::new();
    if let Some(cpu) = metrics.cpu_percent {
        labels.push(format!("CPU {cpu:.1}%"));
    }
    if let Some(bytes) = metrics.working_set_bytes {
        labels.push(format!("内存 {}", format_bytes(bytes)));
    }
    if style == "detailed"
        && let Some(bytes) = metrics.private_bytes
    {
        labels.push(format!("专用 {}", format_bytes(bytes)));
    }
    labels
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else {
        format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
#[path = "runtime_overlay_tests.rs"]
mod tests;
