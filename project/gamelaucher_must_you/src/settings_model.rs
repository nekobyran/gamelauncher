//! Flutter `RuntimeSettings` and launcher appearance preferences used by the
//! full settings page. Values, bounds, defaults and labels are transcribed
//! from `runtime_settings.dart`, `app_appearance_settings.dart`, and
//! `prefs_keys.dart` in the Flutter source.

use rustui::material::ThemeConfig;

use crate::state::AppSettings;
mod graphics;

pub const COLOR_PRESETS: &[(&str, &str, [u8; 3])] = &[
    ("defaultPurple", "默认紫", [0x67, 0x50, 0xa4]),
    ("animekoGreen", "绿", [0x3e, 0x69, 0x2e]),
    ("animekoEmerald", "翠", [0x00, 0x6b, 0x56]),
    ("animekoCyan", "青", [0x00, 0x68, 0x74]),
    ("animekoBlue", "蓝", [0x1b, 0x63, 0x91]),
    ("animekoIndigo", "靛", [0x51, 0x59, 0x99]),
    ("animeko", "紫", [0x4f, 0x37, 0x8b]),
    ("animekoViolet", "罗兰", [0x74, 0x4f, 0x8d]),
    ("animekoPink", "粉", [0x8c, 0x48, 0x6c]),
    ("animekoRed", "红", [0x93, 0x49, 0x32]),
    ("animekoOrange", "橙", [0x85, 0x53, 0x03]),
    ("animekoLime", "青柠", [0x68, 0x60, 0x02]),
    ("gamelaucher", "GameLauncher", [0xd7, 0xb3, 0x6a]),
];
const COLOR_OPTIONS: &[(&str, &str)] = &[
    ("defaultPurple", "默认紫"),
    ("animekoGreen", "绿"),
    ("animekoEmerald", "翠"),
    ("animekoCyan", "青"),
    ("animekoBlue", "蓝"),
    ("animekoIndigo", "靛"),
    ("animeko", "紫"),
    ("animekoViolet", "罗兰"),
    ("animekoPink", "粉"),
    ("animekoRed", "红"),
    ("animekoOrange", "橙"),
    ("animekoLime", "青柠"),
    ("gamelaucher", "GameLauncher"),
];

pub const FPS_OPTIONS: &[i32] = &[30, 60, 90, 120, 144, 165, 240];
pub const INTERPOLATION_TARGET_FPS_OPTIONS: &[i32] = &[0, 60, 90, 120, 144, 165, 240];
pub const SYNTHETIC_BUDGET_OPTIONS: &[i32] = &[-1, 0, 1, 2, 3, 4];
pub const SOURCE_GAP_OPTIONS: &[i32] = &[0, 1, 2, 3, 4];

