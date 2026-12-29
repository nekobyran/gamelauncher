//! Per-export controls. These never mutate launcher-wide preferences.
use super::form::{Form, TILE_GAP, icon, row};
use super::*;
use crate::settings_model::dropdown_options;
use rustui::flutterdesign::controls::AppSlider;

fn available(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(v, l)| (v.to_string(), l.to_string()))
        .collect()
}
pub(super) fn option(
    f: &mut Form<'_>,
    ui: &mut PackageEditorUi,
    key: &str,
    label: &str,
    values: &[(&str, &str)],
    selected: &str,
    enabled: bool,
) {
    let key = format!("package-editor-{key}");
    f.dropdown(
        ui,
        &key,
        label,
        available(values),
        Some(selected),
        "请选择",
        enabled,
    );
    f.space(10.0);
}

pub(super) enum RuntimeSlider {
    BallOpacity,
    Scale { enabled: bool },
    ControlOpacity { enabled: bool },
    Sharpness,
}

impl Form<'_> {
    pub(super) fn slider(
        &mut self,
        key: &str,
        name: &str,
        symbol: MaterialIcon,
        value: f64,
        kind: RuntimeSlider,
    ) {
        let (low, high, divisions, enabled) = match kind {
            RuntimeSlider::BallOpacity => (0.45, 1.0, 11, true),
            RuntimeSlider::Scale { enabled } => (0.75, 1.35, 12, enabled),
            RuntimeSlider::ControlOpacity { enabled } => (0.35, 1.0, 13, enabled),
            RuntimeSlider::Sharpness => (1.0, 5.0, 4, true),
        };
        let mut slider = AppSlider::new(value);
        slider.enabled = enabled;
        slider.min = low;
        slider.max = high;
        slider.divisions = Some(divisions);
        slider.semantic_label = Some(name.into());
        slider.configure_flutter_design(
            crate::game_launcher_layout::DESKTOP_LAYOUT,
            self.theme.config.text_scale,
        );
        let percent = if matches!(kind, RuntimeSlider::Sharpness) {
            format!("{value:.0}/5")
        } else {
            format!("{:.0}%", value * 100.0)
        };
        let mut track = slider.view_with_display(key, percent.clone());
        let (label_size, label_height) = if DESKTOP_LAYOUT {
            AppDesktopDensity::BODY_LARGE
        } else {
            (16.0, 24.0)
        };
        let (value_size, value_height) = if DESKTOP_LAYOUT {
            AppDesktopDensity::SUPPORTING
        } else {
            (14.0, 20.0)
        };
        let advance = rustui::material::measure_styled(
            self.font, self.theme, &percent, value_size, None, None,
        )
        .width;
        let value_width = if DESKTOP_LAYOUT { advance } else { advance.ceil() + 1.0 };
        // ListTile reserves at least 32dp for the trailing slot, while
        // anchoring the value itself at the content's right edge.
        let trailing_width = (value_width + TILE_GAP).max(32.0);
        let w = (self.width - 24.0 - TILE_GAP - trailing_width).max(1.0);
        track.layout.width = Some(w);
        let track_height = track.layout.height.unwrap_or(32.0);
        let caption = text(
            &format!("{key}-caption"),
            name,
            label_size,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(TextFormat {
            font_size: Some(label_size),
            line_height: Some(label_height / label_size),
            platform_even_leading: true,
            ..Default::default()
        })
        .with_layout(Layout {
            height: Some(label_height),
            width: Some(w),
            ..Layout::default()
        });
        let items = View::group(format!("{key}-slider"), [caption, track]).with_layout(Layout {
            width: Some(w),
            height: Some(track_height + label_height),
            ..Layout::default()
        });
        let trailing = text(
            &format!("{key}-value"),
            &percent,
            value_size,
            ColorRole::OnSurfaceVariant,
            false,
        )
        .with_text_format(TextFormat {
            font_size: Some(value_size),
            line_height: Some(value_height / value_size),
            platform_even_leading: true,
            ..Default::default()
        })
        .with_layout(Layout {
            width: Some(value_width),
            height: Some(value_height),
            ..Layout::default()
        });
        let trailing = trailing.with_visual_offset(trailing_width - value_width - TILE_GAP, 0.0);
        let leading = icon(
            &format!("{key}-leading"),
            symbol,
            24.0,
            ColorRole::OnSurfaceVariant,
        );
        self.push(
            row(&format!("{key}-row"), [leading, items, trailing], TILE_GAP),
            track_height + label_height + if DESKTOP_LAYOUT { 8.0 } else { 16.0 },
        );
    }
}

