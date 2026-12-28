//! Per-export fields with no launcher preference writes.
use super::*;
use crate::settings_model::label;
use rustui::flutterdesign::controls::AppSlider;

fn selected(field: &str, value: &str) -> &'static str {
    label(dropdown_options(field), value)
}

fn meter(f: &mut Form<'_>, key: &str, name: &str, value: f64, range: (f64, f64), display: String) {
    f.line(
        &format!("{key}-label"),
        &format!("{name}   {display}"),
        false,
    );
    let mut slider = AppSlider::new(value);
    slider.min = range.0;
    slider.max = range.1;
    slider.semantic_label = Some(name.into());
    slider.configure_flutter_design(
        crate::game_launcher_layout::DESKTOP_LAYOUT,
        f.theme.config.text_scale,
    );
    let track = slider.view_with_display(key, display);
    let height = track.layout.height.unwrap_or(32.0);
    f.push(track, height);
    f.space(8.0);
}

impl PackageEditorUi {
    pub(super) fn runtime_summary(
        &self,
        section: &str,
        s: &RuntimeSettingsData,
        wine: bool,
    ) -> String {
        match section {
            "display" if wine => "真实横屏直启 · ABI 锁定图形栈".into(),
            "display" => format!(
                "{} · {}",
                if s.auto_landscape_enabled {
                    "自动横屏"
                } else {
                    "跟随系统"
                },
                selected("display.renderer", &s.client_renderer)
            ),
            "performance" if wine => "运行时菜单可真实调整 FPS/HUD".into(),
            "performance" => format!(
                "{} · {}",
                if s.fps_limit_enabled {
                    format!("{} FPS", s.target_fps)
                } else {
                    "不限制帧率".into()
                },
                selected("performance.cpu_affinity", &s.cpu_affinity_mode)
            ),
            "upscale" => selected("upscale.mode", &s.upscale_mode).into(),
            "interpolation" => selected("interpolation.mode", &s.frame_interpolation_mode).into(),
            "floating" => format!(
                "透明度 {:.0}% · 大小 {:.0}%",
                s.floating_ball_opacity * 100.,
                s.floating_ball_scale * 100.
            ),
            "controls" if wine => "随包内置方案 · 真实 Winlator ICP".into(),
            "controls" => format!(
                "{} · {}",
                if s.virtual_controls_enabled {
                    "已启用"
                } else {
                    "已关闭"
                },
                selected("virtual.layout", &s.virtual_controls_layout)
            ),
            "touch" => selected("touch.mode", &s.touch_mode).into(),
            "wine" => format!(
                "{} · {}",
                s.wine_compatibility_layer,
                selected("wine.directx", &s.wine_direct_x_mode)
            ),
            _ => unreachable!("unknown runtime section"),
        }
    }