const ANIMATION_STYLES: &[(&str, &str, &str)] = &[
    ("slide", "侧滑", "水平方向滑入"),
    ("fade", "渐隐", "淡入淡出过渡"),
    ("scale", "缩放", "淡入并轻微缩放"),
];
const RENDERERS: &[(&str, &str)] = &[
    ("opengl", "OpenGL/GLES"),
    ("vulkan", "Vulkan"),
    ("angle", "ANGLE"),
    ("skia", "Skia raster"),
    ("impeller", "Impeller"),
    ("software", "Software raster"),
];
const ANGLE_BACKENDS: &[(&str, &str)] = &[
    ("gles", "GLES"),
    ("vulkan", "Vulkan"),
    ("metal", "Metal"),
    ("d3d", "D3D"),
];
const VSYNC: &[(&str, &str)] = &[
    ("auto", "VSync 自动"),
    ("on", "VSync 开启"),
    ("off", "VSync 关闭"),
];
const RENDER_QUEUES: &[(&str, &str)] = &[
    ("auto", "自动渲染队列"),
    ("low-latency", "低延迟队列"),
    ("throughput", "吞吐优先队列"),
];
const THREAD_POLICIES: &[(&str, &str)] = &[
    ("auto", "自动线程"),
    ("performance", "性能线程"),
    ("balanced", "均衡线程"),
    ("efficiency", "能效线程"),
];
const CPU_AFFINITY: &[(&str, &str)] = &[
    ("auto", "系统调度"),
    ("big-cores", "大核优先"),
    ("all-cores", "全核心"),
    ("little-cores", "小核省电"),
];
const TEXTURE_CACHE: &[(&str, &str)] = &[
    ("balanced", "均衡纹理缓存"),
    ("aggressive", "激进纹理缓存"),
    ("conservative", "保守纹理缓存"),
];
const UPSCALES: &[(&str, &str)] = &[
    ("off", "关闭"),
    ("bilinear", "双线性缩放"),
    ("edge-adaptive", "边缘自适应超分"),
    ("lanczos2", "Lanczos2 高质量超分"),
    ("sharp3x3", "3x3 自适应锐化"),
    ("nearest", "最近邻缩放"),
];
const INTERPOLATIONS: &[(&str, &str)] = &[
    ("off", "关闭"),
    ("frame-blend", "帧混合插帧"),
    ("motion-adaptive", "运动自适应插帧"),
    ("block-motion", "块运动补偿插帧"),
];
const DROP_LATE: &[(&str, &str)] = &[("auto", "自动"), ("keep", "保留晚帧"), ("drop", "丢弃晚帧")];
const DOCK_SIDES: &[(&str, &str)] = &[("right", "右侧功能栏"), ("left", "左侧功能栏")];
const BALL_ICONS: &[(&str, &str)] = &[("app-icon", "软件图标"), ("gamepad", "手柄图标")];
const VIRTUAL_LAYOUTS: &[(&str, &str)] = &[
    ("moonlight", "Moonlight"),
    ("galgame", "Galgame"),
    ("compact", "紧凑"),
];
const VIRTUAL_HANDS: &[(&str, &str)] = &[("right", "右手"), ("left", "左手")];
const JOYSTICK_MODES: &[(&str, &str)] = &[
    ("dpad", "十字键"),
    ("left-stick", "摇杆"),
    ("hidden", "隐藏摇杆"),
];
const KEY_MOUSE_MAPPINGS: &[(&str, &str)] = &[
    ("keyboard-mouse", "键鼠映射"),
    ("gamepad", "手柄映射"),
    ("hybrid", "键鼠+手柄"),
];
pub(crate) const TOUCH_MODES: &[(&str, &str)] = &[
    ("direct", "直接触屏"),
    ("trackpad", "触控板（轻触点击）"),
    ("trackpad-no-click", "触控板（仅移动）"),
    ("relative", "相对鼠标（按住拖动）"),
    ("gesture", "手势鼠标"),
];
const DIRECT_X: &[(&str, &str)] = &[("dxvk", "DXVK"), ("vkd3d", "VKD3D"), ("wined3d", "WineD3D")];
const WINE_DISPLAY_RENDERERS: &[(&str, &str)] = &[
    ("vulkan", "Vulkan 低延迟路径"),
    ("surfaceflinger", "SurfaceFlinger 兼容路径"),
    ("gl", "OpenGL 兼容路径"),
];
const WINE_PRESENT_MODES: &[(&str, &str)] = &[
    ("fifo", "FIFO 垂直同步"),
    ("mailbox", "Mailbox 低延迟三缓冲"),
    ("immediate", "Immediate 最低延迟"),
    ("relaxed", "Relaxed 自适应同步"),
];
const FPS_CHOICES: &[(&str, &str)] = &[
    ("30", "30fps"),
    ("60", "60fps"),
    ("90", "90fps"),
    ("120", "120fps"),
    ("144", "144fps"),
    ("165", "165fps"),
    ("240", "240fps"),
];
const INTERPOLATION_FPS_CHOICES: &[(&str, &str)] = &[
    ("0", "自动（跟随显示）"),
    ("60", "60 FPS"),
    ("90", "90 FPS"),
    ("120", "120 FPS"),
    ("144", "144 FPS"),
    ("165", "165 FPS"),
    ("240", "240 FPS"),
];
const SYNTHETIC_BUDGET_CHOICES: &[(&str, &str)] = &[
    ("-1", "自动"),
    ("0", "0（禁用合成）"),
    ("1", "1 帧"),
    ("2", "2 帧"),
    ("3", "3 帧"),
    ("4", "4 帧"),
];
const SOURCE_GAP_CHOICES: &[(&str, &str)] = &[
    ("0", "自动"),
    ("1", "1 帧"),
    ("2", "2 帧"),
    ("3", "3 帧"),
    ("4", "4 帧"),
];

