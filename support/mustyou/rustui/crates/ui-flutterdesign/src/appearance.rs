//! FlutterDesign 外观配色设置的受控状态与 HSV 编辑器。
//! 行为来源：`verification/nav-motion-rebased/lib/src/shared/widgets/app_appearance_palette.dart`
//! 和 `app_screen_color_picker.dart`。公开 Apache-2.0 历史版本见上游记录。

use std::cell::{Cell, Ref, RefCell, RefMut};
use std::rc::Rc;

use crate::controls::{AppSlider, SliderColors, StyledTextMeasure};
use crate::theme::{AppAppearancePalette, AppAppearancePaletteSource, AppAppearancePreferences};
use serde::{Deserialize, Serialize};
use ui_core::{
    ColorRole, Command, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
    model::{ButtonStyle, HitTargetStyle},
};
use ui_render::{BezPath, Color, Point, Rect, Scene};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PalettePreset {
    pub label: &'static str,
    pub argb: u32,
}

/// Persistent motion choice for the AppMaterialDialog family.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppDialogMotionPreference {
    #[default]
    Spatial,
    MaterialReference,
}

impl AppDialogMotionPreference {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spatial => "统一空间欠阻尼",
            Self::MaterialReference => "Material 参考档",
        }
    }
}

/// Shared appearance preferences for multiple views; clones point at the same
/// palette and dialog-motion state instead of duplicating host ownership.
#[derive(Clone)]
pub struct AppAppearancePreferencesScope {
    preferences: Rc<RefCell<AppAppearancePreferences>>,
    dialog_motion: Rc<Cell<AppDialogMotionPreference>>,
}

impl Default for AppAppearancePreferencesScope {
    fn default() -> Self {
        Self::new(AppAppearancePreferences::default())
    }
}

impl AppAppearancePreferencesScope {
    pub fn new(preferences: AppAppearancePreferences) -> Self {
        Self {
            preferences: Rc::new(RefCell::new(preferences)),
            dialog_motion: Rc::new(Cell::new(AppDialogMotionPreference::Spatial)),
        }
    }

    pub fn preferences(&self) -> Ref<'_, AppAppearancePreferences> {
        self.preferences.borrow()
    }

    pub fn preferences_mut(&self) -> RefMut<'_, AppAppearancePreferences> {
        self.preferences.borrow_mut()
    }

    pub fn dialog_motion(&self) -> AppDialogMotionPreference {
        self.dialog_motion.get()
    }

    pub fn set_dialog_motion(&self, motion: AppDialogMotionPreference) {
        self.dialog_motion.set(motion);
    }
}

impl From<AppDialogMotionPreference> for crate::controls::AppMaterialDialogMotion {
    fn from(value: AppDialogMotionPreference) -> Self {
        match value {
            AppDialogMotionPreference::Spatial => Self::Spatial,
            AppDialogMotionPreference::MaterialReference => Self::MaterialReference,
        }
    }
}

pub const PALETTE_PRESETS: [PalettePreset; 6] = [
    PalettePreset {
        label: "紫色",
        argb: 0xff67_50a4,
    },
    PalettePreset {
        label: "蓝色",
        argb: 0xff38_61a8,
    },
    PalettePreset {
        label: "青色",
        argb: 0xff00_6a6a,
    },
    PalettePreset {
        label: "绿色",
        argb: 0xff38_6a20,
    },
    PalettePreset {
        label: "橙色",
        argb: 0xff9a_4613,
    },
    PalettePreset {
        label: "玫红",
        argb: 0xff9d_405c,
    },
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ScreenColorError {
    Busy,
    Unavailable,
    SampleFailed,
    Platform(String),
}

impl std::fmt::Display for ScreenColorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => f.write_str("screen color picker is already active"),
            Self::Unavailable => f.write_str("screen color picker is unavailable"),
            Self::SampleFailed => f.write_str("could not read the selected screen pixel"),
            Self::Platform(message) => f.write_str(message),
        }
    }
}
impl std::error::Error for ScreenColorError {}

