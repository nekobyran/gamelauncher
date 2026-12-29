//! Flutter AiWorkbenchPage column metrics and horizontal prompt controls.
use super::*;
use crate::game_launcher_layout::{HorizontalDrag, centered_row, vertical_spacer};
use rustui::{
    core::{
        Bounds, CornerRadii, Input, Size, Snapshot, TextFormat, TextOverflow, model::HitTargetStyle,
    },
    flutterdesign::feedback::{AppScrollZone, AppScrollZoneButtons},
    material::measure_styled,
};

pub(super) struct QuickActions {
    zone: AppScrollZone,
    bounds: Bounds,
    drag: HorizontalDrag,
}

impl QuickActions {
    pub(super) fn new() -> Self {
        let mut zone = AppScrollZone::new([]);
        zone.label = "快捷任务".to_owned();
        zone.buttons = AppScrollZoneButtons::None;
        Self {
            zone,
            bounds: Bounds::default(),
            drag: HorizontalDrag::default(),
        }
    }
    pub(super) fn snapshot(&mut self, snapshot: &Snapshot) {
        self.bounds = snapshot
            .nodes
            .iter()
            .find(|n| n.key == "ai-quick-actions.viewport")
            .map(|n| n.bounds.intersection(n.clip))
            .unwrap_or_default();
    }
    pub(super) fn view(
        &mut self,
        width: f32,
        enabled: bool,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let h = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
        let size = Size::new(width, h);
        self.zone.children = [
            (
                "ai-prompt-virtual-controls",
                "一键添加键位",
                MaterialIcon::GamepadOutlined,
            ),
            (
                "ai-prompt-translation",
                "翻译游戏文本",
                MaterialIcon::TranslateOutlined,
            ),
            ("ai-prompt-save", "保存 AI 工程", MaterialIcon::SaveOutlined),
        ]
        .into_iter()
        .map(|(key, label, icon)| {
            let text_size = if DESKTOP_LAYOUT { 13.0 } else { 14.0 };
            let chip_height = if DESKTOP_LAYOUT { 32.0 } else { 38.0 };
            let label_style = TextFormat {
                font_size: Some(text_size),
                weight: if DESKTOP_LAYOUT { 400.0 } else { 500.0 },
                line_height: Some(if DESKTOP_LAYOUT {
                    18.0 / 13.0
                } else {
                    20.0 / 14.0
                }),
                letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.1 },
                platform_even_leading: true,
                ..Default::default()
            };
            let natural =
                measure_styled(font, theme, label, text_size, None, Some(label_style)).width;
            let w = natural + if DESKTOP_LAYOUT { 52.0 } else { 54.0 };
            let color = ColorRole::OnSurface;
            // The disabled hit target already applies Material's foreground
            // alpha to its children. Use the themed foreground only once.
            let avatar = View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon,
                    size: 18.0,
                    color: if enabled {
                        ColorRole::Primary
                    } else {
                        color
                    },
                },
            )
            .with_layout(Layout {
                width: Some(18.0),
                height: Some(18.0),
                ..Default::default()
            })
            .with_semantics_excluded();
            let caption = text(&format!("{key}.label"), label, text_size, color, false)
                .with_text_format(label_style)
                .with_semantics_excluded();
            let mut chip = View::new(
                format!("{key}.surface"),
                Widget::Surface {
                    color: ColorRole::Surface,
                    radius: 8.0,
                },
            )
            .with_surface_border(
                match (DESKTOP_LAYOUT, enabled) {
                    (true, false) => ColorRole::OnSurface,
                    (false, true) => ColorRole::Outline,
                    _ => ColorRole::OutlineVariant,
                },
                1.0,
                if DESKTOP_LAYOUT && !enabled {
                    31.0 / 255.0
                } else {
                    1.0
                },
            )
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(w),
                height: Some(chip_height),
                ..Default::default()
            })
            .with_children([
                crate::game_launcher_layout::spacer(
                    format!("{key}.start"),
                    if DESKTOP_LAYOUT { 9.0 } else { 10.0 },
                ),
                avatar,
                // The 18dp icon sits in a 20dp avatar slot before label padding.
                crate::game_launcher_layout::spacer(
                    format!("{key}.gap"),
                    if DESKTOP_LAYOUT { 8.0 } else { 9.0 },
                ),
                caption,
            ]);
            if DESKTOP_LAYOUT {
                let outline = crate::game_launcher_layout::chip_ink_outline(&chip);
                chip.children.push(outline);
            }
            let action = View::new(
                key,
                Widget::HitTarget {
                    label: label.into(),
                },
            )
            .with_hit_target_style(HitTargetStyle::new(
                ColorRole::OnSurface,
                8.0,
                0.08,
                0.10,
                0.10,
            ))
            .with_layout(Layout {
                width: Some(w),
                height: Some(h),
                ..Default::default()
            })
            .with_children([
                vertical_spacer(format!("{key}.top"), (h - chip_height) * 0.5),
                chip,
            ])
            .disabled(!enabled);
            (action, Size::new(w, h))
        })
        .collect();
        self.zone
            .view("ai-quick-actions", size)
            .with_hard_clip_rect()
    }
}

