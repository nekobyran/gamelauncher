//! Flutter `PackagedDirectGameSurface` launch page backed by a real session.

use rustui::{
    core::{
        ButtonStyle, ColorRole, Command, CornerRadii, Direction, Layout, MaterialIcon, TextFormat,
        View, Widget, model::TextOverflow,
    },
    material::{AppExpressiveButton, Theme, measure_styled},
    render::CpuRenderer,
};

use crate::{
    game_launch::{GameLaunchConfig, GameLaunchPhase, GameLaunchSession, GameLaunchSnapshot},
    krkr_runtime::{KrkrRuntimePhase, KrkrRuntimeUi, KrkrUiOutcome},
    pc_engine_settings::PcEngineSettings,
    runtime_overlay::RuntimeOverlayInfo,
    runtime_overlay_window::spawn_runtime_overlay,
    state::{AppSettings, GameEntry},
};

const HEALTHY_GAME_NOTICE: [&str; 2] = [
    "抵制不良游戏，拒绝盗版游戏。注意自我保护，谨防受骗上当。",
    "适度游戏益脑，沉迷游戏伤身。合理安排时间，享受健康生活。",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameLaunchOutcome {
    Unchanged,
    Changed,
    Back,
    Fullscreen,
}

pub struct GameLaunchUi {
    session: Option<GameLaunchSession>,
    krkr: Option<KrkrRuntimeUi>,
    overlay_info: RuntimeOverlayInfo,
    overlay_spawned: bool,
}

impl GameLaunchUi {
    pub fn new(game: &GameEntry, pc_settings: &PcEngineSettings) -> Self {
        Self::new_with_viewport(game, pc_settings, (1280, 820))
    }

    pub fn new_with_viewport(
        game: &GameEntry,
        pc_settings: &PcEngineSettings,
        viewport: (u32, u32),
    ) -> Self {
        let config = GameLaunchConfig::from_game_with_pc_settings(game, pc_settings);
        let settings = AppSettings::load();
        let virtual_controls_label = settings.virtual_controls_label();
        let virtual_controls_position_label = if has_edited_anchor(&settings) {
            "位置已编辑"
        } else {
            "默认位置"
        };
        let virtual_controls_interaction_label = format!(
            "{} / {} / {} / {} / {} / {}",
            if settings.virtual_controls_edit_mode_enabled {
                "拖拽编辑"
            } else {
                "布局锁定"
            },
            if settings.virtual_controls_combo_keys_enabled {
                "组合键"
            } else {
                "单键"
            },
            if settings.virtual_controls_long_press_enabled {
                "长按"
            } else {
                "禁长按"
            },
            if settings.virtual_controls_rapid_fire_enabled {
                "连发"
            } else {
                "禁连发"
            },
            match settings.virtual_controls_joystick_mode.as_str() {
                "left-stick" => "摇杆",
                "hidden" => "隐藏摇杆",
                _ => "十字键",
            },
            match settings.virtual_controls_key_mouse_mapping.as_str() {
                "gamepad" => "手柄映射",
                "hybrid" => "键鼠+手柄",
                _ => "键鼠映射",
            },
        );
        let frame_interpolation_mode =
            normalized_frame_interpolation_mode(&settings.frame_interpolation_mode);
        let upscale_mode = normalized_upscale_mode(&settings.upscale_mode);
        let touch_mode_label = match settings.touch_mode.as_str() {
            "trackpad" => "触控板（轻触点击）",
            "trackpad-no-click" => "触控板（仅移动）",
            "relative" => "相对鼠标（按住拖动）",
            "gesture" => "手势鼠标",
            _ => "直接触屏",
        };
        let touch_pointer_model = match settings.touch_mode.as_str() {
            "trackpad" => "trackpad-tap-click",
            "trackpad-no-click" => "trackpad-hover-only",
            "relative" | "gesture" => "relative-pointer",
            _ => "absolute-touch",
        };
        let touch_label = format!(
            "{} / 灵敏 {:.0}% / 死区 {:.0}px / {} / {}",
            touch_mode_label,
            settings.touch_sensitivity.clamp(0.5, 2.0) * 100.0,
            settings.touch_dead_zone.clamp(0.0, 24.0),
            if settings.touch_haptic_feedback_enabled {
                "触感"
            } else {
                "无触感"
            },
            if settings.touch_gesture_menu_enabled {
                "边缘手势"
            } else {
                "手势关闭"
            },
        );
        let frame_interpolation_label = match frame_interpolation_mode.as_str() {
            "frame-blend" => "帧混合插帧",
            "motion-adaptive" => "运动自适应插帧",
            "block-motion" => "块运动补偿插帧",
            _ => "关闭",
        };
        let frame_interpolation_tuning_label = if frame_interpolation_mode == "off" {
            "关闭".to_owned()
        } else {
            format!(
                "目标 {} / 合成预算 {} / 源帧间隔 {} / {}",
                if settings.frame_interpolation_target_fps == 0 {
                    "自动".to_owned()
                } else {
                    format!("{} FPS", settings.frame_interpolation_target_fps)
                },
                if settings.frame_interpolation_synthetic_budget == -1 {
                    "自动".to_owned()
                } else {
                    settings.frame_interpolation_synthetic_budget.to_string()
                },
                if settings.frame_interpolation_max_source_gap == 0 {
                    "自动".to_owned()
                } else {
                    settings.frame_interpolation_max_source_gap.to_string()
                },
                match settings.frame_interpolation_drop_late_mode.as_str() {
                    "keep" => "保留迟到帧",
                    "drop" => "丢弃迟到帧",
                    _ => "自动丢帧",
                },
            )
        };
        let icon_path = resolve_packaged_game_icon(&config);
        let overlay_info = RuntimeOverlayInfo {
            runtime_arguments_present: true,
            title: config.title.clone(),
            engine_id: game.engine.clone().unwrap_or_else(|| "windows".into()),
            game_path: config.game_path.clone(),
            executable: config.executable.to_string_lossy().into_owned(),
            working_directory: config.working_directory.to_string_lossy().into_owned(),
            engine_label: game.engine_label().to_owned(),
            process_id: 0,
            game_window: 0,
            launcher_process_id: std::process::id(),
            icon_path,
            hud_enabled: settings.perf_overlay,
            hud_style: "compact".into(),
            hud_opacity: 0.82,
            performance_label: settings.performance_label(),
            display_label: settings.display_tuning_label(),
            screen_adaptive_enabled: settings.screen_adaptive_enabled,
            auto_landscape_enabled: settings.auto_landscape_enabled,
            auto_fullscreen_enabled: true,
            floating_ball_label: settings.floating_ball_label(),
            floating_ball_opacity: settings.floating_ball_opacity,
            floating_ball_scale: settings.floating_ball_scale,
            runtime_menu_dock_side: settings.runtime_menu_dock_side.clone(),
            runtime_sidebar_enabled: settings.runtime_side_bar_enabled,
            runtime_sidebar_width: settings.runtime_side_bar_width,
            runtime_sidebar_opacity: settings.runtime_side_bar_opacity,
            floating_ball_icon_mode: settings.floating_ball_icon_mode.clone(),
            virtual_controls_label,
            virtual_controls_enabled: settings.virtual_controls_enabled,
            virtual_controls_layout: settings.virtual_controls_layout.clone(),
            virtual_controls_opacity: settings.virtual_controls_opacity,
            virtual_controls_scale: settings.virtual_controls_scale,
            virtual_controls_safe_margin: settings.virtual_controls_safe_margin,
            virtual_controls_handedness: settings.virtual_controls_handedness.clone(),
            virtual_controls_haptic_feedback_enabled: settings
                .virtual_controls_haptic_feedback_enabled,
            virtual_controls_interaction_label,
            virtual_controls_edit_mode_enabled: settings.virtual_controls_edit_mode_enabled,
            virtual_controls_combo_keys_enabled: settings.virtual_controls_combo_keys_enabled,
            virtual_controls_long_press_enabled: settings.virtual_controls_long_press_enabled,
            virtual_controls_rapid_fire_enabled: settings.virtual_controls_rapid_fire_enabled,
            virtual_controls_dpad_anchor: anchor_payload(
                settings.virtual_controls_dpad_anchor_x,
                settings.virtual_controls_dpad_anchor_y,
            ),
            virtual_controls_face_anchor: anchor_payload(
                settings.virtual_controls_face_anchor_x,
                settings.virtual_controls_face_anchor_y,
            ),
            virtual_controls_system_anchor: anchor_payload(
                settings.virtual_controls_system_anchor_x,
                settings.virtual_controls_system_anchor_y,
            ),
            virtual_controls_layout_position_label: virtual_controls_position_label.into(),
            virtual_controls_joystick_mode: settings.virtual_controls_joystick_mode.clone(),
            virtual_controls_key_mouse_mapping: settings.virtual_controls_key_mouse_mapping.clone(),
            touch_label,
            touch_mode: settings.touch_mode.clone(),
            touch_pointer_model: touch_pointer_model.into(),
            touch_sensitivity: settings.touch_sensitivity,
            touch_dead_zone: settings.touch_dead_zone,
            touch_gesture_menu_enabled: settings.touch_gesture_menu_enabled,
            touch_haptic_feedback_enabled: settings.touch_haptic_feedback_enabled,
            upscale_mode: upscale_mode.clone(),
            upscale_sharpness: f64::from(settings.upscale_sharpness_percent) / 100.0,
            frame_interpolation_mode: frame_interpolation_mode.clone(),
            graphics_evidence_sampling: upscale_mode != "off" || frame_interpolation_mode != "off",
            enhancement_label: format!("{upscale_mode} / {frame_interpolation_mode}"),
            frame_interpolation_label: frame_interpolation_label.into(),
            frame_interpolation_tuning_label,
            wine_profile_label: "Native Wine 11 / WineAndroid 系统图形栈".into(),
            wine_detail_label: wine_detail_label(&settings),
            ..RuntimeOverlayInfo::default()
        };
        let krkr = config.embedded_engine.clone().map(|embedded| {
            KrkrRuntimeUi::new(
                &config,
                embedded,
                settings.clone(),
                overlay_info.clone(),
                viewport,
            )
        });
        let session = krkr.is_none().then(|| GameLaunchSession::start(config));
        Self {
            session,
            krkr,
            overlay_info,
            overlay_spawned: false,
        }
    }

    pub fn poll(&mut self) -> bool {
        if let Some(krkr) = self.krkr.as_mut() {
            return krkr.poll(std::time::Instant::now());
        }
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let changed = session.poll();
        if session.phase() == GameLaunchPhase::Running && !self.overlay_spawned {
            let snapshot = session.snapshot();
            if let (Some(process_id), Some(first_frame)) =
                (snapshot.process_id, snapshot.first_frame.as_ref())
            {
                let mut info = self.overlay_info.clone();
                info.process_id = process_id;
                info.game_window = first_frame.window_handle;
                if spawn_runtime_overlay(&info).is_ok() {
                    self.overlay_spawned = true;
                }
            }
        }
        changed
    }

    pub fn is_busy(&self) -> bool {
        if let Some(krkr) = self.krkr.as_ref() {
            return krkr.wants_continuous_frames();
        }
        self.session
            .as_ref()
            .is_some_and(GameLaunchSession::is_loading)
    }

    pub fn wants_continuous_frames(&self) -> bool {
        self.is_busy()
    }

    pub fn phase(&self) -> GameLaunchPhase {
        if let Some(krkr) = self.krkr.as_ref() {
            return match krkr.phase() {
                KrkrRuntimePhase::Initializing | KrkrRuntimePhase::Creating => {
                    GameLaunchPhase::Launching
                }
                KrkrRuntimePhase::Opening => GameLaunchPhase::WaitingForWindow,
                KrkrRuntimePhase::Running => GameLaunchPhase::Running,
                KrkrRuntimePhase::Failed => GameLaunchPhase::Failed,
                KrkrRuntimePhase::Exited => GameLaunchPhase::Exited,
            };
        }
        self.session
            .as_ref()
            .map_or(GameLaunchPhase::Failed, GameLaunchSession::phase)
    }

    pub fn initial_error(&self) -> Option<String> {
        if let Some(krkr) = self.krkr.as_ref() {
            return krkr.initial_error();
        }
        self.session.as_ref().and_then(|session| {
            (session.phase() == GameLaunchPhase::Failed)
                .then(|| session.snapshot().error)
                .flatten()
        })
    }

    pub fn finish(self) {
        if let Some(session) = self.session {
            session.finish();
        }
    }

    pub fn set_viewport(&mut self, width: u32, height: u32) {
        if let Some(krkr) = self.krkr.as_mut() {
            krkr.set_viewport(width, height);
        }
    }

    pub fn handle_event(&mut self, event: &rustui::platform::AppEvent, scale: f64) -> bool {
        self.krkr
            .as_mut()
            .is_some_and(|krkr| krkr.handle_event(event, scale))
    }

    pub fn sync_paint(&mut self, snapshot: &rustui::core::Snapshot) -> bool {
        self.krkr
            .as_mut()
            .is_some_and(|krkr| krkr.sync_paint(snapshot))
    }

    pub fn set_fullscreen_state(&mut self, fullscreen: bool) {
        if let Some(krkr) = self.krkr.as_mut() {
            krkr.set_fullscreen(fullscreen);
        }
    }

    pub fn view(
        &mut self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
        reduce_motion: bool,
    ) -> View {
        if let Some(krkr) = self.krkr.as_mut() {
            return krkr.view(width, height, theme, font);
        }
        let Some(session) = self.session.as_ref() else {
            return View::new(
                "game-launch-missing-session",
                Widget::Surface {
                    color: ColorRole::Surface,
                    radius: 0.0,
                },
            )
            .with_layout(Layout {
                width: Some(width.max(1.0)),
                height: Some(height.max(1.0)),
                ..Layout::default()
            });
        };
        game_launch_view(
            &session.snapshot(),
            width,
            height,
            theme,
            font,
            reduce_motion,
        )
    }

    pub fn update(&mut self, command: &Command) -> GameLaunchOutcome {
        if let Some(krkr) = self.krkr.as_mut() {
            return match krkr.handle_command(command) {
                KrkrUiOutcome::Unchanged => GameLaunchOutcome::Unchanged,
                KrkrUiOutcome::Changed => GameLaunchOutcome::Changed,
                KrkrUiOutcome::Back => GameLaunchOutcome::Back,
                KrkrUiOutcome::Fullscreen => GameLaunchOutcome::Fullscreen,
            };
        }
        let Some(session) = self.session.as_mut() else {
            return GameLaunchOutcome::Unchanged;
        };
        let phase = session.phase();
        match command {
            Command::Back => {
                if phase.is_loading() {
                    session.cancel();
                }
                GameLaunchOutcome::Back
            }
            Command::Click { key } if key == "game-launch-cancel" && phase.is_loading() => {
                session.cancel();
                GameLaunchOutcome::Changed
            }
            Command::Click { key } if key == "game-launch-retry" && phase.is_terminal() => {
                session.restart();
                self.overlay_spawned = false;
                GameLaunchOutcome::Changed
            }
            Command::Click { key } if key == "game-launch-back" => {
                if phase.is_loading() {
                    session.cancel();
                }
                GameLaunchOutcome::Back
            }
            Command::Click { key }
                if key == "game-launch-focus" && phase == GameLaunchPhase::Running =>
            {
                session.focus_game_window();
                GameLaunchOutcome::Changed
            }
            _ => GameLaunchOutcome::Unchanged,
        }
    }
}

fn game_launch_view(
    snapshot: &GameLaunchSnapshot,
    width: f32,
    height: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    reduce_motion: bool,
) -> View {
    let width = width.max(1.0);
    let height = height.max(1.0);
    let column_width = (width - 64.0).clamp(280.0, 560.0).min(width);
    let notice_width = (column_width - 64.0).max(1.0);
    let error = snapshot.error.as_deref();
    let loading = snapshot.phase.is_loading();
    let mut children = Vec::new();

    let leading = if loading && !reduce_motion {
        AppExpressiveButton::new("", ButtonStyle::Text)
            .loading(true)
            .width(48.0)
            .view("game-launch-spinner")
            .with_scale(44.0 / 18.0, 44.0 / 18.0, 24.0, 24.0)
    } else {
        let icon = if loading {
            MaterialIcon::HourglassEmptyRounded
        } else if error.is_some() {
            MaterialIcon::ErrorOutline
        } else if snapshot.phase == GameLaunchPhase::Running {
            MaterialIcon::VerifiedOutlined
        } else {
            MaterialIcon::CheckCircleRounded
        };
        let color = if error.is_some() {
            ColorRole::Error
        } else if snapshot.phase == GameLaunchPhase::Running {
            ColorRole::Tertiary
        } else {
            ColorRole::OnSurfaceVariant
        };
        View::new(
            "game-launch-leading-icon",
            Widget::Icon {
                icon,
                size: 40.0,
                color,
            },
        )
    };
    children.push(centered("game-launch-leading", leading, column_width));
    children.push(spacer("game-launch-leading-gap", 24.0));

    let title = if error.is_some() {
        "游戏启动失败"
    } else if snapshot.phase == GameLaunchPhase::Running {
        "游戏已在独立窗口运行"
    } else if snapshot.phase == GameLaunchPhase::Exited {
        "游戏进程已退出"
    } else {
        snapshot.status_text.as_str()
    };
    children.push(centered(
        "game-launch-title-row",
        measured_text(
            "game-launch-title",
            title,
            16.0,
            ColorRole::OnSurface,
            500.0,
            1.5,
            column_width,
            false,
            theme,
            font,
        ),
        column_width,
    ));

    if loading {
        children.push(spacer("game-launch-progress-gap", 18.0));
        let progress = View::new(
            "game-launch-progress",
            Widget::ProgressBar {
                label: snapshot.status_text.clone(),
                value: snapshot.progress.map(|value| value.clamp(0.0, 1.0)),
                track: ColorRole::SurfaceContainerHighest,
                thickness: 6.0,
            },
        )
        .with_clip_radii(CornerRadii {
            top_left: 3.0,
            top_right: 3.0,
            bottom_right: 3.0,
            bottom_left: 3.0,
        })
        .with_layout(Layout {
            width: Some(320.0_f32.min(column_width)),
            height: Some(6.0),
            ..Layout::default()
        });
        children.push(centered("game-launch-progress-row", progress, column_width));
        children.push(spacer("game-launch-cancel-gap", 16.0));
        children.push(centered(
            "game-launch-cancel-row",
            AppExpressiveButton::new("取消安装", ButtonStyle::Outlined)
                .icon(MaterialIcon::Close)
                .view("game-launch-cancel"),
            column_width,
        ));
    }

    if let Some(error) = error {
        children.push(spacer("game-launch-error-gap", 8.0));
        children.push(centered_wrapped_text(
            "game-launch-error",
            error,
            14.0,
            ColorRole::OnSurface,
            400.0,
            1.45,
            (column_width - 64.0).max(1.0),
            column_width,
            theme,
            font,
        ));
        children.push(spacer("game-launch-actions-gap", 16.0));
        children.push(centered(
            "game-launch-actions-row",
            View::group(
                "game-launch-actions",
                [
                    AppExpressiveButton::new("返回游戏库", ButtonStyle::Outlined)
                        .icon(MaterialIcon::ArrowBack)
                        .view("game-launch-back"),
                    AppExpressiveButton::new("重新启动", ButtonStyle::Filled)
                        .icon(MaterialIcon::Refresh)
                        .view("game-launch-retry"),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 12.0,
                ..Layout::default()
            }),
            column_width,
        ));
    } else if snapshot.phase == GameLaunchPhase::Running {
        children.push(spacer("game-launch-actions-gap", 16.0));
        children.push(centered(
            "game-launch-actions-row",
            View::group(
                "game-launch-actions",
                [
                    AppExpressiveButton::new("返回游戏库", ButtonStyle::Outlined)
                        .icon(MaterialIcon::ArrowBack)
                        .view("game-launch-back"),
                    AppExpressiveButton::new("切回游戏", ButtonStyle::Filled)
                        .icon(MaterialIcon::PlayArrow)
                        .view("game-launch-focus"),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 12.0,
                ..Layout::default()
            }),
            column_width,
        ));
    } else if snapshot.phase == GameLaunchPhase::Exited {
        children.push(spacer("game-launch-actions-gap", 16.0));
        children.push(centered(
            "game-launch-actions-row",
            View::group(
                "game-launch-actions",
                [
                    AppExpressiveButton::new("返回游戏库", ButtonStyle::Outlined)
                        .icon(MaterialIcon::ArrowBack)
                        .view("game-launch-back"),
                    AppExpressiveButton::new("重新启动", ButtonStyle::Filled)
                        .icon(MaterialIcon::Refresh)
                        .view("game-launch-retry"),
                ],
            )
            .with_layout(Layout {
                direction: Direction::Row,
                gap: 12.0,
                ..Layout::default()
            }),
            column_width,
        ));
    }

    children.push(spacer("game-launch-notice-gap", 28.0));
    for (index, line) in HEALTHY_GAME_NOTICE.iter().enumerate() {
        if index > 0 {
            children.push(spacer("game-launch-notice-line-gap", 6.0));
        }
        children.push(centered(
            &format!("game-launch-notice-row-{index}"),
            measured_text(
                &format!("game-launch-notice-{index}"),
                line,
                12.0,
                ColorRole::OnSurfaceVariant,
                400.0,
                1.45,
                notice_width,
                false,
                theme,
                font,
            ),
            column_width,
        ));
    }

    let column = View::group("game-launch-content", children).with_layout(Layout {
        width: Some(column_width),
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    });
    let centered_column = View::group(
        "game-launch-center",
        [
            flex_spacer("game-launch-top-flex"),
            centered("game-launch-column-row", column, width),
            flex_spacer("game-launch-bottom-flex"),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        direction: Direction::Column,
        ..Layout::default()
    });
    View::new(
        "game-launch-surface",
        Widget::Surface {
            color: ColorRole::Surface,
            radius: 0.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Layout::default()
    })
    .with_children([centered_column])
}

#[allow(clippy::too_many_arguments)]
fn measured_text(
    key: &str,
    text: &str,
    size: f32,
    color: ColorRole,
    weight: f32,
    line_height: f32,
    max_width: f32,
    wrap: bool,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let format = TextFormat {
        weight,
        line_height: Some(line_height),
        overflow: if wrap {
            TextOverflow::Wrap
        } else {
            TextOverflow::Ellipsis
        },
        platform_even_leading: true,
        ..TextFormat::default()
    };
    let measured = measure_styled(font, theme, text, size, Some(max_width), Some(format));
    let natural_width = f32::from(measured.width);
    let slack = 16.0;
    let measured_width = if wrap {
        max_width.max(1.0)
    } else {
        (natural_width + slack).min(max_width).max(1.0)
    };
    let visual_offset = if !wrap && natural_width + slack <= max_width {
        slack * 0.5
    } else {
        0.0
    };
    let view = View::new(
        key.to_owned(),
        Widget::Text {
            text: text.to_owned(),
            size,
            color,
            heading: false,
        },
    )
    .with_text_format(format)
    .with_layout(Layout {
        width: Some(measured_width),
        ..Layout::default()
    });
    if visual_offset > 0.0 {
        view.with_visual_offset(visual_offset, 0.0)
    } else {
        view
    }
}

#[allow(clippy::too_many_arguments)]
fn centered_wrapped_text(
    key: &str,
    text: &str,
    size: f32,
    color: ColorRole,
    weight: f32,
    line_height: f32,
    max_width: f32,
    column_width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let format = TextFormat {
        weight,
        line_height: Some(line_height),
        overflow: TextOverflow::Wrap,
        platform_even_leading: true,
        ..TextFormat::default()
    };
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for character in paragraph.chars() {
            let mut candidate = line.clone();
            candidate.push(character);
            let measured = measure_styled(font, theme, &candidate, size, None, Some(format));
            if !line.is_empty() && f32::from(measured.width) > max_width {
                lines.push(line);
                line = character.to_string();
            } else {
                line = candidate;
            }
        }
        lines.push(line);
    }
    let mut rows = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        rows.push(centered(
            &format!("{key}-row-{index}"),
            measured_text(
                &format!("{key}-{index}"),
                line,
                size,
                color,
                weight,
                line_height,
                max_width,
                false,
                theme,
                font,
            ),
            column_width,
        ));
    }
    View::group(key.to_owned(), rows).with_layout(Layout {
        width: Some(column_width),
        direction: Direction::Column,
        gap: 0.0,
        ..Layout::default()
    })
}