/// `None` 表示取消；取色从用户显式操作后开始，轮询不会阻塞 UI 线程。
pub trait AppScreenColorPicker {
    fn available(&self) -> bool;
    fn begin(&mut self) -> Result<(), ScreenColorError>;
    fn poll(&mut self) -> Option<Result<Option<u32>, ScreenColorError>>;
    fn cancel(&mut self) -> Result<(), ScreenColorError>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppearanceEffect {
    Changed(AppAppearancePalette),
    /// 宿主在当前帧完成后开始单次取色。
    RequestScreenColor,
    PickerFailed(ScreenColorError),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HsvColor {
    pub hue: f64,
    pub saturation: f64,
    pub value: f64,
}

impl HsvColor {
    pub fn from_argb(color: u32) -> Self {
        let red = f64::from((color >> 16) & 255) / 255.0;
        let green = f64::from((color >> 8) & 255) / 255.0;
        let blue = f64::from(color & 255) / 255.0;
        let max = red.max(green).max(blue);
        let min = red.min(green).min(blue);
        let delta = max - min;
        let hue = if delta == 0.0 {
            0.0
        } else if max == red {
            60.0 * ((green - blue) / delta).rem_euclid(6.0)
        } else if max == green {
            60.0 * ((blue - red) / delta + 2.0)
        } else {
            60.0 * ((red - green) / delta + 4.0)
        };
        Self {
            hue,
            saturation: if max == 0.0 { 0.0 } else { delta / max },
            value: max,
        }
    }

    pub fn to_argb(self) -> u32 {
        let hue = self.hue.rem_euclid(360.0);
        let saturation = self.saturation.clamp(0.0, 1.0);
        let value = self.value.clamp(0.0, 1.0);
        let chroma = value * saturation;
        let x = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match (hue / 60.0) as u8 {
            0 => (chroma, x, 0.0),
            1 => (x, chroma, 0.0),
            2 => (0.0, chroma, x),
            3 => (0.0, x, chroma),
            4 => (x, 0.0, chroma),
            _ => (chroma, 0.0, x),
        };
        let offset = value - chroma;
        let byte = |channel: f64| ((channel + offset) * 255.0).round() as u32;
        0xff00_0000 | (byte(r) << 16) | (byte(g) << 8) | byte(b)
    }
}

/// Controlled appearance entry for AppMaterialDialog motion. The host owns
/// modal lifecycle and persistence; this view only exposes the stable hit key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppAppearanceDialogSetting {
    motion: AppDialogMotionPreference,
}

impl AppAppearanceDialogSetting {
    pub const KEY: &'static str = "showcase:settings2.dialog-settings";
    pub const OPTION_KEY: &'static str = "showcase:settings2.dialog-settings/option";

    pub fn new(motion: AppDialogMotionPreference) -> Self {
        Self { motion }
    }

    pub fn motion(&self) -> AppDialogMotionPreference {
        self.motion
    }

    pub fn set_motion(&mut self, motion: AppDialogMotionPreference) {
        self.motion = motion;
    }

    pub fn control_row(&self, width: f32, text_scale: f32) -> View {
        self.list_tile(width, text_scale, false)
    }

    /// The desktop wrapper builds a Material ListTile using bodyLarge and
    /// bodyMedium. The explicit control_row API retains standard row spacing.
    pub fn list_tile(&self, width: f32, text_scale: f32, compact: bool) -> View {
        use crate::theme::{AppDesktopDensity, AppDesktopSettingsList};
        let scale = text_scale.clamp(1.0, 1.5);
        let (title_size, title_height) = AppDesktopDensity::BODY_LARGE;
        let (subtitle_size, subtitle_height) = if compact {
            AppDesktopDensity::BODY
        } else {
            (12.0, 18.0)
        };
        let (edge, gap, min_height) = if compact {
            (10.0, 10.0, 62.0)
        } else {
            (16.0, 12.0, AppDesktopSettingsList::TWO_LINE_HEIGHT * scale)
        };
        let spacer = |key: &str, width: f32| {
            View::group(key, [])
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        let title = View::new(
            format!("{}.title", Self::KEY),
            Widget::Text {
                text: "弹窗设置".into(),
                size: title_size,
                color: ColorRole::OnSurface,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            line_height: Some(title_height / title_size),
            platform_even_leading: true,
            ..TextFormat::default()
        });
        let subtitle = View::new(
            format!("{}.subtitle", Self::KEY),
            Widget::Text {
                text: self.motion.label().into(),
                size: subtitle_size,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            line_height: Some(subtitle_height / subtitle_size),
            platform_even_leading: true,
            ..TextFormat::default()
        });
        let labels =
            View::group(format!("{}.labels", Self::KEY), [title, subtitle]).with_layout(Layout {
                grow: 1.0,
                gap: if compact { 0.0 } else { 2.0 },
                ..Layout::default()
            });
        let icon = |suffix: &str, icon| {
            View::new(
                format!("{}.{suffix}", Self::KEY),
                Widget::Icon {
                    icon,
                    size: 24.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_semantics_excluded()
        };
        View::new(
            Self::KEY,
            Widget::HitTarget {
                label: "弹窗设置".into(),
            },
        )
        .with_layout(Layout {
            direction: Direction::Row,
            width: Some(width),
            min_height,
            ..Layout::default()
        })
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            12.0,
            0.08,
            0.10,
            0.10,
        ))
        .with_children([
            spacer("settings-dialog-settings.start", edge),
            icon("leading-icon", MaterialIcon::TuneRounded),
            spacer("settings-dialog-settings.leading-gap", gap),
            labels,
            spacer("settings-dialog-settings.trailing-gap", gap),
            icon("trailing-icon", MaterialIcon::ChevronRightRounded),
            spacer("settings-dialog-settings.end", edge),
        ])
    }
}

#[derive(Clone, Debug)]
pub struct PaletteEditor {
    pub hsv: HsvColor,
    pub hex: String,
    pub valid_hex: bool,
    pub hue_slider: AppSlider,
    pub saturation_slider: AppSlider,
    pub value_slider: AppSlider,
}

impl PaletteEditor {
    pub const FIELD_WIDTH: f64 = 380.0;
    pub const FIELD_HEIGHT: f64 = 140.0;

    pub fn new(color: u32) -> Self {
        let hsv = HsvColor::from_argb(color);
        let mut editor = Self {
            hsv,
            hex: format_hex(hsv.to_argb()),
            valid_hex: true,
            hue_slider: slider(hsv.hue, 360.0, "色相", "°"),
            saturation_slider: slider(hsv.saturation * 100.0, 100.0, "饱和度", "%"),
            value_slider: slider(hsv.value * 100.0, 100.0, "明度", "%"),
        };
        editor.sync_sliders();
        editor
    }