impl PackageEditorUi {
    pub(super) fn runtime_fields(&mut self, f: &mut Form<'_>) {
        let s = self.runtime.clone();
        f.space(12.0);
        f.section_title("package-editor-performance-title", "方向与性能");
        f.space(8.0);
        f.toggle(
            "package-editor-auto-landscape",
            "启动时传感器横屏",
            if s.auto_landscape_enabled {
                "Android 清单写入 sensorLandscape；设备转向时在横屏方向间切换"
            } else {
                "Android 清单写入 unspecified，跟随系统与设备当前方向"
            },
            MaterialIcon::ScreenRotationAltOutlined,
            s.auto_landscape_enabled,
        );
        let wine = self.engine.uses_wine_compatibility_runtime();
        if wine {
            f.divider("package-editor-fps-divider", 20.0);
            let fps = if s.fps_limit_enabled {
                format!("GameNative 将目标限制为 {} FPS", s.target_fps)
            } else {
                "不限制；性能 HUD 仍显示真实呈现帧率".into()
            };
            f.toggle(
                "package-editor-fps-limit",
                "启用帧率上限",
                &fps,
                MaterialIcon::SpeedOutlined,
                s.fps_limit_enabled,
            );
            let rates = crate::settings_model::FPS_OPTIONS
                .iter()
                .map(|v| (v.to_string(), format!("{v} FPS")))
                .collect();
            f.dropdown(
                self,
                "package-editor-target-fps",
                "目标帧率",
                rates,
                Some(&s.target_fps.to_string()),
                "请选择",
                s.fps_limit_enabled,
            );
            f.space(8.0);
            f.dropdown(
                self,
                "package-editor-cpu-affinity",
                "CPU 调度",
                available(dropdown_options("performance.cpu_affinity")),
                Some(&s.cpu_affinity_mode),
                "请选择",
                true,
            );
            f.slider(
                "package-editor-floating-ball-opacity",
                "悬浮球透明度",
                MaterialIcon::OpacityOutlined,
                s.floating_ball_opacity,
                RuntimeSlider::BallOpacity,
            );
            f.slider(
                "package-editor-floating-ball-scale",
                "悬浮球大小",
                MaterialIcon::OpenInFullOutlined,
                s.floating_ball_scale,
                RuntimeSlider::Scale { enabled: true },
            );
            self.wine_fields(f, &s);
        }
        f.divider("package-editor-overlay-divider", 20.0);
        f.section_title("package-editor-overlay-title", "游戏内侧栏与操控");
        f.space(8.0);
        option(
            f,
            self,
            "menu-dock-side",
            "游戏内功能侧栏",
            dropdown_options("floating.dock_side"),
            &s.runtime_menu_dock_side,
            true,
        );
        let message = if !s.virtual_controls_enabled {
            "关闭后不提交键位方案，游戏画面不会被 Moonlight 等虚拟键位覆盖"
        } else if wine {
            "会把下方 v2 键位方案真实写入打包应用；透明度与缩放由 GameNative 消费"
        } else {
            "会把下方 v2 键位方案与布局风格真实写入打包应用"
        };
        f.toggle(
            "package-editor-virtual-controls-enabled",
            "启动时显示虚拟键位",
            message,
            MaterialIcon::GamepadOutlined,
            s.virtual_controls_enabled,
        );
        if !wine {
            option(
                f,
                self,
                "virtual-controls-layout",
                "虚拟键位布局风格",
                dropdown_options("virtual.layout"),
                &s.virtual_controls_layout,
                s.virtual_controls_enabled,
            );
        }
        if wine {
            f.slider(
                "package-editor-virtual-controls-opacity",
                "虚拟键位透明度",
                MaterialIcon::OpacityOutlined,
                s.virtual_controls_opacity,
                RuntimeSlider::ControlOpacity {
                    enabled: s.virtual_controls_enabled,
                },
            );
            f.slider(
                "package-editor-virtual-controls-scale",
                "虚拟键位缩放",
                MaterialIcon::OpenInFullOutlined,
                s.virtual_controls_scale,
                RuntimeSlider::Scale {
                    enabled: s.virtual_controls_enabled,
                },
            );
        }
        let list = self
            .profiles
            .iter()
            .map(|p| {
                (
                    p.id.clone(),
                    format!("{} · {} 个按键", p.name, p.elements.len()),
                )
            })
            .collect();
        let selected = self
            .profile
            .and_then(|i| self.profiles.get(i))
            .map(|p| p.id.clone());
        f.dropdown(
            self,
            "package-editor-keymap",
            "内置键位方案",
            list,
            selected.as_deref(),
            "未选择方案",
            s.virtual_controls_enabled,
        );
        f.space(8.0);
        f.button(
            "package-editor-edit-keymap",
            "编辑键位方案",
            MaterialIcon::KeyboardOutlined,
            true,
        );
        f.space(12.0);
        option(
            f,
            self,
            "touch-mode",
            "触控模式",
            &[("direct", "直接触屏"), ("relative", "相对鼠标（按住拖动）")],
            &s.touch_mode,
            true,
        );
        f.tile("package-editor-floating-icon","悬浮球图标：打包应用图标（只读）","直包悬浮球固定跟随本包应用图标，并由运行时按 DPI 圆角裁切；图标来源由上方自动提取或自定义。",MaterialIcon::LockOutline,false,None);
        let controls = if s.virtual_controls_enabled {
            selected
                .and_then(|id| self.profiles.iter().find(|v| v.id == id))
                .map_or("未选择方案", |v| v.name.as_str())
        } else {
            "关闭（不内置键位）"
        };
        let summary = if wine {
            format!(
                "{} · {} · {} · {controls}",
                s.wine_screen_size, s.wine_display_renderer, s.wine_direct_x_mode
            )
        } else {
            controls.to_string()
        };
        f.tile(
            "package-editor-runtime-summary",
            "分区编辑与参数说明",
            &summary,
            MaterialIcon::TuneOutlined,
            false,
            Some(false),
        );
    }

