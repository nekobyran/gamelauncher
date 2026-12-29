//! Material 3 Expressive tokens and composable native controls.
//!
//! Color generation uses `material-colors` (the Rust port of Google's
//! Material Color Utilities), which keeps HCT, tonal palettes, contrast and
//! dynamic schemes on the same implementation. Shape, typography and size
//! tokens are renderer-independent values consumed by native views or hosts.

mod material_button;
pub use material_button::{
    AppExpressiveIconButton, AppIconButtonVariant, AppIconButtonWidth, AppMaterialButton,
    AppMaterialButtonShape, AppMaterialButtonVariant,
};

use material_colors::{
    color::Rgb,
    dynamic_color::{DynamicScheme, Variant},
    hct::Hct,
    scheme::Scheme,
};
use ui_core::{
    ColorRole, CornerRadii, Direction, Layout, MaterialIcon, TextFormat, TextOverflow, View,
    Widget,
    model::{ButtonStyle, HitTargetStyle},
};
use ui_render::{BezPath, Color, Point, Rect, Scene, Shape, TextStyle};

/// Dynamic scheme family used when deriving a theme from a seed color.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AppColorVariant {
    #[default]
    TonalSpot,
    Expressive,
    Vibrant,
    Neutral,
}

impl AppColorVariant {
    pub const ALL: [Self; 4] = [
        Self::TonalSpot,
        Self::Expressive,
        Self::Vibrant,
        Self::Neutral,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::TonalSpot => "Tonal Spot",
            Self::Expressive => "Expressive",
            Self::Vibrant => "Vibrant",
            Self::Neutral => "Neutral",
        }
    }

    pub const fn scheme_variant(self) -> Variant {
        match self {
            Self::TonalSpot => Variant::TonalSpot,
            Self::Expressive => Variant::Expressive,
            Self::Vibrant => Variant::Vibrant,
            Self::Neutral => Variant::Neutral,
        }
    }
}

/// Complete Material 3 color roles, including fixed, surface and inverse
/// families, plus explicit application success/warning/info extensions.
#[derive(Clone, Debug, PartialEq)]
pub struct AppColorScheme {
    pub dark: bool,
    pub variant: AppColorVariant,
    pub contrast_level: f64,
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub inverse_primary: Color,
    pub primary_fixed: Color,
    pub primary_fixed_dim: Color,
    pub on_primary_fixed: Color,
    pub on_primary_fixed_variant: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,
    pub secondary_fixed: Color,
    pub secondary_fixed_dim: Color,
    pub on_secondary_fixed: Color,
    pub on_secondary_fixed_variant: Color,
    pub tertiary: Color,
    pub on_tertiary: Color,
    pub tertiary_container: Color,
    pub on_tertiary_container: Color,
    pub tertiary_fixed: Color,
    pub tertiary_fixed_dim: Color,
    pub on_tertiary_fixed: Color,
    pub on_tertiary_fixed_variant: Color,
    pub error: Color,
    pub on_error: Color,
    pub error_container: Color,
    pub on_error_container: Color,
    pub surface_dim: Color,
    pub surface: Color,
    pub surface_tint: Color,
    pub surface_bright: Color,
    pub surface_container_lowest: Color,
    pub surface_container_low: Color,
    pub surface_container: Color,
    pub surface_container_high: Color,
    pub surface_container_highest: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
    pub outline_variant: Color,
    pub inverse_surface: Color,
    pub inverse_on_surface: Color,
    pub surface_variant: Color,
    pub background: Color,
    pub on_background: Color,
    pub shadow: Color,
    pub scrim: Color,
    pub success: Color,
    pub on_success: Color,
    pub success_container: Color,
    pub on_success_container: Color,
    pub warning: Color,
    pub on_warning: Color,
    pub warning_container: Color,
    pub on_warning_container: Color,
    pub info: Color,
    pub on_info: Color,
    pub info_container: Color,
    pub on_info_container: Color,
}

impl AppColorScheme {
    /// Generates all roles with HCT palettes. Contrast is clamped to the
    /// Material dynamic-color range -1..=1.
    pub fn from_seed(
        seed: [u8; 3],
        dark: bool,
        contrast_level: f64,
        variant: AppColorVariant,
    ) -> Self {
        let source = Rgb::new(seed[0], seed[1], seed[2]);
        let dynamic = DynamicScheme::by_variant(
            source,
            &variant.scheme_variant(),
            dark,
            Some(contrast_level.clamp(-1.0, 1.0)),
        );
        Self::from_scheme(
            &Scheme::from(dynamic),
            dark,
            variant,
            contrast_level.clamp(-1.0, 1.0),
        )
    }

    pub fn from_theme_config(config: &crate::ThemeConfig) -> Self {
        Self::from_seed(
            config.seed,
            config.dark,
            config.contrast,
            config.color_variant,
        )
    }

    pub(crate) fn from_scheme(
        s: &Scheme,
        dark: bool,
        variant: AppColorVariant,
        contrast_level: f64,
    ) -> Self {
        let c = |value: Rgb| Color::rgb(value.red, value.green, value.blue);
        let success = tonal_pair(145.0, 56.0, dark);
        let warning = tonal_pair(80.0, 72.0, dark);
        let info = tonal_pair(245.0, 48.0, dark);
        Self {
            dark,
            variant,
            contrast_level,
            primary: c(s.primary),
            on_primary: c(s.on_primary),
            primary_container: c(s.primary_container),
            on_primary_container: c(s.on_primary_container),
            inverse_primary: c(s.inverse_primary),
            primary_fixed: c(s.primary_fixed),
            primary_fixed_dim: c(s.primary_fixed_dim),
            on_primary_fixed: c(s.on_primary_fixed),
            on_primary_fixed_variant: c(s.on_primary_fixed_variant),
            secondary: c(s.secondary),
            on_secondary: c(s.on_secondary),
            secondary_container: c(s.secondary_container),
            on_secondary_container: c(s.on_secondary_container),
            secondary_fixed: c(s.secondary_fixed),
            secondary_fixed_dim: c(s.secondary_fixed_dim),
            on_secondary_fixed: c(s.on_secondary_fixed),
            on_secondary_fixed_variant: c(s.on_secondary_fixed_variant),
            tertiary: c(s.tertiary),
            on_tertiary: c(s.on_tertiary),
            tertiary_container: c(s.tertiary_container),
            on_tertiary_container: c(s.on_tertiary_container),
            tertiary_fixed: c(s.tertiary_fixed),
            tertiary_fixed_dim: c(s.tertiary_fixed_dim),
            on_tertiary_fixed: c(s.on_tertiary_fixed),
            on_tertiary_fixed_variant: c(s.on_tertiary_fixed_variant),
            error: c(s.error),
            on_error: c(s.on_error),
            error_container: c(s.error_container),
            on_error_container: c(s.on_error_container),
            surface_dim: c(s.surface_dim),
            surface: c(s.surface),
            surface_tint: c(s.surface_tint),
            surface_bright: c(s.surface_bright),
            surface_container_lowest: c(s.surface_container_lowest),
            surface_container_low: c(s.surface_container_low),
            surface_container: c(s.surface_container),
            surface_container_high: c(s.surface_container_high),
            surface_container_highest: c(s.surface_container_highest),
            on_surface: c(s.on_surface),
            on_surface_variant: c(s.on_surface_variant),
            outline: c(s.outline),
            outline_variant: c(s.outline_variant),
            inverse_surface: c(s.inverse_surface),
            inverse_on_surface: c(s.inverse_on_surface),
            surface_variant: c(s.surface_variant),
            background: c(s.background),
            on_background: c(s.on_background),
            shadow: c(s.shadow),
            scrim: c(s.scrim),
            success: success.0,
            on_success: success.1,
            success_container: success.2,
            on_success_container: success.3,
            warning: warning.0,
            on_warning: warning.1,
            warning_container: warning.2,
            on_warning_container: warning.3,
            info: info.0,
            on_info: info.1,
            info_container: info.2,
            on_info_container: info.3,
        }
    }
}

