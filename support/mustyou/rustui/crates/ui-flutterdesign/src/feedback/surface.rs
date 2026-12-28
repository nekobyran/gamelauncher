//! Material Plus UI 1.14.0 box, container, divider and icon primitives (MIT).
//! See main/docs/MATERIAL_PLUS_BASE_SOURCES.md for the exact upstream files.
pub use super::{
    AppFooterWidths as AppContainerWidths, AppQuoteColor as AppSurfaceColor,
    AppQuoteVariant as AppSurfaceVariant,
};
use super::{FeedbackSize, footer};
use ui_core::{
    AbsolutePosition, ColorRole, CornerRadii, Layout, MaterialIcon, Role, ShapeClipBehavior, Size,
    TextFormat, TextOverflow, View, Widget,
};
use ui_render::{CpuRenderer, TextDirection, TextStyle};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum AppSurfaceOrientation {
    #[default]
    Horizontal,
    Vertical,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum AppSurfaceAlign {
    Start,
    #[default]
    Center,
    End,
}

pub(super) fn at(mut v: View, x: f32, y: f32, w: f32, h: f32) -> View {
    v.layout.absolute = Some(AbsolutePosition { left: x, top: y });
    v.layout.width = Some(w);
    v.layout.height = Some(h);
    v
}
pub(super) fn radii(r: f32) -> CornerRadii {
    CornerRadii {
        top_left: r,
        top_right: r,
        bottom_left: r,
        bottom_right: r,
    }
}
pub(super) fn sized(mut v: View, w: f32, h: f32) -> View {
    v.layout.width = Some(w);
    v.layout.height = Some(h);
    v
}

impl FeedbackSize {
    pub fn sheet_padding(self, density: i8) -> f32 {
        let pads = match self {
            Self::Xs => [10., 8., 6., 6.],
            Self::Sm => [12., 10., 8., 6.],
            Self::Md => [16., 14., 12., 10.],
            Self::Lg => [20., 18., 16., 14.],
            Self::Xl => [24., 22., 20., 18.],
        };
        pads[(-density.clamp(-3, 0)) as usize]
    }
    pub fn control_height(self) -> f32 {
        [32., 40., 56., 64., 72.][self as usize]
    }
    pub fn control_icon(self) -> f32 {
        [16., 18., 20., 22., 24.][self as usize]
    }
}
pub(super) fn tone(level: u8) -> ColorRole {
    use ColorRole::*;
    match level {
        0 => Surface,
        1 => SurfaceContainerLow,
        2 => SurfaceContainer,
        3 | 4 => SurfaceContainerHigh,
        _ => SurfaceContainerHighest,
    }
}

pub struct AppBox {
    pub child: Option<View>,
    pub variant: AppSurfaceVariant,
    pub elevation: Option<u8>,
    pub size: FeedbackSize,
    pub density: i8,
    pub padded: bool,
    pub clip: Option<ShapeClipBehavior>,
}
impl Default for AppBox {
    fn default() -> Self {
        Self {
            child: None,
            variant: AppSurfaceVariant::Outlined,
            elevation: None,
            size: FeedbackSize::Md,
            density: 0,
            padded: true,
            clip: None,
        }
    }
}
impl AppBox {
    pub fn new(child: View) -> Self {
        Self {
            child: Some(child),
            ..Self::default()
        }
    }
    pub fn inset(&self) -> f32 {
        let edge = if self.variant == AppSurfaceVariant::Outlined {
            1.
        } else {
            0.
        };
        edge + if self.padded {
            self.size.sheet_padding(self.density)
        } else {
            0.
        }
    }
    pub fn view(&self, key: &str) -> View {
        use AppSurfaceVariant::*;
        let (fill, level) = match self.elevation {
            Some(level) => (Some(tone(level)), level.min(5)),
            None => match self.variant {
                Filled => (Some(ColorRole::SurfaceContainerHighest), 0),
                Tonal => (Some(ColorRole::SurfaceContainer), 0),
                Elevated => (Some(ColorRole::SurfaceContainerLow), 1),
                Outlined | Text => (None, 0),
            },
        };
        let pad = self.inset();
        let mut content = View::group(format!("{key}.content"), self.child.iter().cloned())
            .with_layout(Layout {
                padding: pad,
                ..Default::default()
            });
        if let Some(clip) = self.clip {
            content = content
                .with_clip_radii(CornerRadii {
                    top_left: 12.,
                    top_right: 12.,
                    bottom_left: 12.,
                    bottom_right: 12.,
                })
                .with_shape_clip_behavior(clip);
        }
        let mut sheet = View::new(
            key.to_owned(),
            Widget::Surface {
                color: fill.unwrap_or(ColorRole::Surface),
                radius: 12.,
            },
        )
        .with_children([content]);
        if fill.is_none() {
            sheet = sheet.with_surface_alpha(0.);
        }
        if self.variant == Outlined {
            sheet = sheet.with_surface_border(ColorRole::OutlineVariant, 1., 1.);
        }
        if level > 0 {
            sheet = sheet.with_box_shadows(footer::shadows(level));
        }
        sheet.layout.width = self
            .child
            .as_ref()
            .map_or(Some(0.), |v| v.layout.width)
            .map(|w| w + 2. * pad);
        sheet.layout.height = self
            .child
            .as_ref()
            .map_or(Some(0.), |v| v.layout.height)
            .map(|h| h + 2. * pad);
        // BoxDecoration insets its background by half the opaque stroke.
        // The outer shadow and the content remain in the original bounds.
        if self.variant == Outlined
            && fill.is_some()
            && let (Some(w), Some(h)) = (sheet.layout.width, sheet.layout.height)
        {
            sheet = sheet.with_surface_fill_bounds(ui_core::Bounds::new(0.5, 0.5, w - 1., h - 1.));
        }
        sheet
    }
}

pub struct AppContainer {
    pub child: Option<View>,
    pub max_width: AppContainerWidths,
    pub padded: bool,
    pub size: FeedbackSize,
    pub centered: bool,
    pub rtl: bool,
}
impl Default for AppContainer {
    fn default() -> Self {
        Self {
            child: None,
            max_width: AppContainerWidths::default(),
            padded: true,
            size: FeedbackSize::Md,
            centered: true,
            rtl: false,
        }
    }
}
impl AppContainer {
    pub fn new(child: View) -> Self {
        Self {
            child: Some(child),
            ..Self::default()
        }
    }
    /// Returns (start, content width). The window selects the measure, the
    /// local constraint limits that measure, and only then is padding applied.
    pub fn content_bounds(&self, available: f32, window_width: f32) -> (f32, f32) {
        let limit = self
            .max_width
            .resolve(window_width)
            .unwrap_or(f32::INFINITY);
        let pad = if self.padded {
            self.size.sheet_padding(0)
        } else {
            0.
        };
        let natural = self
            .child
            .as_ref()
            .and_then(|c| c.layout.width)
            .unwrap_or(0.)
            + pad * 2.;
        let w = if available.is_finite() {
            available
        } else {
            natural.min(limit)
        };
        let inner = w.min(limit);
        let x = if self.centered {
            (w - inner) * 0.5
        } else if self.rtl {
            w - inner
        } else {
            0.
        };
        (x + pad, (inner - 2. * pad).max(0.))
    }
    pub fn view(&self, key: &str, available: f32, window_width: f32) -> View {
        let (x, width) = self.content_bounds(available, window_width);
        let mut body = self
            .child
            .clone()
            .unwrap_or_else(|| View::group(format!("{key}.empty"), []));
        body.layout.width = Some(width);
        let height = body.layout.height;
        let leading = View::group(format!("{key}.inset"), [])
            .with_layout(Layout {
                width: Some(x),
                ..Default::default()
            })
            .with_input_excluded()
            .with_semantics_excluded();
        let pad = if self.padded {
            self.size.sheet_padding(0)
        } else {
            0.
        };
        let total = if available.is_finite() {
            available
        } else {
            width + 2. * pad
        };
        View::group(key.to_owned(), [leading, body]).with_layout(Layout {
            width: Some(total),
            height,
            direction: ui_core::Direction::Row,
            ..Default::default()
        })
    }
}

pub struct AppDivider {
    pub orientation: AppSurfaceOrientation,
    pub color: Option<AppSurfaceColor>,
    pub size: FeedbackSize,
    pub thickness: f32,
    pub length: Option<f32>,
    pub alignment: AppSurfaceAlign,
    pub text: Option<String>,
    pub child: Option<(View, Size)>,
    pub semantic_label: Option<String>,
    pub rtl: bool,
    pub text_scale: f32,
}
impl Default for AppDivider {
    fn default() -> Self {
        Self {
            orientation: AppSurfaceOrientation::Horizontal,
            color: None,
            size: FeedbackSize::Md,
            thickness: 1.,
            length: None,
            alignment: AppSurfaceAlign::Center,
            text: None,
            child: None,
            semantic_label: None,
            rtl: false,
            text_scale: 1.,
        }
    }
}
impl AppDivider {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn labelled(text: impl Into<String>) -> Self {
        Self {
            text: Some(text.into()),
            ..Self::default()
        }
    }
    fn label(&self, key: &str, font: &mut CpuRenderer) -> Option<(View, Size)> {
        if self.child.is_some() {
            return self.child.clone();
        }
        let text = self.text.as_ref()?;
        let (size, height, tracking) = match self.size {
            FeedbackSize::Xs | FeedbackSize::Sm => (11., 16., 0.5),
            FeedbackSize::Md => (12., 16., 0.5),
            _ => (14., 20., 0.1),
        };
        let style = TextStyle {
            size: size * self.text_scale,
            weight: 500.,
            letter_spacing: tracking,
            line_height: Some(height / size),
        };
        let dir = if self.rtl {
            TextDirection::RightToLeft
        } else {
            TextDirection::LeftToRight
        };
        let width = font
            .measure_styled_text_in_direction(text, style, None, dir)
            .width;
        let label = View::new(
            format!("{key}.label"),
            Widget::Text {
                text: text.clone(),
                size,
                color: ColorRole::OnSurfaceVariant,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: style.weight,
            letter_spacing: tracking,
            line_height: style.line_height,
            rtl: Some(self.rtl),
            platform_even_leading: true,
            overflow: TextOverflow::Ellipsis,
            ..Default::default()
        });
        Some((label, Size::new(width, (height * self.text_scale).round())))
    }
    pub fn view(&self, key: &str, font: &mut CpuRenderer, available: f32) -> View {
        let vertical = self.orientation == AppSurfaceOrientation::Vertical;
        let length = self.length.unwrap_or(available).min(available);
        let outer = if available.is_finite() {
            available
        } else {
            length
        };
        let label = self.label(key, font);
        let cross = label
            .as_ref()
            .map_or(self.thickness, |(_, s)| s.height.max(self.thickness));
        let ink = self
            .color
            .map_or(ColorRole::OutlineVariant, |c| c.roles()[0]);
        let mut children = Vec::new();
        let offset = if vertical {
            (outer - length) * 0.5
        } else if self.rtl {
            outer - length
        } else {
            0.
        };
        let line = |suffix: &str, from: f32, len: f32| {
            let rule = View::new(
                format!("{key}.{suffix}"),
                Widget::Surface {
                    color: ink,
                    radius: 0.,
                },
            )
            .with_semantics_excluded()
            .with_input_excluded();
            let across = (cross - self.thickness) * 0.5;
            if vertical {
                at(rule, across, offset + from, self.thickness, len)
            } else {
                at(rule, offset + from, across, len, self.thickness)
            }
        };
        if let Some((mut label, size)) = label {
            let gap = self.size.sheet_gap();
            let space = (length - size.width - gap * 2.).max(0.);
            let short = 16_f32.min(space);
            let logical = match self.alignment {
                AppSurfaceAlign::Start => short,
                AppSurfaceAlign::Center => space / 2.,
                AppSurfaceAlign::End => space - short,
            };
            let start = if self.rtl && !vertical {
                space - logical
            } else {
                logical
            };
            let end = space - start;
            children.push(line("before", 0., start));
            let axis = offset + start + gap;
            if vertical {
                label = label.with_rotation(
                    std::f64::consts::FRAC_PI_2,
                    size.width / 2.,
                    size.height / 2.,
                );
                label = at(
                    label,
                    (cross - size.width) / 2.,
                    axis + (size.width - size.height) / 2.,
                    size.width,
                    size.height,
                );
            } else {
                label = at(
                    label,
                    axis,
                    (cross - size.height) / 2.,
                    size.width,
                    size.height,
                );
            }
            children.push(label.with_semantics_excluded());
            children.push(line("after", length - end, end));
        } else {
            children.push(line("line", 0., length));
        }
        let (w, h) = if vertical {
            (cross, outer)
        } else {
            (outer, cross)
        };
        let view = sized(View::group(key.to_owned(), children), w, h);
        match self.semantic_label.as_ref().or(self.text.as_ref()) {
            Some(label) => view
                .with_semantic_role(Role::Separator)
                .with_semantic_value(label.clone()),
            None => view.with_semantics_excluded(),
        }
    }
}

pub struct AppIcon {
    pub icon: MaterialIcon,
    pub size: Option<f32>,
    pub color: ColorRole,
    /// Overrides the semantic role for an explicitly tinted glyph.
    pub tint: Option<[u8; 4]>,
    pub label: Option<String>,
    pub child: Option<(View, Size)>,
}
impl AppIcon {
    pub fn new(icon: MaterialIcon) -> Self {
        Self {
            icon,
            size: None,
            color: ColorRole::DefaultIcon,
            tint: None,
            label: None,
            child: None,
        }
    }
    pub fn view(&self, key: &str) -> View {
        let side = self.size.unwrap_or(24.);
        let (mut child, size) = if let Some((child, s)) = &self.child {
            (child.clone(), *s)
        } else {
            (
                View::new(
                    format!("{key}.glyph"),
                    Widget::Icon {
                        icon: self.icon,
                        size: side,
                        color: self.color,
                    },
                ),
                Size::new(side, side),
            )
        };
        let bounds = if self.size.is_some() {
            Size::new(side, side)
        } else {
            size
        };
        let width = size.width.min(bounds.width);
        let height = size.height.min(bounds.height);
        if let Some(tint) = self.tint
            && matches!(child.widget, Widget::Icon { .. })
        {
            child = child.with_surface_color(tint);
        }
        child = at(
            child,
            (bounds.width - width) / 2.,
            (bounds.height - height) / 2.,
            width,
            height,
        )
        .with_semantics_excluded();
        let view = sized(
            View::group(key.to_owned(), [child]),
            bounds.width,
            bounds.height,
        );
        match &self.label {
            Some(label) => view
                .with_semantic_role(Role::Image)
                .with_semantic_value(label.clone()),
            None => view.with_semantics_excluded(),
        }
    }
}