    pub(super) fn wine_fields(&mut self, f: &mut Form<'_>, s: &RuntimeSettingsData) {
        f.divider("package-editor-wine-display-divider", 20.0);
        f.section_title("package-editor-wine-display-title", "Wine 显示与图形");
        f.space(8.0);
        let mut scales = vec![("off", "关闭")];
        if s.wine_display_renderer != "surfaceflinger" {
            scales.extend([
                ("nearest", "最近邻缩放"),
                ("bilinear", "双线性缩放"),
                ("fsr1", "FSR 1.0"),
            ]);
        }
        option(
            f,
            self,
            "upscale-mode",
            "画面缩放",
            &scales,
            &s.upscale_mode,
            true,
        );
        if s.wine_display_renderer != "surfaceflinger" {
            f.slider(
                "package-editor-upscale-sharpness",
                "FSR 锐度",
                MaterialIcon::TuneOutlined,
                (s.upscale_sharpness_percent as f64 / 25.0).round() + 1.0,
                RuntimeSlider::Sharpness,
            );
        }
        let mut frames = vec![("off", "关闭")];
        match s.wine_display_renderer.as_str() {
            "gl" => frames.push(("motion-2x", "运动补偿 2×")),
            "vulkan" => frames.push(("frame-blend", "帧混合")),
            _ => {}
        }
        option(
            f,
            self,
            "frame-mode",
            "帧生成",
            &frames,
            &s.frame_interpolation_mode,
            true,
        );
        let sizes = [
            "800x600",
            "1024x768",
            "1280x720",
            "1280x800",
            "1600x900",
            "1920x1080",
        ]
        .map(|size| (size, size));
        option(
            f,
            self,
            "wine-screen-size",
            "Wine 虚拟桌面分辨率",
            &sizes,
            &s.wine_screen_size,
            true,
        );
        let gl = s.wine_graphics_driver == "virgl";
        let drivers: &[(&str, &str)] = if self.abi == AndroidAbi::Arm64V8a {
            &[
                ("virgl", "VirGL 23.1.9"),
                ("system", "Wrapper-v2"),
                ("wrapper-leegao", "Wrapper-leegao"),
            ]
        } else {
            &[
                ("virgl", "VirGL 23.1.9"),
                ("system-vulkan", "System Vulkan"),
            ]
        };
        option(
            f,
            self,
            "wine-graphics-driver",
            "Wine 图形驱动",
            drivers,
            &s.wine_graphics_driver,
            true,
        );
        option(
            f,
            self,
            "wine-renderer",
            "Wine 显示渲染器",
            &[
                ("vulkan", "Vulkan 低延迟路径"),
                ("surfaceflinger", "SurfaceFlinger 兼容路径"),
                ("gl", "OpenGL 兼容路径"),
            ],
            &s.wine_display_renderer,
            !gl,
        );
        option(
            f,
            self,
            "wine-present-mode",
            "呈现模式",
            &[
                ("fifo", "FIFO 垂直同步"),
                ("mailbox", "Mailbox 低延迟三缓冲"),
                ("immediate", "Immediate 最低延迟"),
                ("relaxed", "Relaxed 自适应同步"),
            ],
            &s.wine_present_mode,
            true,
        );
        option(
            f,
            self,
            "wine-directx",
            "DirectX 转换层",
            if gl {
                &[("wined3d", "WineD3D")]
            } else {
                dropdown_options("wine.directx")
            },
            &s.wine_direct_x_mode,
            !gl,
        );
        option(
            f,
            self,
            "wine-dxvk-version",
            "DXVK 版本",
            &[
                ("default", "模板默认"),
                ("2.4.1-gplasync", "2.4.1-gplasync"),
            ],
            &s.wine_dxvk_version,
            s.wine_direct_x_mode == "dxvk",
        );
        option(
            f,
            self,
            "wine-vkd3d-version",
            "VKD3D 版本",
            &[("default", "模板默认"), ("2.14.1", "2.14.1")],
            &s.wine_vkd3d_version,
            s.wine_direct_x_mode == "vkd3d",
        );
        f.divider("package-editor-wine-audio-divider", 20.0);
        f.line(
            "package-editor-wine-audio-title",
            "Wine 音频、输入与环境",
            true,
        );
        f.space(8.0);
        option(
            f,
            self,
            "wine-audio",
            "Wine 音频驱动",
            &[
                ("pulse", "PulseAudio"),
                ("alsa", "ALSA"),
                ("disabled", "禁用音频"),
            ],
            &s.wine_audio_driver,
            true,
        );
        option(
            f,
            self,
            "wine-dinput",
            "DirectInput DLL 模式",
            &[("native", "原生 DLL"), ("disabled", "禁用")],
            &s.wine_dinput_dll_mode,
            true,
        );
        for (key, title, value, hint) in [
            (
                "package-editor-wine-extra-env",
                "附加 Wine 环境变量",
                &s.wine_extra_env,
                "WINEDEBUG=-all DXVK_LOG_LEVEL=none",
            ),
            (
                "package-editor-launch-args",
                "附加 EXE 启动参数",
                &s.wine_launch_args,
                "例如 --fullscreen",
            ),
        ] {
            f.push(
                fields::text_field(key, title, value, hint, None, f.width, true),
                fields::FIELD_HEIGHT,
            );
            f.space(10.0);
        }
    }

