use super::*;
use rustui::{
    core::{ColorRole, Direction, Layout, TextFormat, View, Widget, model::HitTargetStyle},
    flutterdesign::{
        consistent_size::AppConsistentSize,
        settings::settings_info_row,
        settings_tiles::{AppSettingsButtonGroup, AppSettingsTile},
    },
    material::Theme,
    render::CpuRenderer,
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

fn body_small_format() -> TextFormat {
    TextFormat {
        font_size: Some(12.0),
        line_height: Some(16.0 / 12.0),
        letter_spacing: if crate::game_launcher_layout::DESKTOP_LAYOUT { 0.0 } else { 0.4 },
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

pub(super) fn supporting(key: &str, value: &str) -> View {
    text(key, value, 12.0, ColorRole::OnSurface, false).with_text_format(body_small_format())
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
                height: Some(if multiline { 104.0 } else { 56.0 }),
                ..Layout::default()
            })
            .disabled(!enabled),
        ],
    )
    .with_layout(Layout {
        padding: 12.0,
        gap: 6.0,
        stretch_children: true,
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
    row.hit_target_style =
        Some(HitTargetStyle::new(color, 12.0, 0.08, 0.10, 0.10).with_keyboard_focus_only());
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

fn wrapping_choices(mut group: View) -> View {
    // AppSettingsButtonGroup places the choices after the tile labels.
    if let Some(choices) = group
        .children
        .last_mut()
        .and_then(|body| body.children.last_mut())
    {
        choices.layout.direction = Direction::Wrap;
    }
    group
}

pub(super) fn chip_choice(
    key_base: &str,
    selected: &str,
    options: &[(&str, &str)],
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let label = if key_base.ends_with("provider") {
        "服务类型"
    } else {
        "文字识别方式"
    };
    let mut group = AppSettingsButtonGroup {
        tile: AppSettingsTile::new(label),
        options,
        selected: Some(selected),
    }
    .view(key_base);
    let inset = group.layout.padding * 2.0;
    let available = (width - inset).max(1.0);
    let title_height = measure_styled(font, theme, label, 15.0, Some(available), None).height;
    let button_width = options
        .iter()
        .map(|(_, caption)| measure_styled(font, theme, caption, 14.0, None, None).width + 32.0)
        .sum::<f32>();
    let stacked = button_width + 2.0 > available;
    let button_height = if crate::game_launcher_layout::DESKTOP_LAYOUT {
        32.0
    } else {
        48.0
    };
    let controls_height = if stacked {
        button_height * 2.0 + 2.0
    } else {
        button_height
    };
    group.layout.min_height = inset + title_height + 4.0 + controls_height;
    if stacked {
        wrapping_choices(group)
    } else {
        group
    }
}

pub(super) fn settings_row_width(width: f32) -> f32 {
    if crate::game_launcher_layout::DESKTOP_LAYOUT {
        (width - 56.0).clamp(
            1.0,
            rustui::flutterdesign::theme::AppDesktopSettingsList::CONTENT_WIDTH,
        )
    } else {
        (width - 64.0).max(1.0)
    }
}

pub(super) fn settings_title_format() -> TextFormat {
    let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
    TextFormat {
        font_size: Some(if desktop { 14.0 } else { 16.0 }),
        line_height: Some(if desktop { 20.0 / 14.0 } else { 24.0 / 16.0 }),
        letter_spacing: if desktop { 0.0 } else { 0.5 },
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

/// The Flutter ListTile measures its text column at the final row width.
/// A minimum-content measurement here would reserve one line per CJK glyph.
pub(super) fn settings_field(
    key: &str,
    width: f32,
    title: &str,
    helper: &str,
    trigger: Option<View>,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
    let (start, end, padding) = if desktop {
        (10.0, 10.0, 4.0)
    } else {
        (16.0, 24.0, 8.0)
    };
    let inner = (width - start - end).max(1.0);
    let mut content = vec![
        text(
            &format!("{key}.title"),
            title,
            if desktop { 14.0 } else { 16.0 },
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(settings_title_format()),
    ];
    if !helper.is_empty() {
        content.push(supporting(&format!("{key}.helper"), helper));
    }
    let mut height = 0.0;
    for node in &mut content {
        if let Widget::Text { text, size, .. } = &node.widget {
            let line = measure_styled(font, theme, text, *size, Some(inner), node.text_format);
            node.layout.width = Some(inner);
            node.layout.height = Some(line.height);
            height += line.height;
        }
    }
    if let Some(trigger) = trigger {
        height += trigger
            .layout
            .height
            .expect("dropdown trigger has a fixed height");
        content.push(trigger);
    }
    let body = View::group(format!("{key}.body"), content).with_layout(Layout {
        width: Some(inner),
        height: Some(height),
        ..Layout::default()
    });
    let inset = View::group(format!("{key}.inset"), [])
        .with_layout(Layout {
            width: Some(start - padding),
            ..Layout::default()
        })
        .with_semantics_excluded();
    View::group(format!("{key}.row"), [inset, body]).with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(height + padding * 2.0),
        padding,
        ..Layout::default()
    })
}

pub(super) fn toggle(
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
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
    let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
    if !desktop {
        return rustui::flutterdesign::settings_tiles::AppSettingsSwitchListTile::new(tile, checked)
            .view_measured_with_subtitle(
                key,
                Default::default(),
                width,
                theme.text_dp(1.0),
                font,
                Some((body_small_format(), ColorRole::OnSurface)),
            );
    }
    let mut row = tile.measured_switch_list_tile(key, checked, width, theme.text_dp(1.0), font);
    // The source uses Material SwitchListTile with a standard secondary icon.
    if let [_, glyph, gap, _, _] = row.children.as_mut_slice()
        && let Widget::Icon { size, .. } = &mut glyph.widget
    {
        *size = 24.0;
        gap.layout.width = Some(6.0);
    }
    if let [start, .., labels, end] = row.children.as_mut_slice() {
        row.layout.padding = 4.0;
        row.layout.min_height = 44.0;
        start.layout.width = Some(6.0);
        end.layout.width = Some(64.0);
        labels.layout.gap = 0.0;
        labels.translation = None;
        if let [title, subtitle] = labels.children.as_mut_slice() {
            title.text_format = Some(settings_title_format());
            subtitle.text_format = Some(body_small_format());
            if let Widget::Text { color, .. } = &mut subtitle.widget {
                *color = ColorRole::OnSurface;
            }
        }
    }
    row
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
    let desktop = crate::game_launcher_layout::DESKTOP_LAYOUT;
    TextFormat {
        font_size: Some(if desktop { 13.0 } else { 14.0 }),
        weight: 400.0,
        line_height: Some(if desktop { 18.0 / 13.0 } else { 20.0 / 14.0 }),
        letter_spacing: if desktop { 0.0 } else { 0.25 },
        overflow: rustui::core::model::TextOverflow::Ellipsis,
        platform_even_leading: true,
        ..TextFormat::default()
    }
}