    fn sync_sliders(&mut self) {
        self.hue_slider.value = self.hsv.hue;
        self.hue_slider.semantic_value_override = Some(format!("{:.0}°", self.hsv.hue));
        self.saturation_slider.value = self.hsv.saturation * 100.0;
        self.saturation_slider.semantic_value_override =
            Some(format!("{:.0}%", self.hsv.saturation * 100.0));
        self.value_slider.value = self.hsv.value * 100.0;
        self.value_slider.semantic_value_override = Some(format!("{:.0}%", self.hsv.value * 100.0));
    }

    pub(crate) fn set_hsv(&mut self, hsv: HsvColor) {
        self.hsv = hsv;
        self.hex = format_hex(hsv.to_argb());
        self.valid_hex = true;
        self.sync_sliders();
    }

    pub fn set_hue(&mut self, hue: f64) {
        self.set_hsv(HsvColor {
            hue: hue.clamp(0.0, 360.0),
            ..self.hsv
        });
    }
    pub fn set_saturation(&mut self, percentage: f64) {
        self.set_hsv(HsvColor {
            saturation: (percentage / 100.0).clamp(0.0, 1.0),
            ..self.hsv
        });
    }
    pub fn set_value(&mut self, percentage: f64) {
        self.set_hsv(HsvColor {
            value: (percentage / 100.0).clamp(0.0, 1.0),
            ..self.hsv
        });
    }

    pub fn set_hex(&mut self, input: &str) {
        self.hex = input
            .chars()
            .filter(|ch| ch.is_ascii_hexdigit() || *ch == '#')
            .take(7)
            .collect();
        let digits = self.hex.strip_prefix('#').unwrap_or(&self.hex);
        self.valid_hex = digits.len() == 6 && digits.bytes().all(|ch| ch.is_ascii_hexdigit());
        if self.valid_hex {
            if let Ok(color) = u32::from_str_radix(digits, 16) {
                self.hsv = HsvColor::from_argb(0xff00_0000 | color);
                self.sync_sliders();
            }
        }
    }

    /// 指针位置使用组件的逻辑坐标；拖出区域时保持在边缘。
    pub fn set_sv_from_point(&mut self, bounds: Rect, point: Point) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        self.set_hsv(HsvColor {
            saturation: ((point.x - bounds.x0) / bounds.width()).clamp(0.0, 1.0),
            value: (1.0 - (point.y - bounds.y0) / bounds.height()).clamp(0.0, 1.0),
            ..self.hsv
        });
    }

    pub fn paint_sv_field(&self, scene: &mut Scene, bounds: Rect) {
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        let path = rounded_rect(bounds, 8.0);
        scene.push_clip_path(path.clone());
        let hue = color(
            HsvColor {
                hue: self.hsv.hue,
                saturation: 1.0,
                value: 1.0,
            }
            .to_argb(),
        );
        scene.fill_linear_gradient(
            path.clone(),
            Point::new(bounds.x0, bounds.y0),
            Point::new(bounds.x1, bounds.y0),
            &[(0.0, Color::rgb(255, 255, 255)), (1.0, hue)],
        );
        scene.fill_linear_gradient(
            path,
            Point::new(bounds.x0, bounds.y0),
            Point::new(bounds.x0, bounds.y1),
            &[(0.0, Color::rgba(0, 0, 0, 0)), (1.0, Color::rgb(0, 0, 0))],
        );
        scene.pop_clip();
        let left = (self.hsv.saturation * bounds.width() - 7.0)
            .clamp(0.0, (bounds.width() - 14.0).max(0.0));
        let top = ((1.0 - self.hsv.value) * bounds.height() - 7.0)
            .clamp(0.0, (bounds.height() - 14.0).max(0.0));
        let marker = Rect::new(
            bounds.x0 + left,
            bounds.y0 + top,
            bounds.x0 + left + 14.0,
            bounds.y0 + top + 14.0,
        );
        scene.shadow(marker, 7.0, 2.0, Color::rgba(0, 0, 0, 80));
        scene.fill_rect(marker, 7.0, color(self.hsv.to_argb()));
        scene.stroke_rect(marker, 7.0, Color::rgb(255, 255, 255), 2.0);
    }

    pub fn paint_preview(&self, scene: &mut Scene, bounds: Rect) {
        scene.fill_rect(
            bounds,
            bounds.width().min(bounds.height()) / 2.0,
            color(self.hsv.to_argb()),
        );
    }

