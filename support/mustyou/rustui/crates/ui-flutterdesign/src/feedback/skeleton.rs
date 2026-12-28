//! Material Plus 1.14.0 geometry. The host supplies the clock and constraint.
use ui_core::{AbsolutePosition, ColorRole, Layout, Role, View, Widget};

#[derive(Clone, Copy, Debug, Default)]
pub enum SkeletonSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SkeletonShape {
    #[default]
    Line,
    Rect,
    Circle,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SkeletonFrame<'a> {
    pub available: f32,
    pub size: SkeletonSize,
    pub shape: SkeletonShape,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub color: Option<[u8; 4]>,
    pub label: Option<&'a str>,
    pub elapsed_ms: u64,
    pub reduce_motion: bool,
    pub rtl: bool,
}

impl SkeletonFrame<'_> {
    pub fn new(available: f32) -> Self {
        Self {
            available,
            ..Self::default()
        }
    }

    fn opacity(&self) -> f32 {
        if self.reduce_motion {
            return 1.;
        }
        let phase = (self.elapsed_ms % 2000) as f64 / 1000.;
        let t = if phase < 1. { phase } else { phase - 1. };
        let delta = crate::motion::flutter_cubic(t, 0.4, 0., 0.6, 1.) as f32 * 0.5;
        if phase < 1. { 1. - delta } else { 0.5 + delta }
    }
}

impl super::AppSkeleton {
    /// Constrained Material Plus layout. The original view keeps its legacy padding.
    pub fn frame(&self, key: &str, frame: SkeletonFrame<'_>) -> View {
        let [line, gap, block, diameter] = match frame.size {
            SkeletonSize::Xs => [12., 4., 48., 32.],
            SkeletonSize::Sm => [14., 6., 64., 40.],
            SkeletonSize::Md => [16., 8., 80., 56.],
            SkeletonSize::Lg => [16., 8., 112., 64.],
            SkeletonSize::Xl => [22., 6., 144., 72.],
        };
        let (count, natural, radius) = match frame.shape {
            SkeletonShape::Line => (self.lines, line, 4.),
            SkeletonShape::Rect => (1, block, 12.),
            SkeletonShape::Circle => (1, diameter, frame.height.unwrap_or(diameter) / 2.),
        };
        let width = frame
            .width
            .unwrap_or(if frame.shape == SkeletonShape::Circle {
                diameter
            } else {
                frame.available
            })
            .min(frame.available);
        let height = if count > 1 {
            line
        } else {
            frame.height.unwrap_or(natural)
        };
        let opacity = frame.opacity();
        let children = (0..count).map(|i| {
            let w = if count > 1 && i + 1 == count {
                width * 0.6
            } else {
                width
            };
            let mut bar = View::new(
                format!("{key}.line.{i}"),
                Widget::Surface {
                    color: ColorRole::SurfaceContainerHighest,
                    radius,
                },
            );
            if let Some(color) = frame.color {
                bar = bar.with_surface_color(color);
            }
            bar.with_layout(Layout {
                absolute: Some(AbsolutePosition {
                    left: if frame.rtl { width - w } else { 0. },
                    top: (height + gap) * i as f32,
                }),
                width: Some(w),
                height: Some(height),
                ..Default::default()
            })
            .with_surface_alpha((opacity * 255.).round() / 255.)
            .with_semantics_excluded()
        });
        let group = View::group(key.to_owned(), children).with_layout(Layout {
            width: Some(width),
            height: Some((height + gap) * count as f32 - gap),
            ..Default::default()
        });
        match frame.label.filter(|s| !s.is_empty()) {
            Some(label) => group
                .with_semantic_role(Role::Progress)
                .with_semantic_value(label),
            None => group.with_semantics_excluded(),
        }
    }
}