    pub(super) fn wine_detail_fields(&mut self, f: &mut Form<'_>, s: &RuntimeSettingsData) {
        let armv7 = self.abi == AndroidAbi::ArmeabiV7a;
        let virgl = s.wine_graphics_driver == "virgl"
            || (armv7 && s.wine_graphics_driver != "system-vulkan");
        let profile = match (armv7, virgl) {
            (true, true) => "ARMv7 · Wine32 + Box86 + VirGL",
            (true, false) => "ARMv7 · Wine32 + Box86 + System Vulkan",
            (false, true) => "ARM64 · Wine 9.2 + Box64 + VirGL",
            (false, false) => "ARM64 · Proton 10 + Box64 + Wrapper",
        };
        f.tile(
            "package-runtime-wine-profile",
            profile,
            "架构和图形驱动由打包编辑页选择。",
            MaterialIcon::InfoOutline,
            false,
            None,
        );
        option(
            f,
            self,
            "wine-renderer",
            "Wine 显示渲染路径",
            &[
                ("vulkan", "Vulkan 低延迟路径"),
                ("surfaceflinger", "SurfaceFlinger 兼容路径"),
                ("gl", "OpenGL 兼容路径"),
            ],
            &s.wine_display_renderer,
            !virgl,
        );
        option(
            f,
            self,
            "wine-present-mode",
            "画面提交模式",
            &[
                ("fifo", "FIFO 垂直同步"),
                ("mailbox", "Mailbox 低延迟三缓冲"),
                ("immediate", "Immediate 最低延迟"),
                ("relaxed", "Relaxed 自适应同步"),
            ],
            &s.wine_present_mode,
            true,
        );
        let modes: &[(&str, &str)] = if virgl {
            &[("wined3d", "WineD3D")]
        } else if armv7 {
            &[("dxvk", "DXVK"), ("vkd3d", "VKD3D")]
        } else {
            dropdown_options("wine.directx")
        };
        option(
            f,
            self,
            "wine-directx",
            "DirectX 翻译",
            modes,
            &s.wine_direct_x_mode,
            !virgl,
        );
        match s.wine_direct_x_mode.as_str() {
            "dxvk" => option(
                f,
                self,
                "wine-dxvk-version",
                "DXVK 版本",
                &[
                    ("default", "模板默认"),
                    ("2.4.1-gplasync", "2.4.1-gplasync"),
                ],
                &s.wine_dxvk_version,
                true,
            ),
            "vkd3d" => option(
                f,
                self,
                "wine-vkd3d-version",
                "VKD3D 版本",
                &[("default", "模板默认"), ("2.14.1", "2.14.1")],
                &s.wine_vkd3d_version,
                true,
            ),
            _ => {}
        }
        option(
            f,
            self,
            "wine-audio",
            "音频驱动",
            &[
                ("pulse", "PulseAudio"),
                ("alsa", "ALSA"),
                ("disabled", "禁用音频"),
            ],
            &s.wine_audio_driver,
            true,
        );
        f.toggle(
            "package-runtime-dinput-enabled",
            "启用 DirectInput",
            "控制包内清单的 enableDInput。",
            MaterialIcon::GamepadOutlined,
            s.wine_dinput_dll_mode != "disabled",
        );
        for (key, title, value, hint, help) in [
            (
                "package-editor-wine-extra-env",
                "附加 Wine 环境变量",
                &s.wine_extra_env,
                "例如 WINEDEBUG=-all BOX64_DYNAREC_SAFEFLAGS=2",
                "用空格分隔 KEY=VALUE，同名项覆盖模板默认值。",
            ),
            (
                "package-editor-launch-args",
                "附加 EXE 启动参数",
                &s.wine_launch_args,
                "例如 --fullscreen",
                "原样写入包内启动清单，由 Wine 传给所选 EXE。",
            ),
        ] {
            f.push(
                fields::text_field(key, title, value, hint, None, f.width, true),
                fields::FIELD_HEIGHT,
            );
            f.line(&format!("{key}-hint"), help, false);
            f.space(10.0);
        }
    }

