use super::AppMeter;
use ui_core::{AbsolutePosition, ColorRole, CornerRadii, Layout, Role, View, Widget};

/// The host owns the previous displayed fraction across value changes.
pub struct MeterFrame<'a> {
    pub width: f32,
    pub thickness: f32,
    pub rtl: bool,
    pub previous: Option<f32>,
    pub elapsed_ms: u64,
    pub reduce_motion: bool,
    pub fill: Option<[u8; 4]>,
    pub track: Option<[u8; 4]>,
    pub thresholds: &'a [(f32, [u8; 4])],
}

impl MeterFrame<'_> {
    pub fn new(width: f32) -> Self {
        Self {
            width,
            thickness: 4.,
            rtl: false,
            previous: None,
            elapsed_ms: 0,
            reduce_motion: false,
            fill: None,
            track: None,
            thresholds: &[],
        }
    }
}

impl AppMeter {
    pub fn fraction(&self) -> f32 {
        if self.max > self.min && !self.value.is_nan() {
            ((self.value - self.min) / (self.max - self.min)).clamp(0., 1.)
        } else {
            0.
        }
    }

    pub fn displayed_fraction(&self, frame: &MeterFrame<'_>) -> f32 {
        let target = self.fraction();
        match frame.previous {
            Some(from) if !frame.reduce_motion && frame.elapsed_ms < 200 => {
                let t =
                    crate::motion::flutter_cubic(frame.elapsed_ms as f64 / 200., 0.2, 0., 0., 1.);
                from + (target - from) * t as f32
            }
            _ => target,
        }
    }

    pub fn bar(&self, key: &str, frame: MeterFrame<'_>) -> View {
        let height = frame.thickness;
        let radius = height / 2.;
        let width = frame.width * self.displayed_fraction(&frame);
        let mut fill = View::new(
            format!("{key}.reading"),
            Widget::Surface {
                color: ColorRole::Primary,
                radius,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            absolute: Some(AbsolutePosition {
                left: if frame.rtl { frame.width - width } else { 0. },
                top: 0.,
            }),
            ..Default::default()
        })
        .with_semantics_excluded();
        let band = frame
            .thresholds
            .iter()
            .rev()
            .find(|(from, _)| self.value >= *from);
        if let Some(color) = band.map(|(_, color)| *color).or(frame.fill) {
            fill = fill.with_surface_color(color);
        }
        let mut bar = View::new(
            key.to_owned(),
            Widget::Surface {
                color: ColorRole::OnSurface,
                radius: 0.,
            },
        )
        .with_layout(Layout {
            width: Some(frame.width),
            height: Some(height),
            ..Default::default()
        })
        .with_clip_radii(CornerRadii {
            top_left: radius,
            top_right: radius,
            bottom_left: radius,
            bottom_right: radius,
        })
        .with_surface_alpha(0.12)
        .with_semantic_role(Role::Progress)
        .with_semantic_value(format!(
            "{} {}%",
            self.label,
            (self.fraction() * 100.).round()
        ));
        if let Some(track) = frame.track {
            bar = bar.with_surface_color(track);
        }
        if width > 0. {
            bar.with_children([fill])
        } else {
            bar
        }
    }
}