impl AiWorkbenchUi {
    pub fn intercept_input(&mut self, input: &Input) -> crate::settings_ui::SettingsCategoryInput {
        if self.config_dialog.is_some() {
            self.quick.drag = HorizontalDrag::default();
            return crate::settings_ui::SettingsCategoryInput::Pass;
        }
        let quick = &mut self.quick;
        quick.drag.intercept(input, quick.bounds, &mut quick.zone)
    }
}

fn caption(
    key: &str,
    label: &str,
    width: f32,
    size: f32,
    h: f32,
    weight: f32,
    tracking: f32,
    color: ColorRole,
) -> View {
    text(key, label, size, color, false)
        .with_text_format(TextFormat {
            line_height: Some(h / size),
            letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { tracking },
            weight,
            platform_even_leading: true,
            overflow: TextOverflow::Ellipsis,
            ..Default::default()
        })
        .with_layout(Layout {
            width: Some(width),
            height: Some(h),
            ..Layout::default()
        })
}

pub(super) fn section_title(key: &str, label: &str, width: f32) -> View {
    let (size, h) = if DESKTOP_LAYOUT {
        (13.0, 18.0)
    } else {
        (14.0, 20.0)
    };
    let weight = if DESKTOP_LAYOUT { 600.0 } else { 500.0 };
    caption(key, label, width, size, h, weight, 0.1, ColorRole::OnSurface)
}

pub(super) fn tool_list(width: f32) -> View {
    let mut rows = Vec::new();
    for (name, label, icon) in [
        (
            "inspect_game_project",
            "检查工程",
            MaterialIcon::FolderOpenOutlined,
        ),
        (
            "stage_virtual_controls",
            "生成键位",
            MaterialIcon::GamepadOutlined,
        ),
        (
            "stage_translation",
            "写入翻译",
            MaterialIcon::TranslateOutlined,
        ),
        ("save_game_project", "保存工程", MaterialIcon::SaveOutlined),
    ] {
        let key = format!("ai-tool-{name}");
        let (start, h, sz, lh) = if DESKTOP_LAYOUT {
            (30.0, 44.0, 13.0, 19.0)
        } else {
            (40.0, 64.0, 13.0, 20.0)
        };
        let w = (width - start).max(1.0);
        let leading = View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon,
                size: 21.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(21.0),
            height: Some(21.0),
            ..Layout::default()
        })
        .with_semantics_excluded();
        let labels = View::group(
            format!("{key}.labels"),
            [
                caption(
                    &format!("{key}.title"),
                    label,
                    w,
                    sz,
                    lh,
                    400.0,
                    0.5,
                    ColorRole::OnSurface,
                ),
                caption(
                    &format!("{key}.detail"),
                    name,
                    w,
                    12.0,
                    17.0,
                    400.0,
                    0.25,
                    ColorRole::OnSurfaceVariant,
                ),
            ],
        )
        .with_layout(Layout {
            width: Some(w),
            gap: if DESKTOP_LAYOUT { 0.0 } else { 2.6 },
            ..Layout::default()
        });
        rows.push(View::group(key, [leading, labels]).with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            height: Some(h),
            gap: start - 21.0,
            ..Layout::default()
        }));
    }
    View::group("ai-tool-catalog", rows).with_layout(Layout {
        width: Some(width),
        gap: 0.0,
        ..Layout::default()
    })
}

