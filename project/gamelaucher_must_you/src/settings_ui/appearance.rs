//! Appearance settings use one horizontal viewport for both alternating chip rows.
use super::*;
use crate::game_launcher_layout::{
    DESKTOP_LAYOUT, HorizontalDrag, MaterialButton, spacer, vertical_spacer,
};
use rustui::{
    core::{AbsolutePosition, Bounds, model::HitTargetStyle},
    flutterdesign::{
        controls::AppChoiceChip,
        feedback::{AppScrollZone, AppScrollZoneButtons},
        theme::AppTextScaleSetting,
    },
};

const STRIP: &str = "color-preset-switcher";

pub(super) struct Palette {
    viewport: Bounds,
    zone: AppScrollZone,
    drag: HorizontalDrag,
}

impl Palette {
    pub fn new() -> Self {
        let mut zone = AppScrollZone::new([]);
        zone.buttons = AppScrollZoneButtons::None;
        zone.label = "配色".into();
        zone.gap = 0.0;
        Self {
            zone,
            viewport: Bounds::default(),
            drag: HorizontalDrag::default(),
        }
    }
    pub fn sync(&mut self, snapshot: &Snapshot) {
        self.viewport = snapshot
            .nodes
            .iter()
            .find(|n| n.key == "color-preset-switcher.viewport")
            .map(|n| n.bounds.intersection(n.clip))
            .unwrap_or_default();
    }
    pub fn input(&mut self, input: &Input) -> SettingsCategoryInput {
        self.drag.intercept(input, self.viewport, &mut self.zone)
    }

    pub fn view(
        &mut self,
        settings: &AppSettings,
        width: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let inner = (width - 32.0).max(1.0);
        let labels_width = (inner - 40.0).max(1.0);
        let current = settings_model::label(
            settings_model::dropdown_options("color_preset"),
            &settings.color_preset,
        );
        let selected = format!("当前：{current}");
        let title = text(
            "settings.color.title",
            "配色",
            16.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(settings_title_format());
        let small = TextFormat {
            font_size: Some(12.0),
            line_height: Some(16.0 / 12.0),
            letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.4 },
            platform_even_leading: true,
            ..Default::default()
        };
        let current_height = measure_styled(
            font,
            theme,
            &selected,
            12.0,
            Some(labels_width),
            Some(small),
        )
        .height;
        let subtitle = text(
            "settings.color.current",
            &selected,
            12.0,
            ColorRole::OnSurface,
            false,
        )
        .with_text_format(small);
        let labels_height =
            theme.text_dp(if DESKTOP_LAYOUT { 20.0 } else { 24.0 }) + current_height;
        let labels = View::group("settings.color.labels", [title, subtitle]).with_layout(Layout {
            width: Some(labels_width),
            height: Some(labels_height),
            ..Layout::default()
        });
        let icon = View::new(
            "settings.color.icon",
            Widget::Icon {
                icon: MaterialIcon::PaletteOutlined,
                size: 24.0,
                color: if DESKTOP_LAYOUT {
                    ColorRole::DefaultIcon
                } else {
                    ColorRole::OnSurface
                },
            },
        )
        .with_layout(Layout {
            width: Some(24.0),
            height: Some(24.0),
            ..Layout::default()
        })
        .with_semantics_excluded();
        let heading = View::group(
            "settings.color.heading",
            [icon, spacer("settings.color.gap", 16.0), labels],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(inner),
            height: Some(labels_height),
            ..Layout::default()
        });
        let h = if DESKTOP_LAYOUT { 32.0 } else { 48.0 };
        let mut rows = Vec::new();
        let mut content_width = 0_f32;
        for parity in 0..2 {
            let mut children = Vec::new();
            let mut row_width = 0.0;
            for (index, &(id, label, rgb)) in settings_model::COLOR_PRESETS.iter().enumerate() {
                if index % 2 != parity {
                    continue;
                }
                let key = format!("settings.color.{parity}.choice.{id}");
                let (chip, w) = preset_chip(
                    &key,
                    label,
                    rgb,
                    id == settings.color_preset,
                    h,
                    theme,
                    font,
                );
                children.push(chip);
                row_width += w + 8.0;
            }
            content_width = content_width.max(row_width);
            rows.push(
                View::group(format!("color-preset-row-{parity}"), children).with_layout(Layout {
                    width: Some(row_width),
                    height: Some(h),
                    direction: Direction::Row,
                    gap: 8.0,
                    ..Layout::default()
                }),
            );
        }
        let strip_height = h * 2.0 + 6.0;
        let size = Size::new(content_width, strip_height);
        let list = View::group("color-preset-rows", rows).with_layout(Layout {
            width: Some(content_width),
            height: Some(strip_height),
            gap: 6.0,
            ..Layout::default()
        });
        self.zone.children = vec![(list, size)];
        let strip = self
            .zone
            .view(STRIP, Size::new(inner.min(content_width), strip_height))
            .with_hard_clip_rect();
        let height = 10.0 + labels_height + 10.0 + strip_height + 14.0;
        let body = View::group(
            "settings.color.content",
            [
                vertical_spacer("settings.color.top", 10.0),
                heading,
                vertical_spacer("settings.color.between", 10.0),
                strip,
                vertical_spacer("settings.color.bottom", 14.0),
            ],
        )
        .with_layout(Layout {
            width: Some(inner),
            height: Some(height),
            ..Layout::default()
        });
        View::group(
            "settings.color",
            [spacer("settings.color.start", 16.0), body],
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            direction: Direction::Row,
            ..Layout::default()
        })
    }
}