    /// 用共享 AppSlider 绘制三个控件；bounds 对应其语义节点的可见区域。
    pub fn paint_sliders(
        &self,
        scene: &mut Scene,
        bounds: [Rect; 3],
        colors: &SliderColors,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        for (slider, rect) in [
            &self.hue_slider,
            &self.saturation_slider,
            &self.value_slider,
        ]
        .into_iter()
        .zip(bounds)
        {
            slider.paint(
                scene,
                rect,
                colors,
                Some(&slider.semantics_value()),
                text_scale,
                measure,
            );
        }
    }
}

fn slider(value: f64, max: f64, label: &str, unit: &str) -> AppSlider {
    let mut slider = AppSlider::new(value);
    slider.max = max;
    slider.semantic_label = Some(label.to_owned());
    slider.semantic_value_override = Some(format!("{value:.0}{unit}"));
    slider
}

fn format_hex(color: u32) -> String {
    format!("#{:06X}", color & 0x00ff_ffff)
}
fn color(argb: u32) -> Color {
    Color::rgb((argb >> 16) as u8, (argb >> 8) as u8, argb as u8)
}

fn rounded_rect(rect: Rect, radius: f64) -> BezPath {
    let radius = radius
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    let mut path = BezPath::new();
    path.move_to((rect.x0 + radius, rect.y0));
    path.line_to((rect.x1 - radius, rect.y0));
    path.quad_to((rect.x1, rect.y0), (rect.x1, rect.y0 + radius));
    path.line_to((rect.x1, rect.y1 - radius));
    path.quad_to((rect.x1, rect.y1), (rect.x1 - radius, rect.y1));
    path.line_to((rect.x0 + radius, rect.y1));
    path.quad_to((rect.x0, rect.y1), (rect.x0, rect.y1 - radius));
    path.line_to((rect.x0, rect.y0 + radius));
    path.quad_to((rect.x0, rect.y0), (rect.x0 + radius, rect.y0));
    path.close_path();
    path
}

/// 受控配色：`Changed` 由应用保存并通过 `set_palette` 回传。
pub struct AppAppearancePaletteSetting {
    palette: AppAppearancePalette,
    pub screen_picker_available: bool,
    pub picking: bool,
    pub picker_error: Option<ScreenColorError>,
    pub editor: Option<PaletteEditor>,
}

impl AppAppearancePaletteSetting {
    pub const CONTROL_WIDTH: f32 = 420.0;
    pub const SYSTEM_KEY: &'static str = "appearance-palette-system";
    pub const CUSTOM_KEY: &'static str = "appearance-palette-custom";
    pub const PICKER_KEY: &'static str = "appearance-screen-picker";
    pub const SV_KEY: &'static str = "appearance-sv-field";
    pub const HUE_KEY: &'static str = "appearance-hue";
    pub const SATURATION_KEY: &'static str = "appearance-saturation";
    pub const VALUE_KEY: &'static str = "appearance-value";
    pub const HEX_KEY: &'static str = "appearance-hex";
    pub const CONFIRM_KEY: &'static str = "appearance-confirm";
    pub const CANCEL_KEY: &'static str = "appearance-cancel";

    pub fn new(palette: AppAppearancePalette, screen_picker_available: bool) -> Self {
        Self {
            palette,
            screen_picker_available,
            picking: false,
            picker_error: None,
            editor: None,
        }
    }
    pub fn palette(&self) -> AppAppearancePalette {
        self.palette
    }
    pub fn set_palette(&mut self, palette: AppAppearancePalette) {
        self.palette = palette;
    }
    pub fn preset_key(argb: u32) -> String {
        format!("appearance-palette-{argb}")
    }

    /// 在预设按钮边缘绘制源组件的颜色圆点。
    pub fn paint_preset_swatch(scene: &mut Scene, bounds: Rect, preset: PalettePreset) {
        let size = 18.0_f64.min(bounds.height()).min(bounds.width());
        let y = (bounds.y0 + bounds.y1 - size) / 2.0;
        scene.fill_rect(
            Rect::new(bounds.x0 + 8.0, y, bounds.x0 + 8.0 + size, y + size),
            size / 2.0,
            color(preset.argb),
        );
    }

    pub fn handle(&mut self, action: &Command) -> Option<AppearanceEffect> {
        match action {
            Command::Click { key } if key == Self::SYSTEM_KEY => {
                Some(AppearanceEffect::Changed(AppAppearancePalette {
                    source: AppAppearancePaletteSource::System,
                    ..self.palette
                }))
            }
            Command::Click { key } if key == Self::CUSTOM_KEY => {
                self.editor = Some(PaletteEditor::new(self.palette.custom_color));
                None
            }
            Command::Click { key }
                if key == Self::PICKER_KEY && self.screen_picker_available && !self.picking =>
            {
                self.picking = true;
                self.picker_error = None;
                Some(AppearanceEffect::RequestScreenColor)
            }
            Command::Click { key } if key == Self::CANCEL_KEY => {
                self.editor = None;
                None
            }
            Command::Click { key } if key == Self::CONFIRM_KEY => {
                let color = self
                    .editor
                    .as_ref()
                    .filter(|editor| editor.valid_hex)?
                    .hsv
                    .to_argb();
                self.editor = None;
                Some(AppearanceEffect::Changed(AppAppearancePalette {
                    source: AppAppearancePaletteSource::Custom,
                    custom_color: color,
                    ..self.palette
                }))
            }
            Command::Click { key } => PALETTE_PRESETS
                .iter()
                .find(|preset| *key == Self::preset_key(preset.argb))
                .map(|preset| {
                    AppearanceEffect::Changed(AppAppearancePalette {
                        source: AppAppearancePaletteSource::Preset,
                        preset_color: preset.argb,
                        ..self.palette
                    })
                }),
            Command::ChangeNumber { key, value } => {
                let editor = self.editor.as_mut()?;
                match key.as_str() {
                    Self::HUE_KEY => editor.set_hue(f64::from(*value)),
                    Self::SATURATION_KEY => editor.set_saturation(f64::from(*value)),
                    Self::VALUE_KEY => editor.set_value(f64::from(*value)),
                    _ => (),
                }
                None
            }
            Command::ChangeText { key, value } if key == Self::HEX_KEY => {
                self.editor.as_mut()?.set_hex(value);
                None
            }
            _ => None,
        }
    }

