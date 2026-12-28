//! Material Plus 1.14 blockquote. Keep the accent on the logical
//! leading edge and use the app's semantic colors for all surfaces.
use super::{FeedbackSize, footer};
use ui_core::{
    ColorRole, CornerRadii, Direction, Layout, TextFormat, View, Widget, model::VectorIcon,
};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum AppQuoteVariant {
    #[default]
    Text,
    Filled,
    Tonal,
    Outlined,
    Elevated,
}

#[derive(Default, Clone, Copy)]
pub enum AppQuoteColor {
    #[default]
    Primary,
    Secondary,
    Tertiary,
    Error,
}

impl AppQuoteColor {
    pub(super) fn roles(self) -> [ColorRole; 4] {
        use ColorRole::*;
        match self {
            Self::Primary => [Primary, OnPrimary, PrimaryContainer, OnPrimaryContainer],
            Self::Secondary => [
                Secondary,
                OnSecondary,
                SecondaryContainer,
                OnSecondaryContainer,
            ],
            Self::Tertiary => [Tertiary, OnTertiary, TertiaryContainer, OnTertiaryContainer],
            Self::Error => [Error, OnError, ErrorContainer, OnErrorContainer],
        }
    }
}

pub struct AppBlockquote {
    pub child: View,
    pub variant: AppQuoteVariant,
    pub color: AppQuoteColor,
    pub size: FeedbackSize,
    pub author: Option<View>,
    pub source: Option<View>,
    pub icon: Option<View>,
    pub show_mark: bool,
    pub rtl: bool,
}

impl AppBlockquote {
    pub fn new(child: View) -> Self {
        Self {
            child,
            variant: AppQuoteVariant::Text,
            color: AppQuoteColor::Primary,
            size: FeedbackSize::Md,
            author: None,
            source: None,
            icon: None,
            show_mark: true,
            rtl: false,
        }
    }

    fn row(&self, key: String, items: impl IntoIterator<Item = View>) -> View {
        View::group(key, items).with_layout(Layout {
            direction: Direction::Row,
            rtl: self.rtl,
            ..Default::default()
        })
    }

    fn caption(&self, key: &str, ink: ColorRole) -> View {
        let bare = self.variant == AppQuoteVariant::Text;
        let tint = if bare {
            ColorRole::OnSurfaceVariant
        } else {
            ink
        };
        let style = |mut v: View, weight| {
            if let Widget::Text { size, color, .. } = &mut v.widget {
                *size = 12.;
                *color = tint;
                v.text_format = Some(TextFormat {
                    line_height: Some(16. / 12.),
                    weight,
                    letter_spacing: 0.4,
                    rtl: Some(self.rtl),
                    ..Default::default()
                });
                if !bare {
                    v = v.with_opacity(0.8);
                }
            }
            v
        };
        let mut parts = Vec::new();
        if let Some(author) = self.author.clone() {
            let dash = View::text(format!("{key}.dash"), "— ", 12.).with_semantics_excluded();
            parts.push(self.row(
                format!("{key}.by"),
                [style(dash, 400.), style(author, 500.)],
            ));
        }
        if let Some(source) = self.source.clone() {
            parts.push(style(source, 400.));
        }
        View::group(format!("{key}.attribution"), parts).with_layout(Layout {
            direction: Direction::Wrap,
            gap: 6.,
            rtl: self.rtl,
            ..Default::default()
        })
    }

    pub fn view(&self, key: &str) -> View {
        use AppQuoteVariant::*;
        let [accent, on_accent, container, on_container] = self.color.roles();
        let (fill, ink) = match self.variant {
            Text | Outlined => (None, ColorRole::OnSurface),
            Elevated => (Some(ColorRole::SurfaceContainerLow), ColorRole::OnSurface),
            Tonal => (Some(container), on_container),
            Filled => (Some(accent), on_accent),
        };
        let (font, line, tracking, pad) = match self.size {
            FeedbackSize::Xs => (14., 20., 0.25, 10.),
            FeedbackSize::Sm => (16., 24., 0.5, 12.),
            FeedbackSize::Md => (22., 28., 0., 16.),
            FeedbackSize::Lg => (24., 32., 0., 20.),
            FeedbackSize::Xl => (28., 36., 0., 24.),
        };
        let spacer = |name: &str, height| {
            View::group(format!("{key}.{name}"), [])
                .with_layout(Layout {
                    height: Some(height),
                    ..Default::default()
                })
                .with_semantics_excluded()
        };
        let mut flow = Vec::new();
        if self.variant == Outlined {
            flow.push(spacer("top", 1.));
        }
        if self.show_mark {
            // The two comma paths never overlap, so apply the quantized
            // opacity to each fill. A custom widget can require a layer.
            let mark = if let Some(icon) = self.icon.clone() {
                icon
            } else {
                View::new(
                    format!("{key}.mark"),
                    Widget::VectorIcon {
                        icon: VectorIcon::OpeningQuote,
                        alpha: 97,
                        size: 2. * font,
                        color: ink,
                    },
                )
            };
            let mut decoration = self.row(format!("{key}.decoration"), [mark]);
            if self.icon.is_some() {
                decoration = decoration.with_opacity(97. / 255.);
            }
            flow.push(decoration.with_semantics_excluded());
            flow.push(spacer("mark-gap", 4.));
        }
        let mut child = self.child.clone();
        if let Widget::Text { size, color, .. } = &mut child.widget {
            *size = font;
            *color = ink;
            child.text_format = Some(TextFormat {
                letter_spacing: tracking,
                line_height: Some(line / font),
                rtl: Some(self.rtl),
                ..Default::default()
            });
        }
        flow.push(child);
        if self.author.is_some() || self.source.is_some() {
            flow.push(spacer("caption-gap", 8.));
            flow.push(self.caption(key, ink));
        }
        if self.variant == Outlined {
            flow.push(spacer("bottom", 1.));
        }
        let rule = View::new(
            format!("{key}.rule"),
            Widget::Surface {
                color: accent,
                radius: 0.,
            },
        )
        .with_layout(Layout {
            width: Some(2.),
            ..Default::default()
        })
        .with_semantics_excluded();
        let body = View::group(format!("{key}.body"), flow).with_layout(Layout {
            grow: 1.,
            width: Some(0.),
            padding: if self.variant == Text { 0. } else { pad },
            ..Default::default()
        });
        let mut children = vec![rule, body];
        if self.variant == Outlined {
            children.push(
                View::group(format!("{key}.end"), [])
                    .with_layout(Layout {
                        width: Some(1.),
                        ..Default::default()
                    })
                    .with_semantics_excluded(),
            );
        }
        let mut sheet = if self.variant == Text {
            View::group(key, children)
        } else {
            let radius = if self.rtl { [12., 0.] } else { [0., 12.] };
            View::new(
                key,
                Widget::Surface {
                    color: fill.unwrap_or(ColorRole::Surface),
                    radius: 0.,
                },
            )
            .with_children(children)
            .with_surface_radii(CornerRadii {
                top_left: radius[0],
                bottom_left: radius[0],
                top_right: radius[1],
                bottom_right: radius[1],
            })
        };
        if self.variant == Elevated {
            sheet = sheet.with_box_shadows(footer::shadows(1));
        } else if self.variant == Outlined {
            sheet =
                sheet
                    .with_surface_alpha(0.)
                    .with_surface_border(ColorRole::OutlineVariant, 1., 1.);
        }
        sheet.with_layout(Layout {
            direction: Direction::Row,
            rtl: self.rtl,
            stretch_children: true,
            gap: if self.variant == Text { 16. } else { 0. },
            ..Default::default()
        })
    }
}
