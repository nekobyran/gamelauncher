//! Current FlutterDesign `app_circular_capacity_indicator.dart` from
//! `verification/nav-motion-rebased`. See main/docs/UPSTREAMS.md for provenance.
use super::AppWavyProgressIndicator;
use super::geometry::{StyledTextMeasure, centered_styled_text, dot, ellipsize_styled};
use crate::theme::AppDesktopDensity;
use ui_render::{Color, Point, Rect, Scene, TextStyle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapacityColorTier {
    Primary,
    Secondary,
    Tertiary,
}

#[derive(Clone, Debug)]
pub struct CapacityColors {
    pub primary: Color,
    pub secondary: Color,
    pub tertiary: Color,
    pub text: Color,
    pub title: Color,
    pub container: Option<Color>,
    pub arc_override: Option<Color>,
}

#[derive(Clone, Debug)]
pub struct AppCircularCapacityIndicator {
    pub title: Option<String>,
    pub semantics_label: Option<String>,
    pub size: f64,
    pub stroke_width: f64,
    pub duration: f64,
    /// Progress interpolation; defaults to Flutter's `Curves.easeOutCubic`.
    pub curve: fn(f64) -> f64,
    pub percentage_font_size: f32,
    pub title_font_size: f32,
    /// Flutter's headlineMedium line-height multiple (desktop themes use 1.4).
    pub percentage_line_height: f32,
    /// Flutter's labelMedium metrics; desktop themes use zero letter spacing.
    pub title_letter_spacing: f32,
    pub title_line_height: f32,
    current: f64,
    start: f64,
    target: f64,
    elapsed: f64,
    wave: AppWavyProgressIndicator,
}

impl AppCircularCapacityIndicator {
    const TOUCH_HEADLINE: (f32, f32) = (28.0, 36.0);
    const TOUCH_LABEL: (f32, f32) = (12.0, 16.0);

    pub fn new(progress: f64) -> Self {
        let progress = progress.clamp(0.0, 1.0);
        Self {
            title: None,
            semantics_label: None,
            size: 160.0,
            stroke_width: 12.0,
            duration: 0.5,
            curve: ease_out_cubic,
            percentage_font_size: Self::TOUCH_HEADLINE.0,
            title_font_size: Self::TOUCH_LABEL.0,
            percentage_line_height: Self::TOUCH_HEADLINE.1 / Self::TOUCH_HEADLINE.0,
            title_letter_spacing: 0.5,
            title_line_height: Self::TOUCH_LABEL.1 / Self::TOUCH_LABEL.0,
            current: progress,
            start: progress,
            target: progress,
            elapsed: 0.0,
            wave: AppWavyProgressIndicator::circular(Some(progress)),
        }
    }

    pub fn set_desktop_typography(&mut self, desktop: bool) {
        let (headline, supporting, spacing) = if desktop {
            (
                AppDesktopDensity::HEADING,
                AppDesktopDensity::SUPPORTING,
                0.0,
            )
        } else {
            (Self::TOUCH_HEADLINE, Self::TOUCH_LABEL, 0.5)
        };
        self.percentage_font_size = headline.0;
        self.percentage_line_height = headline.1 / headline.0;
        self.title_font_size = supporting.0;
        self.title_line_height = supporting.1 / supporting.0;
        self.title_letter_spacing = spacing;
    }

    pub fn set_progress(&mut self, progress: f64, reduced_motion: bool) {
        let target = progress.clamp(0.0, 1.0);
        if target == self.target {
            return;
        }
        self.start = self.current;
        self.target = target;
        self.elapsed = 0.0;
        if reduced_motion || self.duration <= 0.0 {
            self.current = target;
        }
    }

    pub fn advance(&mut self, seconds: f64, reduced_motion: bool) {
        self.wave.advance(seconds, reduced_motion);
        if reduced_motion || self.duration <= 0.0 {
            self.current = self.target;
        } else if self.current != self.target {
            self.elapsed = (self.elapsed + seconds.max(0.0)).min(self.duration);
            let t = self.elapsed / self.duration;
            let eased = (self.curve)(t);
            self.current = self.start + (self.target - self.start) * eased;
        }
    }

    pub fn current_progress(&self) -> f64 {
        self.current
    }

    pub fn color_tier(&self) -> CapacityColorTier {
        if self.current >= 0.85 {
            CapacityColorTier::Tertiary
        } else if self.current >= 0.65 {
            CapacityColorTier::Secondary
        } else {
            CapacityColorTier::Primary
        }
    }

    pub fn semantics_value(&self) -> String {
        format!("{}%", (self.target * 100.0).round() as u32)
    }

    pub fn accessible_label(&self) -> String {
        if let Some(label) = &self.semantics_label {
            return label.clone();
        }
        format!(
            "{}: {}",
            self.title.as_deref().unwrap_or("容量占用率"),
            self.semantics_value()
        )
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: &CapacityColors,
        reduced_motion: bool,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        let mut wave = self.wave.clone();
        wave.value = Some(self.current);
        wave.stroke_width = self.stroke_width;
        wave.wavelength = ((self.size - self.stroke_width) / 3.1).max(13.0);
        let arc = colors
            .arc_override
            .clone()
            .unwrap_or_else(|| match self.color_tier() {
                CapacityColorTier::Primary => colors.primary.clone(),
                CapacityColorTier::Secondary => colors.secondary.clone(),
                CapacityColorTier::Tertiary => colors.tertiary.clone(),
            });
        wave.paint(
            scene,
            bounds,
            arc,
            Color::rgba(0, 0, 0, 0),
            reduced_motion,
            false,
        );
        let center = Point::new((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        let inner_diameter = (self.size - self.stroke_width * 2.0 - 12.0).max(0.0);
        if let Some(color) = &colors.container {
            dot(scene, center, inner_diameter / 2.0, color.clone());
        }
        let percentage = format!("{}%", (self.current * 100.0).round() as u32);
        let percentage_style = TextStyle {
            size: self.percentage_font_size * text_scale,
            weight: 700.0,
            letter_spacing: 0.0,
            line_height: Some(self.percentage_line_height),
        };
        let title_style = TextStyle {
            size: self.title_font_size * text_scale,
            weight: 600.0,
            letter_spacing: self.title_letter_spacing,
            line_height: Some(self.title_line_height),
        };
        let percent_height = measure(&percentage, percentage_style).height;
        let title = self
            .title
            .as_deref()
            .map(|s| ellipsize_styled(s, (inner_diameter - 16.0).max(0.0), title_style, measure));
        let title_height = title
            .as_deref()
            .map_or(0.0, |s| measure(s, title_style).height + 2.0);
        let top = center.y - (percent_height + title_height) / 2.0;
        centered_styled_text(
            scene,
            Point::new(center.x, top + percent_height / 2.0),
            &percentage,
            percentage_style,
            colors.text.clone(),
            measure,
        );
        if let Some(title) = title {
            let h = measure(&title, title_style).height;
            centered_styled_text(
                scene,
                Point::new(center.x, top + percent_height + 2.0 + h / 2.0),
                &title,
                title_style,
                colors.title.clone(),
                measure,
            );
        }
    }
}

/// Flutter's `Curves.easeOutCubic` is the Bézier (0.215, 0.61, 0.355, 1).
pub fn ease_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t == 0.0 || t == 1.0 {
        return t;
    }
    let sample = |u: f64, a: f64, b: f64| {
        let v = 1.0 - u;
        3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
    };
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if sample(mid, 0.215, 0.355) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    sample((lo + hi) / 2.0, 0.61, 1.0)
}
