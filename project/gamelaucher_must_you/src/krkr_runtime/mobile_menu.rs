use super::*;
use crate::{
    game_launcher_layout::{MaterialIconButton, spacer, vertical_spacer},
    runtime_overlay_widgets::game_icon_view,
};
use rustui::core::{Bounds, CornerRadii, PhysicalShadow, model::HitTargetStyle};

const MARGIN: f32 = 8.0;

fn rounded(radius: f32) -> CornerRadii {
    CornerRadii {
        top_left: radius,
        top_right: radius,
        bottom_left: radius,
        bottom_right: radius,
    }
}

fn elevated(key: &str, radius: f32) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerHigh,
            radius,
        },
    )
    .with_physical_shadow(PhysicalShadow {
        elevation: 8.0,
        color: ColorRole::Shadow,
        alpha: 1.0,
        transparent_occluder: false,
    })
    .with_clip_radii(rounded(radius))
}

fn label_format(size: f32, line: f32) -> TextFormat {
    TextFormat {
        weight: 400.0,
        line_height: Some(line / size),
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

fn icon_view(key: String, icon: MaterialIcon, size: f32, color: ColorRole) -> View {
    View::new(key, Widget::Icon { icon, size, color })
        .with_layout(Layout {
            width: Some(size),
            height: Some(size),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

impl KrkrRuntimeUi {
    pub(super) fn mobile_ball_bounds(&self, width: f32, height: f32) -> Bounds {
        let size = 48.0 * self.settings.floating_ball_scale.clamp(0.75, 1.35) as f32;
        let right = (width - size - MARGIN).max(MARGIN);
        let bottom = (height - size - MARGIN).max(MARGIN);
        let left = if self.settings.runtime_menu_dock_side == "left" {
            MARGIN
        } else {
            right
        };
        let (x, y) = self.mobile.ball.unwrap_or((left, 96.0));
        Bounds::new(x.clamp(MARGIN, right), y.clamp(MARGIN, bottom), size, size)
    }

    pub(super) fn mobile_menu(
        &self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let bounds = self.mobile_ball_bounds(width, height);
        let radius = bounds.width * 0.28;
        let opacity = self.settings.floating_ball_opacity.clamp(0.45, 1.0) as f32;
        let icon = game_icon_view(
            "krkr.mobile.ball.icon",
            self.overlay.icon.as_ref(),
            bounds.width,
        )
        .with_clip_radii(rounded(radius))
        .with_semantics_excluded();
        let button = View::new(
            "krkr.mobile.open",
            Widget::HitTarget {
                label: "打开游戏功能栏".into(),
            },
        )
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            radius,
            0.08,
            0.10,
            0.10,
        ))
        .with_layout(Layout {
            width: Some(bounds.width),
            height: Some(bounds.height),
            ..Layout::default()
        })
        .with_children([icon]);
        let ball = elevated("krkr.mobile.ball", radius)
            .with_layout(Layout {
                width: Some(bounds.width),
                height: Some(bounds.height),
                absolute: Some(AbsolutePosition {
                    left: bounds.x,
                    top: bounds.y,
                }),
                ..Layout::default()
            })
            .with_opacity(if self.overlay.expanded {
                opacity.max(0.82)
            } else {
                opacity
            })
            .with_children([button]);
        let mut children = vec![ball];
        if self.overlay.expanded {
            children.push(self.mobile_panel(width, height, theme, font));
        }
        View::group("krkr.mobile.layer", children).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            absolute: Some(AbsolutePosition {
                left: 0.0,
                top: 0.0,
            }),
            ..Layout::default()
        })
    }

    fn mobile_panel(&self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        let available = (width - MARGIN * 2.0).max(0.0);
        let preferred = self.settings.runtime_side_bar_width.clamp(260.0, 420.0) as f32;
        let panel_width = if width < 600.0 {
            available
        } else if width < 840.0 {
            preferred.max(available * 0.52).min(available * 0.68)
        } else {
            preferred.max((available * 0.34).min(380.0)).min(available)
        };
        let left = if self.settings.runtime_menu_dock_side == "left" {
            MARGIN
        } else {
            width - MARGIN - panel_width
        };
        let title = View::text("krkr.mobile.title", "功能栏", 16.0)
            .with_text_format(TextFormat {
                weight: 600.0,
                ..label_format(16.0, 24.0)
            })
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            });
        let close = MaterialIconButton::new(
            "krkr.mobile.close",
            "收起功能栏",
            MaterialIcon::CloseFullscreen,
        )
        .view();
        let header = View::group(
            "krkr.mobile.header",
            [
                spacer("krkr.mobile.header.start", 16.0),
                title,
                close,
                spacer("krkr.mobile.header.end", 8.0),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            height: Some(48.0),
            ..Layout::default()
        });
        let mut rows = vec![
            vertical_spacer("krkr.mobile.top", 12.0),
            header,
            vertical_spacer("krkr.mobile.header.bottom", 8.0),
        ];
        let mut content_height = 12.0 + 48.0 + 8.0;
        if let Some(message) = self.mobile.feedback.as_deref() {
            let format = label_format(12.0, 16.0);
            let text_width = (panel_width - 48.0).max(1.0);
            let lines = measure_styled(font, theme, message, 12.0, Some(text_width), Some(format));
            let feedback_height = lines.height.ceil() + 18.0;
            let text = View::new(
                "krkr.mobile.feedback.text",
                Widget::Text {
                    text: message.into(),
                    size: 12.0,
                    color: ColorRole::Primary,
                    heading: false,
                },
            )
            .with_text_format(format)
            .with_layout(Layout {
                width: Some(text_width),
                absolute: Some(AbsolutePosition {
                    left: 12.0,
                    top: 9.0,
                }),
                ..Layout::default()
            });
            let feedback = View::new(
                "krkr.mobile.feedback",
                Widget::Surface {
                    color: ColorRole::Primary,
                    radius: 10.0,
                },
            )
            .with_surface_alpha(0.14)
            .with_layout(Layout {
                width: Some((panel_width - 24.0).max(0.0)),
                height: Some(feedback_height),
                absolute: Some(AbsolutePosition {
                    left: 12.0,
                    top: 0.0,
                }),
                ..Layout::default()
            })
            .with_children([text]);
            rows.push(
                View::group("krkr.mobile.feedback.inset", [feedback]).with_layout(Layout {
                    height: Some(feedback_height + 8.0),
                    ..Layout::default()
                }),
            );
            content_height += feedback_height + 8.0;
        }
        let hud = self.mobile.show_hud;
        let controls = self.settings.virtual_controls_enabled;
        let adaptive = self.settings.screen_adaptive_enabled;
        let paused = self.mobile.paused;
        let touch = format!("输入：{}", self.settings.touch_mode_label());
        let actions = [
            ("collapse", MaterialIcon::OpenInNew, "切回游戏", false),
            (
                "performance-hud",
                MaterialIcon::Speed,
                if hud {
                    "关闭性能 HUD"
                } else {
                    "显示性能 HUD"
                },
                hud,
            ),
            (
                "virtual-controls",
                MaterialIcon::Gamepad,
                if controls {
                    "关闭虚拟键"
                } else {
                    "显示虚拟键"
                },
                controls,
            ),
            (
                "edit-virtual-controls",
                MaterialIcon::DashboardCustomizeOutlined,
                "编辑虚拟键位",
                false,
            ),
            (
                "touch-mode",
                MaterialIcon::TouchAppOutlined,
                touch.as_str(),
                false,
            ),
            (
                "screen-adaptive",
                if adaptive {
                    MaterialIcon::FitScreen
                } else {
                    MaterialIcon::Fullscreen
                },
                if adaptive {
                    "自适应全屏已开启"
                } else {
                    "铺满全屏已开启"
                },
                adaptive,
            ),
            (
                "pause-resume",
                if paused {
                    MaterialIcon::PlayArrow
                } else {
                    MaterialIcon::Pause
                },
                if paused {
                    "继续游戏"
                } else {
                    "暂停游戏"
                },
                paused,
            ),
            ("exit", MaterialIcon::ExitToApp, "退出游戏", false),
        ];
        for (id, icon, label, selected) in actions {
            if matches!(id, "performance-hud" | "exit") {
                rows.push(
                    View::new(format!("krkr.mobile.divider.{id}"), Widget::Divider)
                        .with_opacity(0.55)
                        .with_layout(Layout {
                            height: Some(1.0),
                            ..Layout::default()
                        }),
                );
                content_height += 1.0;
            }
            let text_width = (panel_width - 64.0 - if selected { 18.0 } else { 0.0 }).max(1.0);
            let format = label_format(14.0, 20.0);
            let metrics = measure_styled(font, theme, label, 14.0, Some(text_width), Some(format));
            let row_height = (metrics.height.ceil() + 16.0).max(48.0);
            let enabled = id != "pause-resume" || self.phase == KrkrRuntimePhase::Running;
            rows.push(action_row(id, icon, label, selected, enabled, row_height));
            content_height += row_height;
        }
        rows.push(vertical_spacer("krkr.mobile.bottom", 8.0));
        content_height += 8.0;
        let visible = content_height.min((height - 16.0).max(0.0));
        let content = View::group("krkr.mobile.content", rows).with_layout(Layout {
            width: Some(panel_width),
            height: Some(content_height),
            stretch_children: true,
            ..Layout::default()
        });
        let scroll = View::new("krkr.mobile.scroll", Widget::Scroll)
            .with_layout(Layout {
                width: Some(panel_width),
                height: Some(visible),
                ..Layout::default()
            })
            .with_children([content]);
        elevated("krkr.mobile.panel", 20.0)
            .with_surface_alpha(self.settings.runtime_side_bar_opacity.clamp(0.72, 1.0) as f32)
            .with_layout(Layout {
                width: Some(panel_width),
                height: Some(visible),
                absolute: Some(AbsolutePosition { left, top: MARGIN }),
                ..Layout::default()
            })
            .with_children([scroll])
    }
}

