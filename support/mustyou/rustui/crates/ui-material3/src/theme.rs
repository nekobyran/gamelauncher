use material_colors::{color::Rgb, dynamic_color::DynamicScheme, scheme::Scheme};
use serde::{Deserialize, Serialize};
use ui_core::{Bounds, ColorRole};
use ui_render::{Color, Rect};

use crate::expressive::{AppColorScheme, AppColorVariant};

mod file_manager;
mod flutter_palette;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Auto,
    Compact,
    Standard,
    Comfortable,
    Reference,
}

impl Density {
    pub const CHOICES: [(Self, &'static str); 5] = [
        (Self::Auto, "Auto"),
        (Self::Compact, "Compact"),
        (Self::Standard, "Standard"),
        (Self::Comfortable, "Comfortable"),
        (Self::Reference, "Reference"),
    ];

    pub fn label(self) -> &'static str {
        Self::CHOICES
            .iter()
            .find(|(density, _)| *density == self)
            .expect("density choice")
            .1
    }

    pub fn effective(self, touch: bool) -> Self {
        match self {
            Self::Auto if touch => Self::Comfortable,
            Self::Auto => Self::Compact,
            explicit => explicit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ThemeConfig {
    pub seed: [u8; 3],
    pub dark: bool,
    pub contrast: f64,
    #[serde(default)]
    pub color_variant: AppColorVariant,
    pub text_scale: f32,
    pub density: Density,
    pub reduce_motion: bool,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            seed: [0x67, 0x50, 0xa4],
            dark: false,
            contrast: 0.0,
            color_variant: AppColorVariant::TonalSpot,
            text_scale: 1.0,
            density: Density::Auto,
            reduce_motion: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub config: ThemeConfig,
    pub scheme: Scheme,
    /// Complete semantic palette including fixed, inverse and app extensions.
    pub colors: AppColorScheme,
    /// Live window scale. Never persisted as part of user preferences.
    pub device_pixel_ratio: f64,
}

impl Theme {
    pub fn new(config: ThemeConfig) -> Self {
        let [r, g, b] = config.seed;
        let contrast = config.contrast.clamp(-1.0, 1.0);
        let dynamic = DynamicScheme::by_variant(
            Rgb::new(r, g, b),
            &config.color_variant.scheme_variant(),
            config.dark,
            Some(contrast),
        );
        let scheme: Scheme = dynamic.into();
        let colors =
            AppColorScheme::from_scheme(&scheme, config.dark, config.color_variant, contrast);
        Self {
            config,
            scheme,
            colors,
            device_pixel_ratio: 1.0,
        }
    }

    pub fn color(&self, role: ColorRole) -> Color {
        let role = match role {
            ColorRole::OnSurface => self.scheme.on_surface,
            ColorRole::OnSurfaceVariant => self.scheme.on_surface_variant,
            ColorRole::SurfaceDim => self.scheme.surface_dim,
            ColorRole::SurfaceBright => self.scheme.surface_bright,
            ColorRole::SurfaceVariant => self.scheme.surface_variant,
            ColorRole::SurfaceTint => self.scheme.surface_tint,
            ColorRole::InverseSurface => self.scheme.inverse_surface,
            ColorRole::InverseOnSurface => self.scheme.inverse_on_surface,
            ColorRole::Background => self.scheme.background,
            ColorRole::OnBackground => self.scheme.on_background,
            ColorRole::Primary => self.scheme.primary,
            ColorRole::OnPrimary => self.scheme.on_primary,
            ColorRole::PrimaryContainer => self.scheme.primary_container,
            ColorRole::OnPrimaryContainer => self.scheme.on_primary_container,
            ColorRole::InversePrimary => self.scheme.inverse_primary,
            ColorRole::PrimaryFixed => self.scheme.primary_fixed,
            ColorRole::PrimaryFixedDim => self.scheme.primary_fixed_dim,
            ColorRole::OnPrimaryFixed => self.scheme.on_primary_fixed,
            ColorRole::OnPrimaryFixedVariant => self.scheme.on_primary_fixed_variant,
            ColorRole::Secondary => self.scheme.secondary,
            ColorRole::OnSecondary => self.scheme.on_secondary,
            ColorRole::SecondaryContainer => self.scheme.secondary_container,
            ColorRole::OnSecondaryContainer => self.scheme.on_secondary_container,
            ColorRole::SecondaryFixed => self.scheme.secondary_fixed,
            ColorRole::SecondaryFixedDim => self.scheme.secondary_fixed_dim,
            ColorRole::OnSecondaryFixed => self.scheme.on_secondary_fixed,
            ColorRole::OnSecondaryFixedVariant => self.scheme.on_secondary_fixed_variant,
            ColorRole::Tertiary => self.scheme.tertiary,
            ColorRole::OnTertiary => self.scheme.on_tertiary,
            ColorRole::TertiaryContainer => self.scheme.tertiary_container,
            ColorRole::OnTertiaryContainer => self.scheme.on_tertiary_container,
            ColorRole::TertiaryFixed => self.scheme.tertiary_fixed,
            ColorRole::TertiaryFixedDim => self.scheme.tertiary_fixed_dim,
            ColorRole::OnTertiaryFixed => self.scheme.on_tertiary_fixed,
            ColorRole::OnTertiaryFixedVariant => self.scheme.on_tertiary_fixed_variant,
            ColorRole::Outline => self.scheme.outline,
            ColorRole::OutlineVariant => self.scheme.outline_variant,
            ColorRole::Surface => self.scheme.surface,
            ColorRole::SurfaceContainer => self.scheme.surface_container,
            ColorRole::SurfaceContainerLow => self.scheme.surface_container_low,
            ColorRole::SurfaceContainerHighest => self.scheme.surface_container_highest,
            ColorRole::SurfaceContainerHigh => self.scheme.surface_container_high,
            ColorRole::SurfaceContainerLowest => self.scheme.surface_container_lowest,
            ColorRole::Scrim => self.scheme.scrim,
            ColorRole::Shadow => self.scheme.shadow,
            ColorRole::MobileNavigationSelection => {
                return self.color(ColorRole::SecondaryContainer).lerp_srgba(
                    self.color(ColorRole::OnSecondaryContainer),
                    if self.config.dark { 0.14 } else { 0.10 },
                );
            }
            ColorRole::NavigationSelection => {
                // Resolve the opaque fill before conversion to the backend's
                // color precision. Rounding alpha first changes the RGB bytes.
                let alpha = if self.config.dark { 0.20 } else { 0.12 };
                let base = self.scheme.surface;
                let ink = self.scheme.primary;
                let channel = |from: u8, to: u8| {
                    (f32::from(from) * (1.0 - alpha) + f32::from(to) * alpha) / 255.0
                };
                return Color::from_srgba([
                    channel(base.red, ink.red),
                    channel(base.green, ink.green),
                    channel(base.blue, ink.blue),
                    1.0,
                ]);
            }
            ColorRole::DefaultIcon => {
                return if self.config.dark {
                    Color::rgb(255, 255, 255)
                } else {
                    Color::rgba(0, 0, 0, 0xdd)
                };
            }
            ColorRole::Ink => {
                return if self.config.dark {
                    Color::rgb(255, 255, 255)
                } else {
                    Color::rgb(0, 0, 0)
                };
            }
            ColorRole::Disabled => {
                return if self.config.dark {
                    Color::rgba(255, 255, 255, 98)
                } else {
                    Color::rgba(0, 0, 0, 97)
                };
            }
            ColorRole::Error => self.scheme.error,
            ColorRole::OnError => self.scheme.on_error,
            ColorRole::ErrorContainer => self.scheme.error_container,
            ColorRole::OnErrorContainer => self.scheme.on_error_container,
            ColorRole::Success => return self.colors.success,
            ColorRole::OnSuccess => return self.colors.on_success,
            ColorRole::SuccessContainer => return self.colors.success_container,
            ColorRole::OnSuccessContainer => return self.colors.on_success_container,
            ColorRole::Warning => return self.colors.warning,
            ColorRole::OnWarning => return self.colors.on_warning,
            ColorRole::WarningContainer => return self.colors.warning_container,
            ColorRole::OnWarningContainer => return self.colors.on_warning_container,
            ColorRole::Info => return self.colors.info,
            ColorRole::OnInfo => return self.colors.on_info,
            ColorRole::InfoContainer => return self.colors.info_container,
            ColorRole::OnInfoContainer => return self.colors.on_info_container,
        };
        rgb(role)
    }

    pub fn from_scheme(&self, select: impl FnOnce(&Scheme) -> Rgb) -> Color {
        rgb(select(&self.scheme))
    }

    /// Flutter Color.lerp from transparent black changes RGB as well as alpha.
    /// Keep acrylic and unknown backdrops translucent. Resolve a known solid
    /// background before byte-based renderers quantize the layer opacity.
    pub fn surface_tween(
        &self,
        role: ColorRole,
        opacity: f32,
        progress: f32,
        background: Option<ColorRole>,
    ) -> [f32; 4] {
        let t = progress.clamp(0.0, 1.0);
        let [r, g, b, _] = self.color(role).to_rgba8();
        let component = |value: u8| f32::from(value) / 255.0 * t;
        let alpha = opacity.clamp(0.0, 1.0) * t;
        let rgba = [component(r), component(g), component(b), alpha];
        background
            .filter(|_| alpha > 0.0)
            .map_or(rgba, |base| Color::resolve_layer(rgba, self.color(base)))
    }

    pub fn text_dp(&self, size: f32) -> f32 {
        size * self.config.text_scale
    }
}

fn rgb(rgb: Rgb) -> Color {
    Color::rgb(rgb.red, rgb.green, rgb.blue)
}

pub fn blend(background: Rgb, foreground: Rgb, opacity: f32) -> Color {
    fn component(background: u8, foreground: u8, opacity: f32) -> u8 {
        (f32::from(background) + opacity * (f32::from(foreground) - f32::from(background))).round()
            as u8
    }
    let opacity = opacity.clamp(0.0, 1.0);
    Color::rgb(
        component(background.red, foreground.red, opacity),
        component(background.green, foreground.green, opacity),
        component(background.blue, foreground.blue, opacity),
    )
}

pub fn rect(bounds: Bounds) -> Rect {
    Rect::new(
        f64::from(bounds.x),
        f64::from(bounds.y),
        // Preserve the layout extent when a child paints in local coordinates.
        // A float32 addition at a large origin can otherwise change its width.
        f64::from(bounds.x) + f64::from(bounds.width),
        f64::from(bounds.y) + f64::from(bounds.height),
    )
}
