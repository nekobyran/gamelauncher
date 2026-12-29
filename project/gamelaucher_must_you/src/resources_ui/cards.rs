use super::*;
use crate::game_launcher_layout::{RADIUS_LARGE, fit_two_line_text, vertical_spacer};
use rustui::core::{CornerRadii, model::HitTargetStyle};

pub(super) fn catalog_card(
    record: &CatalogRecord,
    width: f32,
    height: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
    covers: Option<&CoverLoader>,
    scale_factor: f64,
    preview_width: f32,
) -> View {
    let key = format!("resource-card-{}-{}", record.provider, record.id);
    let inner = (width - 24.0).max(1.0);
    let (size, line) = if DESKTOP_LAYOUT {
        (13.0, 18.0)
    } else {
        (14.0, 20.0)
    };
    let title_style = TextFormat {
        weight: 500.0,
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.1 },
        line_height: Some(line / size),
        platform_even_leading: true,
        overflow: TextOverflow::Wrap,
        ..Default::default()
    };
    let (title, title_height) =
        fit_two_line_text(font, theme, &record.title, size, inner, title_style);
    let subtitle = card_subtitle(record);
    let subtitle_style = TextFormat {
        weight: 400.0,
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.4 },
        line_height: Some(16.0 / 12.0),
        platform_even_leading: true,
        overflow: TextOverflow::Ellipsis,
        ..Default::default()
    };
    let subtitle_height = measure_styled(
        font,
        theme,
        &subtitle,
        12.0,
        Some(inner),
        Some(subtitle_style),
    )
    .height;
    let labels_height = 8.0 + title_height + 2.0 + subtitle_height + 12.0;
    let cover_height = (height - labels_height).max(1.0);
    let preview = covers.and_then(|loader| {
        loader.catalog_preview(
            &record.cover_url,
            record.provider == "vndb",
            preview_width,
            cover_height,
            scale_factor,
        )
    });
    let cover_key = format!("{key}.cover");
    let cover = if let Some(preview) = preview {
        let source_width = f32::from(preview.width);
        let source_height = f32::from(preview.height);
        let scale = (width / source_width).max(cover_height / source_height);
        let image_width = source_width * scale;
        let image_height = source_height * scale;
        let image = View::new(
            cover_key.clone(),
            Widget::RasterImage {
                width: preview.width,
                height: preview.height,
                rgba: preview.rgba,
            },
        )
        .with_layout(Layout {
            width: Some(image_width),
            height: Some(image_height),
            absolute: Some(rustui::core::AbsolutePosition {
                left: (width - image_width) * 0.5,
                top: (cover_height - image_height) * 0.5,
            }),
            ..Default::default()
        })
        .with_semantic_value(record.title.clone());
        View::group(format!("{cover_key}.clip"), [image])
    } else {
        let icon = View::new(
            format!("{cover_key}.placeholder"),
            Widget::Icon {
                icon: MaterialIcon::ImageNotSupportedOutlined,
                size: 24.0,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(cover_height),
            ..Default::default()
        })
        .with_semantics_excluded();
        View::new(
            cover_key,
            Widget::Surface {
                color: ColorRole::SurfaceContainerHighest,
                radius: 0.0,
            },
        )
        .with_children([icon])
    }
    .with_layout(Layout {
        width: Some(width),
        height: Some(cover_height),
        ..Default::default()
    })
    .with_clip_radii(CornerRadii {
        top_left: RADIUS_LARGE - 1.0,
        top_right: RADIUS_LARGE - 1.0,
        ..Default::default()
    });
    let label = |suffix: &str, value: &str, size, color, style, height| {
        text(&format!("{key}.{suffix}"), value, size, color, false)
            .with_text_format(style)
            .with_layout(Layout {
                width: Some(inner),
                height: Some(height),
                ..Default::default()
            })
    };
    let labels = View::group(
        format!("{key}.labels"),
        [
            vertical_spacer(format!("{key}.labels.top"), 8.0),
            label(
                "title",
                &title,
                size,
                ColorRole::OnSurface,
                title_style,
                title_height,
            ),
            vertical_spacer(format!("{key}.labels.gap"), 2.0),
            label(
                "subtitle",
                &subtitle,
                12.0,
                ColorRole::OnSurfaceVariant,
                subtitle_style,
                subtitle_height,
            ),
            vertical_spacer(format!("{key}.labels.bottom"), 12.0),
        ],
    )
    .with_layout(Layout {
        width: Some(inner),
        height: Some(labels_height),
        ..Default::default()
    });
    let labels =
        crate::game_launcher_layout::centered_row(format!("{key}.labels.row"), labels, width);
    let surface = View::new(
        format!("{key}.surface"),
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: RADIUS_LARGE,
        },
    )
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Default::default()
    })
    .with_children([cover, labels]);
    let card = View::new(
        key,
        Widget::HitTarget {
            label: format!("打开 {} 的详情", record.title),
        },
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        ..Default::default()
    })
    .with_hit_target_style(
        HitTargetStyle::new(ColorRole::OnSurface, RADIUS_LARGE, 0.08, 0.10, 0.10)
            .with_keyboard_focus_only(),
    )
    .with_children([surface]);
    // ResourcesPage wraps the whole decorated card in a clipped Material.
    // Resolve the edge once, after both the outline and the image are drawn.
    if cfg!(windows) {
        card.with_clip_radii(CornerRadii {
            top_left: RADIUS_LARGE,
            top_right: RADIUS_LARGE,
            bottom_left: RADIUS_LARGE,
            bottom_right: RADIUS_LARGE,
        })
        .with_shape_clip_behavior(rustui::core::ShapeClipBehavior::AntiAliasWithSaveLayer)
    } else {
        card
    }
}