fn centered(key: &str, child: View, width: f32) -> View {
    View::group(
        key.to_owned(),
        [
            flex_spacer(&format!("{key}.leading")),
            child,
            flex_spacer(&format!("{key}.trailing")),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

fn flex_spacer(key: &str) -> View {
    View::new(key.to_owned(), Widget::Group).with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    })
}

fn spacer(key: &str, height: f32) -> View {
    View::new(key.to_owned(), Widget::Group).with_layout(Layout {
        width: Some(1.0),
        height: Some(height),
        ..Layout::default()
    })
}

fn anchor_payload(x: f64, y: f64) -> String {
    if x < 0.0 || y < 0.0 {
        "default".into()
    } else {
        format!("{:.3},{:.3}", x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
    }
}

fn has_edited_anchor(settings: &AppSettings) -> bool {
    [
        settings.virtual_controls_dpad_anchor_x,
        settings.virtual_controls_dpad_anchor_y,
        settings.virtual_controls_face_anchor_x,
        settings.virtual_controls_face_anchor_y,
        settings.virtual_controls_system_anchor_x,
        settings.virtual_controls_system_anchor_y,
    ]
    .into_iter()
    .any(|value| value >= 0.0)
}

fn normalized_upscale_mode(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "nearest" | "bilinear" | "sharp3x3" | "edge-adaptive" | "lanczos2" => {
            value.trim().to_ascii_lowercase()
        }
        _ => "off".into(),
    }
}

fn normalized_frame_interpolation_mode(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "frame-blend" | "motion-adaptive" | "block-motion" => value.trim().to_ascii_lowercase(),
        _ => "off".into(),
    }
}

