//! Read-only palette strip from the current FlutterDesign
//! `lib/src/shared/widgets/app_material_color_scheme.dart` contract.

use material_colors::{color::Rgb, scheme::Scheme};
use ui_render::{Color, CpuRenderer, Point, Rect, Scene, TextDirection, TextStyle};

use crate::{Density, Theme};

#[derive(Clone, Debug)]
pub struct ColorSwatch {
    pub token: &'static str,
    pub value: Rgb,
    pub foreground: Option<Rgb>,
}

impl ColorSwatch {
    pub fn hex(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}",
            self.value.red, self.value.green, self.value.blue
        )
    }

    pub fn semantics_label(&self) -> String {
        format!("{} {}", self.token, self.hex())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AppMaterialColorSchemeStrip {
    pub padding: [f64; 4],
    pub show_heading: bool,
    offset: f64,
}

impl Default for AppMaterialColorSchemeStrip {
    fn default() -> Self {
        Self {
            padding: [24.0, 0.0, 24.0, 12.0],
            show_heading: true,
            offset: 0.0,
        }
    }
}

pub struct ColorStripLayout {
    pub viewport: Rect,
    pub items: Vec<(ColorSwatch, Rect)>,
    pub scroll_extent: f64,
    pub height: f64,
    header_height: f64,
    title_width: f64,
    descriptor_width: f64,
    wrap_heading: bool,
}

fn descriptor(theme: &Theme) -> &'static str {
    if theme.config.dark {
        "dark · ColorScheme"
    } else {
        "light · ColorScheme"
    }
}

fn styles(theme: &Theme) -> (TextStyle, TextStyle) {
    let desktop = theme.config.density != Density::Reference;
    let role = |size, line, weight| TextStyle {
        size: theme.text_dp(size),
        line_height: Some(line / size),
        weight,
        letter_spacing: 0.0,
    };
    let title = if desktop {
        role(13.0, 18.0, 700.0)
    } else {
        role(14.0, 20.0, 700.0)
    };
    let label = if desktop {
        role(12.0, 16.0, 400.0)
    } else {
        role(11.0, 16.0, 500.0)
    };
    (title, label)
}

fn line_height(style: TextStyle) -> f64 {
    f64::from((style.size * style.line_height.unwrap_or(1.0)).round())
}

impl AppMaterialColorSchemeStrip {
    pub fn swatches(scheme: &Scheme) -> [ColorSwatch; 17] {
        let role = |token, value, foreground| ColorSwatch {
            token,
            value,
            foreground,
        };
        let surface = Some(scheme.on_surface);
        [
            role("primary", scheme.primary, Some(scheme.on_primary)),
            role(
                "primaryContainer",
                scheme.primary_container,
                Some(scheme.on_primary_container),
            ),
            role("secondary", scheme.secondary, Some(scheme.on_secondary)),
            role(
                "secondaryContainer",
                scheme.secondary_container,
                Some(scheme.on_secondary_container),
            ),
            role("tertiary", scheme.tertiary, Some(scheme.on_tertiary)),
            role(
                "tertiaryContainer",
                scheme.tertiary_container,
                Some(scheme.on_tertiary_container),
            ),
            role("error", scheme.error, Some(scheme.on_error)),
            role("surface", scheme.surface, surface),
            role("surfaceDim", scheme.surface_dim, surface),
            role("surfaceBright", scheme.surface_bright, surface),
            role(
                "surfaceContainerLowest",
                scheme.surface_container_lowest,
                surface,
            ),
            role("surfaceContainerLow", scheme.surface_container_low, surface),
            role("surfaceContainer", scheme.surface_container, surface),
            role(
                "surfaceContainerHigh",
                scheme.surface_container_high,
                surface,
            ),
            role(
                "surfaceContainerHighest",
                scheme.surface_container_highest,
                surface,
            ),
            role("outline", scheme.outline, None),
            role("outlineVariant", scheme.outline_variant, None),
        ]
    }

    pub fn scroll(&mut self, logical_delta: f64, layout: &ColorStripLayout) {
        self.offset = (self.offset + logical_delta).clamp(0.0, layout.scroll_extent);
    }