    pub fn screen_color_result(
        &mut self,
        result: Result<Option<u32>, ScreenColorError>,
    ) -> Option<AppearanceEffect> {
        if !self.picking {
            return None;
        }
        self.picking = false;
        match result {
            Ok(Some(color)) => Some(AppearanceEffect::Changed(AppAppearancePalette {
                source: AppAppearancePaletteSource::Custom,
                custom_color: color,
                ..self.palette
            })),
            Ok(None) => None,
            Err(error) => {
                self.picker_error = Some(error.clone());
                Some(AppearanceEffect::PickerFailed(error))
            }
        }
    }

    /// 视图节点保留固定键；宿主将 SV 区域快照 bounds 与指针交给 `set_sv_from_point`，并在对应区域调用 `paint_sv_field`。
    pub fn view(&self, width: f32) -> View {
        let mut children = vec![Self::title(), Self::subtitle()];
        children.extend(self.controls(width));
        if let Some(editor) = &self.editor {
            children.push(editor_view(editor));
        }
        Self::group(children)
    }

    fn title() -> View {
        View::text("appearance-palette-title", "配色方案", 14.0)
    }

    fn subtitle() -> View {
        View::new(
            "appearance-palette-subtitle",
            Widget::Text {
                text: "系统配色或选择应用主题颜色".into(),
                size: 12.0,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            },
        )
    }

    /// 用设置行的实际可用宽度换行，编辑器由宿主的弹窗承载。
    pub fn control_row(&self, width: f32, text_scale: f32) -> View {
        use crate::settings::AppSettingsControlRow;
        let (_, trailing) =
            AppSettingsControlRow::control_layout(width, text_scale, Self::CONTROL_WIDTH);
        let mut controls = self.controls(trailing);
        if self.screen_picker_available {
            let mut picker = controls.split_off(1);
            for child in &mut picker {
                if matches!(&child.widget, Widget::Text { .. }) {
                    child.text_format = Some(TextFormat {
                        line_height: Some(16.0 / 12.0),
                        platform_even_leading: true,
                        ..TextFormat::default()
                    });
                }
            }
            controls.push(View::group("appearance-picker-details", picker));
        }
        let mut row = AppSettingsControlRow::new(Self::title(), Self::group(controls));
        row.control_width = Self::CONTROL_WIDTH;
        row.subtitle = Some(Self::subtitle().with_text_format(TextFormat {
            line_height: Some(18.0 / 12.0),
            platform_even_leading: true,
            ..TextFormat::default()
        }));
        let mut view = row.view("appearance-palette-row", width, text_scale, false);
        style_palette_chips(&mut view, width, text_scale);
        view
    }

    /// Paint choice surfaces and the selected mark from this row. Pass the
    /// local key after removing any namespace added by the host.
    pub fn paint_choice(
        scene: &mut Scene,
        node: &ui_core::NodeSnapshot,
        key: &str,
        resolve: impl Fn(ColorRole) -> Color,
    ) -> bool {
        if key.starts_with("appearance-palette-") {
            let bounds = Rect::from_origin_size(
                (f64::from(node.bounds.x), f64::from(node.bounds.y)),
                (f64::from(node.bounds.width), f64::from(node.bounds.height)),
            );
            if key.ends_with(".swatch")
                && let Some([r, g, b, a]) = node.surface_color
            {
                // CircleAvatar uses a circle primitive, including during a
                // category transition when its parent owns a fading layer.
                scene.fill_circle(
                    ui_render::Point::new(
                        bounds.center().x + f64::from(node.local_x_residual),
                        bounds.center().y + f64::from(node.local_y_residual),
                    ),
                    bounds.width().min(bounds.height()) * 0.5,
                    Color::rgba(r, g, b, a),
                );
                return true;
            }
            if key.ends_with(".container")
                && let Widget::Surface { color, radius } = node.widget
            {
                let selected = color == ColorRole::SecondaryContainer;
                let clear = Color::rgba(0, 0, 0, 0);
                crate::controls::paint_chip_material(
                    scene,
                    bounds,
                    resolve(ColorRole::Surface),
                    if selected { resolve(color) } else { clear },
                    if selected {
                        clear
                    } else {
                        resolve(ColorRole::OutlineVariant)
                    },
                    f64::from(radius) / 8.0,
                );
                return true;
            }
            if let Widget::Icon {
                icon: MaterialIcon::Check,
                color,
                size,
            } = node.widget
            {
                crate::controls::paint_chip_checkmark(
                    scene,
                    bounds.center(),
                    f64::from(size),
                    1.0,
                    resolve(color),
                );
                return true;
            }
        }
        false
    }

