use super::*;
use crate::game_launcher_layout::{DESKTOP_LAYOUT, spacer, vertical_spacer};
use rustui::{
    core::model::{HitTargetStyle, TextOverflow},
    flutterdesign::controls::AppSlider,
};

fn style(size: f32, line: f32, tracking: f32) -> TextFormat {
    TextFormat {
        font_size: Some(size),
        weight: 400.0,
        line_height: Some(line / size),
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { tracking },
        platform_even_leading: true,
        ..TextFormat::default()
    }
}

fn glyph(key: String, icon: MaterialIcon, size: f32, color: ColorRole) -> View {
    View::new(key, Widget::Icon { icon, size, color })
        .with_layout(Layout {
            width: Some(size),
            height: Some(size),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

fn label(
    key: &str,
    value: &str,
    width: f32,
    size: f32,
    format: TextFormat,
    color: ColorRole,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> (View, f32) {
    let height = measure_styled(font, theme, value, size, Some(width), Some(format)).height;
    let view = text(key, value, size, color, false)
        .with_text_format(format)
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Layout::default()
        });
    (view, height)
}

pub(super) fn metrics_strip(
    settings: &AppSettings,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let renderer = settings_model::label(
        settings_model::dropdown_options("display.renderer"),
        &settings.client_renderer,
    );
    let angle = settings_model::label(
        settings_model::dropdown_options("display.angle_backend"),
        &settings.client_angle_backend,
    );
    let metrics = [
        (MaterialIcon::Speed, "目标FPS", settings.fps_limit_label()),
        (
            MaterialIcon::MonitorHeart,
            "性能浮层",
            if settings.perf_overlay {
                "开启"
            } else {
                "关闭"
            }
            .into(),
        ),
        (MaterialIcon::Memory, "渲染器", renderer.into()),
        (MaterialIcon::Layers, "ANGLE", angle.into()),
        (MaterialIcon::Tune, "策略", settings.performance_label()),
    ];
    let inner = (width - 8.0).max(1.0);
    let mut large = if DESKTOP_LAYOUT {
        style(13.0, 18.0, 0.0)
    } else {
        style(14.0, 20.0, 0.1)
    };
    let mut medium = style(12.0, 16.0, 0.5);
    if !DESKTOP_LAYOUT {
        large.weight = 500.0;
        medium.weight = 500.0;
    }
    // The opaque page underneath is always the theme surface. Resolve the
    // chip's 70% layer in sRGB before quantizing the Android render target.
    let tint = theme.color(ColorRole::SurfaceContainerHighest);
    let surface = theme.color(ColorRole::Surface);
    let background = if DESKTOP_LAYOUT {
        // The Windows runner blends quantized premultiplied channels over
        // an opaque surface. The alpha and the RGB terms round separately.
        let opacity = 0.7_f32;
        let inverse = 255.0 - (opacity * 255.0).round_ties_even();
        let fg = tint.to_rgba8();
        let bg = surface.to_rgba8();
        let channel = |i: usize| {
            ((f32::from(fg[i]) * opacity).round_ties_even()
                + (f32::from(bg[i]) * inverse / 255.0).round_ties_even()) as u8
        };
        [channel(0), channel(1), channel(2), 255]
    } else {
        surface.lerp(tint, 0.7).to_rgba8()
    };
    let (title, title_height) = label(
        "settings.performance.metrics.title",
        "性能指标",
        inner,
        14.0,
        large,
        ColorRole::OnSurface,
        theme,
        font,
    );
    let mut pills = Vec::new();
    let mut run_width = 0.0;
    let mut run_height = 0.0_f32;
    let mut total = 0.0;
    for (icon, name, value) in metrics {
        let key = format!("settings.metric.{name}");
        let name_size = measure_styled(font, theme, name, 12.0, None, Some(medium));
        let value_size = measure_styled(font, theme, &value, 14.0, None, Some(large));
        // 13 dp on each side includes the outline. The icon and two gaps take 30 dp.
        let available = (inner - 56.0).max(2.0);
        let name_width = name_size.width.min(available - 1.0);
        let value_width = value_size.width.min(140.0).min(available - name_width);
        let pill_width = (56.0 + name_width + value_width).min(inner);
        let pill_height = (18.0 + name_size.height.max(value_size.height)).max(40.0);
        if run_width > 0.0 && run_width + 8.0 + pill_width > inner {
            total += run_height + 8.0;
            run_width = 0.0;
            run_height = 0.0;
        }
        run_height = run_height.max(pill_height);
        run_width += if run_width == 0.0 {
            pill_width
        } else {
            8.0 + pill_width
        };
        let item = |suffix: &str, value: &str, format: TextFormat, color, width| {
            text(&format!("{key}.{suffix}"), value, 12.0, color, false)
                .with_text_format(TextFormat {
                    overflow: TextOverflow::Ellipsis,
                    ..format
                })
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                })
        };
        pills.push(
            View::new(
                &key,
                Widget::Surface {
                    color: ColorRole::SurfaceContainerHighest,
                    radius: 8.0,
                },
            )
            .with_surface_color(background)
            .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(pill_width),
                height: Some(pill_height),
                ..Layout::default()
            })
            .with_children([
                spacer(format!("{key}.start"), 13.0),
                glyph(format!("{key}.icon"), icon, 18.0, ColorRole::Primary),
                spacer(format!("{key}.icon-gap"), 8.0),
                item(
                    "label",
                    name,
                    medium,
                    ColorRole::OnSurfaceVariant,
                    name_width,
                ),
                spacer(format!("{key}.value-gap"), 4.0),
                item("value", &value, large, ColorRole::OnSurface, value_width),
            ]),
        );
    }
    let rows_height = total + run_height;
    let wrap = View::group("settings.performance.metrics.pills", pills).with_layout(Layout {
        width: Some(inner),
        height: Some(rows_height),
        direction: Direction::Wrap,
        gap: 8.0,
        ..Layout::default()
    });
    let body =
        View::group("settings.performance.metrics.body", [title, wrap]).with_layout(Layout {
            width: Some(inner),
            height: Some(title_height + 8.0 + rows_height),
            gap: 8.0,
            ..Layout::default()
        });
    let inset = View::group(
        "settings.performance.metrics.inset",
        [spacer("settings.performance.metrics.start", 4.0), body],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        ..Layout::default()
    });
    View::group(
        "settings.performance.metrics",
        [
            inset,
            vertical_spacer("settings.performance.metrics.end", 8.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(title_height + rows_height + 16.0),
        ..Layout::default()
    })
}

