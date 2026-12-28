//! FlutterDesign 1.5.10+4054 text, appearance and geometric tokens.
//! Behavior reference: app_ui_tokens.dart, app_text_scale.dart and the
//! appearance/text-scale preferences adapters.

mod app_theme;
pub use app_theme::{AppMaterialSurfaceTokens, AppSurfaceHierarchy, AppTheme, AppThemeOptions};

use crate::controls::AppSlider;
use serde::{Deserialize, Serialize};
use ui_core::{Command, Direction, Layout, View, model::ButtonStyle};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AppRadiusPreset {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl AppRadiusPreset {
    pub const fn radius(self) -> f64 {
        match self {
            Self::Compact => 12.0,
            Self::Standard => 24.0,
            Self::Spacious => 28.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AppTextSpacingPreset {
    Compact,
    #[default]
    Standard,
    Spacious,
}

impl AppTextSpacingPreset {
    pub const fn spacing(self) -> (f32, f32) {
        match self {
            Self::Compact => (0.0, 1.15),
            Self::Standard => (0.15, 1.4),
            Self::Spacious => (0.3, 1.65),
        }
    }
}

/// Shared with FlutterDesign's desktop settings navigation. Other sidebars
/// and touch layouts keep their own sizing rules.
pub struct AppDesktopSettingsList;

impl AppDesktopSettingsList {
    pub const WIDTH: f64 = 248.0;
    // Width of GameLauncher's bundled FlutterDesign settings sections.
    pub const CONTENT_WIDTH: f32 = 1120.0;
    pub const INSET: f32 = 10.0;
    pub const FONT_SIZE: f32 = 14.0;
    pub const LINE_HEIGHT: f32 = 20.0;
    pub const ICON_SIZE: f32 = 18.0;
    pub const ICON_GAP: f32 = 12.0;
    pub const ROW_HEIGHT: f32 = 36.0;
    pub const GROUP_GAP: f32 = 20.0;
    pub const HEADING_GAP: f32 = 6.0;
    pub const RADIUS: f32 = 8.0;
    pub const SECTION_GAP: f32 = 24.0;
    pub const SINGLE_LINE_HEIGHT: f32 = 52.0;
    pub const TWO_LINE_HEIGHT: f32 = 68.0;
}

pub struct AppDesktopDensity;

impl AppDesktopDensity {
    pub const BODY_LARGE: (f32, f32) = (14.0, 20.0);
    pub const BODY: (f32, f32) = (13.0, 18.0);
    pub const SUPPORTING: (f32, f32) = (12.0, 16.0);
    pub const TITLE_LARGE: (f32, f32) = (18.0, 24.0);
    pub const HEADING: (f32, f32) = (20.0, 28.0);
    pub const DISPLAY: (f32, f32) = (28.0, 36.0);
    pub const HERO: (f32, f32) = (40.0, 52.0);
    pub const COMPACT_ROW_MIN_HEIGHT: f32 = 28.0;
    pub const NAVIGATION_TEXT_INSET: f32 = 10.0;

    pub fn navigation_row_height(text_height: f32) -> f32 {
        (text_height + Self::NAVIGATION_TEXT_INSET).max(Self::COMPACT_ROW_MIN_HEIGHT)
    }
}

/// Composes an application multiplier onto a platform's original text curve.
pub struct AppTextScale<S> {
    system: S,
    app_scale: f64,
}

impl<S: Fn(f64) -> f64> AppTextScale<S> {
    pub fn new(system: S, app_scale: f64) -> Self {
        assert!(app_scale.is_finite() && app_scale > 0.0);
        Self { system, app_scale }
    }

    pub fn replace_app_scale(self, app_scale: f64) -> Self {
        Self::new(self.system, app_scale)
    }

    pub fn scale(&self, font_dp: f64) -> f64 {
        (self.system)(font_dp) * self.app_scale
    }
}

/// App-owned text scale preference, stored independently of display DPI.
///
/// Mirrors FlutterDesign `AppTextScalePreferences`. Slider previews stay in
/// memory. [`commit`](Self::commit) and [`reset`](Self::reset) return the value
/// the host persists, so file I/O remains outside this crate. A host can use
/// `Preferences::load::<f64>()` and `Preferences::save` directly, or store the
/// value in its own settings payload.
#[derive(Clone, Debug, PartialEq)]
pub struct AppTextScalePreferences {
    scale: f64,
    /// Source `_revision`. Every preview advances it, even for the same value.
    revision: u64,
    /// Observable notification counter. It advances only when `scale` changes.
    change_revision: u64,
    loading: bool,
    loaded: bool,
    disposed: bool,
}

impl Default for AppTextScalePreferences {
    fn default() -> Self {
        Self {
            scale: Self::DEFAULT,
            revision: 0,
            change_revision: 0,
            loading: false,
            loaded: false,
            disposed: false,
        }
    }
}

impl AppTextScalePreferences {
    pub const KEY: &'static str = "flutter_design.desktop_text_scale";
    pub const DEFAULT: f64 = 1.0;
    pub const MIN: f64 = 0.8;
    pub const MAX: f64 = 1.5;

    pub fn scale(&self) -> f64 {
        self.scale
    }
    /// Source edit revision. Pass it back to [`Self::apply_loaded`].
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Notification revision. It changes only when the effective scale changes.
    pub fn change_revision(&self) -> u64 {
        self.change_revision
    }
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// `ensureLoaded` behavior. Returns the edit revision when a read should
    /// start, or `None` when a value is already loaded, the user has edited the
    /// scale, the controller is disposed, or a read is already in flight.
    ///
    /// A failed read calls [`Self::load_failed`] to clear the in-flight state
    /// and allow a later retry.
    pub fn ensure_loaded(&mut self) -> Option<u64> {
        if self.loaded || self.revision != 0 || self.loading || self.disposed {
            return None;
        }
        self.loading = true;
        Some(self.revision)
    }

    /// Applies a value read from storage. `None` selects [`Self::DEFAULT`].
    ///
    /// A read older than the latest user edit is discarded, but the load is
    /// still marked complete so the host does not retry it. Stored values are
    /// normalized to the slider range.
    pub fn apply_loaded(&mut self, revision: u64, value: Option<f64>) -> bool {
        self.loading = false;
        self.loaded = true;
        if self.disposed || revision != self.revision {
            return false;
        }
        self.set_scale(Self::normalize(value.unwrap_or(Self::DEFAULT)))
    }

    /// Clears an in-flight read after the host's storage read fails.
    ///
    /// The source keeps `_loaded` false and clears `_loading` when the read
    /// completes with an error, so a later [`Self::ensure_loaded`] can retry.
    pub fn load_failed(&mut self) {
        self.loading = false;
    }

    /// Memory-only slider preview. Returns whether the scale changed.
    pub fn preview(&mut self, value: f64) -> bool {
        self.revision = self.revision.wrapping_add(1);
        self.set_scale(Self::normalize(value))
    }

    /// Commits a value after release, keyboard commit or reset.
    ///
    /// The returned normalized value is what the host persists. A commit is
    /// still reported when the value did not change.
    pub fn commit(&mut self, value: f64) -> f64 {
        self.preview(value);
        self.scale
    }

    /// Commits [`Self::DEFAULT`] and returns the value to persist.
    pub fn reset(&mut self) -> f64 {
        self.commit(Self::DEFAULT)
    }

    /// Marks the controller disposed so a late load cannot change the scale.
    pub fn dispose(&mut self) {
        self.disposed = true;
    }

    fn set_scale(&mut self, value: f64) -> bool {
        if self.scale == value {
            return false;
        }
        self.scale = value;
        self.change_revision = self.change_revision.wrapping_add(1);
        true
    }

    fn normalize(value: f64) -> f64 {
        if value.is_finite() {
            value.clamp(Self::MIN, Self::MAX)
        } else {
            Self::DEFAULT
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppAppearancePaletteSource {
    Preset,
    Custom,
    #[default]
    #[serde(other)]
    System,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppAppearancePalette {
    pub source: AppAppearancePaletteSource,
    pub preset_color: u32,
    pub custom_color: u32,
}

impl<'de> Deserialize<'de> for AppAppearancePalette {
    fn deserialize<D: serde::Deserializer<'de>>(reader: D) -> Result<Self, D::Error> {
        // FlutterDesign's AppAppearancePalette.fromJson expects an object. Only
        // the individual invalid fields fall back to the corresponding default.
        let object = serde_json::Map::<String, serde_json::Value>::deserialize(reader)?;
        let defaults = Self::default();
        let color = |name: &str, fallback| {
            object
                .get(name)
                .and_then(|value| {
                    value
                        .as_u64()
                        .map(|argb| argb as u32)
                        .or_else(|| value.as_i64().map(|argb| argb as u32))
                })
                .unwrap_or(fallback)
        };
        Ok(Self {
            source: match object.get("source").and_then(serde_json::Value::as_str) {
                Some("preset") => AppAppearancePaletteSource::Preset,
                Some("custom") => AppAppearancePaletteSource::Custom,
                _ => AppAppearancePaletteSource::System,
            },
            preset_color: color("presetColor", defaults.preset_color),
            custom_color: color("customColor", defaults.custom_color),
        })
    }
}

impl Default for AppAppearancePalette {
    fn default() -> Self {
        Self {
            source: AppAppearancePaletteSource::System,
            preset_color: 0xff67_50a4,
            custom_color: 0xff67_50a4,
        }
    }
}

impl AppAppearancePalette {
    pub fn seed_color(self) -> u32 {
        match self.source {
            AppAppearancePaletteSource::Custom => self.custom_color,
            AppAppearancePaletteSource::System | AppAppearancePaletteSource::Preset => {
                self.preset_color
            }
        }
    }

    pub fn uses_system_color(self) -> bool {
        self.source == AppAppearancePaletteSource::System
    }
}

#[derive(Default, Debug)]
pub struct AppAppearancePreferences {
    palette: AppAppearancePalette,
    revision: u64,
    change_revision: u64,
    disposed: bool,
}

impl AppAppearancePreferences {
    pub const KEY: &'static str = "flutter_design.appearance.palette";

    pub fn palette(&self) -> AppAppearancePalette {
        self.palette
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn change_revision(&self) -> u64 {
        self.change_revision
    }
    pub fn dispose(&mut self) {
        self.disposed = true;
    }

    pub fn set_palette(&mut self, palette: AppAppearancePalette) {
        self.palette = palette;
        self.revision = self.revision.wrapping_add(1);
        self.change_revision = self.change_revision.wrapping_add(1);
    }

    pub fn apply_loaded(&mut self, revision: u64, palette: AppAppearancePalette) -> bool {
        if self.disposed || self.revision != revision {
            return false;
        }
        self.palette = palette;
        self.change_revision = self.change_revision.wrapping_add(1);
        true
    }
}

pub struct AppTextScaleSetting {
    pub scale: f64,
    pub slider: AppSlider,
}

impl AppTextScaleSetting {
    // Layout follows the active FlutterDesign text setting and control row.
    // Slider input and painting reuse the crate's AppSlider.
    // Text-button semantics follow Flutter's Material TextButton:
    // https://github.com/flutter/flutter/blob/stable/packages/flutter/lib/src/material/text_button.dart
    pub const SLIDER_KEY: &'static str = "app-text-scale-slider";
    pub const PERCENTAGE_KEY: &'static str = "app-text-scale-percentage";
    pub const RESET_KEY: &'static str = "app-text-scale-reset";
    pub const CONTROL_WIDTH: f32 = 320.0;

    pub fn new(scale: f64) -> Self {
        let mut slider = AppSlider::new(scale);
        slider.min = AppTextScalePreferences::MIN;
        slider.max = AppTextScalePreferences::MAX;
        slider.divisions = Some(14);
        slider.semantic_label = Some("文字大小".to_owned());
        slider.semantic_value_override = Some(Self::format(
            slider.min + slider.visual_fraction() * (slider.max - slider.min),
        ));
        Self { scale, slider }
    }

    pub fn format(scale: f64) -> String {
        format!("{:.0}%", (scale * 100.0).round())
    }

    /// Apply a value received from the host, including a previously loaded preference.
    pub fn set_scale(&mut self, scale: f64) {
        self.scale = scale;
        self.slider.value = scale;
        self.slider.semantic_value_override = Some(Self::format(self.semantic_scale()));
    }

    fn slider_bounds(node: &ui_core::NodeSnapshot) -> ui_render::Rect {
        let b = node.bounds;
        ui_render::Rect::from_origin_size(
            (f64::from(b.x), f64::from(b.y)),
            (f64::from(b.width), f64::from(b.height)),
        )
    }

    fn semantic_scale(&self) -> f64 {
        let mut slider = self.slider.clone();
        slider.value = self.scale;
        slider.min + slider.visual_fraction() * (slider.max - slider.min)
    }

    /// The host forwards a successful reset to both preview and commit listeners.
    pub fn reset(&self, action: &Command) -> Option<(f64, f64)> {
        if matches!(action, Command::Click { key } if key == Self::RESET_KEY)
            && self.scale != AppTextScalePreferences::DEFAULT
        {
            let value = AppTextScalePreferences::DEFAULT;
            Some((value, value))
        } else {
            None
        }
    }

    pub fn labels(&self) -> View {
        self.labels_for(false, 1.0, 1.0)
    }

    fn labels_for(&self, desktop: bool, text_scale: f32, unit: f32) -> View {
        let (title_size, title_height, title_weight) = if desktop {
            (14.0 * unit, 20.0 * unit, 600.0)
        } else {
            (16.0, 0.0, 500.0)
        };
        let (value_size, value_height) = if desktop {
            (14.0 * unit, 20.0 * unit)
        } else {
            (16.0, 0.0)
        };
        let mut reset = View::button(Self::RESET_KEY, "恢复默认", ButtonStyle::Text)
            .disabled(self.scale == AppTextScalePreferences::DEFAULT);
        if desktop {
            reset = reset
                .with_text_format(ui_core::TextFormat {
                    weight: 500.0,
                    font_size: Some(14.0 * unit),
                    line_height: Some(20.0 / 14.0),
                    platform_even_leading: true,
                    ..ui_core::TextFormat::default()
                })
                .with_layout(Layout {
                    // The desktop TextButton's 32px minimum is reduced by the
                    // compact visual density, while its zero vertical padding
                    // leaves the scaled label to determine any larger height.
                    height: Some(24.0_f32.max(20.0 * text_scale) * unit),
                    ..Layout::default()
                });
        }
        let label = View::text("app-text-scale-label", "文字大小", title_size).with_text_format(
            ui_core::TextFormat {
                weight: title_weight,
                line_height: desktop.then_some(title_height / title_size),
                platform_even_leading: desktop,
                ..ui_core::TextFormat::default()
            },
        );
        let mut value = View::text(Self::PERCENTAGE_KEY, Self::format(self.scale), value_size);
        let mut subtitle = View::new(
            "app-text-scale-subtitle",
            ui_core::Widget::Text {
                text: "调整所有页面的文字大小，系统文字设置仍会生效".to_owned(),
                size: if desktop { 12.0 * unit } else { 12.0 },
                color: ui_core::ColorRole::OnSurfaceVariant,
                heading: false,
            },
        );
        if desktop {
            value = value.with_text_format(ui_core::TextFormat {
                line_height: Some(value_height / value_size),
                platform_even_leading: true,
                ..ui_core::TextFormat::default()
            });
            subtitle = subtitle.with_text_format(ui_core::TextFormat {
                line_height: Some(18.0 / 12.0),
                platform_even_leading: true,
                ..ui_core::TextFormat::default()
            });
        }
        let title =
            View::group("app-text-scale-title", [label, value, reset]).with_layout(Layout {
                direction: Direction::Row,
                gap: 16.0 * unit,
                ..Layout::default()
            });
        View::group("app-text-scale-labels", [title, subtitle]).with_layout(Layout {
            gap: 2.0 * unit,
            ..Layout::default()
        })
    }

    /// Build the mountable row for the offered width and effective text scale.
    /// Set the slider's track height from the host theme before building.
    /// `measure` uses the same scaled font metrics as the host's view layout.
    pub fn view(
        &self,
        width: f32,
        text_scale: f32,
        rtl: bool,
        desktop: bool,
        measure: &mut crate::controls::StyledTextMeasure<'_>,
    ) -> View {
        if desktop {
            return self.desktop_view(width, text_scale, rtl, measure);
        }
        let inner = (width - 32.0).max(0.0);
        let label_min = 180.0 * text_scale.clamp(1.0, 1.5);
        let inline = inner >= label_min + 200.0 + 24.0;
        let control_width = Self::CONTROL_WIDTH.min(if inline {
            inner - label_min - 24.0
        } else {
            inner
        });
        let label_width = if inline {
            inner - control_width - 24.0
        } else {
            inner
        };
        let mut labels = self.labels_for(desktop, text_scale, 1.0);
        labels.layout.grow = if inline { 1.0 } else { 0.0 };
        let mut title = labels.children.remove(0);
        let title_size = if desktop {
            AppDesktopDensity::BODY.0
        } else {
            16.0
        };
        let value_size = if desktop {
            AppDesktopDensity::BODY_LARGE.0
        } else {
            16.0
        };
        let reset_size = if desktop {
            AppDesktopDensity::BODY.0
        } else {
            14.0
        };
        let widths = [
            measure(
                "文字大小",
                ui_render::TextStyle {
                    weight: if desktop { 600.0 } else { 500.0 },
                    ..ui_render::TextStyle::new(title_size * text_scale)
                },
            )
            .width as f32,
            measure(
                &Self::format(self.scale),
                ui_render::TextStyle::new(value_size * text_scale),
            )
            .width as f32,
            (measure(
                "恢复默认",
                ui_render::TextStyle::new(reset_size * text_scale),
            )
            .width as f32
                + if desktop { 20.0 } else { 32.0 })
            .max(if desktop { 32.0 } else { 64.0 }),
        ];
        if desktop {
            title.children[2].layout.width = Some(widths[2]);
        }
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut row_width = 0.0;
        for (child, child_width) in std::mem::take(&mut title.children).into_iter().zip(widths) {
            if !row.is_empty() && row_width + 16.0 + child_width > label_width {
                rows.push(
                    View::group(format!("app-text-scale-title-row-{}", rows.len()), row)
                        .with_layout(Layout {
                            direction: Direction::Row,
                            gap: 16.0,
                            rtl,
                            ..Layout::default()
                        }),
                );
                row = Vec::new();
                row_width = 0.0;
            }
            if !row.is_empty() {
                row_width += 16.0;
            }
            row_width += child_width;
            row.push(child);
        }
        if !row.is_empty() {
            rows.push(
                View::group(format!("app-text-scale-title-row-{}", rows.len()), row).with_layout(
                    Layout {
                        direction: Direction::Row,
                        gap: 16.0,
                        rtl,
                        ..Layout::default()
                    },
                ),
            );
        }
        title.layout = Layout::default();
        title.children = rows;
        labels.children.insert(0, title);

        let hit_height = (self.slider.track_height as f32).max(if desktop { 32.0 } else { 48.0 });
        let slider = View::new(
            Self::SLIDER_KEY,
            ui_core::Widget::Slider {
                label: "文字大小".to_owned(),
                value: self.semantic_scale() as f32,
                min: self.slider.min as f32,
                max: self.slider.max as f32,
                step: ((self.slider.max - self.slider.min) / 14.0) as f32,
            },
        )
        .with_semantic_value(Self::format(self.semantic_scale()))
        .disabled(!self.slider.enabled)
        .with_layout(Layout {
            width: Some(control_width),
            height: Some(hit_height),
            rtl,
            ..Layout::default()
        });
        let control = View::group("app-text-scale-slider-slot", [slider]).with_layout(Layout {
            width: Some(control_width),
            height: Some(hit_height),
            ..Layout::default()
        });
        let content =
            View::group("app-text-scale-content", [labels, control]).with_layout(Layout {
                direction: if inline {
                    Direction::Row
                } else {
                    Direction::Column
                },
                gap: if inline { 24.0 } else { 12.0 },
                rtl,
                grow: 1.0,
                ..Layout::default()
            });
        let side = |key| {
            View::group(key, [])
                .with_layout(Layout {
                    width: Some(16.0),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        let vertical = |key| {
            View::group(key, [])
                .with_layout(Layout {
                    height: Some(12.0),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        View::group(
            "app-text-scale-setting",
            [
                vertical("app-text-scale-top"),
                View::group(
                    "app-text-scale-inset",
                    [
                        side("app-text-scale-start"),
                        content,
                        side("app-text-scale-end"),
                    ],
                )
                .with_layout(Layout {
                    direction: Direction::Row,
                    rtl,
                    ..Layout::default()
                }),
                vertical("app-text-scale-bottom"),
            ],
        )
        .with_layout(Layout {
            width: Some(width),
            ..Layout::default()
        })
    }

    fn desktop_view(
        &self,
        width: f32,
        text_scale: f32,
        rtl: bool,
        measure: &mut crate::controls::StyledTextMeasure<'_>,
    ) -> View {
        let unit = self.slider.visual_size(1.0);
        let inner = (width - 32.0 * unit).max(0.0);
        let label_min = 180.0 * unit * text_scale.clamp(1.0, 1.5);
        let inline = inner >= label_min + 200.0 * unit + 24.0 * unit;
        let control_width = (Self::CONTROL_WIDTH * unit).min(if inline {
            inner - label_min - 24.0 * unit
        } else {
            inner
        });
        let label_width = if inline {
            inner - control_width - 24.0 * unit
        } else {
            inner
        };
        let mut labels = self.labels_for(true, text_scale, unit);
        let mut title = labels.children.remove(0);
        let widths = [
            measure(
                "文字大小",
                ui_render::TextStyle {
                    weight: 600.0,
                    ..ui_render::TextStyle::new(14.0 * unit * text_scale)
                },
            )
            .width as f32,
            measure(
                &Self::format(self.scale),
                ui_render::TextStyle::new(14.0 * unit * text_scale),
            )
            .width as f32,
            (measure(
                "恢复默认",
                ui_render::TextStyle::new(14.0 * unit * text_scale),
            )
            .width as f32
                + 20.0 * unit)
                .max(32.0 * unit),
        ];
        title.children[2].layout.width = Some(widths[2]);
        let mut rows = Vec::new();
        let mut row = Vec::new();
        let mut row_width = 0.0;
        for (child, child_width) in std::mem::take(&mut title.children).into_iter().zip(widths) {
            if !row.is_empty() && row_width + 16.0 * unit + child_width > label_width {
                rows.push(
                    View::group(format!("app-text-scale-title-row-{}", rows.len()), row)
                        .with_layout(Layout {
                            direction: Direction::Row,
                            gap: 16.0 * unit,
                            rtl,
                            ..Layout::default()
                        }),
                );
                row = Vec::new();
                row_width = 0.0;
            }
            if !row.is_empty() {
                row_width += 16.0 * unit;
            }
            row_width += child_width;
            row.push(child);
        }
        if !row.is_empty() {
            rows.push(
                View::group(format!("app-text-scale-title-row-{}", rows.len()), row).with_layout(
                    Layout {
                        direction: Direction::Row,
                        gap: 16.0 * unit,
                        rtl,
                        ..Layout::default()
                    },
                ),
            );
        }
        title.layout = Layout::default();
        title.children = rows;
        let subtitle = labels.children.remove(0);
        let hit_height = ((self.slider.track_height as f32) * unit).max(32.0 * unit);
        let slider = View::new(
            Self::SLIDER_KEY,
            ui_core::Widget::Slider {
                label: "文字大小".to_owned(),
                value: self.semantic_scale() as f32,
                min: self.slider.min as f32,
                max: self.slider.max as f32,
                step: ((self.slider.max - self.slider.min) / 14.0) as f32,
            },
        )
        .with_semantic_value(Self::format(self.semantic_scale()))
        .disabled(!self.slider.enabled)
        .with_layout(Layout {
            width: Some(control_width),
            height: Some(hit_height),
            rtl,
            ..Layout::default()
        });
        let control = View::group("app-text-scale-slider-slot", [slider]).with_layout(Layout {
            width: Some(control_width),
            height: Some(hit_height),
            ..Layout::default()
        });
        let mut row = crate::settings::AppSettingsControlRow::new(title, control);
        row.subtitle = Some(subtitle);
        row.control_width = Self::CONTROL_WIDTH * unit;
        let mut view =
            row.view_with_visual_scale("app-text-scale-setting", width, text_scale, rtl, unit);
        view.layout.min_height = AppDesktopSettingsList::TWO_LINE_HEIGHT * unit;
        view
    }

    /// Handle raw slider input using its latest snapshot bounds and clipping.
    /// Route pointer-down only after the host's layer hit test, and keep routing
    /// the captured pointer during a drag. Focus the slider in the host tree
    /// when `started` is returned. Do not also dispatch the tree's
    /// ChangeNumber for an input handled here.
    /// A key adjustment emits preview and commit together. Cancellation ends an
    /// active drag just like the upstream slider's gesture cancellation.
    pub fn input(
        &mut self,
        input: &ui_core::Input,
        node: &ui_core::NodeSnapshot,
    ) -> Option<crate::controls::SliderOutput> {
        use crate::controls::{SliderKey, SliderOutput};
        use ui_core::{Input, KeyInput, Phase};
        if node.key != Self::SLIDER_KEY
            || node.disabled
            || node.input_excluded
            || !self.slider.enabled
        {
            return None;
        }
        self.slider.rtl = node.rtl;
        self.slider.focused = node.focused;
        if !self.slider.is_dragging() {
            self.slider.value = self.scale;
        }
        let bounds = Self::slider_bounds(node);
        let output = match input {
            Input::PointerButton {
                x,
                y,
                phase: Phase::Down,
            } if node.bounds.contains(*x, *y) && node.clip.contains(*x, *y) => self
                .slider
                .pointer_down(f64::from(*x), f64::from(*y), bounds),
            Input::Pointer { x, .. } if self.slider.is_dragging() => {
                self.slider.pointer_move(f64::from(*x), bounds)
            }
            Input::PointerButton {
                x,
                phase: Phase::Up,
                ..
            } if self.slider.is_dragging() => {
                let changed = self.slider.pointer_move(f64::from(*x), bounds).changed;
                SliderOutput {
                    changed,
                    ended: self.slider.pointer_up().ended,
                    ..SliderOutput::default()
                }
            }
            Input::PointerCancel | Input::LoseFocus if self.slider.is_dragging() => {
                self.slider.pointer_up()
            }
            Input::Key {
                key,
                shortcut: false,
                ..
            } if node.focused => {
                let key = match key {
                    KeyInput::Left => SliderKey::Left,
                    KeyInput::Right => SliderKey::Right,
                    KeyInput::Up => SliderKey::Up,
                    KeyInput::Down => SliderKey::Down,
                    KeyInput::Home => SliderKey::Home,
                    KeyInput::End => SliderKey::End,
                    _ => return None,
                };
                let previous = self.semantic_scale();
                self.slider.value = previous;
                self.slider.key(key);
                self.slider.value = self.slider.min
                    + self.slider.visual_fraction() * (self.slider.max - self.slider.min);
                SliderOutput {
                    started: Some(previous),
                    changed: (self.slider.value != self.scale).then_some(self.slider.value),
                    ended: Some(self.slider.value),
                }
            }
            _ => return None,
        };
        if let Some(value) = output.changed.or(output.ended) {
            self.set_scale(value);
        }
        Some(output)
    }

    /// Handle the reset button or a numeric accessibility action. A numeric
    /// action is snapped to the same divisions as the pointer-operated slider.
    pub fn handle_command(&mut self, command: &Command) -> Option<crate::controls::SliderOutput> {
        use crate::controls::SliderOutput;
        if let Some((value, _)) = self.reset(command) {
            self.set_scale(value);
            return Some(SliderOutput {
                changed: Some(value),
                ended: Some(value),
                ..SliderOutput::default()
            });
        }
        let Command::ChangeNumber { key, value } = command else {
            return None;
        };
        if key != Self::SLIDER_KEY || !self.slider.enabled {
            return None;
        }
        let previous = self.scale.clamp(self.slider.min, self.slider.max);
        let fraction = ((f64::from(*value) - self.slider.min)
            / (self.slider.max - self.slider.min))
            .clamp(0.0, 1.0);
        let value = self.slider.min
            + (fraction * 14.0).round() / 14.0 * (self.slider.max - self.slider.min);
        self.set_scale(value);
        Some(SliderOutput {
            started: Some(previous),
            changed: (value != previous).then_some(value),
            ended: Some(value),
        })
    }

    /// Paint the shared AppSlider in the host's custom-paint callback. Returning
    /// true replaces the runtime's default slider drawing for this node.
    pub fn paint_slider(
        &self,
        scene: &mut ui_render::Scene,
        node: &ui_core::NodeSnapshot,
        colors: &crate::controls::SliderColors,
        text_scale: f32,
        measure: &mut crate::controls::StyledTextMeasure<'_>,
    ) -> bool {
        if node.key != Self::SLIDER_KEY {
            return false;
        }
        let mut slider = self.slider.clone();
        slider.value = self.scale;
        slider.focused = node.focused;
        slider.rtl = node.rtl;
        let display = Self::format(self.scale.clamp(slider.min, slider.max));
        let bounds = Self::slider_bounds(node);
        slider.paint(scene, bounds, colors, Some(&display), text_scale, measure);
        true
    }

    /// Paint a discrete slider between positions using the retained motion
    /// state. Call `retarget` after a value change and `advance` on each frame.
    pub fn paint_slider_with_motion(
        &self,
        scene: &mut ui_render::Scene,
        node: &ui_core::NodeSnapshot,
        colors: &crate::controls::SliderColors,
        text_scale: f32,
        measure: &mut crate::controls::StyledTextMeasure<'_>,
        motion: &AppTextScaleSettingMotion,
    ) -> bool {
        if node.key != Self::SLIDER_KEY {
            return false;
        }
        if !motion.is_animating() {
            return self.paint_slider(scene, node, colors, text_scale, measure);
        }
        let bounds = Self::slider_bounds(node);
        let mut slider = self.slider.clone();
        slider.value = slider.min + motion.position * (slider.max - slider.min);
        slider.divisions = None;
        slider.focused = node.focused;
        slider.rtl = node.rtl;
        let display = Self::format(self.scale.clamp(slider.min, slider.max));
        let transparent = ui_render::Color::rgba(0, 0, 0, 0);
        let mut track_colors = colors.clone();
        track_colors.thumb = transparent.clone();
        track_colors.thumb_text = transparent.clone();
        track_colors.overlay = transparent.clone();
        slider.paint(
            scene,
            bounds,
            &track_colors,
            Some(&display),
            text_scale,
            measure,
        );
        let (height, _, start, span) = slider.track_geometry(bounds);
        if height <= 0.0 || bounds.width() <= 0.0 {
            return true;
        }
        let y = (bounds.y0 + bounds.y1) / 2.0;
        let position = if slider.rtl {
            1.0 - motion.position
        } else {
            motion.position
        };
        let thumb_x = start + span * position;
        for index in 1..14 {
            let x = start + span * index as f64 / 14.0;
            if (slider.rtl && x > thumb_x) || (!slider.rtl && x < thumb_x) {
                scene.fill_circle(
                    ui_render::Point::new(x, y),
                    f64::from(slider.visual_size(2.0)),
                    colors.tick.clone(),
                );
            }
        }
        let mut thumb_colors = colors.clone();
        thumb_colors.active = transparent.clone();
        thumb_colors.inactive = transparent.clone();
        thumb_colors.outline = transparent;
        slider.paint(
            scene,
            bounds,
            &thumb_colors,
            Some(&display),
            text_scale,
            measure,
        );
        true
    }
}

/// The shared slider paints discrete positions immediately. This optional
/// state supplies Flutter's 75 ms discrete-position transition to a host that
/// schedules frames. Reduced motion snaps directly to the target.
pub struct AppTextScaleSettingMotion {
    start: f64,
    target: f64,
    position: f64,
    elapsed: std::time::Duration,
}

impl AppTextScaleSettingMotion {
    pub const THUMB_DURATION: std::time::Duration = std::time::Duration::from_millis(75);

    pub fn new(setting: &AppTextScaleSetting) -> Self {
        let position = (setting.semantic_scale() - setting.slider.min)
            / (setting.slider.max - setting.slider.min);
        Self {
            start: position,
            target: position,
            position,
            elapsed: std::time::Duration::ZERO,
        }
    }

    pub fn retarget(&mut self, setting: &AppTextScaleSetting, reduce_motion: bool) {
        let target = (setting.semantic_scale() - setting.slider.min)
            / (setting.slider.max - setting.slider.min);
        if target != self.target {
            self.start = self.position;
            self.target = target;
            self.elapsed = std::time::Duration::ZERO;
        }
        if reduce_motion {
            self.position = self.target;
        }
    }

    /// Returns whether the visible thumb moved. Continue scheduling while
    /// `is_animating` is true and stop scheduling as soon as it is false.
    pub fn advance(&mut self, elapsed: std::time::Duration, reduce_motion: bool) -> bool {
        let previous = self.position;
        if reduce_motion {
            self.position = self.target;
        } else if self.is_animating() {
            self.elapsed = (self.elapsed + elapsed).min(Self::THUMB_DURATION);
            if self.elapsed == Self::THUMB_DURATION {
                self.position = self.target;
            } else {
                let t = self.elapsed.as_secs_f64() / Self::THUMB_DURATION.as_secs_f64();
                let curve = crate::motion::flutter_cubic(t, 0.42, 0.0, 0.58, 1.0);
                self.position = self.start + (self.target - self.start) * curve;
            }
        }
        previous != self.position
    }

    pub fn is_animating(&self) -> bool {
        self.position != self.target
    }
}
