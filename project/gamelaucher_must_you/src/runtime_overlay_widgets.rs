//! Flutter-aligned Material list rows and virtual control primitives for the
//! Windows runtime overlay. These helpers only compose shared rustui views.

use std::sync::Arc;

use rustui::{
    core::{
        ColorRole, CornerRadii, Direction, Layout, MaterialIcon, Size, TextFormat, View, Widget,
        model::{HitTargetStyle, TextOverflow},
    },
    flutterdesign::controls::AppSwitch,
    material::{Theme, measure_styled},
    render::CpuRenderer,
};

use crate::runtime_overlay::RuntimeOverlayIcon;

pub(crate) fn priority_dropdown_text_format() -> TextFormat {
    TextFormat {
        weight: 400.0,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

pub(crate) fn controls_section_title(key: &str, text: &str, width: f32) -> View {
    let label = View::new(
        format!("{key}.text"),
        Widget::Text {
            text: text.to_owned(),
            size: 13.0,
            color: ColorRole::OnSurface,
            heading: false,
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
    });
    View::group(
        key.to_owned(),
        [
            tile_spacer(&format!("{key}.start"), 16.0),
            label,
            tile_spacer(&format!("{key}.end"), 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(28.0),
        direction: Direction::Row,
        ..Layout::default()
    })
}

pub(crate) fn feedback_line(key: &str, message: &str, color: ColorRole, width: f32) -> View {
    let label = View::new(
        format!("{key}.text"),
        Widget::Text {
            text: message.to_owned(),
            size: 12.0,
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 400.0,
        line_height: Some(16.0 / 12.0),
        overflow: TextOverflow::Ellipsis,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        grow: 1.0,
        ..Layout::default()
    });
    View::group(
        key.to_owned(),
        [
            tile_spacer(&format!("{key}.start"), 16.0),
            label,
            tile_spacer(&format!("{key}.end"), 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        min_height: 32.0,
        direction: Direction::Row,
        ..Layout::default()
    })
}

pub(crate) fn tile_spacer(key: &str, width: f32) -> View {
    View::new(key.to_owned(), Widget::Group)
        .with_layout(Layout {
            width: Some(width),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

pub(crate) fn tile_title(key: &str, text: &str, color: ColorRole, grow: f32) -> View {
    View::new(
        key.to_owned(),
        Widget::Text {
            text: text.to_owned(),
            size: 14.0,
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        height: Some(20.0),
        grow,
        ..Layout::default()
    })
}

pub(crate) fn tile_subtitle(key: &str, text: &str, color: ColorRole) -> View {
    View::new(
        key.to_owned(),
        Widget::Text {
            text: text.to_owned(),
            size: 13.0,
            color,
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
    })
}

pub(crate) fn list_tile_icon(key: &str, icon: MaterialIcon, color: ColorRole) -> View {
    View::new(
        key.to_owned(),
        Widget::Icon {
            icon,
            size: 24.0,
            color,
        },
    )
    .with_semantics_excluded()
}

pub(crate) fn list_tile_labels(
    key: &str,
    title: &str,
    title_color: ColorRole,
    subtitle: Option<(&str, ColorRole)>,
) -> View {
    let mut children = vec![tile_title(&format!("{key}.title"), title, title_color, 0.0)];
    if let Some((text, color)) = subtitle {
        children.push(tile_subtitle(&format!("{key}.subtitle"), text, color));
    }
    View::group(format!("{key}.labels"), children).with_layout(Layout {
        grow: 1.0,
        gap: 0.0,
        ..Layout::default()
    })
}

pub(crate) fn compact_button_view(mut view: View) -> View {
    view.layout.height = Some(32.0);
    view.layout.min_height = 0.0;
    if let Some(visual) = view.button_visual.as_mut() {
        visual.size = Size::new(visual.size.width, 32.0);
        visual.label_size = 13.0;
    }
    if let Some(format) = view.text_format.as_mut() {
        format.font_size = Some(13.0);
        format.weight = 400.0;
        format.letter_spacing = 0.0;
    }
    view
}

pub(crate) fn compact_segment_group(mut group: View) -> View {
    for child in &mut group.children {
        *child = compact_button_view(child.clone());
    }
    group
}

pub(crate) fn runtime_icon_button(key: &str, icon: MaterialIcon, enabled: bool) -> View {
    let color = if enabled {
        ColorRole::OnSurfaceVariant
    } else {
        ColorRole::Disabled
    };
    View::new(
        key.to_owned(),
        Widget::HitTarget {
            label: "刷新".into(),
        },
    )
    .with_layout(Layout {
        width: Some(32.0),
        height: Some(32.0),
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurfaceVariant,
        16.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(!enabled)
    .with_children([View::new(
        format!("{key}.icon"),
        Widget::Icon {
            icon,
            size: 24.0,
            color,
        },
    )
    .with_semantics_excluded()])
}

pub(crate) fn media_loading_indicator(key: &str) -> View {
    View::new(
        key.to_owned(),
        Widget::ProgressBar {
            label: "正在读取媒体状态".into(),
            value: None,
            track: ColorRole::SecondaryContainer,
            thickness: 2.0,
        },
    )
    .with_layout(Layout {
        width: Some(20.0),
        height: Some(4.0),
        ..Layout::default()
    })
    .with_semantics_excluded()
}

pub(crate) fn runtime_switch_tile(
    key: &str,
    icon: MaterialIcon,
    title: &str,
    subtitle: Option<&str>,
    checked: bool,
    width: f32,
    disabled: bool,
) -> View {
    let row_height = if subtitle.is_some() { 46.0 } else { 32.0 };
    let title_color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurface
    };
    let subtitle_color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurfaceVariant
    };
    let labels = list_tile_labels(
        key,
        title,
        title_color,
        subtitle.map(|text| (text, subtitle_color)),
    );
    let mut switch = AppSwitch::new(title, checked);
    switch.disabled = disabled;
    let mut control = switch.view(format!("{key}.control"));
    control.layout.width = Some(52.0);
    control.layout.height = Some(32.0);
    control.input_excluded = true;
    control.semantics_excluded = true;
    let icon_color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurfaceVariant
    };
    let mut row = View::new(
        format!("{key}.switch"),
        Widget::HitTarget {
            label: title.to_owned(),
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(row_height),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurface,
        0.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(disabled)
    .with_children([
        tile_spacer(&format!("{key}.start"), 10.0),
        list_tile_icon(&format!("{key}.icon"), icon, icon_color),
        tile_spacer(&format!("{key}.icon-gap"), 10.0),
        labels,
        tile_spacer(&format!("{key}.trailing-gap"), 10.0),
        control,
        tile_spacer(&format!("{key}.end"), 10.0),
    ]);
    row.semantic_role = Some(rustui::core::Role::Button);
    row
}

pub(crate) fn graphics_pipeline_evidence_tile(
    state: &crate::graphics_pipeline::GraphicsPipelineState,
    width: f32,
) -> View {
    let verified = state.output_verified();
    let icon = if verified {
        MaterialIcon::VerifiedOutlined
    } else {
        MaterialIcon::QueryStatsOutlined
    };
    let icon_color = if verified {
        ColorRole::Primary
    } else {
        ColorRole::OnSurfaceVariant
    };
    let subtitle = format!(
        "{} / {}\n捕获 {} ({:.1} FPS) · 实帧 {} · 合成帧 {} · {:.1} FPS · 像素变化 {}\n像素 {} → {}",
        state.upscale_algorithm,
        state.frame_interpolation_algorithm,
        state.captured_frames,
        state.capture_fps,
        state.actual_presented_frames,
        state.synthetic_presented_frames,
        state.present_fps,
        state.pixel_change_count,
        state.source_checksum_hex(),
        state.output_checksum_hex(),
    );
    let top_pad = View::new("windows-overlay-graphics-evidence.pad-top", Widget::Group)
        .with_layout(Layout {
            height: Some(4.0),
            ..Layout::default()
        })
        .with_semantics_excluded();
    let bottom_pad = View::new(
        "windows-overlay-graphics-evidence.pad-bottom",
        Widget::Group,
    )
    .with_layout(Layout {
        height: Some(4.0),
        ..Layout::default()
    })
    .with_semantics_excluded();
    let subtitle_view = View::new(
        "windows-overlay-graphics-evidence.subtitle",
        Widget::Text {
            text: subtitle,
            size: 13.0,
            color: ColorRole::OnSurfaceVariant,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 400.0,
        line_height: Some(18.0 / 13.0),
        overflow: TextOverflow::Wrap,
        platform_even_leading: true,
        ..TextFormat::default()
    });
    let labels = View::group(
        "windows-overlay-graphics-evidence.labels",
        [
            top_pad,
            tile_title(
                "windows-overlay-graphics-evidence.title",
                state.evidence_title(),
                ColorRole::OnSurface,
                0.0,
            ),
            subtitle_view,
            bottom_pad,
        ],
    )
    .with_layout(Layout {
        grow: 1.0,
        gap: 0.0,
        ..Layout::default()
    });
    View::group(
        "windows-overlay-graphics-evidence",
        [
            tile_spacer("windows-overlay-graphics-evidence.start", 10.0),
            list_tile_icon("windows-overlay-graphics-evidence.icon", icon, icon_color),
            tile_spacer("windows-overlay-graphics-evidence.gap", 10.0),
            labels,
            tile_spacer("windows-overlay-graphics-evidence.end", 10.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        min_height: 82.0,
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

pub(crate) fn hud_opacity_tile(slider: &View, width: f32) -> View {
    let title = tile_title(
        "windows-overlay-hud-opacity-label",
        "HUD 透明度",
        ColorRole::OnSurface,
        0.0,
    );
    let labels = View::group(
        "windows-overlay-hud-opacity.labels",
        [title, slider.clone()],
    )
    .with_layout(Layout {
        grow: 1.0,
        gap: 0.0,
        ..Layout::default()
    });
    View::group(
        "windows-overlay-hud-opacity-row",
        [
            tile_spacer("windows-overlay-hud-opacity-start", 10.0),
            list_tile_icon(
                "windows-overlay-hud-opacity-icon",
                MaterialIcon::Opacity,
                ColorRole::OnSurfaceVariant,
            ),
            tile_spacer("windows-overlay-hud-opacity-icon-gap", 10.0),
            labels,
            tile_spacer("windows-overlay-hud-opacity-end", 10.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(60.0),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

pub(crate) fn priority_tile_body(key: &str, title: &str, subtitle: &str, width: f32) -> View {
    let labels = list_tile_labels(
        key,
        title,
        ColorRole::OnSurface,
        Some((subtitle, ColorRole::OnSurfaceVariant)),
    );
    View::group(
        key,
        [
            tile_spacer(&format!("{key}.start"), 10.0),
            list_tile_icon(
                &format!("{key}.icon"),
                MaterialIcon::Speed,
                ColorRole::OnSurfaceVariant,
            ),
            tile_spacer(&format!("{key}.icon-gap"), 10.0),
            labels,
            tile_spacer(&format!("{key}.trailing-gap"), 10.0),
            list_tile_icon(
                &format!("{key}.arrow"),
                MaterialIcon::ArrowDropDown,
                ColorRole::OnSurfaceVariant,
            ),
            tile_spacer(&format!("{key}.end"), 10.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(46.0),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

pub(crate) fn action_tile(
    key: &str,
    icon: MaterialIcon,
    label: &str,
    width: f32,
    disabled: bool,
) -> View {
    let title_color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurface
    };
    let icon_color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurfaceVariant
    };
    let mut row = View::new(
        key.to_owned(),
        Widget::HitTarget {
            label: label.to_owned(),
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(32.0),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurface,
        0.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(disabled)
    .with_children([
        tile_spacer(&format!("{key}.start"), 10.0),
        list_tile_icon(&format!("{key}.icon"), icon, icon_color),
        tile_spacer(&format!("{key}.icon-gap"), 10.0),
        tile_title(&format!("{key}.label"), label, title_color, 1.0),
        tile_spacer(&format!("{key}.trailing-gap"), 10.0),
        list_tile_icon(
            &format!("{key}.trailing"),
            MaterialIcon::ChevronRight,
            icon_color,
        ),
        tile_spacer(&format!("{key}.end"), 10.0),
    ]);
    row.semantic_role = Some(rustui::core::Role::Button);
    row
}

pub(crate) fn media_tile(
    key: &str,
    icon: MaterialIcon,
    title: &str,
    subtitle: &str,
    trailing: View,
    width: f32,
) -> View {
    View::group(
        key,
        [
            tile_spacer(&format!("{key}.start"), 10.0),
            list_tile_icon(&format!("{key}.icon"), icon, ColorRole::OnSurfaceVariant),
            tile_spacer(&format!("{key}.icon-gap"), 10.0),
            list_tile_labels(
                key,
                title,
                ColorRole::OnSurface,
                Some((subtitle, ColorRole::OnSurfaceVariant)),
            ),
            tile_spacer(&format!("{key}.trailing-gap"), 10.0),
            trailing,
            tile_spacer(&format!("{key}.end"), 10.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(46.0),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

pub(crate) fn media_action_tile(
    key: &str,
    icon: MaterialIcon,
    title: &str,
    subtitle: &str,
    width: f32,
    disabled: bool,
) -> View {
    let title_color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurface
    };
    let icon_color = if disabled {
        ColorRole::Disabled
    } else {
        ColorRole::OnSurfaceVariant
    };
    let mut row = View::new(
        key.to_owned(),
        Widget::HitTarget {
            label: title.to_owned(),
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(46.0),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
    .with_hit_target_style(HitTargetStyle::new(
        ColorRole::OnSurface,
        0.0,
        0.08,
        0.10,
        0.10,
    ))
    .disabled(disabled)
    .with_children([
        tile_spacer(&format!("{key}.start"), 10.0),
        list_tile_icon(&format!("{key}.icon"), icon, icon_color),
        tile_spacer(&format!("{key}.icon-gap"), 10.0),
        list_tile_labels(key, title, title_color, Some((subtitle, icon_color))),
        tile_spacer(&format!("{key}.trailing-gap"), 10.0),
        if disabled {
            media_loading_indicator(&format!("{key}.trailing"))
        } else {
            list_tile_icon(
                &format!("{key}.trailing"),
                MaterialIcon::ChevronRight,
                icon_color,
            )
        },
        tile_spacer(&format!("{key}.end"), 10.0),
    ]);
    row.semantic_role = Some(rustui::core::Role::Button);
    row
}

pub(crate) fn media_slider_row(key: &str, mut slider: View, width: f32) -> View {
    slider.layout.width = None;
    slider.layout.grow = 1.0;
    View::group(
        key,
        [
            tile_spacer(&format!("{key}-start"), 56.0),
            slider,
            tile_spacer(&format!("{key}-end"), 16.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

pub(crate) fn virtual_wrap(key: &str, items: Vec<(View, f32, f32)>, width: f32) -> Option<View> {
    if items.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    let mut current: Vec<(View, f32)> = Vec::new();
    let mut current_width = 0.0;
    let mut current_height = 0.0_f32;
    for (item, item_width, item_height) in items {
        let spacing = if current.is_empty() { 0.0 } else { 8.0 };
        if !current.is_empty() && current_width + spacing + item_width > width + 0.01 {
            rows.push(centered_row(
                &format!("{key}-row-{}", rows.len()),
                std::mem::take(&mut current),
                current_height,
                width,
            ));
            current_width = 0.0;
            current_height = 0.0;
        }
        current_width += if current.is_empty() { 0.0 } else { 8.0 } + item_width;
        current_height = current_height.max(item_height);
        current.push((item, item_width));
    }
    if !current.is_empty() {
        rows.push(centered_row(
            &format!("{key}-row-{}", rows.len()),
            current,
            current_height,
            width,
        ));
    }
    Some(View::group(key, rows).with_layout(Layout {
        width: Some(width),
        gap: 8.0,
        ..Layout::default()
    }))
}

pub(crate) fn virtual_corners(radius: f32) -> CornerRadii {
    CornerRadii {
        top_left: radius,
        top_right: radius,
        bottom_right: radius,
        bottom_left: radius,
    }
}

pub(crate) fn virtual_button_surface(
    key_name: String,
    label: String,
    size: f32,
    corner_radius_ratio: f32,
    background: ColorRole,
    enabled: bool,
    content: Vec<View>,
) -> View {
    let radius = (size * corner_radius_ratio.clamp(0.0, 1.0) * 0.5).max(0.0);
    let mut children = vec![
        View::new(format!("{key_name}.start"), Widget::Group).with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        }),
    ];
    children.extend(content);
    children.push(
        View::new(format!("{key_name}.end"), Widget::Group).with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        }),
    );
    let target = View::new(key_name.clone(), Widget::HitTarget { label })
        .with_layout(Layout {
            width: Some(size),
            height: Some(size),
            direction: Direction::Row,
            gap: 0.0,
            ..Layout::default()
        })
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::Primary,
            radius,
            0.08,
            0.10,
            0.10,
        ))
        .disabled(!enabled)
        .with_children(children);
    let surface = View::new(
        format!("{key_name}.surface"),
        Widget::Surface {
            color: background,
            radius,
        },
    )
    .with_layout(Layout {
        width: Some(size),
        height: Some(size),
        ..Layout::default()
    })
    .with_clip_radii(virtual_corners(radius))
    .with_children([target]);
    let mut frame = View::group(format!("{key_name}-frame"), [surface]);
    frame.semantic_role = Some(rustui::core::Role::Button);
    if !enabled {
        frame = frame.with_opacity(0.45);
    }
    frame
}

pub(crate) fn virtual_key_button(
    slot: &str,
    label: &str,
    keys: &[i32],
    size: f32,
    corner_radius_ratio: f32,
) -> View {
    let codes = keys
        .iter()
        .map(|key| format!("{key:X}"))
        .collect::<Vec<_>>()
        .join("-");
    let key_name = format!("windows-overlay-key-{codes}/{slot}");
    let text = View::new(
        format!("{key_name}.label"),
        Widget::Text {
            text: label.to_owned(),
            size: 12.0,
            color: ColorRole::OnSurface,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 400.0,
        line_height: Some(16.0 / 12.0),
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        max_width: Some((size - 8.0).max(1.0)),
        height: Some(16.0),
        ..Layout::default()
    });
    virtual_button_surface(
        key_name,
        label.to_owned(),
        size,
        corner_radius_ratio,
        ColorRole::PrimaryContainer,
        true,
        vec![text],
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn virtual_action_button(
    slot: &str,
    label: &str,
    icon_id: Option<&str>,
    keys: &[i32],
    size: f32,
    corner_radius_ratio: f32,
    enabled: bool,
    running: bool,
    macro_present: bool,
) -> View {
    let codes = keys
        .iter()
        .map(|key| format!("{key:X}"))
        .collect::<Vec<_>>()
        .join("-");
    let key_name = format!("windows-overlay-key-{codes}/{slot}");
    let background = if running {
        ColorRole::TertiaryContainer
    } else {
        ColorRole::PrimaryContainer
    };
    let content = if running {
        vec![media_loading_indicator(&format!("{key_name}.progress"))]
    } else {
        let fallback = if macro_present {
            MaterialIcon::PlaylistPlayRounded
        } else {
            MaterialIcon::RadioButtonChecked
        };
        let icon = crate::virtual_control_icons::lookup(icon_id)
            .map_or(fallback, |(_, icon)| icon);
        let icon = View::new(
            format!("{key_name}.icon"),
            Widget::Icon {
                icon,
                size: 18.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_semantics_excluded();
        let label_width = size.max(1.0);
        let text = View::new(
            format!("{key_name}.label"),
            Widget::Text {
                text: label.to_owned(),
                size: 12.0,
                color: ColorRole::OnSurface,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 400.0,
            line_height: Some(16.0 / 12.0),
            overflow: TextOverflow::Ellipsis,
            platform_even_leading: true,
            ..TextFormat::default()
        })
        .with_layout(Layout {
            max_width: Some(label_width),
            height: Some(16.0),
            ..Layout::default()
        });
        let text = centered(&format!("{key_name}.label-center"), text, label_width);
        vec![
            View::group(format!("{key_name}.content"), [icon, text]).with_layout(Layout {
                width: Some(label_width),
                gap: 0.0,
                ..Layout::default()
            }),
        ]
    };
    virtual_button_surface(
        key_name,
        format!(
            "{label}，{}",
            if macro_present {
                "一键宏"
            } else {
                "虚拟按键"
            }
        ),
        size,
        corner_radius_ratio,
        background,
        enabled,
        content,
    )
}

pub(crate) fn centered_row(
    key: &str,
    children: Vec<(View, f32)>,
    row_height: f32,
    width: f32,
) -> View {
    let slots = children
        .into_iter()
        .map(|(child, child_width)| {
            let child_key = format!("{}-slot", child.key);
            View::group(child_key, [child]).with_layout(Layout {
                width: Some(child_width),
                height: Some(row_height),
                gap: 0.0,
                ..Layout::default()
            })
        })
        .collect::<Vec<_>>();
    let content = View::group(format!("{key}-items"), slots).with_layout(Layout {
        direction: Direction::Row,
        gap: 8.0,
        ..Layout::default()
    });
    View::group(
        key,
        [
            View::new(format!("{key}-leading"), Widget::Group).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            content,
            View::new(format!("{key}-trailing"), Widget::Group).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

pub(crate) fn padded_text(
    _theme: &Theme,
    _font: &mut CpuRenderer,
    key: &str,
    text: &str,
    size: f32,
    weight: f32,
    width: f32,
) -> View {
    View::new(
        key.to_owned(),
        Widget::Text {
            text: text.to_owned(),
            size,
            color: ColorRole::OnSurface,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight,
        overflow: TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_layout(Layout {
        width: Some(width),
        height: Some(32.0),
        padding: 8.0,
        ..Layout::default()
    })
}

pub(crate) fn centered(key: &str, child: View, width: f32) -> View {
    View::group(
        key,
        [
            View::new(format!("{key}-leading"), Widget::Group).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            child,
            View::new(format!("{key}-trailing"), Widget::Group).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        ..Layout::default()
    })
}

pub(crate) fn game_icon_view(key: &str, icon: Option<&RuntimeOverlayIcon>, size: f32) -> View {
    let Some(icon) = icon else {
        return View::new(
            key.to_owned(),
            Widget::Icon {
                icon: MaterialIcon::AppsRounded,
                size,
                color: ColorRole::OnSurface,
            },
        );
    };
    let radius = size * 0.26;
    View::new(
        key.to_owned(),
        Widget::RasterImage {
            width: icon.width,
            height: icon.height,
            rgba: Arc::clone(&icon.rgba),
        },
    )
    .with_clip_radii(CornerRadii {
        top_left: radius,
        top_right: radius,
        bottom_right: radius,
        bottom_left: radius,
    })
    .with_layout(Layout {
        width: Some(size),
        height: Some(size),
        ..Layout::default()
    })
}

pub(crate) fn install_fab_game_icon(
    view: &mut View,
    action_key: &str,
    icon: &RuntimeOverlayIcon,
    size: f32,
) {
    let key = view.key.as_str().to_owned();
    if key == action_key {
        let icon_key = format!("{action_key}.icon");
        let edge_width = ((56.0 - size) * 0.5).max(0.0);
        for child in &mut view.children {
            match child.key.as_str() {
                value
                    if value == format!("{action_key}.start")
                        || value == format!("{action_key}.end") =>
                {
                    child.layout.width = Some(edge_width);
                }
                value if value == icon_key => {
                    child.widget = Widget::RasterImage {
                        width: icon.width,
                        height: icon.height,
                        rgba: Arc::clone(&icon.rgba),
                    };
                    child.text_format = None;
                    child.layout.width = Some(size);
                    child.layout.height = Some(size);
                    let radius = size * 0.26;
                    child.clip_radii = Some(CornerRadii {
                        top_left: radius,
                        top_right: radius,
                        bottom_right: radius,
                        bottom_left: radius,
                    });
                }
                _ => {}
            }
        }
        return;
    }
    for child in &mut view.children {
        install_fab_game_icon(child, action_key, icon, size);
    }
}

pub(crate) fn spacer(key: &str, width: f32) -> View {
    View::new(key.to_owned(), Widget::Group).with_layout(Layout {
        width: Some(width),
        ..Layout::default()
    })
}

pub(crate) fn measure_panel_title(
    font: &mut CpuRenderer,
    theme: &Theme,
    text: &str,
    size: f32,
    width: f32,
) -> Size {
    measure_styled(
        font,
        theme,
        text,
        size,
        Some(width),
        Some(TextFormat {
            overflow: TextOverflow::Ellipsis,
            platform_even_leading: true,
            ..TextFormat::default()
        }),
    )
}