    pub(super) fn choose_runtime(&mut self, key: &str, value: String) {
        let s = &mut self.runtime;
        match key.strip_prefix("package-editor-").unwrap_or(key) {
            "target-fps" => {
                if let Ok(n) = value.parse() {
                    s.target_fps = n;
                }
            }
            "cpu-affinity" => s.cpu_affinity_mode = value,
            "upscale-mode" => s.upscale_mode = value,
            "frame-mode" => s.frame_interpolation_mode = value,
            "wine-screen-size" | "runtime-desktop-size" => s.wine_screen_size = value,
            "wine-graphics-driver" => {
                let gl = value == "virgl";
                s.wine_graphics_driver = value;
                s.wine_display_renderer = if gl { "gl" } else { "vulkan" }.into();
                s.wine_direct_x_mode = if gl { "wined3d" } else { "dxvk" }.into();
                s.wine_compatibility_layer = match (self.abi, gl) {
                    (AndroidAbi::Arm64V8a, true) => "wine9.2-glibc",
                    (AndroidAbi::Arm64V8a, false) => "proton10-gamelauncher-modern",
                    _ => "wine9.2-legacy",
                }
                .into();
                s.frame_interpolation_mode = "off".into();
            }
            "wine-renderer" => {
                if value == "surfaceflinger" {
                    s.upscale_mode = "off".into();
                }
                s.frame_interpolation_mode = "off".into();
                s.wine_display_renderer = value;
            }
            "wine-present-mode" => s.wine_present_mode = value,
            "wine-directx" => s.wine_direct_x_mode = value,
            "wine-dxvk-version" => s.wine_dxvk_version = value,
            "wine-vkd3d-version" => s.wine_vkd3d_version = value,
            "wine-audio" => s.wine_audio_driver = value,
            "wine-dinput" => s.wine_dinput_dll_mode = value,
            "menu-dock-side" => s.runtime_menu_dock_side = value,
            "virtual-controls-layout" => s.virtual_controls_layout = value,
            "touch-mode" => s.touch_mode = value,
            _ => self.choose_runtime_detail(key, value),
        }
    }