fn tonal_pair(hue: f64, chroma: f64, dark: bool) -> (Color, Color, Color, Color) {
    let color = |tone: f64| {
        let rgb: Rgb = Hct::from(hue, chroma, tone).into();
        Color::rgb(rgb.red, rgb.green, rgb.blue)
    };
    if dark {
        (color(80.0), color(20.0), color(30.0), color(90.0))
    } else {
        (color(40.0), color(100.0), color(90.0), color(10.0))
    }
}

/// WCAG relative-luminance contrast ratio for two opaque sRGB colors.
pub fn contrast_ratio(first: Color, second: Color) -> f64 {
    fn linear(channel: u8) -> f64 {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    fn luminance(color: Color) -> f64 {
        let [r, g, b, _] = color.to_rgba8();
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }
    let a = luminance(first);
    let b = luminance(second);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppContrastPair {
    pub name: &'static str,
    pub foreground: Color,
    pub background: Color,
    pub minimum: f64,
    pub ratio: f64,
}

impl AppContrastPair {
    pub fn passes(&self) -> bool {
        self.ratio + 1e-9 >= self.minimum
    }
}

impl AppColorScheme {
    /// Critical text/icon pairs used for theme diagnostics and Gallery.
    pub fn contrast_audit(&self) -> Vec<AppContrastPair> {
        let pairs = [
            ("onPrimary / primary", self.on_primary, self.primary, 4.5),
            (
                "onPrimaryContainer / primaryContainer",
                self.on_primary_container,
                self.primary_container,
                4.5,
            ),
            (
                "onSecondary / secondary",
                self.on_secondary,
                self.secondary,
                4.5,
            ),
            ("onSurface / surface", self.on_surface, self.surface, 4.5),
            (
                "onSurfaceVariant / surfaceContainerHighest",
                self.on_surface_variant,
                self.surface_container_highest,
                4.5,
            ),
            ("error / surface", self.error, self.surface, 4.5),
            ("onError / error", self.on_error, self.error, 4.5),
            (
                "onSuccessContainer / successContainer",
                self.on_success_container,
                self.success_container,
                4.5,
            ),
            (
                "onWarningContainer / warningContainer",
                self.on_warning_container,
                self.warning_container,
                4.5,
            ),
            (
                "onInfoContainer / infoContainer",
                self.on_info_container,
                self.info_container,
                4.5,
            ),
        ];
        pairs
            .into_iter()
            .map(|(name, foreground, background, minimum)| AppContrastPair {
                name,
                foreground,
                background,
                minimum,
                ratio: contrast_ratio(foreground, background),
            })
            .collect()
    }
}

/// Surface roles whose corner radii are distinct in Material 3 Expressive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppShapeRole {
    DesktopPanel,
    Input,
    Overlay,
    Card,
    Button,
    FloatingToolbar,
    Fab,
    Dialog,
}

pub struct AppShapeTokens;

impl AppShapeTokens {
    /// Compact preset radius; this is not the default settings card token.
    pub const COMPACT_PRESET: f64 = 12.0;
    pub const DESKTOP_PANEL: f64 = 10.0;
    pub const INPUT: f64 = 16.0;
    pub const OVERLAY: f64 = 20.0;
    pub const CARD: f64 = 24.0;
    pub const FAB_SMALL: f64 = 12.0;
    pub const FAB_MEDIUM: f64 = 16.0;
    pub const FAB_LARGE: f64 = 28.0;

    pub const fn role(role: AppShapeRole) -> AppShapeSpec {
        match role {
            AppShapeRole::DesktopPanel => AppShapeSpec::rounded(Self::DESKTOP_PANEL),
            AppShapeRole::Input => AppShapeSpec::rounded(Self::INPUT),
            AppShapeRole::Overlay | AppShapeRole::Dialog => AppShapeSpec::rounded(Self::OVERLAY),
            AppShapeRole::Card => AppShapeSpec::rounded(Self::CARD),
            AppShapeRole::Button => AppShapeSpec::capsule(),
            AppShapeRole::FloatingToolbar => AppShapeSpec::rounded(Self::INPUT),
            AppShapeRole::Fab => AppShapeSpec::rounded(Self::FAB_MEDIUM),
        }
    }
}

/// Shared corner, capsule, attachment/concavity and decorative values. Path
/// interpolation, fill, stroke, hit testing and clipping all consume this one
/// representation, so animated states cannot drift apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppShapeSpec {
    pub top_left: f64,
    pub top_right: f64,
    pub bottom_right: f64,
    pub bottom_left: f64,
    /// 0 keeps fixed radii; 1 blends every corner to a half-height capsule.
    pub capsule: f64,
    /// Inward top-center connection depth as a fraction of height.
    pub notch: f64,
    /// Outward bottom-center bulge as a fraction of height.
    pub lobe: f64,
}

