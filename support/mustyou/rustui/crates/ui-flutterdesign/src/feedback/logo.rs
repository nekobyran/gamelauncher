//! Material Plus 1.14 application mark. Artwork has priority over the
//! image. Without either, use a wordmark or Unicode initials on a tile.
pub use super::{AppQuoteColor as AppLogoColor, AppQuoteVariant as AppLogoVariant};
use super::{FeedbackSize, footer};
use crate::controls::{AppRgbaImage, ImageEditError};
use ui_core::{
    AbsolutePosition, ColorRole, Command, CornerRadii, Direction, Layout, Role, TextFormat,
    TextOverflow, View, Widget, model::HitTargetStyle,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppLogoShape {
    #[default]
    Bare,
    App,
    Circle,
}

pub struct AppLogo {
    pub name: String,
    pub initials: Option<String>,
    pub semantic_label: Option<String>,
    pub show_name: bool,
    pub shape: AppLogoShape,
    pub variant: AppLogoVariant,
    pub color: AppLogoColor,
    pub size: FeedbackSize,
    pub padded: bool,
    pub height: Option<f32>,
    pub child: Option<View>,
    pub href: Option<String>,
    pub clickable: bool,
    pub autofocus: bool,
    pub rtl: bool,
    image: Option<Widget>,
}

impl AppLogo {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            initials: None,
            semantic_label: None,
            show_name: false,
            shape: AppLogoShape::Bare,
            variant: AppLogoVariant::Filled,
            color: AppLogoColor::Primary,
            size: FeedbackSize::Md,
            padded: true,
            height: None,
            child: None,
            image: None,
            href: None,
            clickable: false,
            autofocus: false,
            rtl: false,
        }
    }

    pub fn with_image(mut self, image: AppRgbaImage) -> Result<Self, ImageEditError> {
        let dimension = |n| u16::try_from(n).map_err(|_| ImageEditError::InvalidDimensions);
        self.image = Some(Widget::RasterImage {
            width: dimension(image.width)?,
            height: dimension(image.height)?,
            rgba: image.rgba.into(),
        });
        Ok(self)
    }

    pub fn initials(&self) -> String {
        if let Some(value) = &self.initials {
            return value.clone();
        }
        name_initials(&self.name)
    }

    /// The host decides what to open. A URL alone does not enable activation.
    pub fn activated(&self, key: &str, command: &Command) -> bool {
        self.clickable && matches!(command, Command::Click { key: target } if key == target)
    }

    fn label(&self, key: String, value: &str, size: f32, color: ColorRole, beside: bool) -> View {
        View::new(
            key,
            Widget::Text {
                text: value.to_owned(),
                size,
                color,
                heading: false,
            },
        )
        .with_text_format(TextFormat {
            weight: 600.,
            line_height: Some(1.),
            // Beside the tile, MPAppLogo inherits Material bodyMedium tracking.
            letter_spacing: if beside { 0.25 } else { -0.025 * size },
            overflow: TextOverflow::Ellipsis,
            rtl: Some(self.rtl),
            platform_even_leading: true,
            ..Default::default()
        })
        .with_layout(Layout {
            height: Some(size),
            rtl: self.rtl,
            ..Default::default()
        })
    }

    fn artwork(&self, key: &str, side: f32, available: f32, ink: ColorRole) -> Option<View> {
        let (mut item, w, h) = if let Some(child) = &self.child {
            let natural = match child.widget {
                Widget::Icon { size, .. } | Widget::VectorIcon { size, .. } => size,
                _ => side,
            };
            (
                child.clone(),
                child.layout.width.unwrap_or(natural),
                child.layout.height.unwrap_or(natural),
            )
        } else {
            let image = self.image.as_ref()?;
            let Widget::RasterImage { width, height, .. } = image else {
                return None;
            };
            (
                View::new(format!("{key}.image"), image.clone()),
                f32::from(*width),
                f32::from(*height),
            )
        };
        let scale = (side / h).min(available / w);
        let width = w * scale;
        let height = h * scale;
        match &mut item.widget {
            Widget::Icon { size, color, .. } | Widget::VectorIcon { size, color, .. } => {
                *size = width.min(height);
                *color = ink;
            }
            Widget::Text { color, .. } => *color = ink,
            _ => {}
        }
        if item.children.is_empty() && !matches!(item.widget, Widget::Text { .. }) {
            item.layout.width = Some(width);
            item.layout.height = Some(height);
            return Some(item);
        }
        item.layout.width = Some(w);
        item.layout.height = Some(h);
        item.layout.absolute = Some(AbsolutePosition { left: 0., top: 0. });
        Some(
            View::group(
                format!("{key}.fit"),
                [item.with_scale(scale, scale, 0., 0.)],
            )
            .with_layout(Layout {
                width: Some(width),
                height: Some(height),
                ..Default::default()
            }),
        )
    }

    pub fn view(&self, key: &str) -> View {
        use AppLogoVariant::*;
        let (default_side, radius, font, letter, gap) = match self.size {
            FeedbackSize::Xs => (32., 4., 12., 12., 6.),
            FeedbackSize::Sm => (40., 8., 14., 14., 8.),
            FeedbackSize::Md => (56., 12., 17., 17., 8.),
            FeedbackSize::Lg => (64., 12., 22., 21., 10.),
            FeedbackSize::Xl => (72., 12., 26., 25., 12.),
        };
        let side = self.height.unwrap_or(default_side);
        let tile = self.shape != AppLogoShape::Bare;
        let radius = if self.shape == AppLogoShape::Circle {
            side / 2.
        } else {
            radius
        };
        let (fill, ink) = palette(self.color, self.variant);
        let ink = if tile { ink } else { ColorRole::OnSurface };
        let border = tile && self.variant == Outlined;
        let available = if border { (side - 2.).max(0.) } else { side };
        let art_height = if tile && self.padded {
            side * 0.72
        } else {
            side
        };
        let art = self.artwork(
            key,
            art_height.min(available),
            if tile { available } else { f32::INFINITY },
            ink,
        );
        let wordmark = art.is_none() && !tile;
        let beside = self.show_name && !wordmark && !self.name.is_empty();
        let label = if wordmark || beside {
            self.name.as_str()
        } else {
            self.semantic_label.as_deref().unwrap_or(&self.name)
        };
        let content = art.unwrap_or_else(|| {
            let text = if tile {
                self.initials()
            } else {
                self.name.clone()
            };
            let mut item = self.label(
                format!("{key}.letters"),
                &text,
                if tile { letter } else { font },
                ink,
                false,
            );
            if tile {
                item.layout.max_width = Some(available);
            }
            item
        });
        let mut mark = if tile {
            tile_view(key, side, radius, self.variant, fill, content)
        } else {
            content
        };
        let link = self.clickable || self.href.is_some();
        if !wordmark || link {
            mark = mark.with_semantics_excluded();
        }
        let mut items = vec![mark];
        if beside {
            let mut name = self.label(
                format!("{key}.name"),
                &self.name,
                font,
                ColorRole::OnSurface,
                true,
            );
            name.layout.grow = 1.;
            if link {
                name = name.with_semantics_excluded();
            }
            items.push(name);
        }
        let row = Layout {
            direction: Direction::Row,
            height: Some(side),
            gap: if beside { gap } else { 0. },
            rtl: self.rtl,
            ..Default::default()
        };
        if link {
            let mut style = HitTargetStyle::new(ColorRole::Secondary, 4., 0., 0., 0.)
                .with_keyboard_focus_only();
            style.autofocus = self.autofocus;
            let mut view = View::new(
                key,
                Widget::HitTarget {
                    label: label.to_owned(),
                },
            )
            .with_children(items)
            .with_layout(row)
            .with_hit_target_style(style)
            .with_semantic_role(Role::Link);
            if let Some(href) = &self.href {
                view = view.with_semantic_value(href.clone());
            }
            if !self.clickable {
                view = view.with_input_excluded();
            }
            view
        } else {
            let mut view = View::group(key, items).with_layout(row);
            if !wordmark && !beside && !label.is_empty() {
                view = view
                    .with_semantic_role(Role::Image)
                    .with_semantic_value(label.to_owned());
            }
            view
        }
    }
}

