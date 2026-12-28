//! Root appearance policy from the current FlutterDesign `app_theme.dart`.

use super::{AppRadiusPreset, AppTextSpacingPreset};
use ui_core::ColorRole;
use ui_render::Color;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AppThemeOptions {
    pub dark: bool,
    pub desktop_layout: bool,
    pub transparent_window: bool,
    pub windows_font_fallback: bool,
    pub radius_preset: Option<AppRadiusPreset>,
    pub text_spacing_preset: Option<AppTextSpacingPreset>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppMaterialSurfaceTokens {
    pub acrylic_overlay: Color,
    pub mica_surface: Color,
    pub elevated_surface: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppSurfaceHierarchy {
    pub navigation_surface: Color,
    pub navigation_outline: Color,
    pub navigation_selection_surface: Color,
    pub navigation_selection_foreground: Color,
    pub overlay_surface: Color,
    pub overlay_surface_high: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppTheme {
    pub scaffold_surface: Color,
    pub material_surfaces: AppMaterialSurfaceTokens,
    pub surfaces: AppSurfaceHierarchy,
    pub overlay_radius: f64,
    pub text_spacing: Option<(f32, f32)>,
    pub windows_font_families: Option<[&'static str; 2]>,
    pub desktop_layout: bool,
}

impl AppTheme {
    pub const OVERLAY_RADIUS: f64 = 20.0;

    /// Apply the application tokens to an already resolved Material color scheme.
    pub fn create(options: AppThemeOptions, color: impl Fn(ColorRole) -> Color) -> Self {
        let transparent = options.transparent_window;
        let surface = color(ColorRole::Surface);
        let low = color(ColorRole::SurfaceContainerLow);
        let high = color(ColorRole::SurfaceContainerHigh);
        let outline = color(ColorRole::OutlineVariant);
        let primary = color(ColorRole::Primary);
        let material_surfaces = AppMaterialSurfaceTokens {
            acrylic_overlay: low.with_alpha(if transparent { 0.58 } else { 1.0 }),
            mica_surface: surface.with_alpha(if transparent { 0.42 } else { 1.0 }),
            elevated_surface: high,
        };
        let (selection, foreground) = if options.desktop_layout {
            (color(ColorRole::NavigationSelection), primary)
        } else {
            (
                color(ColorRole::SecondaryContainer),
                color(ColorRole::OnSecondaryContainer),
            )
        };
        Self {
            scaffold_surface: if transparent {
                Color::rgba(0, 0, 0, 0)
            } else {
                surface
            },
            material_surfaces,
            surfaces: AppSurfaceHierarchy {
                navigation_surface: match (transparent, options.desktop_layout) {
                    (true, true) => low.with_alpha(0.0),
                    (true, false) => low.with_alpha(0.72),
                    _ => low,
                },
                navigation_outline: outline.with_alpha(if transparent { 0.72 } else { 1.0 }),
                navigation_selection_surface: selection,
                navigation_selection_foreground: foreground,
                overlay_surface: high,
                overlay_surface_high: color(ColorRole::SurfaceContainerHighest),
            },
            overlay_radius: options
                .radius_preset
                .map_or(Self::OVERLAY_RADIUS, AppRadiusPreset::radius),
            text_spacing: options
                .text_spacing_preset
                .map(AppTextSpacingPreset::spacing),
            windows_font_families: options
                .windows_font_fallback
                .then_some(["Segoe UI", "Microsoft YaHei UI"]),
            desktop_layout: options.desktop_layout,
        }
    }
}

#[test]
fn desktop_acrylic_preserves_opaque_selection_and_dialogs() {
    let scheme = |role| match role {
        ColorRole::NavigationSelection => Color::rgb(215, 231, 248),
        ColorRole::SurfaceContainerHigh => Color::rgb(239, 239, 245),
        ColorRole::SurfaceContainerHighest => Color::rgb(232, 232, 238),
        _ => Color::rgb(250, 250, 252),
    };
    for desktop_layout in [false, true] {
        let theme = AppTheme::create(
            AppThemeOptions {
                desktop_layout,
                transparent_window: true,
                windows_font_fallback: true,
                ..Default::default()
            },
            scheme,
        );
        assert_eq!(theme.scaffold_surface.alpha(), 0.0);
        assert_eq!(
            theme.material_surfaces.acrylic_overlay,
            scheme(ColorRole::SurfaceContainerLow).with_alpha(0.58)
        );
        assert_eq!(
            theme.material_surfaces.mica_surface,
            scheme(ColorRole::Surface).with_alpha(0.42)
        );
        assert_eq!(
            theme.surfaces.navigation_surface,
            scheme(ColorRole::SurfaceContainerLow).with_alpha(if desktop_layout {
                0.0
            } else {
                0.72
            })
        );
        assert_eq!(
            theme.surfaces.navigation_selection_surface,
            scheme(if desktop_layout {
                ColorRole::NavigationSelection
            } else {
                ColorRole::SecondaryContainer
            })
        );
        assert_eq!(
            theme.surfaces.overlay_surface,
            scheme(ColorRole::SurfaceContainerHigh)
        );
        assert_eq!(
            theme.surfaces.overlay_surface_high,
            scheme(ColorRole::SurfaceContainerHighest)
        );
        assert_eq!(
            theme.windows_font_families,
            Some(["Segoe UI", "Microsoft YaHei UI"])
        );
        assert_eq!(theme.overlay_radius, 20.0);
    }
}