fn preset_chip(
    key: &str,
    label: &str,
    rgb: [u8; 3],
    selected: bool,
    h: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> (View, f32) {
    let format = TextFormat {
        weight: if DESKTOP_LAYOUT { 400.0 } else { 500.0 },
        letter_spacing: if DESKTOP_LAYOUT { 0.0 } else { 0.1 },
        ..dropdown_text_format()
    };
    let size = if DESKTOP_LAYOUT { 13.0 } else { 14.0 };
    let metrics = measure_styled(font, theme, label, size, None, Some(format));
    let inset = if DESKTOP_LAYOUT { 35.0 } else { 37.0 };
    let material_height = if DESKTOP_LAYOUT { 32.0 } else { 38.0 };
    let width = metrics.width + if DESKTOP_LAYOUT { 52.0 } else { 54.0 };
    let place = |left: f32, w: f32, height: f32| Layout {
        width: Some(w),
        height: Some(height),
        absolute: Some(AbsolutePosition {
            left,
            top: (h - height) / 2.0,
        }),
        ..Layout::default()
    };
    let mut surface = View::new(
        format!("{key}.background"),
        Widget::Surface {
            color: if selected {
                ColorRole::SecondaryContainer
            } else {
                ColorRole::Surface
            },
            radius: 8.0,
        },
    )
    .with_layout(place(0.0, width, material_height));
    if !selected {
        surface = surface.with_surface_alpha(0.0).with_surface_border(
            ColorRole::OutlineVariant,
            1.0,
            1.0,
        );
    }
    // RawChip centers the 18dp icon in the avatar box. Its right edge
    // precedes the caption by the 8dp label padding.
    let avatar_radius = if DESKTOP_LAYOUT { 9.0 } else { 10.0 };
    let avatar_center = inset - 8.0 - avatar_radius;
    let avatar_size = if DESKTOP_LAYOUT { 18.0 } else { 15.0 };
    let avatar = View::new(
        format!("{key}.avatar"),
        if DESKTOP_LAYOUT {
            Widget::Icon {
                icon: MaterialIcon::Circle,
                color: ColorRole::Primary,
                size: 18.0,
            }
        } else {
            Widget::Surface {
                color: ColorRole::Primary,
                radius: 7.5,
            }
        },
    )
    .with_surface_color([rgb[0], rgb[1], rgb[2], 255])
    .with_layout(place(
        avatar_center - avatar_size / 2.0,
        avatar_size,
        avatar_size,
    ));
    let title = text(
        &format!("{key}.label"),
        label,
        size,
        if selected {
            ColorRole::OnSecondaryContainer
        } else {
            ColorRole::OnSurfaceVariant
        },
        false,
    )
    .with_text_format(format)
    .with_layout(place(inset, metrics.width.ceil() + 1.0, metrics.height));
    let mut pieces = vec![surface, avatar, title];
    if DESKTOP_LAYOUT && !selected {
        pieces.push(crate::game_launcher_layout::chip_ink_outline(&pieces[0]));
    }
    if selected {
        // Flutter RawChip paints its selection scrim over the whole avatar.
        pieces.push(
            View::new(
                format!("{key}.scrim"),
                Widget::Surface {
                    color: ColorRole::Scrim,
                    radius: avatar_radius,
                },
            )
            .with_surface_color([25, 25, 25, 96])
            .with_layout(place(
                avatar_center - avatar_radius,
                avatar_radius * 2.0,
                avatar_radius * 2.0,
            )),
        );
        pieces.push(
            View::new(
                format!("{key}.selected"),
                Widget::Icon {
                    icon: MaterialIcon::CheckRounded,
                    size: 18.0,
                    color: ColorRole::OnSecondaryContainer,
                },
            )
            .with_layout(place(
                avatar_center - avatar_radius * 0.75,
                avatar_radius * 1.5,
                avatar_radius * 1.5,
            )),
        );
    }
    // Preserve the single-selection role and value while fitting Flutter's
    // permanent, seed-coloured avatar slot instead of the check-only layout.
    let mut chip = AppChoiceChip::new(label, selected).view(key);
    chip.widget = Widget::HitTarget {
        label: label.into(),
    };
    let chip = chip
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            8.0,
            0.08,
            0.1,
            0.1,
        ))
        .with_layout(Layout {
            width: Some(width),
            height: Some(h),
            ..Layout::default()
        })
        .with_children(
            pieces
                .into_iter()
                .map(|v| v.with_semantics_excluded().with_input_excluded()),
        );
    (chip, width)
}