pub(super) fn send_button(enabled: bool, height: f32) -> View {
    let size = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
    let diameter = if DESKTOP_LAYOUT { 32.0 } else { 40.0 };
    let inset = (size - diameter) * 0.5;
    let mut button = MaterialIconButton::new("ai-send", "发送任务", MaterialIcon::ArrowUpward)
        .disabled(!enabled)
        .page_action();
    button = button.with_hit_target_style(HitTargetStyle::new(
        ColorRole::Primary,
        size / 2.0,
        0.08,
        0.10,
        0.10,
    ));
    if let Some(icon) = button.children.first_mut()
        && let Widget::Icon { color, .. } = &mut icon.widget
    {
        *color = if enabled {
            ColorRole::OnPrimary
        } else if DESKTOP_LAYOUT {
            ColorRole::OnSurface
        } else {
            ColorRole::Disabled
        };
    }
    let circle = View::new(
        "ai-send-surface",
        Widget::Surface {
            radius: diameter / 2.0,
            color: if enabled {
                ColorRole::Primary
            } else {
                ColorRole::OnSurface
            },
        },
    )
    .with_surface_alpha(if enabled { 1.0 } else { 0.12 })
    .with_layout(Layout {
        width: Some(diameter),
        height: Some(diameter),
        absolute: Some(rustui::core::AbsolutePosition {
            left: inset,
            top: inset,
        }),
        ..Layout::default()
    })
    .with_input_excluded()
    .with_semantics_excluded();
    button.children.insert(0, circle);
    View::group(
        "ai-workbench-send",
        [
            vertical_spacer("ai-send-top", (height - size).max(0.0)),
            button,
        ],
    )
    .with_layout(Layout {
        width: Some(size),
        height: Some(height),
        gap: 0.0,
        ..Layout::default()
    })
}

pub(super) fn composer(
    quick: &mut QuickActions,
    prompt: &str,
    width: f32,
    enabled: bool,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let inside = (width - 32.0).max(1.0);
    let w = (inside - 10.0 - if DESKTOP_LAYOUT { 32.0 } else { 48.0 }).max(1.0);
    let hint = "告诉 AI 要为当前游戏添加什么能力…";
    let (size, line, extra, margin) = if DESKTOP_LAYOUT {
        (14.0, 20.0, 12.0, 28.0)
    } else {
        (16.0, 24.0, 32.0, 32.0)
    };
    let format = TextFormat {
        font_size: Some(size),
        line_height: Some(line / size),
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.5 },
        platform_even_leading: true,
        ..Default::default()
    };
    let sample = if prompt.is_empty() { hint } else { prompt };
    let m = measure_styled(
        font,
        theme,
        sample,
        size,
        Some((w - margin).max(1.0)),
        Some(format),
    );
    let scaled_line = theme.text_dp(line).round().max(1.0);
    // The fallback font can increase the measured height of a mixed-script
    // line. Keep that extra leading once instead of adding it to every run.
    let h = if DESKTOP_LAYOUT {
        (m.height / scaled_line).round().clamp(1.0, 5.0) * scaled_line
    } else {
        m.height.clamp(scaled_line, 5.0 * scaled_line)
    } + extra;
    let field = View::new(
        "ai-prompt",
        Widget::Input {
            label: String::new(),
            value: prompt.into(),
            hint: hint.into(),
            multiline: true,
        },
    )
    .with_text_format(format)
    .with_filled_input(CornerRadii {
        top_left: 4.0,
        top_right: 4.0,
        bottom_left: 4.0,
        bottom_right: 4.0,
    })
    .with_surface_color(theme.color(ColorRole::SurfaceContainerHighest).to_rgba8())
    .with_surface_border(
        if enabled {
            ColorRole::Outline
        } else {
            ColorRole::OnSurface
        },
        1.0,
        if enabled { 1.0 } else { 0.38 },
    )
    .with_layout(Layout {
        width: Some(w),
        height: Some(h),
        ..Layout::default()
    })
    .disabled(!enabled);
    let prompt = View::group("ai-workbench-prompt", [field]).with_layout(Layout {
        width: Some(w),
        height: Some(h),
        ..Layout::default()
    });
    let row = View::group("ai-input-row", [prompt, send_button(enabled, h)]).with_layout(Layout {
        direction: Direction::Row,
        width: Some(inside),
        height: Some(h),
        gap: 10.0,
        ..Layout::default()
    });
    let actions = quick.view(inside, enabled, theme, font);
    let composer_height = 12.0 + actions.layout.height.unwrap_or_default() + 10.0 + h + 16.0;
    let body = View::group(
        "ai-compose-content",
        [
            vertical_spacer("ai-compose-top", 12.0),
            actions,
            vertical_spacer("ai-compose-gap", 10.0),
            row,
            vertical_spacer("ai-compose-bottom", 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(inside),
        gap: 0.0,
        ..Layout::default()
    });
    View::new(
        "ai-prompt-section",
        Widget::Surface {
            color: ColorRole::SurfaceContainer,
            radius: 0.0,
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(composer_height),
        gap: 0.0,
        ..Layout::default()
    })
    .with_children([centered_row("ai-compose-center", body, width)])
}

