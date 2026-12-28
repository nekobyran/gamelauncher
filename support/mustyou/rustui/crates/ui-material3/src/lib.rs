//! Theme and component rendering shared by the desktop and headless hosts.

pub mod expressive;
mod icons;
pub use icons::draw as paint_material_icon;
pub mod motion;
#[cfg(feature = "official-reference")]
#[doc(hidden)]
pub mod official_reference;
mod paint;
mod theme;

pub use expressive::{
    AppButtonSegments, AppButtonSize, AppButtonTokens, AppColorScheme, AppColorVariant,
    AppConnectedButtonGroup, AppContrastPair, AppExpressiveButton, AppExpressiveIconButton,
    AppFabSize, AppFabVariant, AppFloatingActionButton, AppFloatingToolbar, AppFontAxes,
    AppIconButtonVariant, AppIconButtonWidth, AppMaterialButton, AppMaterialButtonShape,
    AppMaterialButtonVariant, AppShapeMorph, AppShapeRole, AppShapeSpec, AppShapeTokens,
    AppSizeTokens, AppSplitButton, AppTypeEmphasis, AppTypeRole, AppTypeStyle, AppTypographyScale,
    contrast_ratio,
};
pub use motion::{
    FilledInputMotion, InkFrame, InkMotionSet, InputMotionController, MotionCurve, MotionValue,
    ToggleMotion,
};
pub use paint::{
    AppSwitchMotion, SettingsSwitchMotion, measure, measure_styled, paint,
    paint_button_with_motion, paint_filled_input_with_motion, paint_hit_target_with_motion,
    paint_icon_with_color, paint_search_input, paint_selected, paint_switch, paint_text_with_color,
    paint_widgets, paint_with,
};
pub use theme::{Density, Theme, ThemeConfig, blend, rect};

mod color_strip;
pub use color_strip::{AppMaterialColorSchemeStrip, ColorStripLayout, ColorSwatch};
