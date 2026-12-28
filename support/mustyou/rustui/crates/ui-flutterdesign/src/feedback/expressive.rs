//! Material UI 1.14.0, BSD-3-Clause. See main/docs/third-party/material-ui-LICENSE.txt.
//! Layout, semantics and frame timing live here. Geometry is rendered from
//! the same normalized Beziers as MaterialShapes in the shared painter.
use std::{
    f64::consts::{PI, TAU},
    time::Duration,
};
pub use ui_core::model::MaterialShape as AppMaterialShapeKind;
use ui_core::{ColorRole, Layout, Role, View, Widget, model::VectorIcon, motion::sample_spring};

#[derive(Clone, Debug)]
pub struct AppMaterialShape {
    pub shape: AppMaterialShapeKind,
    pub width: f32,
    pub height: f32,
    pub squash: f64,
    pub color: ColorRole,
    pub label: Option<String>,
}
impl AppMaterialShape {
    pub fn new(shape: AppMaterialShapeKind) -> Self {
        Self {
            shape,
            width: 48.,
            height: 48.,
            squash: 0.,
            color: ColorRole::Primary,
            label: None,
        }
    }
    pub fn view(&self, key: &str) -> View {
        let shape = View::new(
            key.to_owned(),
            Widget::VectorIcon {
                icon: VectorIcon::MaterialShape {
                    shape: self.shape,
                    squash_bits: self.squash.clamp(0., 1.).to_bits(),
                },
                color: self.color,
                alpha: 255,
                size: self.width.min(self.height),
            },
        )
        .with_layout(Layout {
            width: Some(self.width),
            height: Some(self.height),
            ..Default::default()
        })
        .with_input_excluded();
        match &self.label {
            Some(label) => shape
                .with_semantic_role(Role::Image)
                .with_semantic_value(label),
            None => shape.with_semantics_excluded(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct AppLoadingIndicator {
    pub contained: bool,
    pub size: f32,
    pub color: Option<ColorRole>,
    pub container_color: ColorRole,
    pub label: Option<String>,
    value: Option<f64>,
    elapsed: Duration,
    start_rotation: f64,
}

impl AppLoadingIndicator {
    pub fn new(value: Option<f64>) -> Self {
        Self {
            contained: false,
            size: 48.,
            color: None,
            container_color: ColorRole::PrimaryContainer,
            label: None,
            value: value.map(|v| v.clamp(0., 1.)),
            elapsed: Duration::ZERO,
            start_rotation: 0.,
        }
    }

    pub fn value(&self) -> Option<f64> {
        self.value
    }

    /// Switching from a fixed fraction to a loop preserves the rotation.
    pub fn set_value(&mut self, value: Option<f64>) {
        if self.value.is_some() != value.is_some() {
            self.start_rotation = self.pose().2;
            self.elapsed = Duration::ZERO;
        }
        self.value = value.map(|v| v.clamp(0., 1.));
    }

    /// Only a visible indeterminate indicator needs an active clock.
    pub fn advance(&mut self, delta: Duration, reduced_motion: bool) -> bool {
        if reduced_motion || self.value.is_some() {
            return false;
        }
        self.elapsed += delta;
        true
    }

    fn pose(&self) -> (u8, f64, f64) {
        if let Some(value) = self.value {
            return (0, value, -value * PI);
        }
        let us = self.elapsed.as_micros();
        let cycles = us / 650_000;
        let seconds = (us % 650_000) as f64 / 1_000_000.;
        let (position, velocity) = sample_spring(0., 1., 0., 200., 0.6, seconds);
        let progress = if (position - 1.).abs() < 0.001 && velocity.abs() < 0.001 {
            1.
        } else {
            position
        };
        let turns = (us % 4_666_000) as f64 / 4_666_000. + ((cycles % 4) as f64 + progress) / 4.;
        (
            1 + (cycles % 7) as u8,
            progress,
            self.start_rotation + TAU * turns,
        )
    }

    pub fn view(&self, key: &str) -> View {
        let layout = Layout {
            width: Some(self.size),
            height: Some(self.size),
            ..Default::default()
        };
        let (morph, progress, rotation) = self.pose();
        let mark = View::new(
            format!("{key}.indicator"),
            Widget::VectorIcon {
                icon: VectorIcon::LoadingIndicator {
                    morph,
                    progress_bits: progress.to_bits(),
                    rotation_bits: rotation.to_bits(),
                },
                size: self.size,
                alpha: 255,
                color: self.color.unwrap_or(if self.contained {
                    ColorRole::OnPrimaryContainer
                } else {
                    ColorRole::Primary
                }),
            },
        )
        .with_layout(layout.clone())
        .with_semantics_excluded()
        .with_input_excluded();
        let mut view = if self.contained {
            View::new(
                key.to_owned(),
                Widget::Surface {
                    color: self.container_color,
                    radius: self.size / 2.,
                },
            )
            .with_children([mark])
        } else {
            View::group(key.to_owned(), [mark])
        }
        .with_layout(layout)
        .with_semantic_role(Role::Progress)
        .with_input_excluded();
        let mut message = self.label.clone().unwrap_or_default();
        if let Some(v) = self.value {
            if !message.is_empty() {
                message.push(' ');
            }
            message.push_str(&format!("{}%", (v * 100.).round() as u8));
        }
        if !message.is_empty() {
            view = view.with_semantic_value(message);
        }
        view
    }
}
