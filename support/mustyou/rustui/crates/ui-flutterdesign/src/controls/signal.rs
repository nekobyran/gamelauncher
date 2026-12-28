//! Current FlutterDesign `app_custom_painted_control.dart` from
//! `verification/nav-motion-rebased`. See main/docs/UPSTREAMS.md for provenance.
use super::geometry::{
    StyledTextMeasure, centered_styled_text, line, start_aligned_letter_spacing,
};
use crate::theme::AppDesktopDensity;
use std::f64::consts::PI;
use ui_render::{Affine, Color, Path, Point, Rect, Scene, Size, TextStyle};

/// Styled text metrics with an optional line-breaking width in logical pixels.
pub type SignalTextMeasure<'a> = dyn FnMut(&str, TextStyle, Option<f32>) -> Size + 'a;

#[derive(Clone, Debug)]
pub struct SignalColors {
    pub surface_high: Color,
    pub surface_low: Color,
    pub outline_variant: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
}

#[derive(Clone, Debug)]
pub struct AppCustomPaintedSignalControl {
    pub progress: f64,
    pub label: String,
    pub value_label: String,
    pub percentage_font_size: f32,
    pub label_font_size: f32,
    /// Material headlineSmall and labelMedium typography; callers can supply
    /// desktop theme values (20 dp/1.4 and 12 dp/400/0/16÷12 respectively).
    pub percentage_line_height: f32,
    pub label_font_weight: f32,
    pub label_letter_spacing: f32,
    pub label_line_height: f32,
}

impl AppCustomPaintedSignalControl {
    const TOUCH_HEADLINE: (f32, f32) = (24.0, 32.0);
    const TOUCH_LABEL: (f32, f32) = (12.0, 16.0);

    pub fn preferred_size() -> Size {
        Size::new(176.0, 112.0)
    }
    pub fn new(progress: f64, label: impl Into<String>, value_label: impl Into<String>) -> Self {
        Self {
            progress,
            label: label.into(),
            value_label: value_label.into(),
            percentage_font_size: Self::TOUCH_HEADLINE.0,
            label_font_size: Self::TOUCH_LABEL.0,
            percentage_line_height: Self::TOUCH_HEADLINE.1 / Self::TOUCH_HEADLINE.0,
            label_font_weight: 500.0,
            label_letter_spacing: 0.5,
            label_line_height: Self::TOUCH_LABEL.1 / Self::TOUCH_LABEL.0,
        }
    }

    pub fn set_desktop_typography(&mut self, desktop: bool) {
        let (headline, supporting, weight, spacing) = if desktop {
            (
                AppDesktopDensity::HEADING,
                AppDesktopDensity::SUPPORTING,
                400.0,
                0.0,
            )
        } else {
            (Self::TOUCH_HEADLINE, Self::TOUCH_LABEL, 500.0, 0.5)
        };
        self.percentage_font_size = headline.0;
        self.percentage_line_height = headline.1 / headline.0;
        self.label_font_size = supporting.0;
        self.label_line_height = supporting.1 / supporting.0;
        self.label_font_weight = weight;
        self.label_letter_spacing = spacing;
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: &SignalColors,
        text_scale: f32,
        measure: &mut StyledTextMeasure<'_>,
    ) {
        self.paint_impl(
            scene,
            bounds,
            colors,
            text_scale,
            &mut |text, style, _| measure(text, style),
            false,
        );
    }

    /// Paint with bounded styled text. Long labels wrap to the available width;
    /// short labels keep the same single-line layout as `paint`.
    pub fn paint_with_paragraph(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: &SignalColors,
        text_scale: f32,
        measure: &mut SignalTextMeasure<'_>,
    ) {
        self.paint_impl(scene, bounds, colors, text_scale, measure, true);
    }

    fn paint_impl(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        colors: &SignalColors,
        text_scale: f32,
        measure: &mut SignalTextMeasure<'_>,
        wrap_label: bool,
    ) {
        let progress = self.progress.clamp(0.0, 1.0);
        let size = bounds.size();
        scene.push_transform(Affine::translate((bounds.x0, bounds.y0)));
        let surface = Rect::new(1.0, 1.0, size.width - 1.0, size.height - 1.0);
        let path = Path::rounded_rect(surface, 28.0);
        scene.fill_linear_gradient(
            path.clone(),
            Point::ORIGIN,
            Point::new(size.width, size.height),
            &[
                (0.0, colors.surface_high.clone()),
                (1.0, colors.surface_low.clone()),
            ],
        );
        scene.stroke_path(path, colors.outline_variant.clone().with_alpha(0.70), 1.0);
        let center = Point::new(size.width / 2.0, size.height / 2.0 + 2.0);
        let start = PI * 0.78;
        let sweep = PI * 1.44;
        let arc = |amount| Path::circular_arc(center, 42.0, start, amount);
        scene.stroke_path_round(arc(sweep), colors.on_surface.clone().with_alpha(0.12), 9.0);
        if progress > 0.0 {
            scene.stroke_path_round(arc(sweep * progress), colors.primary.clone(), 9.0);
        }
        for i in 0..=6 {
            let angle = start + sweep * i as f64 / 6.0;
            let point = |radius: f64| {
                Point::new(
                    center.x + angle.cos() * radius,
                    center.y + angle.sin() * radius,
                )
            };
            line(
                scene,
                point(47.0),
                point(52.0),
                colors.on_surface_variant.clone().with_alpha(0.55),
                1.5,
            );
        }
        let angle = start + sweep * progress;
        let knob = Point::new(center.x + angle.cos() * 42.0, center.y + angle.sin() * 42.0);
        scene.fill_circle(knob, 5.5, colors.primary_container);
        scene.fill_circle(knob, 3.2, colors.on_primary_container);
        scene.pop_transform();
        let percentage = format!("{}%", (progress * 100.0).round() as u32);
        let percentage_style = TextStyle {
            size: self.percentage_font_size * text_scale,
            weight: 700.0,
            letter_spacing: 0.0,
            line_height: Some(self.percentage_line_height),
        };
        let label_style = TextStyle {
            size: self.label_font_size * text_scale,
            weight: self.label_font_weight,
            letter_spacing: self.label_letter_spacing,
            line_height: Some(self.label_line_height),
        };
        let h1 = measure(&percentage, percentage_style, None).height;
        let single_line = measure(&self.label, label_style, None);
        let max_width = bounds.width().max(0.0) as f32;
        let wrap = wrap_label && single_line.width > f64::from(max_width);
        let label_size = if wrap {
            measure(&self.label, label_style, Some(max_width))
        } else {
            single_line
        };
        let h2 = label_size.height;
        let top = (bounds.y0 + bounds.y1 - h1 - h2 - 4.0) / 2.0;
        let cx = (bounds.x0 + bounds.x1) / 2.0;
        let mut measure_single = |text: &str, style: TextStyle| measure(text, style, None);
        centered_styled_text(
            scene,
            Point::new(cx, top + h1 / 2.0),
            &percentage,
            percentage_style,
            colors.on_surface.clone(),
            &mut measure_single,
        );
        let label_spacing = start_aligned_letter_spacing(&self.label, label_style);
        if wrap {
            scene.styled_paragraph(
                Point::new(bounds.x0 + label_spacing, top + h1 + 4.0),
                &self.label,
                label_style,
                max_width,
                colors.on_surface_variant.clone(),
            );
        } else {
            centered_styled_text(
                scene,
                Point::new(cx + label_spacing, top + h1 + 4.0 + h2 / 2.0),
                &self.label,
                label_style,
                colors.on_surface_variant.clone(),
                &mut measure_single,
            );
        }
    }
}
