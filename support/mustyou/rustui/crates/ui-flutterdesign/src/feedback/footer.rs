//! Material Plus 1.14 footer. The surrounding sheet spans the available
//! width. Only the centred content, including its padding, is constrained.
use super::FeedbackSize;
use ui_core::{ColorRole, Direction, Layout, Role, Translation, View, Widget, model::BoxShadow};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppFooterVariant {
    #[default]
    Outlined,
    Filled,
    Tonal,
    Elevated,
    Text,
}

#[derive(Default, Clone, Copy)]
pub struct AppFooterWidths {
    pub compact: Option<f32>,
    pub medium: Option<f32>,
    pub expanded: Option<f32>,
    pub large: Option<f32>,
    pub extra_large: Option<f32>,
}

impl AppFooterWidths {
    pub fn resolve(self, window_width: f32) -> Option<f32> {
        [
            (1600., self.extra_large),
            (1200., self.large),
            (840., self.expanded),
            (600., self.medium),
            (0., self.compact),
        ]
        .into_iter()
        .find_map(|(min, limit)| limit.filter(|_| window_width >= min))
    }
}

pub struct AppFooter {
    pub child: Option<View>,
    pub variant: AppFooterVariant,
    pub size: FeedbackSize,
    pub density: i8,
    pub elevation: Option<u8>,
    pub max_width: AppFooterWidths,
    pub padded: bool,
    pub semantic_label: Option<String>,
    /// A footer inside an article is a region only when it has a name.
    pub nested: bool,
}

impl Default for AppFooter {
    fn default() -> Self {
        Self {
            child: None,
            variant: AppFooterVariant::Outlined,
            size: FeedbackSize::Md,
            density: 0,
            elevation: None,
            max_width: AppFooterWidths::default(),
            padded: true,
            semantic_label: None,
            nested: false,
        }
    }
}

impl AppFooter {
    pub fn new(child: View) -> Self {
        Self {
            child: Some(child),
            ..Self::default()
        }
    }

    fn padding(&self) -> f32 {
        if !self.padded {
            return 0.;
        }
        self.size.sheet_padding(self.density)
    }

    fn paint(&self) -> (Option<ColorRole>, u8) {
        use ColorRole::*;
        if let Some(level) = self.elevation {
            let tone = super::surface::tone(level);
            return (Some(tone), level.min(5));
        }
        match self.variant {
            AppFooterVariant::Outlined => (Some(Surface), 0),
            AppFooterVariant::Filled => (Some(SurfaceContainerHighest), 0),
            AppFooterVariant::Tonal => (Some(SurfaceContainer), 0),
            AppFooterVariant::Elevated => (Some(SurfaceContainerLow), 2),
            AppFooterVariant::Text => (None, 0),
        }
    }

    pub fn view(&self, key: &str, window_width: f32) -> View {
        let limit = self.max_width.resolve(window_width);
        let body =
            View::group(format!("{key}.content"), self.child.iter().cloned()).with_layout(Layout {
                padding: self.padding(),
                width: limit,
                max_width: limit,
                grow: if limit.is_some() { 1. } else { 0. },
                ..Default::default()
            });
        let content = if limit.is_some() {
            let spacer = |side: &str| {
                View::group(format!("{key}.{side}"), [])
                    .with_layout(Layout {
                        grow: 1.,
                        width: Some(0.),
                        ..Default::default()
                    })
                    .with_semantics_excluded()
            };
            View::group(format!("{key}.row"), [spacer("start"), body, spacer("end")]).with_layout(
                Layout {
                    direction: Direction::Row,
                    ..Default::default()
                },
            )
        } else {
            body
        };
        let mut children = Vec::new();
        if self.variant == AppFooterVariant::Outlined {
            children.push(
                View::new(
                    format!("{key}.rule"),
                    Widget::Surface {
                        color: ColorRole::OutlineVariant,
                        radius: 0.,
                    },
                )
                .with_layout(Layout {
                    height: Some(1.),
                    ..Default::default()
                })
                .with_semantics_excluded(),
            );
        }
        children.push(content);
        let (tone, level) = self.paint();
        let mut sheet = match tone {
            Some(color) => {
                View::new(key, Widget::Surface { color, radius: 0. }).with_children(children)
            }
            None => View::group(key, children),
        };
        if level != 0 {
            sheet = sheet.with_box_shadows(shadows(level));
        }
        if !self.nested {
            sheet = sheet.with_semantic_role(Role::ContentInfo);
        } else if self.semantic_label.is_some() {
            sheet = sheet.with_semantic_role(Role::Region);
        }
        if let Some(label) = &self.semantic_label {
            sheet = sheet.with_semantic_value(label.clone());
        }
        sheet
    }
}

// MPShadows.of uses a key layer followed by ambient light. Flutter
// converts the blur radius to Gaussian sigma before recording the draw.
pub(super) fn shadows(level: u8) -> [BoxShadow; 2] {
    let layer = |y, blur: f64, spread, alpha| BoxShadow {
        offset: Translation { x: 0., y },
        spread,
        sigma: (blur * 0.57735 + 0.5) as f32,
        rgba: [0, 0, 0, alpha],
    };
    let (ky, kb, ay, ab, spread) = match level {
        1 => (1., 2., 1., 3., 1.),
        2 => (1., 2., 2., 6., 2.),
        3 => (1., 3., 4., 8., 3.),
        4 => (2., 3., 6., 10., 4.),
        _ => (4., 4., 8., 12., 6.),
    };
    [layer(ky, kb, 0., 77), layer(ay, ab, spread, 38)]
}