    pub(super) fn game_section(
        &mut self,
        f: &mut Form<'_>,
        section: &str,
        s: &RuntimeSettingsData,
    ) {
        match section {
            "display" => {
                f.toggle(
                    "package-runtime-adaptive",
                    "屏幕自适应",
                    "按设备屏幕调整游戏画面。",
                    MaterialIcon::TuneOutlined,
                    s.screen_adaptive_enabled,
                );
                f.toggle(
                    "package-editor-auto-landscape",
                    "自动横屏",
                    "启动游戏时切换到横屏。",
                    MaterialIcon::ScreenRotationAltOutlined,
                    s.auto_landscape_enabled,
                );
                option(
                    f,
                    self,
                    "runtime-renderer",
                    "客户端渲染器",
                    dropdown_options("display.renderer"),
                    &s.client_renderer,
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-angle",
                    "ANGLE 后端",
                    dropdown_options("display.angle_backend"),
                    &s.client_angle_backend,
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-vsync",
                    "VSync",
                    dropdown_options("display.vsync"),
                    &s.graphics_vsync_mode,
                    true,
                );
                f.toggle(
                    "package-runtime-evidence",
                    "图形证据导出",
                    "导出运行时图形诊断信息。",
                    MaterialIcon::TuneOutlined,
                    s.graphics_evidence_export_enabled,
                );
            }
            "performance" => {
                option(
                    f,
                    self,
                    "runtime-queue",
                    "渲染队列",
                    dropdown_options("performance.render_queue"),
                    &s.render_queue_mode,
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-thread",
                    "线程策略",
                    dropdown_options("performance.thread_policy"),
                    &s.thread_policy,
                    true,
                );
                option(
                    f,
                    self,
                    "cpu-affinity",
                    "CPU 亲和",
                    dropdown_options("performance.cpu_affinity"),
                    &s.cpu_affinity_mode,
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-texture",
                    "纹理缓存",
                    dropdown_options("performance.texture_cache"),
                    &s.texture_cache_mode,
                    true,
                );
                f.toggle(
                    "package-runtime-low-latency",
                    "低延迟",
                    "优先缩短输入到画面显示的延迟。",
                    MaterialIcon::TuneOutlined,
                    s.low_latency_mode,
                );
                f.toggle(
                    "package-runtime-battery",
                    "省电",
                    "降低游戏运行时的功耗。",
                    MaterialIcon::TuneOutlined,
                    s.battery_saver_mode,
                );
                f.toggle(
                    "package-runtime-low-memory",
                    "低内存模式",
                    "减少运行时内存占用。",
                    MaterialIcon::TuneOutlined,
                    s.low_memory_mode,
                );
                f.toggle(
                    "package-runtime-package-size",
                    "体积优化开关",
                    "对打包内容启用体积优化。",
                    MaterialIcon::TuneOutlined,
                    s.package_size_optimization_enabled,
                );
            }
            "upscale" => {
                option(
                    f,
                    self,
                    "upscale-mode",
                    "方案",
                    dropdown_options("upscale.mode"),
                    &s.upscale_mode,
                    true,
                );
                meter(
                    f,
                    "package-runtime-sharpness",
                    "空间超分强度",
                    s.upscale_sharpness_percent as f64,
                    (0.0, 100.0),
                    format!("{:.0}%", s.upscale_sharpness_percent as f64),
                );
            }
            "interpolation" => {
                option(
                    f,
                    self,
                    "frame-mode",
                    "方案",
                    dropdown_options("interpolation.mode"),
                    &s.frame_interpolation_mode,
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-frame-fps",
                    "目标 FPS",
                    dropdown_options("interpolation.target_fps"),
                    &s.frame_interpolation_target_fps.to_string(),
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-budget",
                    "合成帧预算",
                    dropdown_options("interpolation.synthetic_budget"),
                    &s.frame_interpolation_synthetic_budget.to_string(),
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-source-gap",
                    "最大源帧间隔",
                    dropdown_options("interpolation.max_source_gap"),
                    &s.frame_interpolation_max_source_gap.to_string(),
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-drop-late",
                    "晚帧策略",
                    dropdown_options("interpolation.drop_late"),
                    &s.frame_interpolation_drop_late_mode,
                    true,
                );
            }
            "floating" => {
                f.toggle(
                    "package-runtime-sidebar",
                    "游戏内功能栏",
                    "在游戏中显示侧边功能栏。",
                    MaterialIcon::TuneOutlined,
                    s.runtime_side_bar_enabled,
                );
                meter(
                    f,
                    "package-runtime-sidebar-width",
                    "功能栏宽度",
                    s.runtime_side_bar_width,
                    (260.0, 420.0),
                    format!("{:.0} dp", s.runtime_side_bar_width),
                );
                meter(
                    f,
                    "package-runtime-sidebar-opacity",
                    "功能栏透明度",
                    s.runtime_side_bar_opacity,
                    (0.72, 1.0),
                    format!("{:.0}%", s.runtime_side_bar_opacity * 100.0),
                );
                option(
                    f,
                    self,
                    "runtime-ball-icon",
                    "悬浮球图标",
                    dropdown_options("floating.icon"),
                    &s.floating_ball_icon_mode,
                    true,
                );
            }
            "controls" => {
                meter(
                    f,
                    "package-runtime-safe-margin",
                    "安全边距",
                    s.virtual_controls_safe_margin,
                    (8.0, 48.0),
                    format!("{:.0} px", s.virtual_controls_safe_margin),
                );
                f.toggle(
                    "package-runtime-control-haptic",
                    "按键触感",
                    "按下虚拟按键时振动。",
                    MaterialIcon::TuneOutlined,
                    s.virtual_controls_haptic_feedback_enabled,
                );
                f.toggle(
                    "package-runtime-edit-layout",
                    "拖拽编辑布局",
                    "在游戏内拖动按键来微调位置。",
                    MaterialIcon::TuneOutlined,
                    s.virtual_controls_edit_mode_enabled,
                );
                f.toggle(
                    "package-runtime-combo",
                    "组合键层",
                    "启用 A+B、Start/Menu 等组合键映射。",
                    MaterialIcon::TuneOutlined,
                    s.virtual_controls_combo_keys_enabled,
                );
                f.toggle(
                    "package-runtime-long-press",
                    "长按保持",
                    "按住时保持按键按下，松开时释放。",
                    MaterialIcon::TuneOutlined,
                    s.virtual_controls_long_press_enabled,
                );
                f.toggle(
                    "package-runtime-rapid",
                    "连发层",
                    "允许支持连发的按键重复触发。",
                    MaterialIcon::TuneOutlined,
                    s.virtual_controls_rapid_fire_enabled,
                );
                option(
                    f,
                    self,
                    "runtime-joystick",
                    "摇杆/十字键",
                    dropdown_options("virtual.joystick"),
                    &s.virtual_controls_joystick_mode,
                    true,
                );
                option(
                    f,
                    self,
                    "runtime-mapping",
                    "键鼠/手柄映射",
                    dropdown_options("virtual.mapping"),
                    &s.virtual_controls_key_mouse_mapping,
                    true,
                );
            }
            "touch" => {
                option(
                    f,
                    self,
                    "touch-mode",
                    "触屏模式",
                    dropdown_options("touch.mode"),
                    &s.touch_mode,
                    true,
                );
                meter(
                    f,
                    "package-runtime-sensitivity",
                    "触屏灵敏度",
                    s.touch_sensitivity,
                    (0.5, 2.0),
                    format!("{:.2}×", s.touch_sensitivity),
                );
                meter(
                    f,
                    "package-runtime-dead-zone",
                    "触屏死区",
                    s.touch_dead_zone,
                    (0.0, 24.0),
                    format!("{:.0} px", s.touch_dead_zone),
                );
                f.toggle(
                    "package-runtime-gestures",
                    "边缘手势菜单",
                    "从屏幕边缘滑动打开菜单。",
                    MaterialIcon::TuneOutlined,
                    s.touch_gesture_menu_enabled,
                );
                f.toggle(
                    "package-runtime-touch-haptic",
                    "触屏触感",
                    "触屏操作时振动。",
                    MaterialIcon::TuneOutlined,
                    s.touch_haptic_feedback_enabled,
                );
            }
            "wine" => {
                f.tile(
                    "package-runtime-wine-config",
                    "Wine 配置",
                    &format!(
                        "兼容层 {} · 图形驱动 {}",
                        s.wine_compatibility_layer, s.wine_graphics_driver
                    ),
                    MaterialIcon::InfoOutline,
                    false,
                    None,
                );
                option(
                    f,
                    self,
                    "wine-directx",
                    "DirectX 翻译",
                    dropdown_options("wine.directx"),
                    &s.wine_direct_x_mode,
                    true,
                );
            }
            _ => unreachable!("unknown game runtime section"),
        }
    }