pub(super) fn slider_row(
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    title: &str,
    key: &str,
    value: f32,
    min: f32,
    max: f32,
    display: String,
) -> View {
    slider_row_with_divisions(width, theme, font, title, key, value, min, max, display, None)
}

pub(crate) fn slider_row_with_divisions(
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    title: &str,
    key: &str,
    value: f32,
    min: f32,
    max: f32,
    display: String,
    divisions: Option<u32>,
) -> View {
    let (start, end, gap) = if DESKTOP_LAYOUT {
        (10.0, 10.0, 6.0)
    } else {
        (16.0, 24.0, 16.0)
    };
    // Material 3 ListTile uses labelSmall for the trailing value.
    let caption = if DESKTOP_LAYOUT {
        style(12.0, 16.0, 0.0)
    } else {
        TextFormat {
            weight: 500.0,
            ..style(11.0, 16.0, 0.5)
        }
    };
    let value_width = measure_styled(font, theme, &display, 12.0, None, Some(caption)).width;
    // ListTile sizes its trailing slot independently of the text advance.
    let gap = (32.0_f32 - value_width).max(gap);
    let inner = (width - start - end - gap - value_width).max(1.0);
    let (heading, heading_height) = label(
        &format!("{key}.title"),
        title,
        inner,
        16.0,
        settings_title_format(),
        ColorRole::OnSurface,
        theme,
        font,
    );
    let mut slider = AppSlider::new(f64::from(value));
    slider.configure_flutter_design(DESKTOP_LAYOUT, theme.config.text_scale);
    slider.min = f64::from(min);
    slider.max = f64::from(max);
    slider.divisions = divisions;
    slider.semantic_label = Some(title.into());
    slider.semantic_value_override = Some(display.clone());
    let mut track = slider.view_with_display(format!("{key}.slider"), &display);
    track.layout.width = Some(inner);
    let height = heading_height
        + track
            .layout
            .height
            .expect("AppSlider reserves track height");
    let body = View::group(format!("{key}.body"), [heading, track]).with_layout(Layout {
        width: Some(inner),
        height: Some(height),
        ..Layout::default()
    });
    let trailing = text(
        &format!("{key}.value"),
        &display,
        12.0,
        ColorRole::OnSurfaceVariant,
        false,
    )
    .with_text_format(caption)
    .with_layout(Layout {
        width: Some(value_width),
        ..Layout::default()
    })
    .with_semantics_excluded();
    View::group(
        key,
        [
            spacer(format!("{key}.start"), start),
            body,
            spacer(format!("{key}.gap"), gap),
            trailing,
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(height + if DESKTOP_LAYOUT { 8.0 } else { 16.0 }),
        ..Layout::default()
    })
}