pub fn normalize(settings: &mut AppSettings) {
    settings.screen_translation.normalize();
    settings.pc_engine.normalize();
    settings.text_scale = settings.text_scale.clamp(0.8, 1.5);
    allow(&mut settings.color_preset, "defaultPurple", COLOR_OPTIONS);
    allow(
        &mut settings.page_switch_animation_style,
        "slide",
        ANIMATION_OPTIONS,
    );
    allow(
        &mut settings.top_route_animation_style,
        "fade",
        ANIMATION_OPTIONS,
    );
    allow(&mut settings.graphics_vsync_mode, "auto", VSYNC);
    allow(&mut settings.client_renderer, "opengl", RENDERERS);
    allow(&mut settings.client_angle_backend, "gles", ANGLE_BACKENDS);
    allow(&mut settings.render_queue_mode, "auto", RENDER_QUEUES);
    allow(&mut settings.thread_policy, "auto", THREAD_POLICIES);
    allow(&mut settings.cpu_affinity_mode, "auto", CPU_AFFINITY);
    allow(&mut settings.texture_cache_mode, "balanced", TEXTURE_CACHE);
    allow(&mut settings.upscale_mode, "off", UPSCALES);
    allow(
        &mut settings.frame_interpolation_mode,
        "off",
        INTERPOLATIONS,
    );
    allow(
        &mut settings.frame_interpolation_drop_late_mode,
        "auto",
        DROP_LATE,
    );
    allow(&mut settings.runtime_menu_dock_side, "right", DOCK_SIDES);
    allow(
        &mut settings.floating_ball_icon_mode,
        "app-icon",
        BALL_ICONS,
    );
    allow(
        &mut settings.virtual_controls_layout,
        "moonlight",
        VIRTUAL_LAYOUTS,
    );
    allow(
        &mut settings.virtual_controls_handedness,
        "right",
        VIRTUAL_HANDS,
    );
    allow(
        &mut settings.virtual_controls_joystick_mode,
        "dpad",
        JOYSTICK_MODES,
    );
    allow(
        &mut settings.virtual_controls_key_mouse_mapping,
        "keyboard-mouse",
        KEY_MOUSE_MAPPINGS,
    );
    allow(&mut settings.touch_mode, "direct", TOUCH_MODES);
    allow(&mut settings.wine_direct_x_mode, "wined3d", DIRECT_X);
    allow(
        &mut settings.wine_display_renderer,
        "vulkan",
        WINE_DISPLAY_RENDERERS,
    );
    allow(
        &mut settings.wine_present_mode,
        "mailbox",
        WINE_PRESENT_MODES,
    );
    if !FPS_OPTIONS.contains(&settings.target_fps) {
        settings.target_fps = 60;
    }
    settings.upscale_sharpness_percent = settings.upscale_sharpness_percent.clamp(0, 100);
    if !INTERPOLATION_TARGET_FPS_OPTIONS.contains(&settings.frame_interpolation_target_fps) {
        settings.frame_interpolation_target_fps = 0;
    }
    if !SYNTHETIC_BUDGET_OPTIONS.contains(&settings.frame_interpolation_synthetic_budget) {
        settings.frame_interpolation_synthetic_budget = -1;
    }
    if !SOURCE_GAP_OPTIONS.contains(&settings.frame_interpolation_max_source_gap) {
        settings.frame_interpolation_max_source_gap = 0;
    }
    settings.floating_ball_opacity = settings.floating_ball_opacity.clamp(0.45, 1.0);
    settings.floating_ball_scale = settings.floating_ball_scale.clamp(0.75, 1.35);
    settings.runtime_side_bar_width = settings.runtime_side_bar_width.clamp(260.0, 420.0);
    settings.runtime_side_bar_opacity = settings.runtime_side_bar_opacity.clamp(0.72, 1.0);
    settings.virtual_controls_opacity = settings.virtual_controls_opacity.clamp(0.35, 1.0);
    settings.virtual_controls_scale = settings.virtual_controls_scale.clamp(0.75, 1.35);
    settings.virtual_controls_safe_margin = settings.virtual_controls_safe_margin.clamp(8.0, 48.0);
    for anchor in [
        &mut settings.virtual_controls_dpad_anchor_x,
        &mut settings.virtual_controls_dpad_anchor_y,
        &mut settings.virtual_controls_face_anchor_x,
        &mut settings.virtual_controls_face_anchor_y,
        &mut settings.virtual_controls_system_anchor_x,
        &mut settings.virtual_controls_system_anchor_y,
    ] {
        *anchor = if *anchor < 0.0 {
            -1.0
        } else {
            anchor.clamp(0.0, 1.0)
        };
    }
    settings.touch_sensitivity = settings.touch_sensitivity.clamp(0.5, 2.0);
    settings.touch_dead_zone = settings.touch_dead_zone.clamp(0.0, 24.0);
}

impl AppSettings {
    pub fn normalize(&mut self) {
        normalize(self);
    }

    fn effective_dark(&self) -> bool {
        if self.follow_system_theme {
            system_prefers_dark()
        } else {
            self.dark
        }
    }

    pub fn color_seed(&self) -> [u8; 3] {
        #[cfg(target_os = "android")]
        if self.android_material_you_enabled
            && let Some(color) = crate::android_host::wallpaper_accent_for(self.effective_dark())
        {
            return color;
        }
        COLOR_PRESETS
            .iter()
            .find(|(id, _, _)| *id == self.color_preset)
            .map_or(COLOR_PRESETS[0].2, |entry| entry.2)
    }

    pub fn theme_config(&self) -> ThemeConfig {
        ThemeConfig {
            #[cfg(target_os = "android")]
            android_palette: if self.android_material_you_enabled {
                crate::android_host::wallpaper_palette()
            } else {
                None
            },
            seed: self.color_seed(),
            dark: self.effective_dark(),
            text_scale: if cfg!(target_os = "android") {
                1.0
            } else {
                self.text_scale
            },
            reduce_motion: self.reduce_motion,
            ..ThemeConfig::default()
        }
    }

