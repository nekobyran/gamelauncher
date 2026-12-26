use super::*;
use rustui::{
    core::{ColorRole, Direction, Layout, TextFormat, View, Widget, model::HitTargetStyle},
    flutterdesign::{
        consistent_size::AppConsistentSize,
        settings::settings_info_row,
        settings_tiles::{AppSettingsButtonGroup, AppSettingsTile},
    },
    material::Theme,
    render::{CpuRenderer, Rect, Size as DrawSize, TextStyle},
};

pub(super) fn text(key: &str, value: &str, size: f32, color: ColorRole, heading: bool) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size,
            color,
            heading,
        },
    )
}

pub(super) fn supporting(key: &str, value: &str) -> View {
    View::new(
        key,
        Widget::Text {
            text: value.into(),
            size: 12.0,
            color: ColorRole::OnSurfaceVariant,
            heading: false,
        },
    )
}

pub(super) fn input(key: &str, label: &str, value: &str, hint: &str, multiline: bool) -> View {
    View::new(
        key,
        Widget::Input {
            label: label.into(),
            value: value.into(),
            hint: hint.into(),
            multiline,
        },
    )
    .with_layout(Layout {
        width: Some(440.0),
        height: Some(if multiline { 104.0 } else { 56.0 }),
        ..Layout::default()
    })
}

pub(super) fn editable_row(
    field: &str,
    title: &str,
    value: &str,
    placeholder: &str,
    multiline: bool,
    enabled: bool,
) -> View {
    let key = format!("pc.field.{field}");
    View::group(
        format!("pc.editable.{field}"),
        [
            text(
                &format!("pc.editable.{field}.title"),
                title,
                14.0,
                ColorRole::OnSurface,
                false,
            ),
            View::new(
                key,
                Widget::Input {
                    label: title.into(),
                    value: value.into(),
                    hint: placeholder.into(),
                    multiline,
                },
            )
            .with_layout(Layout {
                width: Some(720.0),
                height: Some(if multiline { 104.0 } else { 56.0 }),
                ..Layout::default()
            })
            .disabled(!enabled),
        ],
    )
    .with_layout(Layout {
        padding: 12.0,
        gap: 6.0,
        ..Layout::default()
    })
    .disabled(!enabled)
}

pub(super) fn unsupported_row(key: &str, title: &str, reason: &str) -> View {
    settings_info_row(
        AppConsistentSize::default(),
        key,
        title,
        Some(reason),
        Some("不可用"),
        Some(MaterialIcon::LockOutlineRounded),
    )
}

pub(super) fn wine_file_manager_row(available: bool) -> View {
    action_row(
        "pc.assets.manage",
        "管理 Wine 容器文件",
        "真实浏览、复制、移动、重命名、删除与新建目录；限制在 prefix 根内",
        MaterialIcon::FolderOpenRounded,
        available,
        "当前宿主没有可验证的 Wine 容器根目录，入口已禁用",
        false,
    )
}

pub(super) fn action_row(
    key: &str,
    title: &str,
    subtitle: &str,
    icon: MaterialIcon,
    enabled: bool,
    disabled_reason: &str,
    destructive: bool,
) -> View {
    action_row_label(
        key,
        title,
        subtitle,
        icon,
        "打开",
        enabled,
        disabled_reason,
        destructive,
    )
}

pub(super) fn action_row_label(
    key: &str,
    title: &str,
    subtitle: &str,
    icon: MaterialIcon,
    action_label: &str,
    enabled: bool,
    disabled_reason: &str,
    destructive: bool,
) -> View {
    if !enabled {
        return unsupported_row(key, title, disabled_reason);
    }
    let mut row = AppSettingsTile::new(title)
        .subtitle(subtitle)
        .icon(icon)
        .error(destructive)
        .open(key, action_label);
    let _ = row.children.pop();
    row.widget = Widget::HitTarget {
        label: title.into(),
    };
    let color = if destructive {
        ColorRole::Error
    } else {
        ColorRole::OnSurface
    };
    row.hit_target_style = Some(
        HitTargetStyle::new(color, 12.0, 0.08, 0.10, 0.10).with_keyboard_focus_only(),
    );
    row.animated_button_hover = true;
    row
}

pub(super) fn component_action_row(
    key: &str,
    title: &str,
    subtitle: &str,
    icon: MaterialIcon,
    action_label: &str,
    enabled: bool,
) -> View {
    if !enabled {
        return settings_info_row(
            AppConsistentSize::default(),
            key,
            title,
            Some(subtitle),
            Some(action_label),
            Some(icon),
        );
    }
    let mut row = AppSettingsTile::new(title)
        .subtitle(subtitle)
        .icon(icon)
        .open(key, action_label);
    let _ = row.children.pop();
    row.widget = Widget::HitTarget {
        label: title.into(),
    };
    row.hit_target_style = Some(
        HitTargetStyle::new(ColorRole::OnSurface, 12.0, 0.08, 0.10, 0.10)
            .with_keyboard_focus_only(),
    );
    row.animated_button_hover = true;
    row
}