pub(super) fn info_tile(
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    key: &str,
    title: &str,
    subtitle: &str,
    icon: Option<MaterialIcon>,
    open: bool,
) -> View {
    let (start, end, icon_size, icon_gap) = if DESKTOP_LAYOUT {
        (10.0, 10.0, 24.0, 6.0)
    } else {
        (16.0, 24.0, 24.0, 16.0)
    };
    let leading = if icon.is_some() {
        icon_size + icon_gap
    } else {
        0.0
    };
    let trailing = if open {
        if DESKTOP_LAYOUT { 32.0 } else { 40.0 }
    } else {
        0.0
    };
    let inner = (width - start - end - leading - trailing).max(1.0);
    let mut children = vec![spacer(format!("{key}.start"), start)];
    if let Some(icon) = icon {
        children.push(glyph(
            format!("{key}.icon"),
            icon,
            icon_size,
            ColorRole::OnSurfaceVariant,
        ));
        children.push(spacer(format!("{key}.icon-gap"), icon_gap));
    }
    let (heading, title_height) = label(
        &format!("{key}.title"),
        title,
        inner,
        16.0,
        settings_title_format(),
        ColorRole::OnSurface,
        theme,
        font,
    );
    let format = if DESKTOP_LAYOUT {
        style(13.0, 18.0, 0.0)
    } else {
        style(14.0, 20.0, 0.25)
    };
    let (description, sub_height) = label(
        &format!("{key}.subtitle"),
        subtitle,
        inner,
        14.0,
        format,
        ColorRole::OnSurfaceVariant,
        theme,
        font,
    );
    let height = title_height + sub_height;
    children.push(
        View::group(format!("{key}.labels"), [heading, description]).with_layout(Layout {
            width: Some(inner),
            height: Some(height),
            ..Layout::default()
        }),
    );
    let mut view = if open {
        children.push(spacer(format!("{key}.arrow-gap"), trailing - icon_size));
        children.push(glyph(
            format!("{key}.arrow"),
            MaterialIcon::ChevronRight,
            icon_size,
            ColorRole::OnSurfaceVariant,
        ));
        View::new(
            format!("{key}.open"),
            Widget::HitTarget {
                label: format!("{title}，{subtitle}"),
            },
        )
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            0.0,
            0.08,
            0.10,
            0.10,
        ))
        .with_children(children.into_iter().map(View::with_semantics_excluded))
    } else {
        View::group(key, children)
    };
    view.layout = Layout {
        direction: Direction::Row,
        width: Some(width),
        height: Some(if DESKTOP_LAYOUT {
            height + 8.0
        } else {
            (height + 16.0).max(72.0)
        }),
        ..Layout::default()
    };
    view
}

/// ListTile with a measured trailing control. Unlike a labelled form field,
/// its two lines share the row with the menu, even on a narrow Android view.
pub(super) fn trailing_tile(
    key: &str,
    title: &str,
    subtitle: &str,
    icon: MaterialIcon,
    control: View,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    enabled: bool,
) -> View {
    let (start, end, icon_size, gap, trailing_gap, padding) = if DESKTOP_LAYOUT {
        (10.0, 10.0, 24.0, 6.0, 6.0, 4.0)
    } else {
        (16.0, 24.0, 24.0, 16.0, 16.0, 8.0)
    };
    let control_width = control.layout.width.expect("trailing control width");
    let control_height = control.layout.height.unwrap_or(40.0);
    let inner = (width - start - end - icon_size - gap - trailing_gap - control_width).max(1.0);
    let tone = |color| if enabled { color } else { ColorRole::Disabled };
    let (heading, first) = label(
        &format!("{key}.title"),
        title,
        inner,
        16.0,
        settings_title_format(),
        tone(ColorRole::OnSurface),
        theme,
        font,
    );
    let description = if DESKTOP_LAYOUT {
        style(13.0, 18.0, 0.0)
    } else {
        style(14.0, 20.0, 0.25)
    };
    let (line, second) = label(
        &format!("{key}.subtitle"),
        subtitle,
        inner,
        14.0,
        description,
        tone(ColorRole::OnSurfaceVariant),
        theme,
        font,
    );
    let text_height = first + second;
    let height = (text_height + 2.0 * padding)
        .max(control_height)
        .max(if DESKTOP_LAYOUT { 46.0 } else { 72.0 });
    let labels = View::group(format!("{key}.labels"), [heading, line]).with_layout(Layout {
        width: Some(inner),
        height: Some(text_height),
        ..Layout::default()
    });
    View::group(
        format!("{key}.row"),
        [
            spacer(format!("{key}.inset"), start),
            glyph(
                format!("{key}.leading"),
                icon,
                icon_size,
                tone(ColorRole::OnSurfaceVariant),
            ),
            spacer(format!("{key}.lead-gap"), gap),
            labels,
            spacer(format!("{key}.trailing-gap"), trailing_gap),
            control,
            spacer(format!("{key}.end"), end),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        direction: Direction::Row,
        ..Layout::default()
    })
}