    pub fn animation_subtitle(&self, top_route: bool) -> &'static str {
        if self.reduce_motion {
            return "“减少动画”已开启";
        }
        let value = if top_route {
            &self.top_route_animation_style
        } else {
            &self.page_switch_animation_style
        };
        ANIMATION_STYLES
            .iter()
            .find(|(id, _, _)| *id == value)
            .map_or("", |entry| entry.2)
    }

    pub fn display_tuning_label(&self) -> String {
        format!(
            "{} / {}",
            if self.screen_adaptive_enabled {
                "屏幕自适应"
            } else {
                "拉伸填满"
            },
            if self.auto_landscape_enabled {
                "自动横屏"
            } else {
                "跟随系统方向"
            }
        )
    }

    pub fn fps_limit_label(&self) -> String {
        if self.fps_limit_enabled {
            format!("{}fps limit", self.target_fps)
        } else {
            "unlimited fps".into()
        }
    }

    pub fn performance_label(&self) -> String {
        format!(
            "{} / {}",
            if self.low_latency_mode {
                "低延迟"
            } else {
                "标准"
            },
            if self.battery_saver_mode {
                "省电"
            } else {
                "全速"
            }
        )
    }

    pub fn performance_tuning_label(&self) -> String {
        format!(
            "{} / {} / {} / {} / {} / {}",
            label(RENDER_QUEUES, &self.render_queue_mode),
            label(THREAD_POLICIES, &self.thread_policy),
            label(CPU_AFFINITY, &self.cpu_affinity_mode),
            label(TEXTURE_CACHE, &self.texture_cache_mode),
            if self.low_memory_mode {
                "低内存"
            } else {
                "标准内存"
            },
            self.package_size_optimization_label(),
        )
    }

    pub fn package_size_optimization_label(&self) -> &'static str {
        if self.package_size_optimization_enabled {
            "default package slim"
        } else {
            "full assets allowed"
        }
    }

    pub fn keyboard_policy_label(&self) -> String {
        format!(
            "{} / {}",
            label(VSYNC, &self.graphics_vsync_mode),
            if self.graphics_evidence_export_enabled {
                "runtime evidence export on"
            } else {
                "runtime evidence export off"
            }
        )
    }

    pub fn floating_ball_label(&self) -> String {
        format!(
            "透明 {:.0}% / 大小 {:.0}%",
            self.floating_ball_opacity * 100.0,
            self.floating_ball_scale * 100.0
        )
    }

    pub fn runtime_side_bar_label(&self) -> String {
        format!(
            "{} / 宽 {:.0}px / 透明 {:.0}%",
            if self.runtime_side_bar_enabled {
                "启用"
            } else {
                "关闭"
            },
            self.runtime_side_bar_width,
            self.runtime_side_bar_opacity * 100.0
        )
    }

    pub fn virtual_controls_label(&self) -> String {
        format!(
            "{} / {} / 边距 {:.0}px / {}",
            label(VIRTUAL_LAYOUTS, &self.virtual_controls_layout),
            label(VIRTUAL_HANDS, &self.virtual_controls_handedness),
            self.virtual_controls_safe_margin,
            if self.virtual_controls_haptic_feedback_enabled {
                "触感"
            } else {
                "无触感"
            }
        )
    }

    pub fn virtual_controls_settings_label(&self) -> String {
        let edited = [
            self.virtual_controls_dpad_anchor_x,
            self.virtual_controls_dpad_anchor_y,
            self.virtual_controls_face_anchor_x,
            self.virtual_controls_face_anchor_y,
            self.virtual_controls_system_anchor_x,
            self.virtual_controls_system_anchor_y,
        ]
        .into_iter()
        .any(|value| value >= 0.0);
        let position = if edited {
            "位置已编辑"
        } else {
            "默认位置"
        };
        format!("{} / {position}", self.virtual_controls_label())
    }

    pub fn upscale_availability_reason(&self) -> &'static str {
        match self.upscale_mode.as_str() {
            "off" => "disabled",
            "nearest" | "bilinear" => "windows-requires-d3d11;android-requires-pixelcopy-api24",
            "sharp3x3" | "edge-adaptive" | "lanczos2" => {
                "windows-requires-d3d11;android-requires-pixelcopy-api24-and-agsl-api33"
            }
            _ => "graphics_enhancement_mode_not_implemented",
        }
    }

    pub fn interpolation_description(&self) -> String {
        let mode = self.frame_interpolation_mode.as_str();
        let algorithm = match mode {
            "frame-blend" => "temporal-alpha-frame-blend",
            "motion-adaptive" => "temporal-neighborhood-clamp-deghost",
            "block-motion" => "local-block-motion-search-warped-blend",
            _ => "off",
        };
        let reason = match mode {
            "frame-blend" => {
                "windows-requires-d3d11;android-requires-pixelcopy-api24-and-choreographer"
            }
            "motion-adaptive" | "block-motion" => {
                "windows-requires-d3d11;android-requires-pixelcopy-api24-and-agsl-api33"
            }
            _ => "disabled",
        };
        let action = if mode == "off" {
            "disabled".to_owned()
        } else {
            format!("execute-native-{}", mode.replace('-', "_"))
        };
        format!("{reason}
算法：{algorithm}
原生后处理：{action}。帧混合、运动自适应与块运动补偿都会生成新的中间帧，并用原生合成帧计数和校验和验真；不可用平台失败关闭。RIFE 本地模型属于主页“运行组件”的离线文件插帧工具，不冒充实时驱动插帧。")
    }

    pub fn touch_mode_label(&self) -> &'static str {
        label(TOUCH_MODES, &self.touch_mode)
    }

    pub fn touch_description(&self) -> &'static str {
        match self.touch_mode.as_str() {
            "trackpad-no-click" => "拖动只移动游戏鼠标，轻触也不会点击，适合只需要悬停的界面。",
            "trackpad" => "拖动只移动鼠标，短距离轻触在当前位置发送一次左键。",
            "direct" => "触点按实际渲染变换映射到游戏坐标，并直接按下与抬起。",
            "gesture" => "拖动只移动持久游戏鼠标，轻触发送一次左键；拖动期间不会保持鼠标按键。",
            _ => "使用持久相对游标并保持按键拖动；灵敏度和累计死区会在输入发送前生效。",
        }
    }

    pub fn touch_label(&self) -> String {
        let mut parts = vec![
            self.touch_mode_label().to_owned(),
            format!(
                "灵敏 {:.0}% / 死区 {:.0}px",
                self.touch_sensitivity * 100.0,
                self.touch_dead_zone
            ),
            if self.touch_haptic_feedback_enabled {
                "触感".into()
            } else {
                "无触感".into()
            },
        ];
        if self.touch_gesture_menu_enabled {
            parts.push("边缘手势".into());
        }
        parts.join(" / ")
    }

    pub fn wine_detail_label(&self) -> String {
        let mode = self.wine_direct_x_mode.as_str();
        let mut parts = vec![label(DIRECT_X, mode).to_owned()];
        let (role, support) = match mode {
            "dxvk" => {
                parts.push(format!("DXVK {}", self.wine_dxvk_version));
                (
                    "d3d9-d3d11-vulkan-translator",
                    "configurable-d3d9-d3d11-vulkan-requires-runtime-proof",
                )
            }
            "vkd3d" => {
                parts.push(format!("VKD3D {}", self.wine_vkd3d_version));
                (
                    "d3d12-vulkan-translator",
                    "configurable-d3d12-vulkan-requires-runtime-proof",
                )
            }
            _ => (
                "opengl-gdi-fallback",
                "configurable-opengl-gdi-fallback-requires-runtime-proof",
            ),
        };
        if !self.wine_launch_args.trim().is_empty() {
            parts.push("Args".into());
        }
        if !self.wine_extra_env.trim().is_empty() {
            parts.push("Env".into());
        }
        parts.push(label(WINE_DISPLAY_RENDERERS, &self.wine_display_renderer).into());
        parts.push(label(WINE_PRESENT_MODES, &self.wine_present_mode).into());
        format!(
            "Native Wine 11 / WineAndroid 系统图形栈
{}
GPU: WineAndroid 系统图形栈（固定，不可切换）
DirectX: {} / {role} / {support}",
            parts.join(" / "),
            wine_direct_x_api(mode),
        )
    }
}