fn wine_detail_label(settings: &AppSettings) -> String {
    let mut parts = vec![wine_direct_x_label(&settings.wine_direct_x_mode)];
    if settings.wine_direct_x_mode == "dxvk" {
        parts.push(format!(
            "DXVK {}",
            wine_version_label(&settings.wine_dxvk_version)
        ));
    }
    if settings.wine_direct_x_mode == "vkd3d" {
        parts.push(format!(
            "VKD3D {}",
            wine_version_label(&settings.wine_vkd3d_version)
        ));
    }
    if !settings.wine_launch_args.trim().is_empty() {
        parts.push("Args".into());
    }
    if !settings.wine_extra_env.trim().is_empty() {
        parts.push("Env".into());
    }
    parts.push(wine_display_renderer_label(&settings.wine_display_renderer).into());
    parts.push(wine_present_mode_label(&settings.wine_present_mode).into());
    parts.join(" / ")
}

fn wine_direct_x_label(value: &str) -> String {
    match value {
        "vkd3d" => "VKD3D".into(),
        "wined3d" => "WineD3D".into(),
        _ => "DXVK".into(),
    }
}

fn wine_version_label(value: &str) -> String {
    if value == "default" {
        "default".into()
    } else {
        value.to_owned()
    }
}

fn wine_display_renderer_label(value: &str) -> &'static str {
    match value {
        "surfaceflinger" => "SurfaceFlinger 兼容路径",
        "gl" => "OpenGL 兼容路径",
        _ => "Vulkan 低延迟路径",
    }
}