    pub(super) fn runtime_command(&mut self, command: &Command) -> bool {
        let s = &mut self.runtime;
        match command {
            Command::ChangeBool { key, .. } | Command::Click { key } => {
                let state = |current: bool| match command {
                    Command::ChangeBool { value, .. } => *value,
                    _ => !current,
                };
                let field = match key.trim_end_matches(".switch") {
                    "package-editor-auto-landscape" => &mut s.auto_landscape_enabled,
                    "package-editor-fps-limit" => &mut s.fps_limit_enabled,
                    "package-editor-virtual-controls-enabled" => &mut s.virtual_controls_enabled,
                    _ => return false,
                };
                *field = state(*field);
            }
            Command::ChangeNumber { key, value } => {
                // Restore the integer percentage after the UI event's f32 conversion.
                let fraction = (f64::from(*value) * 100.0).round() / 100.0;
                match key.as_str() {
                    "package-editor-floating-ball-scale" => s.floating_ball_scale = fraction,
                    "package-editor-floating-ball-opacity" => s.floating_ball_opacity = fraction,
                    "package-editor-virtual-controls-scale" => s.virtual_controls_scale = fraction,
                    "package-editor-virtual-controls-opacity" => {
                        s.virtual_controls_opacity = fraction
                    }
                    "package-editor-upscale-sharpness" => {
                        s.upscale_sharpness_percent = (value.round() as i64 - 1) * 25;
                    }
                    _ => return false,
                }
            }
            Command::ChangeText { key, value } => match key.as_str() {
                "package-editor-wine-extra-env" => s.wine_extra_env = value.clone(),
                "package-editor-launch-args" => s.wine_launch_args = value.clone(),
                _ => return false,
            },
            _ => return false,
        }
        true
    }
}