    fn controls(&self, width: f32) -> Vec<View> {
        let mut choices = vec![choice(
            Self::SYSTEM_KEY,
            "系统",
            self.palette.uses_system_color(),
        )];
        choices.extend(PALETTE_PRESETS.iter().map(|preset| {
            choice(
                &Self::preset_key(preset.argb),
                preset.label,
                self.palette.source == AppAppearancePaletteSource::Preset
                    && self.palette.preset_color == preset.argb,
            )
        }));
        choices.push(choice(
            Self::CUSTOM_KEY,
            "自定义",
            self.palette.source == AppAppearancePaletteSource::Custom,
        ));
        let mut children = vec![
            View::group("appearance-palette-choices", choices).with_layout(Layout {
                direction: Direction::Grid,
                columns: ((width + 8.0) / 107.0).floor().clamp(1.0, 4.0) as u16,
                gap: 8.0,
                ..Layout::default()
            }),
        ];
        if self.screen_picker_available {
            children.push(
                View::button(Self::PICKER_KEY, "开启一键取色", ButtonStyle::Outlined)
                    .disabled(self.picking),
            );
            children.push(View::text(
                "appearance-picker-instructions",
                if self.picking {
                    "点击屏幕任意位置取色，按 Esc 取消"
                } else {
                    "从屏幕选择颜色，按 Esc 取消"
                },
                12.0,
            ));
            if self.picker_error.is_some() {
                children.push(View::new(
                    "appearance-picker-error",
                    Widget::Text {
                        text: "取色失败，请重试".into(),
                        size: 12.0,
                        color: ColorRole::Error,
                        heading: false,
                    },
                ));
            }
        }
        children
    }

    fn group(children: Vec<View>) -> View {
        View::group("appearance-palette-setting", children).with_layout(Layout {
            max_width: Some(Self::CONTROL_WIDTH),
            gap: 8.0,
            ..Layout::default()
        })
    }

    /// 对话框宿主可分别挂载选择区与编辑器，维持独立的模态与焦点路由。
    pub fn selection_view(&self, width: f32) -> View {
        let mut view = self.view(width);
        view.children
            .retain(|child| child.key != "appearance-editor");
        view
    }