pub(super) fn status(
    message: &str,
    error: bool,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let (start, end, gap, close_width, size, line, vertical) = if DESKTOP_LAYOUT {
        (10.0, 10.0, 6.0, 32.0, 14.0, 20.0, 4.0)
    } else {
        (16.0, 24.0, 16.0, 48.0, 16.0, 24.0, 8.0)
    };
    let inner = (width - start - end - gap * 2.0 - 24.0 - close_width).max(1.0);
    let format = TextFormat {
        weight: 400.0,
        line_height: Some(line / size),
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.5 },
        platform_even_leading: true,
        ..Default::default()
    };
    let measured = measure_styled(font, theme, message, size, Some(inner), Some(format));
    let row_height =
        (measured.height + 2.0 * vertical).max(if DESKTOP_LAYOUT { 32.0 } else { 56.0 });
    let icon = View::new(
        "ai-workbench-status-icon",
        Widget::Icon {
            icon: if error {
                MaterialIcon::ErrorOutline
            } else {
                MaterialIcon::InfoOutline
            },
            size: 24.0,
            color: ColorRole::OnSurfaceVariant,
        },
    )
    .with_layout(Layout {
        width: Some(24.0),
        height: Some(24.0),
        ..Default::default()
    })
    .with_semantics_excluded();
    let label = text(
        "ai-workbench-status-text",
        message,
        size,
        ColorRole::OnSurface,
        false,
    )
    .with_text_format(format)
    .with_layout(Layout {
        width: Some(inner),
        height: Some(measured.height),
        ..Default::default()
    });
    let close =
        MaterialIconButton::new("ai-dismiss-status", "关闭状态", MaterialIcon::Close).page_action();
    let status = View::new(
        "ai-workbench-status",
        Widget::Surface {
            color: if error {
                ColorRole::ErrorContainer
            } else {
                ColorRole::SecondaryContainer
            },
            radius: 0.0,
        },
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(row_height),
        ..Default::default()
    })
    .with_children([
        crate::game_launcher_layout::spacer("ai-workbench-status-start", start),
        icon,
        crate::game_launcher_layout::spacer("ai-workbench-status-leading", gap),
        label,
        crate::game_launcher_layout::spacer("ai-workbench-status-trailing", gap),
        close,
    ]);
    View::new("ai-workbench-message", Widget::Scroll)
        .with_layout(Layout {
            width: Some(width),
            height: Some(row_height.min(if DESKTOP_LAYOUT { 112.0 } else { 104.0 })),
            ..Default::default()
        })
        .with_children([status])
}