    pub(super) fn runtime_detail_command(&mut self, command: &Command) -> bool {
        let s = &mut self.runtime;
        match command {
            Command::ChangeBool { key, .. } | Command::Click { key } => {
                let state = |current: bool| match command {
                    Command::ChangeBool { value, .. } => *value,
                    _ => !current,
                };
                let field = match key.trim_end_matches(".switch") {
                    "package-runtime-dinput-enabled" => {
                        let on = state(s.wine_dinput_dll_mode != "disabled");
                        s.wine_dinput_dll_mode = if on { "native" } else { "disabled" }.into();
                        return true;
                    }
                    "package-runtime-adaptive" => &mut s.screen_adaptive_enabled,
                    "package-runtime-evidence" => &mut s.graphics_evidence_export_enabled,
                    "package-runtime-low-latency" => &mut s.low_latency_mode,
                    "package-runtime-battery" => &mut s.battery_saver_mode,
                    "package-runtime-low-memory" => &mut s.low_memory_mode,
                    "package-runtime-package-size" => &mut s.package_size_optimization_enabled,
                    "package-runtime-sidebar" => &mut s.runtime_side_bar_enabled,
                    "package-runtime-control-haptic" => {
                        &mut s.virtual_controls_haptic_feedback_enabled
                    }
                    "package-runtime-edit-layout" => &mut s.virtual_controls_edit_mode_enabled,
                    "package-runtime-combo" => &mut s.virtual_controls_combo_keys_enabled,
                    "package-runtime-long-press" => &mut s.virtual_controls_long_press_enabled,
                    "package-runtime-rapid" => &mut s.virtual_controls_rapid_fire_enabled,
                    "package-runtime-gestures" => &mut s.touch_gesture_menu_enabled,
                    "package-runtime-touch-haptic" => &mut s.touch_haptic_feedback_enabled,
                    _ => return false,
                };
                *field = state(*field);
            }
            Command::ChangeNumber { key, value } => {
                let number = (f64::from(*value) * 100.0).round() / 100.0;
                match key.as_str() {
                    "package-runtime-sharpness" => {
                        s.upscale_sharpness_percent = number.round() as i64
                    }
                    "package-runtime-sidebar-width" => s.runtime_side_bar_width = number,
                    "package-runtime-sidebar-opacity" => s.runtime_side_bar_opacity = number,
                    "package-runtime-safe-margin" => s.virtual_controls_safe_margin = number,
                    "package-runtime-sensitivity" => s.touch_sensitivity = number,
                    "package-runtime-dead-zone" => s.touch_dead_zone = number,
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    pub(in super::super) fn choose_runtime_detail(&mut self, key: &str, value: String) {
        let s = &mut self.runtime;
        match key.strip_prefix("package-editor-").unwrap_or(key) {
            "runtime-handedness" => s.virtual_controls_handedness = value,
            "runtime-renderer" => s.client_renderer = value,
            "runtime-angle" => s.client_angle_backend = value,
            "runtime-vsync" => s.graphics_vsync_mode = value,
            "runtime-queue" => s.render_queue_mode = value,
            "runtime-thread" => s.thread_policy = value,
            "runtime-texture" => s.texture_cache_mode = value,
            "runtime-frame-fps" => {
                s.frame_interpolation_target_fps =
                    value.parse().expect("numeric runtime dropdown option")
            }
            "runtime-budget" => {
                s.frame_interpolation_synthetic_budget =
                    value.parse().expect("numeric runtime dropdown option")
            }
            "runtime-source-gap" => {
                s.frame_interpolation_max_source_gap =
                    value.parse().expect("numeric runtime dropdown option")
            }
            "runtime-drop-late" => s.frame_interpolation_drop_late_mode = value,
            "runtime-ball-icon" => s.floating_ball_icon_mode = value,
            "runtime-joystick" => s.virtual_controls_joystick_mode = value,
            "runtime-mapping" => s.virtual_controls_key_mouse_mapping = value,
            _ => {}
        }
    }
}