pub(super) fn translation_toggle(
    key: &str,
    title: &str,
    description: &str,
    icon: MaterialIcon,
    checked: bool,
    enabled: bool,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let tile = SettingsLabel::new(title)
        .subtitle(description)
        .icon(icon)
        .disabled(!enabled);
    let mut row = AppSettingsSwitchListTile::new(tile, checked)
        .view_measured(key, Default::default(), width, theme.text_dp(1.0), font);
    if !DESKTOP_LAYOUT {
        return row;
    }
    let inner = (width - 40.0 - 68.0).max(1.0);
    let color = |role| if enabled { role } else { ColorRole::Disabled };
    let (heading, first) = label(
        &format!("{key}.title"),
        title,
        inner,
        14.0,
        settings_title_format(),
        color(ColorRole::OnSurface),
        theme,
        font,
    );
    let (line, second) = label(
        &format!("{key}.subtitle"),
        description,
        inner,
        13.0,
        style(13.0, 18.0, 0.0),
        color(ColorRole::OnSurfaceVariant),
        theme,
        font,
    );
    let labels = View::group(format!("{key}.labels"), [heading, line]).with_layout(Layout {
        width: Some(inner),
        height: Some(first + second),
        ..Layout::default()
    });
    row.children = vec![
        spacer(format!("{key}.start"), 6.0),
        glyph(
            format!("{key}.leading"),
            icon,
            24.0,
            color(ColorRole::OnSurfaceVariant),
        ),
        spacer(format!("{key}.icon-gap"), 6.0),
        labels,
        spacer(format!("{key}.end"), 64.0),
    ]
    .into_iter()
    .map(View::with_semantics_excluded)
    .collect();
    row.layout.width = Some(width);
    row.layout.height = Some((first + second + 8.0).max(46.0));
    row.layout.padding = 4.0;
    row.layout.min_height = 46.0;
    row
}

pub(super) fn translation_help(width: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
    let inner = (width - 72.0).max(1.0);
    let format = if DESKTOP_LAYOUT {
        style(13.0, 18.0, 0.0)
    } else {
        style(14.0, 20.0, 0.25)
    };
    let (note, height) = label(
        "translation.empty",
        "可连接 OpenAI 兼容视觉模型，或本机 LunaTranslator HTTP 服务。",
        inner,
        14.0,
        format,
        ColorRole::OnSurface,
        theme,
        font,
    );
    let line = View::group(
        "translation.empty.line",
        [spacer("translation.empty.inset", 56.0), note],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        direction: Direction::Row,
        ..Layout::default()
    });
    View::group(
        "translation.empty.help",
        [
            vertical_spacer("translation.empty.top", 8.0),
            line,
            vertical_spacer("translation.empty.bottom", 20.0),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height + 28.0),
        ..Layout::default()
    })
}

pub(super) fn category_toggle(
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    key: &str,
    title: &str,
    subtitle: impl Into<String>,
    checked: bool,
) -> View {
    let subtitle = subtitle.into();
    let single = subtitle.is_empty();
    let mut tile = SettingsLabel::new(title);
    if !single {
        tile = tile.subtitle(subtitle);
    }
    let switch = AppSettingsSwitchListTile::new(tile, checked);
    if !DESKTOP_LAYOUT {
        return switch.view_measured(key, Default::default(), width, theme.text_dp(1.0), font);
    }
    let mut row = switch.view(key);
    let (padding, start, end) = (4.0, 10.0, 68.0);
    let inner = (width - start - end).max(1.0);
    let [left, labels, right] = row.children.as_mut_slice() else {
        return row;
    };
    left.layout.width = Some(start - padding);
    right.layout.width = Some(end - padding);
    let mut height = 0.0;
    for (i, line) in labels.children.iter_mut().enumerate() {
        let format = if i == 0 {
            settings_title_format()
        } else {
            style(13.0, 18.0, 0.0)
        };
        if let Widget::Text { text, size, .. } = &line.widget {
            let metrics = measure_styled(font, theme, text, *size, Some(inner), Some(format));
            line.text_format = Some(format);
            line.layout.width = Some(inner);
            line.layout.height = Some(metrics.height);
            height += metrics.height;
        }
    }
    labels.layout.width = Some(inner);
    labels.layout.height = Some(height);
    row.layout.padding = padding;
    row.layout.min_height = if single { 32.0 } else { 46.0 };
    row.layout.height = Some((height + padding * 2.0).max(row.layout.min_height));
    row
}