    pub fn editor_view(&self) -> Option<View> {
        self.editor.as_ref().map(editor_view)
    }
}

// ChoiceChip uses neutral outlines, not the foreground of an outlined button.
fn style_palette_chips(view: &mut View, width: f32, scale: f32) {
    let width = view.layout.width.unwrap_or(width);
    if view.key == AppAppearancePaletteSetting::PICKER_KEY {
        let Widget::Button { label, .. } = &view.widget else {
            return;
        };
        let label = label.clone();
        let key = view.key.clone();
        let button_width = (50.0 + 78.0 * scale).min(width);
        let button_height = 32.0_f32.max(18.0 * scale + 8.0);
        // 保留原有点击键与语义，复用按钮边框并独立放置图标和文字。
        let background = View::new(
            format!("{key}.background"),
            Widget::Surface {
                color: ColorRole::Surface,
                radius: button_height / 2.0,
            },
        )
        .with_surface_alpha(0.0)
        .with_surface_border(ColorRole::Outline, 1.0, 1.0)
        .with_layout(Layout {
            absolute: Some(ui_core::AbsolutePosition {
                left: 0.0,
                top: 0.0,
            }),
            width: Some(button_width),
            height: Some(button_height),
            ..Layout::default()
        })
        .with_input_excluded()
        .with_semantics_excluded();
        let spacer = |suffix: &str, width: f32| {
            View::group(format!("{key}.{suffix}"), [])
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        let icon = View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon: MaterialIcon::Colorize,
                size: 18.0,
                color: ColorRole::Primary,
            },
        )
        .with_semantics_excluded();
        let text = View::new(
            format!("{key}.label"),
            Widget::Text {
                text: label.clone(),
                size: 13.0,
                color: ColorRole::Primary,
                heading: false,
            },
        )
        .with_layout(Layout {
            width: Some((button_width - 50.0).max(0.0)),
            ..Layout::default()
        })
        .with_text_format(TextFormat {
            weight: 500.0,
            line_height: Some(18.0 / 13.0),
            overflow: ui_core::TextOverflow::Ellipsis,
            platform_even_leading: true,
            ..TextFormat::default()
        })
        .with_semantics_excluded();
        view.widget = Widget::HitTarget { label };
        view.layout = Layout {
            direction: Direction::Row,
            width: Some(button_width),
            height: Some(button_height),
            ..Layout::default()
        };
        view.hit_target_style = Some(HitTargetStyle::new(
            ColorRole::Primary,
            button_height / 2.0,
            0.08,
            0.12,
            0.10,
        ));
        view.hard_clip_rect = button_width < 38.0;
        view.children = vec![
            background,
            spacer("leading", 12.0),
            icon,
            spacer("icon-gap", 8.0),
            text,
        ];
        return;
    }
    if view.key != "appearance-palette-choices" {
        for child in &mut view.children {
            style_palette_chips(child, width, scale);
        }
        return;
    }
    let choices = std::mem::take(&mut view.children);
    view.layout = Layout {
        gap: 4.0,
        ..Default::default()
    };
    let mut line_width = 0.0;
    for choice in choices {
        let Widget::Button { label, style } = &choice.widget else {
            continue;
        };
        let selected = *style == ButtonStyle::Tonal;
        let key = &choice.key;
        let has_icon = selected || key != AppAppearancePaletteSetting::SYSTEM_KEY;
        let chip_width = (if has_icon { 52.0 } else { 32.0 }
            + label.chars().count() as f32 * 13.0 * scale)
            .min(width);
        if view.children.is_empty() || line_width + 8.0 + chip_width > width {
            let line = View::group(format!("{}.line.{}", view.key, view.children.len()), [])
                .with_layout(Layout {
                    direction: Direction::Row,
                    gap: 8.0,
                    ..Layout::default()
                });
            view.children.push(line);
            line_width = chip_width;
        } else {
            line_width += 8.0 + chip_width;
        }
        let tint = if selected {
            ColorRole::OnSecondaryContainer
        } else {
            ColorRole::OnSurfaceVariant
        };
        let icon = |icon, color| {
            View::new(
                format!("{key}.icon"),
                Widget::Icon {
                    icon,
                    size: 18.0,
                    color,
                },
            )
            .with_semantics_excluded()
        };
        let space = |side, width| {
            View::group(format!("{key}.{side}"), [])
                .with_layout(Layout {
                    width: Some(width),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        // Flutter ChoiceChip reserves a 20px avatar slot, with a centered
        // 18px icon and symmetrical 8px outer and label padding.
        let mut content = vec![space("start", if has_icon { 9.0 } else { 16.0 })];
        if selected {
            content.push(icon(MaterialIcon::Check, tint));
        } else if key == AppAppearancePaletteSetting::CUSTOM_KEY {
            content.push(icon(MaterialIcon::PaletteOutlined, ColorRole::Primary));
        } else if let Some(preset) = PALETTE_PRESETS
            .iter()
            .find(|p| *key == AppAppearancePaletteSetting::preset_key(p.argb))
        {
            let [alpha, r, g, b] = preset.argb.to_be_bytes();
            content.push(
                View::new(
                    format!("{key}.swatch"),
                    Widget::Surface {
                        color: ColorRole::Primary,
                        radius: 9.0,
                    },
                )
                .with_surface_color([r, g, b, alpha])
                .with_layout(Layout {
                    width: Some(18.0),
                    height: Some(18.0),
                    ..Default::default()
                })
                .with_semantics_excluded(),
            );
        }
        if has_icon {
            content.push(space("label-gap", 8.0));
        }
        content.push(
            View::new(
                format!("{key}.label"),
                Widget::Text {
                    text: label.clone(),
                    size: 13.0,
                    color: tint,
                    heading: false,
                },
            )
            .with_text_format(TextFormat {
                weight: 500.0,
                line_height: Some(18.0 / 13.0),
                platform_even_leading: true,
                ..Default::default()
            })
            .with_semantics_excluded(),
        );
        content.push(space("end", if has_icon { 17.0 } else { 16.0 }));
        let target = View::new(
            key.clone(),
            Widget::HitTarget {
                label: label.clone(),
            },
        )
        .with_semantic_selected(selected)
        .with_hit_target_style(HitTargetStyle::new(tint, 8.0, 0.08, 0.10, 0.10))
        .with_layout(Layout {
            direction: Direction::Row,
            min_height: 32.0,
            ..Default::default()
        })
        .with_children(content);
        let surface = View::new(
            format!("{key}.container"),
            Widget::Surface {
                color: if selected {
                    ColorRole::SecondaryContainer
                } else {
                    ColorRole::Surface
                },
                radius: 8.0,
            },
        )
        .with_children([target]);
        let chip = if selected {
            surface
        } else {
            surface.with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
        }
        .with_layout(Layout {
            width: Some(chip_width),
            ..Default::default()
        });
        view.children
            .last_mut()
            .expect("chip row")
            .children
            .push(chip);
    }
}

fn choice(key: &str, label: &str, selected: bool) -> View {
    View::button(
        key,
        label,
        if selected {
            ButtonStyle::Tonal
        } else {
            ButtonStyle::Outlined
        },
    )
}

fn editor_view(editor: &PaletteEditor) -> View {
    let sv = View::button(
        AppAppearancePaletteSetting::SV_KEY,
        "饱和度和明度",
        ButtonStyle::Text,
    )
    .with_layout(Layout {
        height: Some(PaletteEditor::FIELD_HEIGHT as f32),
        ..Layout::default()
    });
    let slider_view = |key: &str, slider: &AppSlider| {
        View::new(
            key,
            Widget::Slider {
                label: slider.semantic_label.clone().unwrap_or_default(),
                value: slider.value as f32,
                min: slider.min as f32,
                max: slider.max as f32,
                step: 1.0,
            },
        )
        .with_layout(Layout {
            height: Some((slider.track_height as f32).max(48.0)),
            ..Layout::default()
        })
    };
    let hex = View::new(
        AppAppearancePaletteSetting::HEX_KEY,
        Widget::Input {
            label: "HEX".into(),
            value: editor.hex.clone(),
            hint: "#RRGGBB".into(),
            multiline: false,
        },
    );
    let mut content = vec![
        View::text("appearance-editor-title", "自定义配色", 20.0),
        sv,
        slider_view(AppAppearancePaletteSetting::HUE_KEY, &editor.hue_slider),
        slider_view(
            AppAppearancePaletteSetting::SATURATION_KEY,
            &editor.saturation_slider,
        ),
        slider_view(AppAppearancePaletteSetting::VALUE_KEY, &editor.value_slider),
        hex,
    ];
    if !editor.valid_hex {
        content.push(View::new(
            "appearance-hex-error",
            Widget::Text {
                text: "请输入 6 位十六进制颜色".into(),
                size: 12.0,
                color: ColorRole::Error,
                heading: false,
            },
        ));
    }
    content.push(
        View::group(
            "appearance-editor-actions",
            [
                View::button(
                    AppAppearancePaletteSetting::CANCEL_KEY,
                    "取消",
                    ButtonStyle::Text,
                ),
                View::button(
                    AppAppearancePaletteSetting::CONFIRM_KEY,
                    "确认",
                    ButtonStyle::Filled,
                )
                .disabled(!editor.valid_hex),
            ],
        )
        .with_layout(Layout {
            direction: Direction::Row,
            gap: 8.0,
            ..Layout::default()
        }),
    );
    View::new(
        "appearance-editor",
        Widget::Surface {
            color: ColorRole::SurfaceContainerHigh,
            radius: 24.0,
        },
    )
    .with_layout(Layout {
        max_width: Some(428.0),
        padding: 24.0,
        gap: 12.0,
        ..Layout::default()
    })
    .with_children([View::new("appearance-editor-scroll", Widget::Scroll).with_children(content)])
}

#[cfg(test)]
mod dialog_settings_tests {
    use super::*;

    fn texts(view: &View, output: &mut Vec<String>) {
        if let Widget::Text { text, .. } = &view.widget {
            output.push(text.clone());
        }
        for child in &view.children {
            texts(child, output);
        }
    }

    #[test]
    fn dialog_motion_preference_uses_exact_storage_values_and_mapping() {
        assert_eq!(
            AppDialogMotionPreference::default(),
            AppDialogMotionPreference::Spatial
        );
        assert_eq!(
            serde_json::to_string(&AppDialogMotionPreference::Spatial).unwrap(),
            "\"spatial\""
        );
        assert_eq!(
            serde_json::to_string(&AppDialogMotionPreference::MaterialReference).unwrap(),
            "\"material_reference\""
        );
        assert_eq!(
            serde_json::from_str::<AppDialogMotionPreference>("\"material_reference\"").unwrap(),
            AppDialogMotionPreference::MaterialReference
        );
        assert!(serde_json::from_str::<AppDialogMotionPreference>("\"reference\"").is_err());
        assert_eq!(
            crate::controls::AppMaterialDialogMotion::from(AppDialogMotionPreference::Spatial),
            crate::controls::AppMaterialDialogMotion::Spatial
        );
        assert_eq!(
            crate::controls::AppMaterialDialogMotion::from(
                AppDialogMotionPreference::MaterialReference
            ),
            crate::controls::AppMaterialDialogMotion::MaterialReference
        );
    }

    #[test]
    fn controlled_dialog_setting_preserves_key_labels_and_motion() {
        let mut setting = AppAppearanceDialogSetting::new(AppDialogMotionPreference::Spatial);
        assert_eq!(setting.motion(), AppDialogMotionPreference::Spatial);
        let row = setting.control_row(720.0, 1.25);
        assert_eq!(row.key, AppAppearanceDialogSetting::KEY);
        assert!(matches!(row.widget, Widget::HitTarget { .. }));
        assert_eq!(row.layout.width, Some(720.0));
        assert!(row.layout.min_height >= crate::theme::AppDesktopSettingsList::TWO_LINE_HEIGHT);
        let mut labels = Vec::new();
        texts(&row, &mut labels);
        assert!(labels.iter().any(|label| label == "弹窗设置"));
        assert!(labels.iter().any(|label| label == "统一空间欠阻尼"));
        let mut icons = Vec::new();
        fn collect_icons(view: &View, output: &mut Vec<MaterialIcon>) {
            if let Widget::Icon { icon, .. } = &view.widget {
                output.push(*icon);
            }
            for child in &view.children {
                collect_icons(child, output);
            }
        }
        collect_icons(&row, &mut icons);
        assert!(icons.contains(&MaterialIcon::TuneRounded));
        assert!(icons.contains(&MaterialIcon::ChevronRightRounded));

        setting.set_motion(AppDialogMotionPreference::MaterialReference);
        assert_eq!(
            setting.motion(),
            AppDialogMotionPreference::MaterialReference
        );
        let mut labels = Vec::new();
        texts(&setting.control_row(720.0, 1.0), &mut labels);
        assert!(labels.iter().any(|label| label == "Material 参考档"));
    }

    #[test]
    fn appearance_preferences_scope_shares_palette_and_dialog_motion() {
        let scope = AppAppearancePreferencesScope::default();
        let clone = scope.clone();
        assert_eq!(clone.dialog_motion(), AppDialogMotionPreference::Spatial);
        assert_eq!(
            clone.preferences().palette(),
            AppAppearancePalette::default()
        );

        scope.set_dialog_motion(AppDialogMotionPreference::MaterialReference);
        assert_eq!(
            clone.dialog_motion(),
            AppDialogMotionPreference::MaterialReference
        );
        clone.preferences_mut().set_palette(AppAppearancePalette {
            source: AppAppearancePaletteSource::Preset,
            ..AppAppearancePalette::default()
        });
        assert_eq!(
            scope.preferences().palette().source,
            AppAppearancePaletteSource::Preset
        );
    }
}
