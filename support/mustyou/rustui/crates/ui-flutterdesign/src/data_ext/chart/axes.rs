//! Default medium Cartesian frame, following Material Plus chart_frame and
//! chart.dart. One projection for labels, grid lines, marks and pointer hits.
use super::*;
use ui_render::{CpuRenderer, TextStyle};

pub(super) struct Scale {
    pub lo: f64,
    pub hi: f64,
    step: f64,
}

impl Scale {
    fn new((lo, hi): (f64, f64)) -> Self {
        let rough = (hi - lo) / 5.;
        let magnitude = 10_f64.powf(rough.log10().floor());
        let unit = [1., 2., 5., 10.]
            .into_iter()
            .find(|k| k * magnitude >= rough)
            .unwrap_or(10.);
        let step = magnitude * unit;
        Self {
            lo: (lo / step).floor() * step,
            hi: (hi / step).ceil() * step,
            step,
        }
    }
    fn ticks(&self) -> impl Iterator<Item = (f64, String)> + '_ {
        let count = ((self.hi - self.lo) / self.step).round() as usize;
        (0..=count.min(10)).map(move |i| {
            let x = self.lo + self.step * i as f64;
            let digits = (-self.step.log10().floor()).clamp(0., 12.) as usize;
            (x, format!("{x:.digits$}"))
        })
    }
}
pub(super) struct Frame {
    pub plot: Rect,
    pub x: Scale,
    pub y: Scale,
    scatter: bool,
}

impl Frame {
    pub fn new(chart: &AppChart, b: Rect, mut limits: (f64, f64)) -> Option<Self> {
        use AppPlotKind::*;
        if !matches!(chart.kind, Line | Area | Bar | Scatter) {
            return None;
        }
        if matches!(chart.kind, Area | Bar) {
            limits.0 = limits.0.min(0.);
            limits.1 = limits.1.max(0.);
        }
        let scatter = chart.kind == Scatter;
        let x = Scale::new(extent(chart.x.iter().copied()));
        let y = Scale::new(limits);
        let widest = y.ticks().map(|(_, s)| s.len()).max().unwrap_or(0) as f64 * 7.2;
        let inset = if scatter { 7. } else { 0. };
        let last = if scatter {
            x.ticks()
                .map(|(_, s)| s.len() as f64 * 7.2)
                .fold(0., f64::max)
        } else {
            chart
                .labels
                .iter()
                .map(|s| s.chars().count() as f64 * 7.2)
                .fold(0., f64::max)
        };
        let plot = Rect::new(
            b.x0 + (widest + 10. + inset).min(b.width() * 0.45),
            b.y0 + (8_f64 + inset).min(b.height() * 0.3),
            b.x1 - (8_f64.max(last / 2.) + inset).min(b.width() * 0.4),
            b.y1 - (24_f64 + inset).min(b.height() * 0.45),
        );
        Some(Self {
            plot,
            x,
            y,
            scatter,
        })
    }
    fn row(&self, value: f64) -> f64 {
        self.plot.y1 - (value - self.y.lo) / (self.y.hi - self.y.lo) * self.plot.height()
    }
    pub fn grid(&self, chart: &AppChart, scene: &mut Scene) {
        let p = self.plot;
        let mut line = |a: Point, b: Point, color| {
            let mut path = BezPath::new();
            path.move_to(a);
            path.line_to(b);
            scene.stroke_path(path, color, 1.);
        };
        for (value, _) in self.y.ticks() {
            let y = self.row(value);
            let ink = if value == 0. && self.y.lo < 0. {
                chart.outline
            } else {
                chart.grid
            };
            line(Point::new(p.x0, y), Point::new(p.x1, y), ink);
        }
        if self.scatter {
            for (value, _) in self.x.ticks() {
                let x = p.x0 + (value - self.x.lo) / (self.x.hi - self.x.lo) * p.width();
                line(Point::new(x, p.y0), Point::new(x, p.y1), chart.grid);
            }
        }
        self.baseline(chart, scene);
    }

    pub fn baseline(&self, chart: &AppChart, scene: &mut Scene) {
        let y = self.row(0_f64.clamp(self.y.lo, self.y.hi));
        let mut line = BezPath::new();
        line.move_to((self.plot.x0, y));
        line.line_to((self.plot.x1, y));
        scene.stroke_path(line, chart.outline, 1.);
    }

    pub fn labels(&self, chart: &AppChart, scene: &mut Scene, font: &mut CpuRenderer, scale: f32) {
        let p = self.plot;
        let style = TextStyle {
            line_height: Some(1.),
            letter_spacing: 0.25,
            ..TextStyle::new(12. * scale)
        };
        let count = self.y.ticks().count();
        let available = (p.height() / (24. * f64::from(scale))).floor().max(1.) as usize;
        let stride = count.div_ceil(available);
        let step = p.height() / (count - 1).max(1) as f64;
        for (index, (v, label)) in self.y.ticks().enumerate() {
            let fits_last = index + 1 == count
                && (index % stride) as f64 * step >= 19.2 * f64::from(scale) + 8.;
            if !index.is_multiple_of(stride) && !fits_last {
                continue;
            }
            let y = self.row(v);
            let m = font.measure_styled_text(&label, style);
            scene.styled_text_in_direction_with_platform_even_leading(
                Point::new(
                    p.x0 - 8. - f64::from(m.width),
                    y - f64::from(m.height) * 0.5,
                ),
                &label,
                style,
                None,
                ui_render::TextDirection::Auto,
                chart.on_surface_variant,
            );
        }
        let mut last_end = f64::NEG_INFINITY;
        let mut label_at = |t: f64, name: &str| {
            let m = font.measure_styled_text(name, style);
            let x = p.x0 + t * p.width() - f64::from(m.width) * 0.5;
            if x >= last_end {
                scene.styled_text_in_direction_with_platform_even_leading(
                    Point::new(x, p.y1 + 18. - f64::from(m.baseline)),
                    name,
                    style,
                    None,
                    ui_render::TextDirection::Auto,
                    chart.on_surface_variant,
                );
                last_end = x + f64::from(m.width) + 4.;
            }
        };
        if self.scatter {
            for (value, name) in self.x.ticks() {
                label_at((value - self.x.lo) / (self.x.hi - self.x.lo), &name);
            }
        } else {
            let count = chart.labels.len() as f64;
            for (i, name) in chart.labels.iter().enumerate() {
                let t = if chart.kind == AppPlotKind::Bar {
                    (i as f64 + 0.5) / count
                } else if count == 1. {
                    0.5
                } else {
                    i as f64 / (count - 1.)
                };
                label_at(t, name);
            }
        }
    }
}