impl AppShapeSpec {
    pub const fn rounded(radius: f64) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
            capsule: 0.0,
            notch: 0.0,
            lobe: 0.0,
        }
    }
    pub const fn capsule() -> Self {
        Self {
            top_left: 0.0,
            top_right: 0.0,
            bottom_right: 0.0,
            bottom_left: 0.0,
            capsule: 1.0,
            notch: 0.0,
            lobe: 0.0,
        }
    }
    /// Different corner families for expressive grouping and cards.
    pub const fn asymmetric() -> Self {
        Self {
            top_left: 28.0,
            top_right: 12.0,
            bottom_right: 28.0,
            bottom_left: 12.0,
            capsule: 0.0,
            notch: 0.0,
            lobe: 0.0,
        }
    }
    /// Leading segment of a connected pair in left-to-right layout.
    pub const fn connected() -> Self {
        Self {
            top_left: 12.0,
            top_right: 4.0,
            bottom_right: 4.0,
            bottom_left: 12.0,
            capsule: 0.0,
            notch: 0.0,
            lobe: 0.0,
        }
    }
    /// Rounded lower body with an inward top-center concavity.
    pub const fn concave() -> Self {
        Self {
            top_left: 24.0,
            top_right: 24.0,
            bottom_right: 24.0,
            bottom_left: 24.0,
            capsule: 0.0,
            notch: 0.12,
            lobe: 0.0,
        }
    }
    /// Asymmetric corners with an inset top edge and a lower lobe.
    pub const fn decorative() -> Self {
        Self {
            top_left: 32.0,
            top_right: 12.0,
            bottom_right: 28.0,
            bottom_left: 8.0,
            capsule: 0.05,
            notch: 0.04,
            lobe: 0.08,
        }
    }

    pub fn morph(self, target: Self, progress: f64) -> Self {
        let t = if progress.is_finite() { progress } else { 0.0 };
        let mix = |from: f64, to: f64| from + (to - from) * t;
        if t == 0.0 {
            return self;
        }
        if t == 1.0 {
            return target;
        }
        let capsule = mix(self.capsule, target.capsule);
        // The outline adds the capsule contribution after interpolation.
        // Interpolate the remaining fixed contribution only once.
        let corner = |a: f64, b: f64| {
            if capsule == 1.0 {
                0.0
            } else {
                mix(a * (1.0 - self.capsule), b * (1.0 - target.capsule)) / (1.0 - capsule)
            }
        };
        Self {
            top_left: corner(self.top_left, target.top_left),
            top_right: corner(self.top_right, target.top_right),
            bottom_right: corner(self.bottom_right, target.bottom_right),
            bottom_left: corner(self.bottom_left, target.bottom_left),
            capsule,
            notch: mix(self.notch, target.notch),
            lobe: mix(self.lobe, target.lobe),
        }
    }

    pub fn path(self, rect: Rect) -> BezPath {
        self.outline(rect).as_bez_path().clone()
    }

    fn outline(self, rect: Rect) -> ui_render::Path {
        let width = rect.width();
        let height = rect.height();
        let mut path = ui_render::Path::new();
        if width <= 0.0 || height <= 0.0 {
            return path;
        }
        let limit = width.min(height) * 0.5;
        let radius = |value: f64| (value + (limit - value) * self.capsule).clamp(0.0, limit);
        let tl = radius(self.top_left);
        let tr = radius(self.top_right);
        let br = radius(self.bottom_right);
        let bl = radius(self.bottom_left);
        let notch = self.notch.clamp(0.0, 0.35) * height;
        let lobe = self.lobe.clamp(0.0, 0.35) * height;
        let mid = rect.center().x;
        let weight = std::f64::consts::FRAC_1_SQRT_2;
        path.move_to((rect.x0 + tl, rect.y0));
        if notch > 0.0 {
            let half = width * 0.16;
            path.line_to(((mid - half).max(rect.x0 + tl), rect.y0));
            path.quad_to(
                (mid, rect.y0 + 2.0 * notch),
                ((mid + half).min(rect.x1 - tr), rect.y0),
            );
        }
        path.line_to((rect.x1 - tr, rect.y0));
        if tr > 0.0 {
            path.conic_to((rect.x1, rect.y0), (rect.x1, rect.y0 + tr), weight);
        }
        path.line_to((rect.x1, rect.y1 - br));
        if br > 0.0 {
            path.conic_to((rect.x1, rect.y1), (rect.x1 - br, rect.y1), weight);
        }
        if lobe > 0.0 {
            let half = width * 0.18;
            path.line_to(((mid + half).min(rect.x1 - br), rect.y1));
            path.quad_to(
                (mid, rect.y1 + 2.0 * lobe),
                ((mid - half).max(rect.x0 + bl), rect.y1),
            );
        }
        path.line_to((rect.x0 + bl, rect.y1));
        if bl > 0.0 {
            path.conic_to((rect.x0, rect.y1), (rect.x0, rect.y1 - bl), weight);
        }
        path.line_to((rect.x0, rect.y0 + tl));
        if tl > 0.0 {
            path.conic_to((rect.x0, rect.y0), (rect.x0 + tl, rect.y0), weight);
        }
        path.close_path();
        path
    }

    pub fn contains(self, rect: Rect, point: Point) -> bool {
        self.outline(rect).as_bez_path().contains(point)
    }

    pub fn fill(self, scene: &mut Scene, rect: Rect, color: Color) {
        scene.fill_path(self.outline(rect), color);
    }

    pub fn stroke(self, scene: &mut Scene, rect: Rect, color: Color, width: f64) {
        scene.stroke_path(self.outline(rect), color, width.max(0.0));
    }

    pub fn with_clip(self, scene: &mut Scene, rect: Rect, draw: impl FnOnce(&mut Scene)) {
        scene.push_clip_path(self.outline(rect));
        draw(scene);
        scene.pop_clip();
    }

    pub fn focus_ring(self, scene: &mut Scene, rect: Rect, color: Color, width: f64) {
        self.stroke(scene, rect, color, width);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppShapeMorph {
    pub from: AppShapeSpec,
    pub to: AppShapeSpec,
    pub progress: f64,
    pub reverse: bool,
}

impl AppShapeMorph {
    pub fn new(from: AppShapeSpec, to: AppShapeSpec) -> Self {
        Self {
            from,
            to,
            progress: 0.0,
            reverse: false,
        }
    }
    pub fn spec(&self) -> AppShapeSpec {
        self.from.morph(self.to, self.progress)
    }
    pub fn retarget(&mut self, target: AppShapeSpec) {
        let current = self.spec();
        self.from = current;
        self.to = target;
        self.progress = 0.0;
        self.reverse = false;
    }
    pub fn set_progress(&mut self, progress: f64) {
        self.progress = progress;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AppTypeRole {
    DisplayLarge,
    DisplayMedium,
    DisplaySmall,
    HeadlineLarge,
    HeadlineMedium,
    HeadlineSmall,
    TitleLarge,
    TitleMedium,
    TitleSmall,
    BodyLarge,
    BodyMedium,
    BodySmall,
    LabelLarge,
    LabelMedium,
    LabelSmall,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppTypeEmphasis {
    #[default]
    Normal,
    Emphasized,
}

/// Variable-font axes at unit scale. Text shaping resolves optical size
/// after system scaling and ignores axes absent from the selected face.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AppFontAxes {
    pub weight: Option<f32>,
    pub optical_size: Option<f32>,
    pub width: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppTypeStyle {
    pub role: AppTypeRole,
    pub emphasis: AppTypeEmphasis,
    pub size: f64,
    pub line_height: f64,
    pub weight: f64,
    pub letter_spacing: f64,
    pub axes: AppFontAxes,
}

impl AppTypeStyle {
    /// Contrasting emphasis weight; normal roles keep the Material baseline.
    pub fn text_style(self, scale: f64) -> TextStyle {
        TextStyle {
            size: (self.size * scale) as f32,
            weight: self.weight as f32,
            letter_spacing: self.letter_spacing as f32,
            line_height: Some((self.line_height / self.size) as f32),
        }
    }
}

pub struct AppTypographyScale;

impl AppTypographyScale {
    pub fn style(role: AppTypeRole, emphasis: AppTypeEmphasis) -> AppTypeStyle {
        use AppTypeRole::*;
        let (size, line, base, tracking) = match role {
            DisplayLarge => (57.0, 64.0, 400.0, -0.25),
            DisplayMedium => (45.0, 52.0, 400.0, 0.0),
            DisplaySmall => (36.0, 44.0, 400.0, 0.0),
            HeadlineLarge => (32.0, 40.0, 400.0, 0.0),
            HeadlineMedium => (28.0, 36.0, 400.0, 0.0),
            HeadlineSmall => (24.0, 32.0, 400.0, 0.0),
            TitleLarge => (22.0, 28.0, 400.0, 0.0),
            TitleMedium => (16.0, 24.0, 500.0, 0.15),
            TitleSmall => (14.0, 20.0, 500.0, 0.1),
            BodyLarge => (16.0, 24.0, 400.0, 0.5),
            BodyMedium => (14.0, 20.0, 400.0, 0.25),
            BodySmall => (12.0, 16.0, 400.0, 0.4),
            LabelLarge => (14.0, 20.0, 500.0, 0.1),
            LabelMedium => (12.0, 16.0, 500.0, 0.5),
            LabelSmall => (11.0, 16.0, 500.0, 0.5),
        };
        let weight = if emphasis == AppTypeEmphasis::Emphasized {
            700.0
        } else {
            base
        };
        AppTypeStyle {
            role,
            emphasis,
            size,
            line_height: line,
            weight,
            letter_spacing: tracking,
            axes: AppFontAxes {
                weight: Some(weight as f32),
                optical_size: Some(size as f32),
                width: None,
            },
        }
    }

    pub fn all(emphasis: AppTypeEmphasis) -> [AppTypeStyle; 15] {
        use AppTypeRole::*;
        [
            Self::style(DisplayLarge, emphasis),
            Self::style(DisplayMedium, emphasis),
            Self::style(DisplaySmall, emphasis),
            Self::style(HeadlineLarge, emphasis),
            Self::style(HeadlineMedium, emphasis),
            Self::style(HeadlineSmall, emphasis),
            Self::style(TitleLarge, emphasis),
            Self::style(TitleMedium, emphasis),
            Self::style(TitleSmall, emphasis),
            Self::style(BodyLarge, emphasis),
            Self::style(BodyMedium, emphasis),
            Self::style(BodySmall, emphasis),
            Self::style(LabelLarge, emphasis),
            Self::style(LabelMedium, emphasis),
            Self::style(LabelSmall, emphasis),
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppButtonSize {
    ExtraSmall,
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl AppButtonSize {
    pub const ALL: [Self; 5] = [
        Self::ExtraSmall,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::ExtraLarge,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppButtonTokens {
    pub height: f32,
    pub horizontal_padding: f32,
    pub icon_size: f32,
    pub label_size: f32,
    pub gap: f32,
}

pub struct AppSizeTokens;

impl AppSizeTokens {
    pub const fn button(size: AppButtonSize) -> AppButtonTokens {
        match size {
            AppButtonSize::ExtraSmall => AppButtonTokens {
                height: 32.0,
                horizontal_padding: 12.0,
                icon_size: 20.0,
                label_size: 14.0,
                gap: 6.0,
            },
            AppButtonSize::Small => AppButtonTokens {
                height: 40.0,
                horizontal_padding: 16.0,
                icon_size: 20.0,
                label_size: 14.0,
                gap: 8.0,
            },
            AppButtonSize::Medium => AppButtonTokens {
                height: 48.0,
                horizontal_padding: 24.0,
                icon_size: 24.0,
                label_size: 16.0,
                gap: 8.0,
            },
            AppButtonSize::Large => AppButtonTokens {
                height: 56.0,
                horizontal_padding: 32.0,
                icon_size: 24.0,
                label_size: 16.0,
                gap: 8.0,
            },
            AppButtonSize::ExtraLarge => AppButtonTokens {
                height: 64.0,
                horizontal_padding: 40.0,
                icon_size: 28.0,
                label_size: 16.0,
                gap: 10.0,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppFabSize {
    Small,
    #[default]
    Medium,
    Large,
    Extended,
}

impl AppFabSize {
    pub const fn height(self) -> f32 {
        match self {
            Self::Small => 40.0,
            Self::Medium => 56.0,
            Self::Large => 96.0,
            Self::Extended => 56.0,
        }
    }
    pub const fn width(self, extended: bool) -> Option<f32> {
        match self {
            Self::Small => Some(40.0),
            Self::Medium => Some(56.0),
            Self::Large => Some(96.0),
            Self::Extended => {
                if extended {
                    Some(128.0)
                } else {
                    None
                }
            }
        }
    }
    pub const fn radius(self) -> f64 {
        match self {
            Self::Small => AppShapeTokens::FAB_SMALL,
            Self::Medium | Self::Extended => AppShapeTokens::FAB_MEDIUM,
            Self::Large => AppShapeTokens::FAB_LARGE,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppExpressiveButton {
    pub label: String,
    pub icon: Option<MaterialIcon>,
    pub style: ButtonStyle,
    pub size: AppButtonSize,
    pub selected: bool,
    pub disabled: bool,
    pub loading: bool,
    pub width: Option<f32>,
}

impl AppExpressiveButton {
    pub fn new(label: impl Into<String>, style: ButtonStyle) -> Self {
        Self {
            label: label.into(),
            icon: None,
            style,
            size: AppButtonSize::Medium,
            selected: false,
            disabled: false,
            loading: false,
            width: None,
        }
    }
    /// Loading replaces this decorative icon without moving the label.
    pub const fn icon(mut self, icon: MaterialIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub const fn size(mut self, size: AppButtonSize) -> Self {
        self.size = size;
        self
    }
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub const fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }
    pub const fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn measured_icon_view(
        &self,
        key: impl Into<String>,
        font: &mut ui_render::CpuRenderer,
        scale: f32,
        max_width: f32,
    ) -> View {
        let mut view = self.material_icon_view(key);
        let format = view.text_format.expect("expressive button typography");
        let style = TextStyle {
            size: format.font_size.expect("expressive button font size") * scale,
            line_height: format.line_height,
            letter_spacing: format.letter_spacing,
            weight: format.weight,
        };
        let width = font.intrinsic_label_width(&self.label, style);
        let inset = view.button_inset.expect("expressive button padding");
        let indicator = if self.icon.is_some() || self.loading {
            ui_core::model::BUTTON_LOADING_WIDTH
        } else {
            0.0
        };
        view.layout.width = Some((width + 2.0 * inset + indicator).max(64.0).min(max_width));
        view
    }

    /// Material 3 TextButton.icon uses 12/16 dp padding. FilledButton.icon
    /// and OutlinedButton.icon use 16/24 dp. Keep both the total and bias.
    pub fn material_icon_view(&self, key: impl Into<String>) -> View {
        let mut view = self.view(key);
        if self.icon.is_some() {
            let (inset, bias) = match self.style {
                ButtonStyle::Text => (14.0, 2.0),
                ButtonStyle::Filled | ButtonStyle::Outlined => (20.0, 4.0),
                _ => return view,
            };
            view.button_inset = Some(inset);
            view.button_visual
                .as_mut()
                .expect("expressive button visual")
                .leading_bias = bias;
        }
        view
    }

    pub fn view(&self, key: impl Into<String>) -> View {
        let tokens = AppSizeTokens::button(self.size);
        let role = if tokens.height < 48.0 {
            AppTypeRole::LabelLarge
        } else {
            AppTypeRole::TitleMedium
        };
        let emphasis = if self.selected {
            AppTypeEmphasis::Emphasized
        } else {
            AppTypeEmphasis::Normal
        };
        let typography = AppTypographyScale::style(role, emphasis);
        let mut view = View::button(key, self.label.clone(), self.style)
            .with_layout(Layout {
                width: self.width.map(|width| width.max(48.0)),
                height: Some(tokens.height.max(48.0)),
                min_height: 48.0,
                ..Layout::default()
            })
            .with_button_visual(ui_core::ButtonVisual {
                leading_bias: 0.0,
                // The painter intersects this maximum with the measured width.
                size: ui_core::Size::new(self.width.unwrap_or(f32::MAX), tokens.height),
                label_size: tokens.label_size,
                outline_width: 1.0,
                device_pixel_ratio: 1.0,
            })
            .with_text_format(TextFormat {
                font_size: Some(tokens.label_size),
                platform_even_leading: true,
                weight: typography.weight as f32,
                letter_spacing: typography.letter_spacing as f32,
                line_height: Some((typography.line_height / typography.size) as f32),
                overflow: TextOverflow::Ellipsis,
                ..TextFormat::default()
            })
            .disabled(self.disabled || self.loading)
            .with_animated_button_hover();
        view.button_inset = Some(tokens.horizontal_padding);
        if !self.loading {
            view.button_leading_icon = self.icon;
        }
        let radius = tokens.height * 0.5;
        view.clip_radii = Some(CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_left: radius,
            bottom_right: radius,
        });
        view.button_press_radius = Some(8.0);
        if self.selected {
            view = view.with_semantic_selected(true);
        }
        if self.loading {
            view.button_loading = true;
            view = view.with_semantic_value("loading");
        }
        view
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppFabVariant {
    Primary,
    Secondary,
    Tertiary,
    Surface,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppFloatingActionButton {
    pub label: String,
    pub icon: MaterialIcon,
    pub variant: AppFabVariant,
    pub size: AppFabSize,
    pub disabled: bool,
}

impl AppFloatingActionButton {
    pub fn new(label: impl Into<String>, icon: MaterialIcon) -> Self {
        Self {
            label: label.into(),
            icon,
            variant: AppFabVariant::Primary,
            size: AppFabSize::Medium,
            disabled: false,
        }
    }
    pub const fn variant(mut self, variant: AppFabVariant) -> Self {
        self.variant = variant;
        self
    }
    pub const fn size(mut self, size: AppFabSize) -> Self {
        self.size = size;
        self
    }
    pub fn view(&self, key: impl Into<String>) -> View {
        let key = key.into();
        let extended = self.size == AppFabSize::Extended;
        let height = self.size.height();
        let radius = self.size.radius() as f32;
        let (background, foreground) = match self.variant {
            AppFabVariant::Primary => (ColorRole::PrimaryContainer, ColorRole::OnPrimaryContainer),
            AppFabVariant::Secondary => (
                ColorRole::SecondaryContainer,
                ColorRole::OnSecondaryContainer,
            ),
            AppFabVariant::Tertiary => {
                (ColorRole::TertiaryContainer, ColorRole::OnTertiaryContainer)
            }
            AppFabVariant::Surface => (ColorRole::SurfaceContainerHigh, ColorRole::Primary),
        };
        let size = if self.size == AppFabSize::Large {
            36.0
        } else {
            24.0
        };
        let spacer = |name: &str, width| {
            View::group(format!("{key}.{name}"), [])
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        let target = height.max(48.0);
        let inset = (target - size) / 2.0;
        let mut content = vec![
            spacer("start", inset),
            View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon: self.icon,
                    size,
                    color: foreground,
                },
            )
            .with_layout(Layout {
                width: Some(size),
                height: Some(size),
                ..Layout::default()
            })
            .with_text_format(TextFormat {
                disabled_foreground: Some(foreground),
                ..TextFormat::default()
            })
            .with_semantics_excluded(),
        ];
        if extended {
            content.push(spacer("gap", 8.0));
            content.push(
                View::new(
                    format!("{key}.label"),
                    Widget::Text {
                        text: self.label.clone(),
                        size: 14.0,
                        color: foreground,
                        heading: false,
                    },
                )
                .with_text_format(TextFormat {
                    disabled_foreground: Some(foreground),
                    weight: 500.0,
                    line_height: Some(20.0 / 14.0),
                    letter_spacing: 0.1,
                    overflow: TextOverflow::Ellipsis,
                    ..TextFormat::default()
                })
                .with_semantics_excluded(),
            );
        }
        content.push(spacer("end", if extended { 20.0 } else { inset }));
        let mut ink = HitTargetStyle::new(foreground, radius, 0.08, 0.1, 0.1)
            .with_keyboard_focus_only()
            .with_ink_overlay(foreground, 26);
        let padding = (target - height) * 0.5;
        if padding > 0.0 {
            ink = ink.with_bounds(ui_core::Bounds::new(padding, padding, height, height));
        }
        let action = View::new(
            key.clone(),
            Widget::HitTarget {
                label: self.label.clone(),
            },
        )
        .with_layout(Layout {
            direction: Direction::Row,
            height: Some(target),
            ..Layout::default()
        })
        .with_hit_target_style(ink)
        .with_children(content)
        .disabled(self.disabled);
        let mut surface = View::new(
            format!("{key}.surface"),
            Widget::Surface {
                color: background,
                radius,
            },
        )
        .with_layout(Layout {
            width: self.size.width(false),
            height: Some(height),
            min_height: height,
            ..Layout::default()
        })
        .with_physical_shadow(ui_core::model::PhysicalShadow {
            elevation: 6.0,
            color: ColorRole::Shadow,
            alpha: 1.0,
            transparent_occluder: false,
        });
        if padding == 0.0 {
            return surface.with_children([action]);
        }
        surface.layout.absolute = Some(ui_core::AbsolutePosition {
            left: padding,
            top: padding,
        });
        View::group(format!("{key}.touch"), [surface, action]).with_layout(Layout {
            width: Some(target),
            height: Some(target),
            ..Layout::default()
        })
    }
}

fn connected_segment(mut view: View, index: usize, count: usize, inner: f32, rtl: bool) -> View {
    view.layout.rtl = rtl;
    let index = if rtl { count - 1 - index } else { index };
    let radius = view
        .button_visual
        .expect("expressive button metrics")
        .size
        .height
        * 0.5;
    let left = if index == 0 { radius } else { inner };
    let right = if index + 1 == count { radius } else { inner };
    view.with_clip_radii(CornerRadii {
        top_left: left,
        bottom_left: left,
        top_right: right,
        bottom_right: right,
    })
}

/// Connects same-size expressive buttons while preserving one focus target
/// per action. Selection is expressed through each button's semantic state.
#[derive(Clone, Debug)]
pub struct AppConnectedButtonGroup {
    pub actions: Vec<AppExpressiveButton>,
    pub size: AppButtonSize,
    pub style: ButtonStyle,
    pub gap: f32,
}

impl AppConnectedButtonGroup {
    pub fn new(actions: impl IntoIterator<Item = AppExpressiveButton>) -> Self {
        Self {
            actions: actions.into_iter().collect(),
            size: AppButtonSize::Medium,
            style: ButtonStyle::Outlined,
            gap: 2.0,
        }
    }
    pub fn view(&self, key: &str) -> View {
        self.view_directional(key, false)
    }

    /// Mirror the visual edges and row order without changing focus keys.
    pub fn view_directional(&self, key: &str, rtl: bool) -> View {
        let children = self
            .actions
            .iter()
            .enumerate()
            .map(|(index, action)| {
                let mut action = action.clone();
                action.size = self.size;
                action.style = self.style;
                connected_segment(
                    action.view(format!("{key}.{index}")),
                    index,
                    self.actions.len(),
                    4.0,
                    rtl,
                )
            })
            .collect::<Vec<_>>();
        View::group(key, children).with_layout(Layout {
            direction: Direction::Row,
            rtl,
            gap: self.gap,
            ..Layout::default()
        })
    }
}

/// The caller owns both the stable identifiers and the selected values.
/// Reordering the options does not change the keys used for input and focus.
pub struct AppButtonSegments<'a> {
    pub options: &'a [(String, AppExpressiveButton)],
    pub selected: &'a std::collections::BTreeSet<String>,
    pub multi_select: bool,
}

impl AppConnectedButtonGroup {
    pub fn segments<'a>(
        options: &'a [(String, AppExpressiveButton)],
        selected: &'a std::collections::BTreeSet<String>,
        multi_select: bool,
    ) -> AppButtonSegments<'a> {
        AppButtonSegments {
            options,
            selected,
            multi_select,
        }
    }
}

impl AppButtonSegments<'_> {
    pub fn view(&self, key: &str) -> View {
        self.view_directional(key, false)
    }

    /// Mirror the visual edges and row order without changing focus keys.
    pub fn view_directional(&self, key: &str, rtl: bool) -> View {
        let segments = self
            .options
            .iter()
            .enumerate()
            .map(|(index, (value, action))| {
                let selected = self.selected.contains(value);
                let mut item = action.clone().selected(false).size(AppButtonSize::Small);
                item.style = if selected {
                    ButtonStyle::Tonal
                } else {
                    ButtonStyle::Outlined
                };
                let mut view = item
                    .view(format!("{key}.{value}"))
                    .with_semantic_selected(selected);
                if let Some(format) = view.text_format.as_mut() {
                    format.rtl = Some(rtl);
                    format.platform_even_leading = true;
                }
                view.segment = Some(ui_core::model::SegmentVisual {
                    index,
                    count: self.options.len(),
                    previous_disabled: index > 0 && {
                        let previous = &self.options[index - 1].1;
                        previous.disabled || previous.loading
                    },
                });
                view.button_press_radius = None;
                if selected && !action.loading {
                    view.button_leading_icon = Some(MaterialIcon::Check);
                }
                let column = if rtl {
                    self.options.len() - index
                } else {
                    index + 1
                };
                view.layout.grid_cell = Some((1, i16::try_from(column).expect("segment column")));
                connected_segment(view, index, self.options.len(), 0.0, rtl)
            });
        View::group(key, segments).with_layout(Layout {
            direction: Direction::Grid,
            columns: u16::try_from(self.options.len().max(1)).expect("segment count"),
            rtl,
            ..Layout::default()
        })
    }

    /// Returns a proposed set only. The host decides whether to accept it.
    pub fn selection_change(
        &self,
        base: &str,
        command: &ui_core::Command,
    ) -> Option<std::collections::BTreeSet<String>> {
        let ui_core::Command::Click { key } = command else {
            return None;
        };
        let value = key.strip_prefix(base)?.strip_prefix('.')?;
        let (_, item) = self.options.iter().find(|(id, _)| id == value)?;
        if item.disabled || item.loading {
            return None;
        }
        if !self.multi_select {
            return (!self.selected.contains(value)).then(|| [value.to_owned()].into());
        }
        let mut next = self.selected.clone();
        if !next.insert(value.to_owned()) {
            next.remove(value);
        }
        (!next.is_empty()).then_some(next)
    }
}

/// Main action plus a separately focusable trailing menu action.
#[derive(Clone, Debug, PartialEq)]
pub struct AppSplitButton {
    pub main: AppExpressiveButton,
    pub menu_label: String,
    pub size: AppButtonSize,
    pub menu_open: bool,
}

impl AppSplitButton {
    pub fn new(main: AppExpressiveButton) -> Self {
        let size = main.size;
        Self {
            main,
            menu_label: "更多操作".into(),
            size,
            menu_open: false,
        }
    }
    pub fn view(&self, key: &str) -> View {
        self.view_with_menu(key, true, false)
    }

    /// The menu remains usable when only the main operation is unavailable.
    pub fn view_with_menu(&self, key: &str, has_entries: bool, rtl: bool) -> View {
        let tokens = AppSizeTokens::button(self.size);
        let height = tokens.height.max(48.0);
        let (left, right) = if rtl { (12.0, 4.0) } else { (4.0, 12.0) };
        let corners = CornerRadii {
            top_left: left,
            bottom_left: left,
            top_right: right,
            bottom_right: right,
        };
        let start = CornerRadii {
            top_left: right,
            bottom_left: right,
            top_right: left,
            bottom_right: left,
        };
        let mut action = self.main.clone();
        action.size = self.size;
        action.style = if action.selected {
            ButtonStyle::Filled
        } else {
            ButtonStyle::Tonal
        };
        let mut hit = action.view(format!("{key}.main")).with_clip_radii(start);
        hit.layout.rtl = rtl;
        let main = View::group(format!("{key}.main-surface"), [hit]).with_layout(Layout {
            grow: 1.0,
            height: Some(height),
            ..Layout::default()
        });
        let square = Layout {
            width: Some(48.0),
            height: Some(48.0),
            ..Layout::default()
        };
        let arrow = View::new(
            format!("{key}.arrow"),
            Widget::Icon {
                icon: MaterialIcon::ArrowDropDown,
                size: 24.0,
                color: if has_entries {
                    ColorRole::OnSecondaryContainer
                } else {
                    ColorRole::OnSurface
                },
            },
        )
        .with_semantics_excluded();
        let mut hit = View::new(
            format!("{key}.menu"),
            Widget::HitTarget {
                label: self.menu_label.clone(),
            },
        )
        .with_semantic_expanded(has_entries && self.menu_open)
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSecondaryContainer,
            0.0,
            0.08,
            0.1,
            0.1,
        ))
        .with_layout(square.clone())
        .with_children([arrow])
        .disabled(!has_entries);
        hit.layout.padding = 12.0;
        let mut menu = View::new(
            format!("{key}.menu-surface"),
            Widget::Surface {
                color: if has_entries {
                    ColorRole::SecondaryContainer
                } else {
                    ColorRole::OnSurface
                },
                radius: 0.0,
            },
        )
        .with_surface_radii(corners)
        .with_clip_radii(corners)
        .with_layout(square)
        .with_children([hit]);
        if !has_entries {
            menu = menu.with_surface_alpha(31.0 / 255.0);
        }
        View::group(key, [main, menu]).with_layout(Layout {
            direction: Direction::Row,
            rtl,
            gap: 2.0,
            height: Some(height),
            ..Layout::default()
        })
    }
}

/// Floating expressive toolbar that composes the shared compact buttons.
#[derive(Clone, Debug)]
pub struct AppFloatingToolbar {
    pub actions: Vec<AppExpressiveButton>,
    pub size: AppButtonSize,
    pub padding: f32,
    pub gap: f32,
}

impl AppFloatingToolbar {
    pub fn new(actions: impl IntoIterator<Item = AppExpressiveButton>) -> Self {
        Self {
            actions: actions.into_iter().collect(),
            size: AppButtonSize::Small,
            padding: 8.0,
            gap: 4.0,
        }
    }
    pub fn view(&self, key: &str) -> View {
        let children = self
            .actions
            .iter()
            .enumerate()
            .map(|(index, action)| {
                let mut action = action.clone();
                action.size = self.size;
                action.view(format!("{key}.{index}"))
            })
            .collect::<Vec<_>>();
        self.wrap(key, children)
    }

    /// Keep host-provided actions, focus keys and styles intact.
    pub fn wrap(&self, key: &str, children: impl IntoIterator<Item = View>) -> View {
        let radius = AppShapeTokens::OVERLAY as f32;
        View::new(
            key,
            Widget::Surface {
                color: ColorRole::SurfaceContainerHigh,
                radius,
            },
        )
        .with_clip_radii(CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        })
        .with_physical_shadow(ui_core::PhysicalShadow {
            elevation: 3.0,
            color: ColorRole::Shadow,
            alpha: 1.0,
            transparent_occluder: false,
        })
        .with_children(children)
        .with_layout(Layout {
            direction: Direction::Wrap,
            padding: self.padding,
            gap: self.gap,
            ..Layout::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fab_sizes_keep_one_action_and_show_text_only_when_extended() {
        use ui_core::{Command, Size, UiTree};
        for (variant, width, height, icon) in [
            (AppFabSize::Small, 40.0_f32, 40.0_f32, 24.0),
            (AppFabSize::Medium, 56.0, 56.0, 24.0),
            (AppFabSize::Large, 96.0, 96.0, 36.0),
            (AppFabSize::Extended, 108.0, 56.0, 24.0),
        ] {
            let mut fab =
                AppFloatingActionButton::new("Create", MaterialIcon::AddRounded).size(variant);
            let mut tree = UiTree::default();
            let parent = |button: View| {
                View::group("row", [button]).with_layout(Layout {
                    direction: Direction::Row,
                    ..Layout::default()
                })
            };
            tree.reconcile(parent(fab.view("create"))).unwrap();
            tree.layout(Size::new(360.0, height.max(48.0)), |_, _, _| {
                Size::new(40.0, 20.0)
            })
            .unwrap();
            let snapshot = tree.snapshot(0);
            let bounds = |key: &str| {
                snapshot
                    .nodes
                    .iter()
                    .find(|node| node.key == key)
                    .unwrap()
                    .bounds
            };
            let action = bounds("create");
            let surface = bounds("create.surface");
            assert_eq!(
                (surface.width, surface.height),
                (width, height),
                "{variant:?}"
            );
            assert_eq!(
                (action.width, action.height),
                (width.max(48.0), height.max(48.0))
            );
            if variant == AppFabSize::Small {
                assert_eq!((surface.x, surface.y), (action.x + 4.0, action.y + 4.0));
                for phase in [ui_core::Phase::Down, ui_core::Phase::Up] {
                    let result = tree.input(ui_core::Input::PointerButton {
                        x: action.x + 1.0,
                        y: action.y + 24.0,
                        phase,
                    });
                    if phase == ui_core::Phase::Up {
                        assert!(matches!(result, Some(Command::Click { key }) if key == "create"));
                    }
                }
            }
            let glyph = bounds("create.icon");
            assert_eq!((glyph.width, glyph.height), (icon, icon));
            assert_eq!(glyph.x - action.x, (action.height - icon) / 2.0);
            assert_eq!(glyph.y - action.y, (action.height - icon) / 2.0);
            assert_eq!(
                snapshot.nodes.iter().any(|n| n.key == "create.label"),
                variant == AppFabSize::Extended
            );
            assert!(
                matches!(tree.action_click("create").unwrap(), Some(Command::Click { key }) if key == "create")
            );
            fab.disabled = true;
            tree.reconcile(parent(fab.view("create"))).unwrap();
            assert!(matches!(
                tree.action_click("create"),
                Err(ui_core::UiError::InactiveNode(_))
            ));
        }
    }

    #[test]
    fn dynamic_schemes_cover_full_roles_and_extensions() {
        for variant in AppColorVariant::ALL {
            for dark in [false, true] {
                let scheme = AppColorScheme::from_seed([0x67, 0x50, 0xa4], dark, 0.0, variant);
                assert_eq!(scheme.dark, dark);
                assert_ne!(scheme.primary, scheme.surface);
                assert_ne!(scheme.success_container, scheme.surface);
            }
        }
        let expressive =
            AppColorScheme::from_seed([0x67, 0x50, 0xa4], false, 0.0, AppColorVariant::Expressive);
        let tonal =
            AppColorScheme::from_seed([0x67, 0x50, 0xa4], false, 0.0, AppColorVariant::TonalSpot);
        assert_ne!(expressive.tertiary, tonal.tertiary);
        assert!(contrast_ratio(Color::rgb(0, 0, 0), Color::rgb(255, 255, 255)) > 20.0);
    }

    #[test]
    fn shape_morph_shares_path_for_hit_clip_and_focus() {
        let rect = Rect::new(0.0, 0.0, 240.0, 120.0);
        let shape = AppShapeSpec::rounded(24.0).morph(AppShapeSpec::capsule(), 0.5);
        let path = shape.path(rect);
        assert!(shape.contains(rect, rect.center()));
        assert!(!shape.contains(rect, Point::new(0.0, 0.0)));
        let mut scene = Scene::default();
        shape.with_clip(&mut scene, rect, |scene| {
            shape.stroke(scene, rect, Color::rgb(1, 2, 3), 2.0);
        });
        scene.stroke_path(path, Color::rgb(1, 2, 3), 2.0);
    }

    #[test]
    fn capsule_interpolates_actual_radius_for_each_layout() {
        let from = AppShapeSpec::capsule();
        let to = AppShapeSpec::rounded(8.0);
        let midpoint = from.morph(to, 0.5);
        for (height, radius) in [(48.0, 16.0), (64.0, 20.0)] {
            let rect = Rect::new(0.0, 0.0, 160.0, height);
            assert_eq!(
                midpoint.path(rect),
                AppShapeSpec::rounded(radius).path(rect)
            );
        }
        let mut motion = AppShapeMorph::new(from, to);
        motion.set_progress(0.5);
        motion.retarget(AppShapeSpec::connected());
        assert_eq!(motion.spec(), midpoint);
    }

    #[test]
    fn shape_geometry_tracks_height_and_allows_spring_overshoot() {
        let rect = Rect::new(0.0, 0.0, 200.0, 100.0);
        let concave = AppShapeSpec::concave();
        assert!(!concave.contains(rect, Point::new(100.0, 11.0)));
        assert!(concave.contains(rect, Point::new(100.0, 13.0)));
        assert!(concave.contains(Rect::new(0.0, 0.0, 200.0, 50.0), Point::new(100.0, 7.0)));
        let decorative = AppShapeSpec::decorative();
        assert!(decorative.contains(rect, Point::new(100.0, 107.0)));
        assert!(!decorative.contains(rect, Point::new(100.0, 109.0)));
        let mut morph = AppShapeMorph::new(AppShapeSpec::connected(), AppShapeSpec::rounded(8.0));
        morph.set_progress(1.125);
        assert_eq!(morph.spec().top_left, 7.5);
        assert_eq!(morph.spec().top_right, 8.5);
        assert!(AppShapeSpec::asymmetric().contains(rect, Point::new(196.0, 4.0)));
        assert!(!AppShapeSpec::asymmetric().contains(rect, Point::new(4.0, 4.0)));
    }

    #[test]
    fn expressive_labels_use_scaled_type_roles_and_emphasis() {
        for size in AppButtonSize::ALL {
            for selected in [false, true] {
                let view = AppExpressiveButton::new("保存", ButtonStyle::Tonal)
                    .size(size)
                    .selected(selected)
                    .view("save");
                let style = view.text_format.unwrap();
                let small = matches!(size, AppButtonSize::ExtraSmall | AppButtonSize::Small);
                assert_eq!(style.weight, if selected { 700.0 } else { 500.0 });
                assert_eq!(style.letter_spacing, if small { 0.1 } else { 0.15 });
                assert_eq!(
                    style.line_height,
                    Some(if small { 20.0 / 14.0 } else { 24.0 / 16.0 })
                );
            }
        }
        for token in AppTypographyScale::all(AppTypeEmphasis::Emphasized) {
            assert_eq!(token.axes.weight, Some(700.0));
            assert_eq!(token.axes.optical_size, Some(token.size as f32));
            assert_eq!(
                token.text_style(1.25).optical_size(),
                (token.size * 1.25) as f32
            );
        }
    }

    #[test]
    fn type_and_size_tokens_scale_and_keep_hierarchy() {
        let all = AppTypographyScale::all(AppTypeEmphasis::Normal);
        assert_eq!(all.len(), 15);
        assert!(all[0].size > all[6].size && all[6].size > all[9].size);
        let emphasized =
            AppTypographyScale::style(AppTypeRole::LabelLarge, AppTypeEmphasis::Emphasized);
        assert!(emphasized.weight > all[12].weight);
        assert_eq!(emphasized.text_style(2.0).size, 28.0);
        assert!(
            AppSizeTokens::button(AppButtonSize::ExtraLarge).height
                > AppSizeTokens::button(AppButtonSize::ExtraSmall).height
        );
    }

    #[test]
    fn expressive_components_controlled_selection_and_split_menu() {
        let make = |id: &str| {
            (
                id.to_string(),
                AppExpressiveButton::new(id, ButtonStyle::Outlined),
            )
        };
        let mut options = [make("day"), make("week"), make("off")];
        options[2].1.disabled = true;
        let selected = ["day".to_owned()].into();
        let click = |key: &str| ui_core::Command::Click {
            key: format!("range.{key}"),
        };
        let one = AppConnectedButtonGroup::segments(&options, &selected, false);
        assert_eq!(
            one.selection_change("range", &click("week")),
            Some(["week".to_owned()].into())
        );
        assert_eq!(one.selection_change("range", &click("day")), None);
        assert_eq!(one.selection_change("range", &click("off")), None);
        options.swap(0, 1);
        let multi = AppConnectedButtonGroup::segments(&options, &selected, true);
        let both = multi.selection_change("range", &click("week")).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(multi.selection_change("range", &click("day")), None);
        assert_eq!(multi.view("range").children[1].key, "range.day");
        assert_eq!(selected.len(), 1);
        let split = AppSplitButton::new(
            AppExpressiveButton::new("Save", ButtonStyle::Filled).disabled(true),
        );
        let rtl = split.view_with_menu("save", true, true);
        assert!(rtl.layout.rtl);
        assert!(rtl.children[0].children[0].disabled);
        let main_shape = rtl.children[0].children[0].clip_radii.unwrap();
        assert_eq!((main_shape.top_left, main_shape.top_right), (4.0, 12.0));
        assert_eq!(rtl.children[1].surface_radii.unwrap().top_right, 4.0);
        let menu = &rtl.children[1].children[0];
        assert_eq!(menu.key, "save.menu");
        assert!(!menu.disabled);
        assert_eq!(menu.layout.width, Some(48.0));
        assert!(split.view_with_menu("save", false, false).children[1].children[0].disabled);
    }

    #[test]
    fn loading_split_main_keeps_its_menu_action_available() {
        let split = AppSplitButton::new(
            AppExpressiveButton::new("保存", ButtonStyle::Filled).loading(true),
        );
        let mut tree = ui_core::UiTree::default();
        tree.reconcile(split.view_with_menu("save", true, false))
            .unwrap();
        tree.layout(ui_core::Size::new(240.0, 48.0), |_, _, _| {
            ui_core::Size::new(32.0, 20.0)
        })
        .unwrap();
        let frame = tree.snapshot(1);
        let find = |key: &str| frame.nodes.iter().find(|node| node.key == key).unwrap();
        let main = find("save.main");
        let menu = find("save.menu");
        assert!(main.disabled && main.animation_ms.is_some());
        assert_eq!(main.semantic_value.as_deref(), Some("loading"));
        assert!(!menu.disabled && menu.animation_ms.is_none());
        assert_eq!(menu.bounds.width, 48.0);
        assert_eq!(main.bounds.x + main.bounds.width + 2.0, menu.bounds.x);
    }

    #[test]
    fn expressive_components_compose_public_button_and_toolbar_views() {
        let button = AppExpressiveButton::new("保存", ButtonStyle::Filled)
            .size(AppButtonSize::Large)
            .loading(true)
            .view("save");
        assert!(button.disabled);
        assert_eq!(button.layout.height, Some(56.0));
        assert_eq!(button.semantic_value.as_deref(), Some("loading"));

        let group = AppConnectedButtonGroup::new([
            AppExpressiveButton::new("日", ButtonStyle::Outlined).selected(true),
            AppExpressiveButton::new("周", ButtonStyle::Outlined),
        ])
        .view("range");
        assert_eq!(group.children.len(), 2);
        assert_eq!(group.layout.direction, Direction::Row);

        let split =
            AppSplitButton::new(AppExpressiveButton::new("运行", ButtonStyle::Filled)).view("run");
        assert_eq!(split.children.len(), 2);

        let toolbar = AppFloatingToolbar::new([
            AppExpressiveButton::new("撤销", ButtonStyle::Text),
            AppExpressiveButton::new("重做", ButtonStyle::Text),
        ])
        .view("editor.toolbar");
        assert_eq!(toolbar.children.len(), 2);
        assert!(matches!(
            toolbar.widget,
            Widget::Surface { radius: 20.0, .. }
        ));
        assert_eq!(toolbar.physical_shadow.unwrap().elevation, 3.0);
        let mut tree = ui_core::UiTree::default();
        let items = ["a", "b", "c"].map(|id| {
            View::button(id, id, ButtonStyle::Tonal).with_layout(Layout {
                width: Some(48.0),
                height: Some(40.0),
                ..Layout::default()
            })
        });
        let wrapped = AppFloatingToolbar::new([]).wrap("tools", items);
        tree.reconcile(View::group("root", [wrapped])).unwrap();
        tree.layout(ui_core::Size::new(116.0, 200.0), |_, _, _| {
            ui_core::Size::default()
        })
        .unwrap();
        let frame = tree.snapshot(0);
        let bounds = |id: &str| frame.nodes.iter().find(|n| n.key == id).unwrap().bounds;
        assert_eq!(bounds("b").x - bounds("a").x, 52.0);
        assert_eq!(bounds("c").y - bounds("a").y, 44.0);
        assert_eq!(bounds("tools").height, 100.0);
    }
}
