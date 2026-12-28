//! The page palette follows Flutter AppFileManager.managerTheme. Do not
//! replace the host's system accent or the rest of the window's theme.
use super::*;

impl Theme {
    pub fn file_manager(mut config: ThemeConfig, accent: Option<[u8; 3]>, black: bool) -> Self {
        config.seed = accent.unwrap_or([0, 102, 139]);
        config.color_variant = AppColorVariant::TonalSpot;
        let mut theme = Self::new(config);
        let s = &mut theme.scheme;
        if !config.dark && accent.is_none() {
            s.primary = Rgb::new(0, 102, 139);
            s.on_primary = Rgb::new(255, 255, 255);
            s.on_surface = Rgb::new(25, 28, 30);
            s.on_surface_variant = Rgb::new(64, 72, 77);
            s.surface = Rgb::new(245, 250, 255);
            s.surface_container = Rgb::new(226, 238, 246);
            s.surface_container_high = Rgb::new(226, 233, 240);
            s.primary_container = Rgb::new(209, 229, 244);
            s.on_primary_container = Rgb::new(0, 30, 46);
            s.secondary_container = Rgb::new(207, 227, 237);
            s.outline = Rgb::new(112, 119, 124);
            s.outline_variant = Rgb::new(196, 199, 197);
        } else if config.dark && black {
            s.surface = Rgb::new(0, 0, 0);
        } else {
            return theme;
        }
        theme.colors =
            AppColorScheme::from_scheme(s, config.dark, config.color_variant, config.contrast);
        theme
    }
}