pub(super) fn chip_choice(
    key_base: &str,
    selected: &str,
    options: &[(&str, &str)],
    font: &mut CpuRenderer,
) -> View {
    let _ = font;
    AppSettingsButtonGroup {
        tile: AppSettingsTile::new(if key_base.ends_with("provider") {
            "服务类型"
        } else {
            "文字识别方式"
        }),
        options,
        selected: Some(selected),
    }
    .view(key_base)
}

pub(super) fn toggle(
    key: &str,
    title: &str,
    subtitle: impl Into<String>,
    icon: Option<MaterialIcon>,
    checked: bool,
) -> View {
    let mut tile = AppSettingsTile::new(title).subtitle(subtitle);
    if let Some(icon) = icon {
        tile = tile.icon(icon);
    }
    tile.switch_list_tile(key, checked)
}

pub(super) fn color_preset_row(settings: &AppSettings, width: f32, font: &mut CpuRenderer) -> View {
    let _ = font;
    let options_for = |parity: usize| -> Vec<(&'static str, &'static str)> {
        settings_model::COLOR_PRESETS
            .iter()
            .enumerate()
            .filter(|(index, _)| index % 2 == parity)
            .map(|(_, (id, label, _))| (*id, *label))
            .collect()
    };
    let first = options_for(0);
    let second = options_for(1);
    let current = settings_model::label(
        settings_model::dropdown_options("color_preset"),
        &settings.color_preset,
    );
    let primary = AppSettingsButtonGroup {
        tile: AppSettingsTile::new("配色")
            .subtitle(format!("当前：{current}"))
            .icon(MaterialIcon::PaletteOutlined),
        options: &first,
        selected: Some(settings.color_preset.as_str()),
    }
    .view("settings.color.0");
    let secondary = AppSettingsButtonGroup {
        tile: AppSettingsTile::new("更多配色"),
        options: &second,
        selected: Some(settings.color_preset.as_str()),
    }
    .view("settings.color.1");
    View::group("settings.color", [primary, secondary]).with_layout(Layout {
        width: Some(width),
        gap: 4.0,
        ..Layout::default()
    })
}

pub(super) fn metrics_strip(settings: &AppSettings) -> View {
    let renderer = settings_model::label(
        settings_model::dropdown_options("display.renderer"),
        &settings.client_renderer,
    );
    let angle = settings_model::label(
        settings_model::dropdown_options("display.angle_backend"),
        &settings.client_angle_backend,
    );
    let metrics = [
        ("目标FPS", settings.fps_limit_label()),
        (
            "性能浮层",
            if settings.perf_overlay {
                "开启"
            } else {
                "关闭"
            }
            .into(),
        ),
        ("渲染器", renderer.into()),
        ("ANGLE", angle.into()),
        ("策略", settings.performance_label()),
    ];
    let pills = metrics.into_iter().map(|(label, value)| {
        View::new(
            format!("settings.metric.{label}"),
            Widget::Surface {
                color: ColorRole::SurfaceContainerHighest,
                radius: 8.0,
            },
        )
        .with_layout(Layout {
            padding: 8.0,
            gap: 4.0,
            ..Layout::default()
        })
        .with_children([
            supporting(&format!("settings.metric.{label}.label"), label),
            text(
                &format!("settings.metric.{label}.value"),
                &value,
                14.0,
                ColorRole::OnSurface,
                false,
            ),
        ])
    });
    View::group(
        "settings.performance.metrics",
        [
            text(
                "settings.performance.metrics.title",
                "性能指标",
                14.0,
                ColorRole::OnSurface,
                true,
            ),
            View::group("settings.performance.metrics.pills", pills).with_layout(Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        padding: 8.0,
        gap: 8.0,
        ..Layout::default()
    })
}

pub(super) fn dialog_action(key: &str, caption: &str, color: ColorRole, width: f32) -> View {
    let label = View::new(
        format!("{key}.label"),
        Widget::Text {
            text: caption.into(),
            size: 13.0,
            color,
            heading: false,
        },
    )
    .with_text_format(TextFormat {
        weight: 500.0,
        line_height: Some(18.0 / 13.0),
        platform_even_leading: true,
        ..TextFormat::default()
    })
    .with_semantics_excluded();
    let margin = |side: &str| {
        View::group(format!("{key}.{side}"), []).with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
    };
    View::new(
        key,
        Widget::HitTarget {
            label: caption.into(),
        },
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(32.0),
        ..Layout::default()
    })
    .with_hit_target_style(
        HitTargetStyle::new(color, 16.0, 0.08, 0.10, 0.10).with_keyboard_focus_only(),
    )
    .with_children([margin("start"), label, margin("end")])
}

pub(super) fn dropdown_text_format() -> TextFormat {
    TextFormat {
        font_size: Some(14.0),
        weight: 400.0,
        line_height: Some(20.0 / 14.0),
        overflow: rustui::core::model::TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}
