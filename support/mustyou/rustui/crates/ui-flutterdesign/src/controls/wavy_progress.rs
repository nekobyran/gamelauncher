//! Wave geometry from FlutterDesign `app_wavy_progress_indicator.dart`.
//! Apache-2.0, revision
//! 9f282bf034600a51b8f2a01bbfef5c231a0c6e96.
use std::f64::consts::{PI, TAU};
use ui_render::{Affine, BezPath, Color, Point, Rect, Scene};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppWavyProgressShape {
    Linear,
    Circular,
}

#[derive(Clone, Debug)]
pub struct AppWavyProgressIndicator {
    pub shape: AppWavyProgressShape,
    pub value: Option<f64>,
    pub semantics_label: Option<String>,
    pub wave_amplitude: f64,
    pub wavelength: f64,
    pub stroke_width: f64,
    pub linear_height: f64,
    pub circular_size: f64,
    pub animation_duration: f64,
    phase: f64,
}

impl AppWavyProgressIndicator {
    pub fn linear(value: Option<f64>) -> Self {
        Self {
            shape: AppWavyProgressShape::Linear,
            value,
            semantics_label: None,
            wave_amplitude: 2.5,
            wavelength: 16.0,
            stroke_width: 4.0,
            linear_height: 14.0,
            circular_size: 48.0,
            animation_duration: 1.0,
            phase: 0.0,
        }
    }

    pub fn circular(value: Option<f64>) -> Self {
        Self {
            shape: AppWavyProgressShape::Circular,
            wavelength: 13.0,
            ..Self::linear(value)
        }
    }

    /// Advance the repeating phase in seconds; reduced motion freezes it.
    pub fn advance(&mut self, seconds: f64, reduced_motion: bool) {
        if !reduced_motion && self.animation_duration > 0.0 {
            self.phase = (self.phase + seconds.max(0.0) / self.animation_duration).rem_euclid(1.0);
        }
    }

    pub fn phase(&self) -> f64 {
        self.phase
    }

    pub fn semantics_value(&self) -> Option<String> {
        self.value
            .map(|p| format!("{}%", (p.clamp(0.0, 1.0) * 100.0).round() as u32))
    }

    pub fn paint(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        color: Color,
        track_color: Color,
        reduced_motion: bool,
        rtl: bool,
    ) {
        // Flutter's CustomPainter records local coordinates before the
        // containing render box offsets the canvas.
        scene.push_transform(Affine::translate((bounds.x0, bounds.y0)));
        let bounds = Rect::new(0.0, 0.0, bounds.width(), bounds.height());
        match self.shape {
            AppWavyProgressShape::Linear => {
                self.paint_linear(scene, bounds, color, track_color, reduced_motion, rtl)
            }
            AppWavyProgressShape::Circular => {
                self.paint_circular(scene, bounds, color, track_color, reduced_motion)
            }
        }
        scene.pop_transform();
    }

    fn paint_linear(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        color: Color,
        track_color: Color,
        reduced_motion: bool,
        rtl: bool,
    ) {
        let center_y = (bounds.y0 + bounds.y1) / 2.0;
        let usable = (bounds.width() - self.stroke_width).max(0.0);
        let mut track = BezPath::new();
        track.move_to((bounds.x0 + self.stroke_width / 2.0, center_y));
        track.line_to((bounds.x1 - self.stroke_width / 2.0, center_y));
        scene.stroke_path_round(track, track_color, self.stroke_width);
        if usable <= 0.0 {
            return;
        }
        let phase = if reduced_motion { 0.18 } else { self.phase };
        let (start, end) = match self.value {
            Some(value) => (0.0, usable * value.clamp(0.0, 1.0)),
            None => {
                let start = -usable * 0.42 + phase * usable * 1.42;
                (start, start + usable * 0.42)
            }
        };
        if end <= start {
            return;
        }
        let first = self.stroke_width / 2.0 + start;
        let last = self.stroke_width / 2.0 + end;
        let point = |x: f64| {
            Point::new(
                x,
                center_y
                    + (((x - self.stroke_width / 2.0) / self.wavelength) * TAU + phase * TAU).sin()
                        * self.wave_amplitude,
            )
        };
        let mut path = BezPath::new();
        path.move_to(point(first));
        let mut x = first + 1.25;
        while x <= last + 0.01 {
            path.line_to(point(x));
            x += 1.25;
        }
        path.line_to(point(last));
        scene.push_clip(bounds);
        if rtl {
            scene.push_transform(
                Affine::translate((bounds.width(), 0.0)) * Affine::scale_non_uniform(-1.0, 1.0),
            );
        }
        scene.stroke_path_rounded(path, color, self.stroke_width);
        if rtl {
            scene.pop_transform();
        }
        scene.pop_clip();
    }

    fn paint_circular(
        &self,
        scene: &mut Scene,
        bounds: Rect,
        color: Color,
        track_color: Color,
        reduced_motion: bool,
    ) {
        let center = Point::new((bounds.x0 + bounds.x1) / 2.0, (bounds.y0 + bounds.y1) / 2.0);
        let amplitude = self.wave_amplitude.max(0.0);
        let radius =
            bounds.width().min(bounds.height()) / 2.0 - self.stroke_width / 2.0 - amplitude;
        if radius <= 0.0 {
            return;
        }
        scene.stroke_circle(center, radius, track_color, self.stroke_width);
        let phase = if reduced_motion { 0.12 } else { self.phase };
        let sweep = self.value.map_or(PI * 1.45, |p| TAU * p.clamp(0.0, 1.0));
        if sweep <= 0.0 {
            return;
        }
        let start_angle = -PI / 2.0
            + if self.value.is_none() {
                phase * TAU
            } else {
                0.0
            };
        let waves = (TAU * radius / self.wavelength.max(1.0)).max(3.0);
        let steps = ((sweep * radius / 1.25).ceil() as usize).max(48);
        let mut path = BezPath::new();
        for i in 0..=steps {
            let angle = start_angle + sweep * (i as f64 / steps as f64);
            let r = radius + (angle * waves + phase * TAU).sin() * amplitude;
            let point = Point::new(center.x + angle.cos() * r, center.y + angle.sin() * r);
            if i == 0 {
                path.move_to(point);
            } else {
                path.line_to(point);
            }
        }
        scene.stroke_path_rounded(path, color, self.stroke_width);
    }
}
