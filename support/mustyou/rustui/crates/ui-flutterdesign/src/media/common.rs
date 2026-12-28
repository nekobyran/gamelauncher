use std::time::Duration;

use ui_core::{Layout, View, Widget, model::ButtonStyle};
use ui_render::{Color, Point, Rect, Scene, Size, TextStyle};

use crate::controls::{AppSlider, SliderColors, StyledTextMeasure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaIcon {
    Shuffle,
    ShuffleSelected,
    Previous,
    Play,
    Pause,
    Next,
    Repeat,
    RepeatOne,
    VolumeDown,
    VolumeUp,
    VolumeOff,
    Playlist,
    Speed,
    Fullscreen,
    Tune,
    Close,
}

/// Colors are resolved by the host from its active Material theme.
#[derive(Clone, Debug)]
pub struct MediaColors {
    pub surface: Color,
    pub surface_low: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub inverse_surface: Color,
    pub on_inverse_surface: Color,
    pub slider: SliderColors,
    pub disabled_slider: SliderColors,
}

/// Default Material 3 type roles. Hosts using a desktop type ramp can provide
/// their theme-resolved sizes, weights, tracking and line-height multiples.
#[derive(Clone, Copy, Debug)]
pub struct MediaTypography {
    pub headline_small: TextStyle,
    pub body_large: TextStyle,
    pub body_medium: TextStyle,
    pub title_medium: TextStyle,
}
impl Default for MediaTypography {
    fn default() -> Self {
        Self {
            headline_small: TextStyle {
                size: 24.0,
                weight: 700.0,
                letter_spacing: 0.0,
                line_height: Some(1.33),
            },
            body_large: TextStyle {
                size: 16.0,
                weight: 400.0,
                letter_spacing: 0.5,
                line_height: Some(1.5),
            },
            body_medium: TextStyle {
                size: 14.0,
                weight: 400.0,
                letter_spacing: 0.25,
                line_height: Some(1.43),
            },
            title_medium: TextStyle {
                size: 16.0,
                weight: 700.0,
                letter_spacing: 0.15,
                line_height: Some(1.5),
            },
        }
    }
}

/// Appearance values that Flutter resolves from the platform/theme.
#[derive(Clone, Copy, Debug)]
pub struct MediaLayoutOptions {
    pub text_scale: f32,
    pub slider_track_height: f64,
    pub slider_hit_height: f64,
    pub rtl: bool,
    pub typography: MediaTypography,
}
impl MediaLayoutOptions {
    /// Compact desktop panels use the resolved button height for every row.
    pub fn compact_panel(mut self) -> Self {
        self.slider_hit_height = self.slider_track_height;
        self
    }
}
impl Default for MediaLayoutOptions {
    fn default() -> Self {
        Self {
            text_scale: 1.0,
            slider_track_height: 40.0,
            slider_hit_height: 48.0,
            rtl: false,
            typography: MediaTypography::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaResponse<E> {
    pub handled: bool,
    pub event: Option<E>,
}
impl<E> MediaResponse<E> {
    pub(crate) fn ignored() -> Self {
        Self {
            handled: false,
            event: None,
        }
    }
    pub(crate) fn handled() -> Self {
        Self {
            handled: true,
            event: None,
        }
    }
    pub(crate) fn event(event: E) -> Self {
        Self {
            handled: true,
            event: Some(event),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaSlider {
    Seek,
    Volume,
    Brightness,
    Contrast,
    Saturation,
}

/// A semantic node and the absolute logical bounds at which the host can
/// mount it. Useful for overlays because `ui-core::Layout` is flow-based.
#[derive(Clone, Debug)]
pub struct MediaViewSlot {
    pub view: View,
    pub bounds: Rect,
}
impl MediaViewSlot {
    pub(crate) fn new(mut view: View, bounds: Rect) -> Self {
        view.layout.width = Some(bounds.width().max(0.0) as f32);
        view.layout.height = Some(bounds.height().max(0.0) as f32);
        Self { view, bounds }
    }
}

pub(crate) fn scaled(mut style: TextStyle, scale: f32) -> TextStyle {
    style.size *= scale;
    style
}
pub(crate) fn ms(duration: Duration) -> f64 {
    // Match Dart Duration.inMilliseconds before mapping the slider range.
    duration.as_millis() as f64
}
pub(crate) fn seek(value: f64, duration: Duration) -> Duration {
    Duration::from_millis(value.clamp(0.0, ms(duration)).round() as u64)
}
pub(crate) fn slider(
    value: f64,
    min: f64,
    max: f64,
    enabled: bool,
    label: &str,
    options: MediaLayoutOptions,
) -> AppSlider {
    let mut slider = AppSlider::new(value.clamp(min, max));
    slider.min = min;
    slider.max = max;
    slider.enabled = enabled;
    slider.rtl = options.rtl;
    slider.track_height = options.slider_track_height;
    slider.semantic_label = Some(label.into());
    slider
}
pub(crate) fn slider_view(
    key: String,
    label: &str,
    value: f64,
    min: f64,
    max: f64,
    enabled: bool,
    height: f64,
    rtl: bool,
) -> View {
    View::new(
        key,
        Widget::Slider {
            label: label.into(),
            value: value.clamp(min, max) as f32,
            min: min as f32,
            max: max as f32,
            step: 0.0,
        },
    )
    .with_layout(Layout {
        height: Some(height as f32),
        rtl,
        ..Layout::default()
    })
    .disabled(!enabled)
}
pub(crate) fn button(key: String, label: &str) -> View {
    View::button(key, label, ButtonStyle::Text).with_layout(Layout {
        width: Some(48.0),
        height: Some(48.0),
        ..Layout::default()
    })
}

pub(crate) fn ellipsize(
    text: &str,
    width: f64,
    style: TextStyle,
    measure: &mut StyledTextMeasure<'_>,
) -> String {
    if measure(text, style).width <= width {
        return text.to_owned();
    }
    let mut prefix = text.to_owned();
    while !prefix.is_empty() {
        prefix.pop();
        let candidate = format!("{prefix}…");
        if measure(&candidate, style).width <= width {
            return candidate;
        }
    }
    if measure("…", style).width <= width {
        "…".into()
    } else {
        String::new()
    }
}
pub(crate) fn paint_text(
    scene: &mut Scene,
    rect: Rect,
    text: &str,
    style: TextStyle,
    color: Color,
    measure: &mut StyledTextMeasure<'_>,
    align: f64,
    ellipsis: bool,
) {
    let text = if ellipsis {
        ellipsize(text, rect.width().max(0.0), style, measure)
    } else {
        text.to_owned()
    };
    let extent = measure(&text, style);
    scene.push_clip(rect);
    scene.styled_text(
        Point::new(
            rect.x0 + (rect.width() - extent.width) * align,
            rect.y0 + (rect.height() - extent.height) / 2.0,
        ),
        &text,
        style,
        color,
    );
    scene.pop_clip();
}
pub(crate) fn paint_slider(
    scene: &mut Scene,
    rect: Rect,
    value: f64,
    min: f64,
    max: f64,
    enabled: bool,
    label: &str,
    display: &str,
    colors: &MediaColors,
    options: MediaLayoutOptions,
    measure: &mut StyledTextMeasure<'_>,
) {
    slider(value, min, max, enabled, label, options).paint(
        scene,
        rect,
        if enabled {
            &colors.slider
        } else {
            &colors.disabled_slider
        },
        Some(display),
        options.text_scale,
        measure,
    );
}
pub(crate) fn paint_icon_button(
    scene: &mut Scene,
    rect: Rect,
    icon: MediaIcon,
    foreground: Color,
    fill: Option<Color>,
    icon_size: f64,
    draw: &mut impl FnMut(&mut Scene, MediaIcon, Rect, Color),
) {
    if let Some(color) = fill {
        scene.fill_rect(rect, rect.height().min(rect.width()) / 2.0, color);
    }
    let icon_rect = Rect::from_center_size(rect.center(), Size::new(icon_size, icon_size));
    draw(scene, icon, icon_rect, foreground);
}

/// Flutter's music time is total minutes, including durations longer than one hour.
pub fn format_music_duration(duration: Duration) -> String {
    let seconds = duration.as_secs().min(359_999);
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
pub fn format_video_duration(duration: Duration) -> String {
    let seconds = duration.as_secs().min(359_999);
    let hours = seconds / 3600;
    if hours > 0 {
        format!("{hours}:{:02}:{:02}", (seconds % 3600) / 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// FractionalTranslation wraps the full route, not the 320 dp Material.
pub(crate) fn adjustment_offset(viewport: Rect, progress: f64) -> f64 {
    viewport.width() * (1. - progress)
}

pub(crate) const ADJUSTMENT_SCRIM_ALPHA: f64 = 0.22;
pub(crate) const ADJUSTMENT_WIDTH: f64 = 320.;

pub(crate) fn adjustment_outline(panel: Rect) -> ui_render::Path {
    ui_render::Path::rounded_rect_corners(panel, [24., 0., 0., 24.])
}

pub(crate) fn advance_adjustment(
    motion: &mut crate::motion::AppMotionEffectController,
    open: bool,
    elapsed: Duration,
    reduced: bool,
) {
    let target = f64::from(u8::from(open));
    motion.set_reduce_motion(reduced);
    if motion.target().offset.0 != target {
        let values = crate::motion::AppMotionValues {
            offset: (target, 0.),
            opacity: target,
            ..Default::default()
        };
        motion.animate_to(values, None, None, None);
    }
    motion.advance(elapsed);
}

pub(crate) fn adjustment_text(
    scene: &mut Scene,
    text: &str,
    origin: Point,
    title: bool,
    scale: f32,
    color: Color,
) {
    let (size, line) = crate::theme::AppDesktopDensity::BODY;
    let style = TextStyle {
        size: size * scale,
        weight: if title { 600. } else { 400. },
        letter_spacing: 0.,
        line_height: Some(line / size),
    };
    scene.styled_text_in_direction_with_platform_even_leading(
        Point::new(origin.x, origin.y - f64::from((line * scale).round()) * 0.5),
        text,
        style,
        None,
        ui_render::TextDirection::LeftToRight,
        color,
    );
}

pub(crate) fn adjustment_row(
    scene: &mut Scene,
    panel: Rect,
    rect: Rect,
    mut slider: AppSlider,
    display: &str,
    colors: &SliderColors,
    foreground: Color,
    metrics: crate::consistent_size::AppConsistentSize,
    scale: f32,
    measure: &mut StyledTextMeasure<'_>,
) {
    let y = rect.center().y;
    let (size, line) = crate::theme::AppDesktopDensity::BODY;
    let style = TextStyle {
        size: size * scale,
        weight: 400.,
        letter_spacing: 0.,
        line_height: Some(line / size),
    };
    adjustment_text(
        scene,
        slider.semantic_label.as_deref().unwrap_or_default(),
        Point::new(panel.x0 + 20., y),
        false,
        scale,
        foreground,
    );
    let width = measure(display, style).width;
    adjustment_text(
        scene,
        display,
        Point::new(panel.x1 - 20. - width, y),
        false,
        scale,
        foreground,
    );
    slider.configure_flutter_design(true, scale);
    slider.set_size_metrics(metrics);
    slider.paint(scene, rect, colors, Some(display), scale, measure);
}
