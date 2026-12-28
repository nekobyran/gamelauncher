//! Reference: current `verification/nav-motion-rebased/lib/src/shared/widgets/app_slider.dart`.
use super::geometry::StyledTextMeasure;
use crate::consistent_size::AppConsistentSize;
use crate::theme::AppDesktopDensity;
use ui_render::{Rect, Scene};

pub use ui_render::SliderColors;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SliderOutput {
    pub started: Option<f64>,
    pub changed: Option<f64>,
    pub ended: Option<f64>,
}

/// Local interaction state; `changed` values can be forwarded to the model.
#[derive(Clone, Debug)]
pub struct AppSlider {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub divisions: Option<u32>,
    pub enabled: bool,
    pub rtl: bool,
    pub focused: bool,
    /// Material button height resolved by the host theme. The 40dp initial
    /// value is the normal-density fallback; FlutterDesign desktop resolves to
    /// 32dp. The host must use its resolved button height for fidelity.
    pub track_height: f64,
    pub outline_width: f64,
    pub font_size: f32,
    pub continuous_step: f64,
    pub semantic_label: Option<String>,
    pub semantic_value_override: Option<String>,
    size_metrics: Option<AppConsistentSize>,
    desktop: bool,
    dragging: bool,
}

impl AppSlider {
    pub fn new(value: f64) -> Self {
        Self {
            value,
            min: 0.0,
            max: 1.0,
            divisions: None,
            enabled: true,
            rtl: false,
            focused: false,
            track_height: 40.0,
            outline_width: 2.0,
            font_size: 11.0,
            continuous_step: 0.05,
            semantic_label: None,
            semantic_value_override: None,
            size_metrics: None,
            desktop: false,
            dragging: false,
        }
    }

    /// 按 FlutterDesign 的桌面或常规主题解析滑块默认尺寸与文字字号。
    /// 宿主仍可在调用后覆盖 `track_height` 和 `font_size`。
    pub fn configure_flutter_design(&mut self, desktop: bool, text_scale: f32) {
        self.desktop = desktop;
        self.font_size = if desktop {
            AppDesktopDensity::SUPPORTING.0
        } else {
            11.0
        };
        let line_height = if desktop {
            AppDesktopDensity::BODY.1
        } else {
            20.0
        };
        let padding = if desktop { 8.0 } else { 0.0 };
        let minimum = if desktop { 32.0 } else { 40.0 };
        self.track_height = f64::from((line_height * text_scale + padding).max(minimum));
    }

    /// 在主题配置及自定义轨道高度之后设置桌面窗口的像素换算。
    /// 原始配置保持不变，窗口 DPI 变化时可直接再次调用。
    pub fn set_size_metrics(&mut self, metrics: AppConsistentSize) {
        self.size_metrics = Some(metrics);
    }

    /// 将滑块可见部件的参考像素换算成当前窗口的逻辑尺寸。
    pub fn visual_size(&self, pixels: f32) -> f32 {
        self.size_metrics
            .map_or(pixels, |metrics| metrics.logical(pixels))
    }