    pub fn layout(
        &self,
        bounds: Rect,
        theme: &Theme,
        font: &mut CpuRenderer,
        rtl: bool,
    ) -> ColorStripLayout {
        let [left, top, right, bottom] = self.padding;
        let (title, label) = styles(theme);
        let measured = font.measure_styled_text("surfaceContainerHighest", label);
        let item_width = (f64::from(measured.width) + 16.0).max(160.0);
        let strip_height = 38.0 + 4.0 + 2.0 * line_height(label) + 1.0;
        let mut title_width = 0.0;
        let mut descriptor_width = 0.0;
        let mut wrap_heading = false;
        let header_height = if self.show_heading {
            title_width = f64::from(font.measure_styled_text("Material 取色", title).width);
            descriptor_width = f64::from(font.measure_styled_text(descriptor(theme), label).width);
            wrap_heading = title_width + 12.0 + descriptor_width > bounds.width() - left - right;
            let lines = if wrap_heading {
                line_height(title) + 4.0 + line_height(label)
            } else {
                line_height(title).max(line_height(label))
            };
            lines + 8.0
        } else {
            0.0
        };
        let top_edge = bounds.y0 + top + header_height;
        let viewport = Rect::new(
            bounds.x0 + left,
            top_edge,
            (bounds.x1 - right).max(bounds.x0 + left),
            top_edge + strip_height,
        );
        let swatches = Self::swatches(&theme.scheme);
        let stride = item_width + 8.0;
        let scroll_extent = (stride * swatches.len() as f64 - 8.0 - viewport.width()).max(0.0);
        let offset = self.offset.clamp(0.0, scroll_extent);
        let items = swatches
            .into_iter()
            .enumerate()
            .filter_map(|(i, role)| {
                let logical = i as f64 * stride - offset;
                let x = if rtl {
                    viewport.x1 - logical - item_width
                } else {
                    viewport.x0 + logical
                };
                let rect = Rect::new(x, top_edge, x + item_width, viewport.y1);
                (rect.intersect(viewport).area() > 0.0).then_some((role, rect))
            })
            .collect();
        ColorStripLayout {
            viewport,
            items,
            scroll_extent,
            header_height,
            title_width,
            descriptor_width,
            wrap_heading,
            height: top + header_height + strip_height + bottom,
        }
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        layout: &ColorStripLayout,
        theme: &Theme,
        font: &mut CpuRenderer,
        rtl: bool,
    ) {
        let scheme = &theme.scheme;
        let (title, label) = styles(theme);
        let direction = if rtl {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        let draw = |scene: &mut Scene, x, y, value: &str, style, color| {
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::new(x, y),
                value,
                style,
                None,
                direction,
                rgb(color),
            );
        };
        if self.show_heading {
            let y = layout.viewport.y0 - layout.header_height;
            let title_x = if rtl {
                layout.viewport.x1 - layout.title_width
            } else {
                layout.viewport.x0
            };
            // Wrap shrink-wraps to its children inside the start-aligned Column.
            let offset = if layout.wrap_heading {
                0.0
            } else {
                layout.title_width + 12.0
            };
            let desc_x = if rtl {
                layout.viewport.x1 - offset - layout.descriptor_width
            } else {
                layout.viewport.x0 + offset
            };
            let desc_y = if layout.wrap_heading {
                y + line_height(title) + 4.0
            } else {
                y + (line_height(title) - line_height(label)) / 2.0
            };
            draw(scene, title_x, y, "Material 取色", title, scheme.on_surface);
            draw(
                scene,
                desc_x,
                desc_y,
                descriptor(theme),
                label,
                scheme.on_surface_variant,
            );
        }
        scene.push_clip_hard(layout.viewport);
        let sample = TextStyle {
            size: theme.text_dp(12.0),
            weight: 700.0,
            line_height: Some(16.0 / 12.0),
            letter_spacing: 0.0,
        };
        let sample_width = f64::from(font.measure_styled_text("Aa", sample).width);
        for (swatch, item) in &layout.items {
            let rectangle = Rect::new(item.x0, item.y0, item.x1, item.y0 + 38.0);
            // BoxDecoration insets the fill by half an opaque border so the
            // background cannot leak past the antialiased outer corners.
            scene.fill_rounded_rect(rectangle.inset(-0.5), 10.0, rgb(swatch.value));
            scene.fill_rounded_rect_border(rectangle, 10.0, 1.0, rgb(scheme.outline_variant));
            if let Some(foreground) = swatch.foreground {
                let center = rectangle.center();
                let scale = (36.0 / line_height(sample))
                    .min((rectangle.width() - 2.0) / sample_width)
                    .min(1.0);
                let fitted = TextStyle {
                    size: sample.size * scale as f32,
                    ..sample
                };
                draw(
                    scene,
                    center.x - sample_width * scale / 2.0,
                    center.y - line_height(fitted) / 2.0,
                    "Aa",
                    fitted,
                    foreground,
                );
            }
            let token = TextStyle {
                weight: 600.0,
                ..label
            };
            let hex = swatch.hex();
            for (line, (value, style, color)) in [
                (swatch.token, token, scheme.on_surface),
                (hex.as_str(), label, scheme.on_surface_variant),
            ]
            .into_iter()
            .enumerate()
            {
                let x = if rtl {
                    item.x1 - f64::from(font.measure_styled_text(value, style).width)
                } else {
                    item.x0
                };
                draw(
                    scene,
                    x,
                    item.y0 + 42.0 + line as f64 * line_height(label),
                    value,
                    style,
                    color,
                );
            }
        }
        scene.pop_clip();
    }
}

fn rgb(color: Rgb) -> Color {
    Color::rgb(color.red, color.green, color.blue)
}