fn wine_present_mode_label(value: &str) -> &'static str {
    match value {
        "fifo" => "FIFO 垂直同步",
        "immediate" => "Immediate 最低延迟",
        "relaxed" => "Relaxed 自适应同步",
        _ => "Mailbox 低延迟三缓冲",
    }
}

fn wine_direct_x_api(value: &str) -> &'static str {
    match value {
        "vkd3d" => "D3D12 -> Vulkan",
        "wined3d" => "D3D -> OpenGL/GDI",
        _ => "D3D9-D3D11 -> Vulkan",
    }
}

fn resolve_packaged_game_icon(config: &GameLaunchConfig) -> Option<String> {
    let mut roots = Vec::new();
    if let Some(parent) = config.executable.parent() {
        roots.push(parent.to_path_buf());
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(parent) = executable.parent()
    {
        roots.push(parent.to_path_buf());
    }
    if let Ok(current) = std::env::current_dir() {
        roots.push(current);
    }
    roots.push(config.working_directory.clone());
    let game_path = std::path::Path::new(&config.game_path);
    if game_path.is_dir() {
        roots.push(game_path.to_path_buf());
    } else if let Some(parent) = game_path.parent() {
        roots.push(parent.to_path_buf());
    }
    roots.into_iter().find_map(|root| {
        ["packaged-game-icon.png", "packaged-game-icon.ico"]
            .into_iter()
            .map(|leaf| root.join(leaf))
            .find(|candidate| candidate.is_file())
            .map(|candidate| candidate.to_string_lossy().into_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustui::{
        core::{Size, UiTree},
        material::ThemeConfig,
    };
    use std::path::PathBuf;

    fn snapshot(phase: GameLaunchPhase, error: Option<&str>) -> GameLaunchSnapshot {
        GameLaunchSnapshot {
            title: "Fixture".into(),
            executable: PathBuf::from(r"C:\Games\fixture.exe"),
            phase,
            progress: match phase {
                GameLaunchPhase::Launching => Some(0.06),
                GameLaunchPhase::WaitingForWindow => Some(0.42),
                GameLaunchPhase::WindowDetected => Some(0.72),
                GameLaunchPhase::Running | GameLaunchPhase::Failed | GameLaunchPhase::Exited => {
                    Some(1.0)
                }
            },
            status_text: if error.is_some() {
                "启动失败".into()
            } else {
                "正在启动 Fixture".into()
            },
            error: error.map(str::to_owned),
            process_id: Some(42),
            exit_code: None,
            first_frame: None,
            logs: Vec::new(),
        }
    }

    fn contains_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| contains_key(child, key))
    }

    fn contains_text(view: &View, value: &str) -> bool {
        matches!(&view.widget, Widget::Text { text, .. } if text == value)
            || matches!(&view.widget, Widget::Button { label, .. } if label == value)
            || view
                .children
                .iter()
                .any(|child| contains_text(child, value))
    }

    fn layout(
        view: View,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> UiTree {
        let mut tree = UiTree::default();
        tree.reconcile(view).expect("launch view keys are unique");
        tree.layout_styled(Size::new(width, height), |text, size, width, format| {
            measure_styled(font, theme, text, size, width, format)
        })
        .expect("launch view lays out");
        tree
    }

    fn assert_horizontally_centered(tree: &UiTree, key: &str, width: f32) {
        let snapshot = tree.snapshot(0);
        let node = snapshot
            .nodes
            .iter()
            .find(|node| node.key == key)
            .unwrap_or_else(|| panic!("missing laid out node {key}"));
        let center = node.bounds.x + node.bounds.width * 0.5;
        assert!(
            (center - width * 0.5).abs() <= 1.0,
            "{key} center {center} is not page center {}",
            width * 0.5
        );
    }

    #[test]
    fn loading_title_uses_full_natural_width() {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut status = snapshot(GameLaunchPhase::WaitingForWindow, None);
        status.status_text = "正在启动 Launch Fixture".into();
        let view = game_launch_view(&status, 1280.0, 820.0, &theme, &mut font, false);
        let tree = layout(view, 1280.0, 820.0, &theme, &mut font);
        let snapshot = tree.snapshot(0);
        let title = snapshot
            .nodes
            .iter()
            .find(|node| node.key == "game-launch-title")
            .expect("title node");
        let natural = measure_styled(
            &mut font,
            &theme,
            "正在启动 Launch Fixture",
            16.0,
            None,
            title.text_format,
        );
        assert!(
            title.bounds.width >= f32::from(natural.width) + 8.0,
            "laid out title width {} lacks fitting slack over natural width {}",
            title.bounds.width,
            natural.width
        );
    }

    #[test]
    fn loading_surface_matches_flutter_progress_cancel_and_notice_structure() {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = game_launch_view(
            &snapshot(GameLaunchPhase::WaitingForWindow, None),
            1280.0,
            820.0,
            &theme,
            &mut font,
            false,
        );
        for key in [
            "game-launch-surface",
            "game-launch-spinner",
            "game-launch-title",
            "game-launch-progress",
            "game-launch-cancel",
            "game-launch-notice-0",
            "game-launch-notice-1",
        ] {
            assert!(contains_key(&view, key), "missing {key}");
        }
        assert!(contains_text(&view, "正在启动 Fixture"));
        assert!(contains_text(&view, "取消安装"));
        assert!(contains_text(&view, HEALTHY_GAME_NOTICE[0]));
        assert!(contains_text(&view, HEALTHY_GAME_NOTICE[1]));
        let tree = layout(view, 1280.0, 820.0, &theme, &mut font);
        assert_horizontally_centered(&tree, "game-launch-title", 1280.0);
        assert_horizontally_centered(&tree, "game-launch-progress", 1280.0);

        let reduced = game_launch_view(
            &snapshot(GameLaunchPhase::WaitingForWindow, None),
            1280.0,
            820.0,
            &theme,
            &mut font,
            true,
        );
        assert!(!contains_key(&reduced, "game-launch-spinner"));
        assert!(contains_key(&reduced, "game-launch-leading-icon"));
    }

    #[test]
    fn failed_surface_shows_os_error_and_flutter_actions() {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = game_launch_view(
            &snapshot(
                GameLaunchPhase::Failed,
                Some("启动失败：系统找不到指定的文件。"),
            ),
            1280.0,
            820.0,
            &theme,
            &mut font,
            false,
        );
        for key in ["game-launch-back", "game-launch-retry", "game-launch-error"] {
            assert!(contains_key(&view, key), "missing {key}");
        }
        assert!(!contains_key(&view, "game-launch-progress"));
        assert!(!contains_key(&view, "game-launch-cancel"));
        assert!(contains_text(&view, "游戏启动失败"));
        assert!(contains_text(&view, "返回游戏库"));
        assert!(contains_text(&view, "重新启动"));
        assert!(contains_text(&view, "启动失败：系统找不到指定的文件。"));
        layout(view, 1280.0, 820.0, &theme, &mut font);
    }

    #[test]
    fn running_surface_offers_focus_and_library_return_without_loading_controls() {
        let theme = Theme::new(ThemeConfig::default());
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let view = game_launch_view(
            &snapshot(GameLaunchPhase::Running, None),
            1280.0,
            820.0,
            &theme,
            &mut font,
            false,
        );
        assert!(contains_key(&view, "game-launch-focus"));
        assert!(contains_key(&view, "game-launch-back"));
        assert!(!contains_key(&view, "game-launch-progress"));
        assert!(!contains_key(&view, "game-launch-retry"));
        assert!(contains_text(&view, "游戏已在独立窗口运行"));
        assert!(contains_text(&view, "切回游戏"));
        layout(view, 1280.0, 820.0, &theme, &mut font);
    }

    #[test]
    fn wine_detail_label_matches_flutter_runtime_settings_parts() {
        let mut settings = AppSettings::default();
        assert_eq!(
            wine_detail_label(&settings),
            "WineD3D / Vulkan 低延迟路径 / Mailbox 低延迟三缓冲"
        );
        settings.wine_direct_x_mode = "dxvk".into();
        settings.wine_dxvk_version = "2.4".into();
        settings.wine_launch_args = " -windowed ".into();
        settings.wine_extra_env = "WINEDEBUG=-all".into();
        settings.wine_display_renderer = "gl".into();
        settings.wine_present_mode = "immediate".into();
        assert_eq!(
            wine_detail_label(&settings),
            "DXVK / DXVK 2.4 / Args / Env / OpenGL 兼容路径 / Immediate 最低延迟"
        );
        settings.wine_direct_x_mode = "vkd3d".into();
        settings.wine_launch_args.clear();
        settings.wine_extra_env.clear();
        settings.wine_display_renderer = "surfaceflinger".into();
        settings.wine_present_mode = "fifo".into();
        assert_eq!(
            wine_detail_label(&settings),
            "VKD3D / VKD3D default / SurfaceFlinger 兼容路径 / FIFO 垂直同步"
        );
    }
}