fn action_row(
    id: &str,
    icon: MaterialIcon,
    label: &str,
    selected: bool,
    enabled: bool,
    height: f32,
) -> View {
    let key = format!("krkr.mobile.{id}");
    let color = if id == "exit" {
        ColorRole::Error
    } else {
        ColorRole::OnSurface
    };
    let mut children = vec![
        spacer(format!("{key}.start"), 16.0),
        icon_view(format!("{key}.icon"), icon, 20.0, color),
        spacer(format!("{key}.gap"), 12.0),
        View::new(
            format!("{key}.label"),
            Widget::Text {
                text: label.into(),
                size: 14.0,
                color,
                heading: false,
            },
        )
        .with_text_format(label_format(14.0, 20.0))
        .with_semantics_excluded()
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        }),
    ];
    if selected {
        children.push(icon_view(
            format!("{key}.check"),
            MaterialIcon::Check,
            18.0,
            color,
        ));
    }
    children.push(spacer(format!("{key}.end"), 16.0));
    let value = if !enabled {
        "游戏尚未进入可控制状态"
    } else if selected {
        "已启用"
    } else {
        "可用"
    };
    let target = View::new(
        key.clone(),
        Widget::HitTarget {
            label: label.into(),
        },
    )
    .with_layout(Layout {
        direction: Direction::Row,
        height: Some(height),
        ..Layout::default()
    })
    .with_semantic_selected(selected)
    .with_semantic_value(value)
    .with_hit_target_style(HitTargetStyle::new(color, 0.0, 0.08, 0.10, 0.10))
    .with_opacity(if enabled { 0.82 } else { 0.38 })
    .disabled(!enabled)
    .with_children(children);
    View::new(
        format!("{key}.surface"),
        Widget::Surface {
            color: ColorRole::SecondaryContainer,
            radius: 0.0,
        },
    )
    .with_surface_alpha(if selected { 0.42 } else { 0.0 })
    .with_layout(Layout {
        height: Some(height),
        ..Layout::default()
    })
    .with_children([target])
}