    pub fn format_value(value: f64) -> String {
        if !value.is_finite() {
            return value.to_string();
        }
        if (value - value.round()).abs() < 0.0001 {
            return format!("{:.0}", value.round());
        }
        let mut text = format!("{value:.2}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }

    pub fn semantics_value(&self) -> String {
        self.semantic_value_override
            .clone()
            .unwrap_or_else(|| Self::format_value(self.clamped()))
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Flutter places a discrete thumb on the nearest division even while the
    /// caller's controlled value (and its label) lies between two divisions.
    pub fn visual_fraction(&self) -> f64 {
        if self.max <= self.min {
            return 0.0;
        }
        let fraction = (self.clamped() - self.min) / (self.max - self.min);
        self.divisions
            .filter(|&v| v > 0)
            .map_or(fraction, |v| (fraction * v as f64).round() / v as f64)
    }

    fn clamped(&self) -> f64 {
        // Reconciliation reports an invalid range instead of panicking during view creation.
        if self.min <= self.max {
            self.value.clamp(self.min, self.max)
        } else {
            self.value
        }
    }

    /// 返回轨道高度、滑块半径、圆心起点和圆心行程，供绘制及输入共用。
    pub fn track_geometry(&self, bounds: Rect) -> (f64, f64, f64, f64) {
        ui_render::PillSlider::geometry(
            self.track_height * f64::from(self.visual_size(1.0)),
            bounds,
        )
    }

    fn value_at(&self, x: f64, bounds: Rect) -> f64 {
        let (_, _, start, span) = self.track_geometry(bounds);
        if span == 0.0 {
            return self.clamped();
        }
        let mut fraction = ((x - start) / span).clamp(0.0, 1.0);
        if self.rtl {
            fraction = 1.0 - fraction;
        }
        if let Some(divisions) = self.divisions.filter(|&v| v > 0) {
            fraction = (fraction * divisions as f64).round() / divisions as f64;
        }
        self.min + fraction * (self.max - self.min)
    }

    pub fn pointer_down(&mut self, x: f64, y: f64, bounds: Rect) -> SliderOutput {
        if !self.enabled
            || self.min >= self.max
            || x < bounds.x0
            || x > bounds.x1
            || y < bounds.y0
            || y > bounds.y1
        {
            return SliderOutput::default();
        }
        self.dragging = true;
        let previous = self.clamped();
        let next = self.value_at(x, bounds);
        self.value = next;
        SliderOutput {
            started: Some(previous),
            changed: (next != previous).then_some(next),
            ended: None,
        }
    }

    pub fn pointer_move(&mut self, x: f64, bounds: Rect) -> SliderOutput {
        if !self.dragging || !self.enabled {
            return SliderOutput::default();
        }
        let next = self.value_at(x, bounds);
        let changed = (next != self.clamped()).then_some(next);
        self.value = next;
        SliderOutput {
            changed,
            ..SliderOutput::default()
        }
    }

    pub fn pointer_up(&mut self) -> SliderOutput {
        if !self.dragging {
            return SliderOutput::default();
        }
        self.dragging = false;
        SliderOutput {
            ended: Some(self.clamped()),
            ..SliderOutput::default()
        }
    }

    /// Arrow keys follow the visual direction in RTL. The host may select the
    /// platform's continuous step (0.05 on Windows/Linux, 0.10 on Apple).
    pub fn key(&mut self, key: SliderKey) -> Option<f64> {
        if !self.enabled || self.min >= self.max {
            return None;
        }
        let step = self
            .divisions
            .filter(|&v| v > 0)
            .map_or(self.continuous_step, |v| 1.0 / v as f64)
            * (self.max - self.min);
        let current = self.clamped();
        let next = match key {
            SliderKey::Home => self.min,
            SliderKey::End => self.max,
            SliderKey::Left if self.rtl => current + step,
            SliderKey::Right if self.rtl => current - step,
            SliderKey::Left | SliderKey::Down => current - step,
            SliderKey::Right | SliderKey::Up => current + step,
        }
        .clamp(self.min, self.max);
        self.value = next;
        (next != current).then_some(next)
    }

    /// The formatter can provide localized units independently of semantics.
    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: &SliderColors,
        display: Option<&str>,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let default_text = Self::format_value(self.clamped());
        ui_render::PillSlider {
            track_height: self.track_height * f64::from(self.visual_size(1.0)),
            outline_width: self.outline_width * f64::from(self.visual_size(1.0)),
            unit: self.visual_size(1.0),
            label_size: self.visual_size((self.font_size * text_scale).min(20.0)),
            tracking: self.visual_size(-0.2),
            fraction: self.visual_fraction(),
            divisions: self.divisions,
            rtl: self.rtl,
            highlighted: self.focused || self.dragging,
        }
        .paint(
            scene,
            bounds,
            colors,
            display.unwrap_or(&default_text),
            measure,
        );
    }

    /// Mount one controlled slider. Handle Command::ChangeNumber for this key
    /// and pass the accepted value back on the next reconciliation.
    pub fn view(&self, key: impl Into<String>) -> ui_core::View {
        self.view_with_display(key, Self::format_value(self.clamped()))
    }

    pub fn view_with_display(
        &self,
        key: impl Into<String>,
        display: impl Into<String>,
    ) -> ui_core::View {
        let key = key.into();
        let divisions = self.divisions.filter(|&n| n > 0);
        let unit = self.visual_size(1.0);
        let height = self.track_height * f64::from(unit);
        let minimum = if self.desktop { 32.0 } else { 48.0 };
        let mut view = ui_core::View::new(
            key.clone(),
            ui_core::Widget::Slider {
                label: self.semantic_label.clone().unwrap_or(key),
                value: self.clamped() as f32,
                min: self.min as f32,
                max: self.max as f32,
                step: divisions.map_or(0.0, |n| ((self.max - self.min) / f64::from(n)) as f32),
            },
        )
        .with_layout(ui_core::Layout {
            height: Some((self.track_height as f32).max(minimum)),
            min_height: minimum,
            rtl: self.rtl,
            ..Default::default()
        })
        .with_semantic_value(self.semantics_value())
        .disabled(!self.enabled || self.min == self.max);
        view.slider_visual = Some(Box::new(ui_core::model::SliderVisual {
            track_height: height,
            outline_width: self.outline_width * f64::from(unit),
            unit,
            font_size: self.font_size,
            tracking: self.visual_size(-0.2),
            continuous_step: self.continuous_step as f32,
            divisions,
            display: display.into(),
        }));
        view
    }
}