pub fn animation_style_options() -> &'static [(&'static str, &'static str, &'static str)] {
    ANIMATION_STYLES
}

pub fn dropdown_options(field: &str) -> &'static [(&'static str, &'static str)] {
    match field {
        "color_preset" => COLOR_OPTIONS,
        "appearance.page_animation" | "appearance.top_animation" => ANIMATION_OPTIONS,
        "display.renderer" => RENDERERS,
        "display.angle_backend" => ANGLE_BACKENDS,
        "display.vsync" => VSYNC,
        "performance.render_queue" => RENDER_QUEUES,
        "performance.thread_policy" => THREAD_POLICIES,
        "performance.cpu_affinity" => CPU_AFFINITY,
        "performance.texture_cache" => TEXTURE_CACHE,
        "performance.target_fps" => FPS_CHOICES,
        "upscale.mode" => UPSCALES,
        "interpolation.mode" => INTERPOLATIONS,
        "interpolation.target_fps" => INTERPOLATION_FPS_CHOICES,
        "interpolation.synthetic_budget" => SYNTHETIC_BUDGET_CHOICES,
        "interpolation.max_source_gap" => SOURCE_GAP_CHOICES,
        "interpolation.drop_late" => DROP_LATE,
        "floating.dock_side" => DOCK_SIDES,
        "floating.icon" => BALL_ICONS,
        "virtual.layout" => VIRTUAL_LAYOUTS,
        "virtual.handedness" => VIRTUAL_HANDS,
        "virtual.joystick" => JOYSTICK_MODES,
        "virtual.mapping" => KEY_MOUSE_MAPPINGS,
        "touch.mode" => TOUCH_MODES,
        "wine.directx" => DIRECT_X,
        _ => &[],
    }
}

pub fn current_option(settings: &AppSettings, field: &str) -> String {
    match field {
        "performance.target_fps" => return settings.target_fps.to_string(),
        "interpolation.target_fps" => return settings.frame_interpolation_target_fps.to_string(),
        "interpolation.synthetic_budget" => {
            return settings.frame_interpolation_synthetic_budget.to_string();
        }
        "interpolation.max_source_gap" => {
            return settings.frame_interpolation_max_source_gap.to_string();
        }
        _ => {}
    }
    let value = match field {
        "appearance.page_animation" => &settings.page_switch_animation_style,
        "appearance.top_animation" => &settings.top_route_animation_style,
        "color_preset" => &settings.color_preset,
        "display.renderer" => &settings.client_renderer,
        "display.angle_backend" => &settings.client_angle_backend,
        "display.vsync" => &settings.graphics_vsync_mode,
        "performance.render_queue" => &settings.render_queue_mode,
        "performance.thread_policy" => &settings.thread_policy,
        "performance.cpu_affinity" => &settings.cpu_affinity_mode,
        "performance.texture_cache" => &settings.texture_cache_mode,
        "upscale.mode" => &settings.upscale_mode,
        "interpolation.mode" => &settings.frame_interpolation_mode,
        "interpolation.drop_late" => &settings.frame_interpolation_drop_late_mode,
        "floating.dock_side" => &settings.runtime_menu_dock_side,
        "floating.icon" => &settings.floating_ball_icon_mode,
        "virtual.layout" => &settings.virtual_controls_layout,
        "virtual.handedness" => &settings.virtual_controls_handedness,
        "virtual.joystick" => &settings.virtual_controls_joystick_mode,
        "virtual.mapping" => &settings.virtual_controls_key_mouse_mapping,
        "touch.mode" => &settings.touch_mode,
        "wine.directx" => &settings.wine_direct_x_mode,
        _ => return String::new(),
    };
    value.clone()
}