pub(super) fn text_scale_row(
    settings: &AppSettings,
    width: f32,
    theme: &Theme,
    font: &mut CpuRenderer,
) -> View {
    let mut setting = AppTextScaleSetting::new(f64::from(settings.text_scale));
    setting
        .slider
        .configure_flutter_design(true, theme.config.text_scale);
    let inner = (width - 32.0).max(1.0);
    let format = dropdown_text_format();
    let shown = AppTextScaleSetting::format(setting.scale);
    let label = |key: &str, caption: &str, font: &mut CpuRenderer| {
        let m = measure_styled(font, theme, caption, 13.0, None, Some(format));
        text(key, caption, 13.0, ColorRole::OnSurface, false)
            .with_text_format(format)
            .with_layout(Layout {
                width: Some(m.width),
                height: Some(m.height),
                ..Layout::default()
            })
    };
    let title = label("app-text-scale-label", "文字大小", font).with_text_format(TextFormat {
        weight: 600.0,
        ..format
    });
    let percentage = label(AppTextScaleSetting::PERCENTAGE_KEY, &shown, font);
    let mut reset = MaterialButton::new(
        AppTextScaleSetting::RESET_KEY,
        "恢复默认",
        ButtonStyle::Text,
    )
    .disabled((setting.scale - 1.0).abs() < f64::EPSILON)
    .view();
    let reset_width =
        measure_styled(font, theme, "恢复默认", 13.0, None, Some(format)).width + 20.0;
    reset.layout.width = Some(reset_width);
    let fits = title.layout.width.unwrap() + percentage.layout.width.unwrap() + reset_width + 32.0
        <= inner;
    let head_height = if fits { 32.0 } else { 64.0 };
    let head =
        View::group("app-text-scale-title", [title, percentage, reset]).with_layout(Layout {
            width: Some(inner),
            height: Some(head_height),
            direction: if fits {
                Direction::Row
            } else {
                Direction::Wrap
            },
            gap: 16.0,
            ..Layout::default()
        });
    let mut labels = setting.labels();
    let mut subtitle = labels.children.pop().expect("scale description");
    subtitle.text_format = Some(TextFormat {
        font_size: Some(12.0),
        line_height: Some(16.0 / 12.0),
        platform_even_leading: true,
        ..Default::default()
    });
    let Widget::Text {
        text: caption,
        color,
        ..
    } = &mut subtitle.widget
    else {
        unreachable!()
    };
    *color = ColorRole::OnSurface;
    let info_height = measure_styled(
        font,
        theme,
        caption,
        12.0,
        Some(inner),
        subtitle.text_format,
    )
    .height;
    subtitle.layout.width = Some(inner);
    subtitle.layout.height = Some(info_height);
    let mut track = setting
        .slider
        .view_with_display("settings.text_scale.slider", &shown);
    track.layout.width = Some(inner);
    track.layout.height = Some(32.0);
    let height = 24.0 + head_height + info_height + 32.0;
    let content = View::group(
        "settings.text_scale.content",
        [
            vertical_spacer("settings.text_scale.top", 12.0),
            head,
            subtitle,
            track,
            vertical_spacer("settings.text_scale.bottom", 12.0),
        ],
    )
    .with_layout(Layout {
        width: Some(inner),
        height: Some(height),
        ..Layout::default()
    });
    View::group(
        "settings.text_scale",
        [spacer("settings.text_scale.start", 16.0), content],
    )
    .with_layout(Layout {
        width: Some(width),
        height: Some(height),
        direction: Direction::Row,
        ..Layout::default()
    })
}
