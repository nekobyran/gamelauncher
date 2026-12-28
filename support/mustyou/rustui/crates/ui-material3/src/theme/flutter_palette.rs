//! Flutter SDK 3.47.7, packages/flutter/lib/src/material/theme_data.dart.
//! Copyright The Flutter Authors. BSD-3-Clause, see main/docs/third-party/flutter-LICENSE.txt.
use super::*;

impl Theme {
    /// The static Material 3 palette used by ThemeData without a seed.
    /// Theme::new retains the caller's dynamic seed and contrast behavior.
    pub fn flutter_material3(dark: bool) -> Self {
        let config = ThemeConfig {
            dark,
            ..ThemeConfig::default()
        };
        let token = |light: u32, night: u32| {
            let [_, r, g, b] = if dark { night } else { light }.to_be_bytes();
            Rgb::new(r, g, b)
        };
        let scheme = Scheme {
            primary: token(0x6750A4, 0xD0BCFF),
            on_primary: token(0xFFFFFF, 0x381E72),
            primary_container: token(0xEADDFF, 0x4F378B),
            on_primary_container: token(0x4F378B, 0xEADDFF),
            primary_fixed: token(0xEADDFF, 0xEADDFF),
            primary_fixed_dim: token(0xD0BCFF, 0xD0BCFF),
            on_primary_fixed: token(0x21005D, 0x21005D),
            on_primary_fixed_variant: token(0x4F378B, 0x4F378B),
            secondary: token(0x625B71, 0xCCC2DC),
            on_secondary: token(0xFFFFFF, 0x332D41),
            secondary_container: token(0xE8DEF8, 0x4A4458),
            on_secondary_container: token(0x4A4458, 0xE8DEF8),
            secondary_fixed: token(0xE8DEF8, 0xE8DEF8),
            secondary_fixed_dim: token(0xCCC2DC, 0xCCC2DC),
            on_secondary_fixed: token(0x1D192B, 0x1D192B),
            on_secondary_fixed_variant: token(0x4A4458, 0x4A4458),
            tertiary: token(0x7D5260, 0xEFB8C8),
            on_tertiary: token(0xFFFFFF, 0x492532),
            tertiary_container: token(0xFFD8E4, 0x633B48),
            on_tertiary_container: token(0x633B48, 0xFFD8E4),
            tertiary_fixed: token(0xFFD8E4, 0xFFD8E4),
            tertiary_fixed_dim: token(0xEFB8C8, 0xEFB8C8),
            on_tertiary_fixed: token(0x31111D, 0x31111D),
            on_tertiary_fixed_variant: token(0x633B48, 0x633B48),
            error: token(0xB3261E, 0xF2B8B5),
            on_error: token(0xFFFFFF, 0x601410),
            error_container: token(0xF9DEDC, 0x8C1D18),
            on_error_container: token(0x8C1D18, 0xF9DEDC),
            background: token(0xFEF7FF, 0x141218),
            on_background: token(0x1D1B20, 0xE6E0E9),
            surface: token(0xFEF7FF, 0x141218),
            surface_bright: token(0xFEF7FF, 0x3B383E),
            surface_container_lowest: token(0xFFFFFF, 0x0F0D13),
            surface_container_low: token(0xF7F2FA, 0x1D1B20),
            surface_container: token(0xF3EDF7, 0x211F26),
            surface_container_high: token(0xECE6F0, 0x2B2930),
            surface_container_highest: token(0xE6E0E9, 0x36343B),
            surface_dim: token(0xDED8E1, 0x141218),
            on_surface: token(0x1D1B20, 0xE6E0E9),
            surface_variant: token(0xE7E0EC, 0x49454F),
            on_surface_variant: token(0x49454F, 0xCAC4D0),
            outline: token(0x79747E, 0x938F99),
            outline_variant: token(0xCAC4D0, 0x49454F),
            shadow: token(0x000000, 0x000000),
            scrim: token(0x000000, 0x000000),
            inverse_surface: token(0x322F35, 0xE6E0E9),
            inverse_on_surface: token(0xF5EFF7, 0x322F35),
            inverse_primary: token(0xD0BCFF, 0x6750A4),
            surface_tint: token(0x6750A4, 0xD0BCFF),
        };
        let colors =
            AppColorScheme::from_scheme(&scheme, dark, config.color_variant, config.contrast);
        Self {
            config,
            scheme,
            colors,
            device_pixel_ratio: 1.,
        }
    }
}