pub fn apply_string(settings: &mut AppSettings, field: &str, value: String) -> bool {
    if field == "pc.language" {
        if settings.pc_engine.language == value {
            return false;
        }
        settings.pc_engine.language = value;
        settings.pc_engine.normalize();
        return true;
    }
    if field == "pc.resolution" {
        let Some((width, height)) = value.split_once('x') else {
            return false;
        };
        let (Ok(width), Ok(height)) = (width.parse::<i32>(), height.parse::<i32>()) else {
            return false;
        };
        if (
            settings.pc_engine.desktop_width,
            settings.pc_engine.desktop_height,
        ) == (width, height)
        {
            return false;
        }
        settings.pc_engine.desktop_width = width;
        settings.pc_engine.desktop_height = height;
        settings.pc_engine.normalize();
        return true;
    }
    if field == "pc.directx" {
        if settings.pc_engine.direct_x_mode == value {
            return false;
        }
        settings.pc_engine.direct_x_mode = value;
        settings.pc_engine.normalize();
        return true;
    }
    if field == "pc.dxvk_version" {
        if settings.pc_engine.dxvk_version == value {
            return false;
        }
        settings.pc_engine.dxvk_version = value;
        settings.pc_engine.normalize();
        return true;
    }
    if field == "pc.vkd3d_version" {
        if settings.pc_engine.vkd3d_version == value {
            return false;
        }
        settings.pc_engine.vkd3d_version = value;
        settings.pc_engine.normalize();
        return true;
    }
    if field == "pc.fps" {
        let Ok(value) = value.parse::<i32>() else {
            return false;
        };
        if settings.pc_engine.fps_limit == value {
            return false;
        }
        settings.pc_engine.fps_limit = value;
        settings.pc_engine.normalize();
        return true;
    }
    if field == "translation.interval" {
        let Ok(value) = value.parse::<i32>() else {
            return false;
        };
        if settings.screen_translation.auto_translate_interval_seconds == value {
            return false;
        }
        settings.screen_translation.auto_translate_interval_seconds = value;
        settings.screen_translation.normalize();
        return true;
    }
    if field == "translation.max_regions" {
        let Ok(value) = value.parse::<i32>() else {
            return false;
        };
        if settings.screen_translation.max_overlay_regions == value {
            return false;
        }
        settings.screen_translation.max_overlay_regions = value;
        settings.screen_translation.normalize();
        return true;
    }
    if matches!(
        field,
        "performance.target_fps"
            | "interpolation.target_fps"
            | "interpolation.synthetic_budget"
            | "interpolation.max_source_gap"
    ) {
        let Ok(value) = value.parse::<f32>() else {
            return false;
        };
        return apply_number(settings, field, value);
    }
    let target = match field {
        "appearance.page_animation" => &mut settings.page_switch_animation_style,
        "appearance.top_animation" => &mut settings.top_route_animation_style,
        "color_preset" => &mut settings.color_preset,
        "display.renderer" => &mut settings.client_renderer,
        "display.angle_backend" => &mut settings.client_angle_backend,
        "display.vsync" => &mut settings.graphics_vsync_mode,
        "performance.render_queue" => &mut settings.render_queue_mode,
        "performance.thread_policy" => &mut settings.thread_policy,
        "performance.cpu_affinity" => &mut settings.cpu_affinity_mode,
        "performance.texture_cache" => &mut settings.texture_cache_mode,
        "upscale.mode" => &mut settings.upscale_mode,
        "interpolation.mode" => &mut settings.frame_interpolation_mode,
        "interpolation.drop_late" => &mut settings.frame_interpolation_drop_late_mode,
        "floating.dock_side" => &mut settings.runtime_menu_dock_side,
        "floating.icon" => &mut settings.floating_ball_icon_mode,
        "virtual.layout" => &mut settings.virtual_controls_layout,
        "virtual.handedness" => &mut settings.virtual_controls_handedness,
        "virtual.joystick" => &mut settings.virtual_controls_joystick_mode,
        "virtual.mapping" => &mut settings.virtual_controls_key_mouse_mapping,
        "touch.mode" => &mut settings.touch_mode,
        "wine.directx" => &mut settings.wine_direct_x_mode,
        _ => return false,
    };
    if *target == value {
        return false;
    }
    *target = value;
    normalize(settings);
    true
}

pub fn apply_number(settings: &mut AppSettings, key: &str, value: f32) -> bool {
    let value = f64::from(value);
    let rounded = value.round() as i32;
    let before = serde_json::to_vec(settings).unwrap_or_default();
    match key {
        "settings.text_scale" => settings.text_scale = value as f32,
        "performance.target_fps" => settings.target_fps = rounded,
        "upscale.sharpness" => settings.upscale_sharpness_percent = rounded,
        "interpolation.target_fps" => settings.frame_interpolation_target_fps = rounded,
        "interpolation.synthetic_budget" => settings.frame_interpolation_synthetic_budget = rounded,
        "interpolation.max_source_gap" => settings.frame_interpolation_max_source_gap = rounded,
        "floating.opacity" => settings.floating_ball_opacity = value,
        "floating.scale" => settings.floating_ball_scale = value,
        "floating.side_bar_width" => settings.runtime_side_bar_width = value,
        "floating.side_bar_opacity" => settings.runtime_side_bar_opacity = value,
        "virtual.opacity" => settings.virtual_controls_opacity = value,
        "virtual.scale" => settings.virtual_controls_scale = value,
        "virtual.safe_margin" => settings.virtual_controls_safe_margin = value,
        "touch.sensitivity" => settings.touch_sensitivity = value,
        "touch.dead_zone" => settings.touch_dead_zone = value,
        _ => return false,
    }
    normalize(settings);
    serde_json::to_vec(settings).unwrap_or_default() != before
}