pub(super) fn name_initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().and_then(|s| s.chars().next());
    let last = words.next_back().and_then(|s| s.chars().next());
    first
        .into_iter()
        .chain(last)
        .flat_map(char::to_uppercase)
        .collect()
}

pub(super) fn palette(
    color: AppLogoColor,
    variant: AppLogoVariant,
) -> (Option<ColorRole>, ColorRole) {
    use AppLogoVariant::*;
    let [accent, on_accent, container, on_container] = color.roles();
    let (fill, ink) = match variant {
        Filled => (Some(accent), on_accent),
        Tonal => (Some(container), on_container),
        Elevated => (Some(ColorRole::SurfaceContainerLow), accent),
        Outlined => (None, accent),
        Text => (None, ColorRole::OnSurfaceVariant),
    };
    (fill, ink)
}

pub(super) fn tile_view(
    key: &str,
    side: f32,
    radius: f32,
    variant: AppLogoVariant,
    fill: Option<ColorRole>,
    content: View,
) -> View {
    let border = variant == AppLogoVariant::Outlined;
    let spacer = |end| {
        View::group(format!("{key}.{end}"), [])
            .with_layout(Layout {
                grow: 1.,
                width: Some(0.),
                ..Default::default()
            })
            .with_semantics_excluded()
    };
    let mut panel = View::new(
        format!("{key}.tile"),
        Widget::Surface {
            color: fill.unwrap_or(ColorRole::Surface),
            radius,
        },
    )
    .with_layout(Layout {
        direction: Direction::Row,
        width: Some(side),
        height: Some(side),
        ..Default::default()
    })
    .with_children([spacer("before"), content, spacer("after")])
    .with_clip_radii(CornerRadii {
        top_left: radius,
        top_right: radius,
        bottom_left: radius,
        bottom_right: radius,
    });
    if fill.is_none() {
        panel = panel.with_surface_alpha(0.);
    }
    if border {
        panel = panel.with_surface_border(ColorRole::Outline, 1., 1.);
    }
    if variant == AppLogoVariant::Elevated {
        panel = panel.with_box_shadows(footer::shadows(1));
    }
    panel
}