pub fn apply_bool(settings: &mut AppSettings, key: &str, value: bool) -> bool {
    if key == "appearance.follow_system_theme" && !value {
        settings.dark = false;
    }
    let target = match key {
        "appearance.follow_system_theme" => &mut settings.follow_system_theme,
        "appearance.reduce_motion" => &mut settings.reduce_motion,
        "appearance.acrylic" => &mut settings.windows_acrylic_enabled,
        "appearance.material_you" => &mut settings.android_material_you_enabled,
        "display.screen_adaptive" => &mut settings.screen_adaptive_enabled,
        "display.auto_landscape" => &mut settings.auto_landscape_enabled,
        "display.graphics_evidence" => &mut settings.graphics_evidence_export_enabled,
        "performance.fps_limit" => &mut settings.fps_limit_enabled,
        "performance.low_latency" => &mut settings.low_latency_mode,
        "performance.battery_saver" => &mut settings.battery_saver_mode,
        "performance.low_memory" => &mut settings.low_memory_mode,
        "performance.package_size_optimization" => &mut settings.package_size_optimization_enabled,
        "floating.side_bar_enabled" => &mut settings.runtime_side_bar_enabled,
        "virtual.enabled" => &mut settings.virtual_controls_enabled,
        "virtual.haptic" => &mut settings.virtual_controls_haptic_feedback_enabled,
        "virtual.edit_mode" => &mut settings.virtual_controls_edit_mode_enabled,
        "virtual.combo_keys" => &mut settings.virtual_controls_combo_keys_enabled,
        "virtual.long_press" => &mut settings.virtual_controls_long_press_enabled,
        "virtual.rapid_fire" => &mut settings.virtual_controls_rapid_fire_enabled,
        "touch.gesture_menu" => &mut settings.touch_gesture_menu_enabled,
        "touch.haptic" => &mut settings.touch_haptic_feedback_enabled,
        "translation.auto" => &mut settings.screen_translation.auto_translate_enabled,
        "translation.replace_regions" => {
            &mut settings.screen_translation.replace_text_regions_enabled
        }
        "pc.auto_orientation" => &mut settings.pc_engine.auto_orientation,
        _ => return false,
    };
    if *target == value {
        return false;
    }
    *target = value;
    true
}

pub fn label<'a>(options: &[(&'a str, &'a str)], value: &str) -> &'a str {
    options
        .iter()
        .find(|(id, _)| *id == value)
        .map_or("", |(_, label)| *label)
}

const ANIMATION_OPTIONS: &[(&str, &str)] =
    &[("slide", "侧滑"), ("fade", "渐隐"), ("scale", "缩放")];

fn allow(value: &mut String, fallback: &str, options: &[(&str, &str)]) {
    if !options.iter().any(|(id, _)| id == value) {
        *value = fallback.into();
    }
}

fn wine_direct_x_api(value: &str) -> &'static str {
    match value {
        "vkd3d" => "D3D12 -> Vulkan",
        "wined3d" => "D3D -> OpenGL/GDI",
        _ => "D3D9-D3D11 -> Vulkan",
    }
}

fn system_prefers_dark() -> bool {
    #[cfg(target_os = "windows")]
    {
        unsafe extern "system" {
            fn RegGetValueW(
                key: *mut core::ffi::c_void,
                subkey: *const u16,
                value: *const u16,
                flags: u32,
                kind: *mut u32,
                data: *mut core::ffi::c_void,
                size: *mut u32,
            ) -> i32;
        }
        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let value: Vec<u16> = "AppsUseLightTheme".encode_utf16().chain(Some(0)).collect();
        let mut light = 1u32;
        let mut size = 4u32;
        let result = unsafe {
            RegGetValueW(
                (-2147483647isize) as *mut core::ffi::c_void,
                subkey.as_ptr(),
                value.as_ptr(),
                0x00000010,
                std::ptr::null_mut(),
                (&mut light as *mut u32).cast(),
                &mut size,
            )
        };
        return result == 0 && light == 0;
    }
    #[cfg(target_os = "android")]
    {
        crate::android_host::prefers_dark()
    }
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        false
    }
}

pub fn virtual_controls_profile_export(settings: &AppSettings) -> String {
    serde_json::json!({
        "schema": "gamelaucher.virtual-controls.v1",
        "kind": "virtual-controls-touch",
        "summary": settings.virtual_controls_label(),
        "platformPolicy": "shared Flutter settings for Android/Windows/Linux/macOS/iOS; platform shells inject input or fail-fast",
        "fields": {
            "virtualControlsEnabled": settings.virtual_controls_enabled,
            "virtualControlsLayout": settings.virtual_controls_layout,
            "virtualControlsOpacity": settings.virtual_controls_opacity,
            "virtualControlsScale": settings.virtual_controls_scale,
            "virtualControlsSafeMargin": settings.virtual_controls_safe_margin,
            "virtualControlsHandedness": settings.virtual_controls_handedness,
            "virtualControlsHapticFeedbackEnabled": settings.virtual_controls_haptic_feedback_enabled,
            "virtualControlsEditModeEnabled": settings.virtual_controls_edit_mode_enabled,
            "virtualControlsComboKeysEnabled": settings.virtual_controls_combo_keys_enabled,
            "virtualControlsLongPressEnabled": settings.virtual_controls_long_press_enabled,
            "virtualControlsRapidFireEnabled": settings.virtual_controls_rapid_fire_enabled,
            "virtualControlsDpadAnchorX": settings.virtual_controls_dpad_anchor_x,
            "virtualControlsDpadAnchorY": settings.virtual_controls_dpad_anchor_y,
            "virtualControlsFaceAnchorX": settings.virtual_controls_face_anchor_x,
            "virtualControlsFaceAnchorY": settings.virtual_controls_face_anchor_y,
            "virtualControlsSystemAnchorX": settings.virtual_controls_system_anchor_x,
            "virtualControlsSystemAnchorY": settings.virtual_controls_system_anchor_y,
            "virtualControlsJoystickMode": settings.virtual_controls_joystick_mode,
            "virtualControlsKeyMouseMapping": settings.virtual_controls_key_mouse_mapping,
            "touchMode": settings.touch_mode,
            "touchGestureMenuEnabled": settings.touch_gesture_menu_enabled,
            "touchHapticFeedbackEnabled": settings.touch_haptic_feedback_enabled,
            "touchSensitivity": settings.touch_sensitivity,
            "touchDeadZone": settings.touch_dead_zone
        }
    })
    .to_string()
}

pub fn apply_virtual_controls_profile_text(
    settings: &mut AppSettings,
    source: &str,
) -> Result<bool, &'static str> {
    let root: serde_json::Value =
        serde_json::from_str(source).map_err(|_| "配置不是有效的 JSON。")?;
    let root = root.as_object().ok_or("虚拟按键配置必须是 JSON 对象。")?;
    if root.get("schema").and_then(serde_json::Value::as_str)
        != Some("gamelaucher.virtual-controls.v1")
    {
        return Err("不支持的虚拟按键配置版本。");
    }
    let fields = root
        .get("fields")
        .and_then(serde_json::Value::as_object)
        .ok_or("虚拟按键配置缺少 fields。")?;
    let before = serde_json::to_vec(settings).unwrap_or_default();
    let mut apply = settings.clone();
    if let Some(value) = profile_string(fields.get("virtualControlsLayout")) {
        apply.virtual_controls_layout = value;
    }
    if let Some(value) = profile_string(fields.get("virtualControlsHandedness")) {
        apply.virtual_controls_handedness = value;
    }
    if let Some(value) = profile_string(fields.get("virtualControlsJoystickMode")) {
        apply.virtual_controls_joystick_mode = value;
    }
    if let Some(value) = profile_string(fields.get("virtualControlsKeyMouseMapping")) {
        apply.virtual_controls_key_mouse_mapping = value;
    }
    if let Some(value) = profile_string(fields.get("touchMode")) {
        apply.touch_mode = value;
    }
    for (key, target) in [
        (
            "virtualControlsEnabled",
            &mut apply.virtual_controls_enabled,
        ),
        (
            "virtualControlsHapticFeedbackEnabled",
            &mut apply.virtual_controls_haptic_feedback_enabled,
        ),
        (
            "virtualControlsEditModeEnabled",
            &mut apply.virtual_controls_edit_mode_enabled,
        ),
        (
            "virtualControlsComboKeysEnabled",
            &mut apply.virtual_controls_combo_keys_enabled,
        ),
        (
            "virtualControlsLongPressEnabled",
            &mut apply.virtual_controls_long_press_enabled,
        ),
        (
            "virtualControlsRapidFireEnabled",
            &mut apply.virtual_controls_rapid_fire_enabled,
        ),
        (
            "touchGestureMenuEnabled",
            &mut apply.touch_gesture_menu_enabled,
        ),
        (
            "touchHapticFeedbackEnabled",
            &mut apply.touch_haptic_feedback_enabled,
        ),
    ] {
        if let Some(value) = fields.get(key).and_then(profile_bool) {
            *target = value;
        }
    }
    for (key, target) in [
        (
            "virtualControlsOpacity",
            &mut apply.virtual_controls_opacity,
        ),
        ("virtualControlsScale", &mut apply.virtual_controls_scale),
        (
            "virtualControlsSafeMargin",
            &mut apply.virtual_controls_safe_margin,
        ),
        (
            "virtualControlsDpadAnchorX",
            &mut apply.virtual_controls_dpad_anchor_x,
        ),
        (
            "virtualControlsDpadAnchorY",
            &mut apply.virtual_controls_dpad_anchor_y,
        ),
        (
            "virtualControlsFaceAnchorX",
            &mut apply.virtual_controls_face_anchor_x,
        ),
        (
            "virtualControlsFaceAnchorY",
            &mut apply.virtual_controls_face_anchor_y,
        ),
        (
            "virtualControlsSystemAnchorX",
            &mut apply.virtual_controls_system_anchor_x,
        ),
        (
            "virtualControlsSystemAnchorY",
            &mut apply.virtual_controls_system_anchor_y,
        ),
        ("touchSensitivity", &mut apply.touch_sensitivity),
        ("touchDeadZone", &mut apply.touch_dead_zone),
    ] {
        if let Some(value) = fields.get(key).and_then(profile_double) {
            *target = value;
        }
    }
    normalize(&mut apply);
    *settings = apply;
    Ok(serde_json::to_vec(settings).unwrap_or_default() != before)
}

fn profile_string(value: Option<&serde_json::Value>) -> Option<String> {
    value.and_then(serde_json::Value::as_str).map(str::to_owned)
}

fn profile_double(value: &serde_json::Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
}

fn profile_bool(value: &serde_json::Value) -> Option<bool> {
    value.as_bool().or_else(|| {
        value
            .as_str()
            .and_then(|text| match text.to_ascii_lowercase().as_str() {
                "true" | "1" => Some(true),
                "false" | "0" => Some(false),
                _ => None,
            })
    })
}
