//! Launcher-level composition shared by regular destinations.
//!
//! Mirrors `GameLauncherPageHeader`, `GameLauncherSurface` and the adaptive
//! spacing rules from the Flutter design system instead of rebuilding them per
//! page.

use rustui::{
    core::{
        ButtonStyle, ColorRole, Direction, Layout, MaterialIcon, TextFormat, View, Widget,
        model::{HitTargetStyle, TextOverflow},
    },
    flutterdesign::{controls::DialogPresentation, theme::AppDesktopDensity},
    material::{AppExpressiveButton, Theme, measure_styled},
    render::CpuRenderer,
};

pub const SPACING_XXS: f32 = 4.0;
pub const SPACING_XS: f32 = 8.0;
pub const SPACING_SM: f32 = 12.0;
pub const SPACING_MD: f32 = 16.0;
pub const SPACING_LG: f32 = 24.0;

pub const RADIUS_LARGE: f32 = 20.0;
pub const RADIUS_EXTRA_LARGE: f32 = 28.0;

/// FlutterDesign uses the desktop layout on Windows/Linux/macOS and the
/// compact touch layout on Android.
pub const DESKTOP_LAYOUT: bool = !cfg!(target_os = "android");

/// `showAppMaterialDialog` uses a centered desktop dialog on desktop hosts and
/// the mobile presentation on Android.
pub const DIALOG_PRESENTATION: DialogPresentation = if DESKTOP_LAYOUT {
    DialogPresentation::Desktop
} else {
    DialogPresentation::Mobile
};

/// Compose a master/detail pane header using the active platform geometry.
pub fn pane_header_view(
    header: &rustui::flutterdesign::settings::AppMasterDetailPaneHeader,
    key: &str,
    safe_top: f32,
) -> View {
    header.view_with_options(
        key,
        rustui::flutterdesign::settings::AppPaneHeaderOptions {
            environment: rustui::flutterdesign::settings::AppHeaderEnvironment {
                desktop: DESKTOP_LAYOUT,
                safe_top,
                ..rustui::flutterdesign::settings::AppHeaderEnvironment::default()
            },
            ..rustui::flutterdesign::settings::AppPaneHeaderOptions::default()
        },
    )
}

pub fn adaptive_horizontal_padding(width: f32) -> f32 {
    if width < 600.0 {
        SPACING_MD
    } else if width < 840.0 {
        SPACING_LG
    } else if width < 1200.0 {
        32.0
    } else {
        40.0
    }
}

pub fn adaptive_vertical_padding(width: f32) -> f32 {
    if width < 840.0 {
        SPACING_MD
    } else {
        SPACING_LG
    }
}

pub struct GameLauncherPageHeader {
    pub title: String,
    pub description: Option<String>,
    pub icon: Option<MaterialIcon>,
}

impl GameLauncherPageHeader {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            icon: None,
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn icon(mut self, icon: MaterialIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn view(self, key: &str) -> View {
        let mut children = Vec::new();
        if let Some(icon) = self.icon {
            children.push(
                View::new(
                    format!("{key}.icon-surface"),
                    Widget::Surface {
                        color: ColorRole::SecondaryContainer,
                        radius: 16.0,
                    },
                )
                .with_layout(Layout {
                    width: Some(48.0),
                    height: Some(48.0),
                    padding: 12.0,
                    ..Layout::default()
                })
                .with_semantics_excluded()
                .with_children([View::new(
                    format!("{key}.icon"),
                    Widget::Icon {
                        icon,
                        size: 24.0,
                        color: ColorRole::OnSecondaryContainer,
                    },
                )]),
            );
            children.push(spacer(format!("{key}.icon-gap"), SPACING_MD));
        }
        let (heading_size, heading_line) = AppDesktopDensity::HEADING;
        let mut labels = vec![
            View::new(
                format!("{key}.title"),
                Widget::Text {
                    text: self.title,
                    size: heading_size,
                    color: ColorRole::OnSurface,
                    heading: true,
                },
            )
            .with_text_format(TextFormat {
                weight: 600.0,
                line_height: Some(heading_line / heading_size),
                platform_even_leading: true,
                ..TextFormat::default()
            }),
        ];
        if let Some(description) = self.description {
            let (body_size, body_line) = AppDesktopDensity::BODY;
            labels.push(
                View::new(
                    format!("{key}.description"),
                    Widget::Text {
                        text: description,
                        size: body_size,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                )
                .with_text_format(TextFormat {
                    weight: 400.0,
                    line_height: Some(body_line / body_size),
                    platform_even_leading: true,
                    ..TextFormat::default()
                }),
            );
        }
        children.push(
            View::group(format!("{key}.labels"), labels).with_layout(Layout {
                direction: Direction::Column,
                gap: SPACING_XS,
                grow: 1.0,
                ..Layout::default()
            }),
        );
        View::group(key, children).with_layout(Layout {
            direction: Direction::Row,
            gap: 0.0,
            stretch_children: false,
            ..Layout::default()
        })
    }
}

pub fn spacer(key: impl Into<String>, width: f32) -> View {
    View::new(key, Widget::Group)
        .with_layout(Layout {
            width: Some(width.max(0.0)),
            height: Some(0.0),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

pub fn vertical_spacer(key: impl Into<String>, height: f32) -> View {
    View::new(key, Widget::Group)
        .with_layout(Layout {
            width: Some(0.0),
            height: Some(height.max(0.0)),
            ..Layout::default()
        })
        .with_semantics_excluded()
}

pub fn flex_spacer(key: impl Into<String>) -> View {
    View::new(key, Widget::Group)
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
        .with_semantics_excluded()
}

pub fn centered_row(key: impl Into<String>, child: View, width: f32) -> View {
    let key = key.into();
    View::group(
        key.clone(),
        [
            flex_spacer(format!("{key}.leading")),
            child,
            flex_spacer(format!("{key}.trailing")),
        ],
    )
    .with_layout(Layout {
        width: Some(width.max(1.0)),
        direction: Direction::Row,
        gap: 0.0,
        ..Layout::default()
    })
}

pub fn surface(key: &str, children: Vec<View>) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: RADIUS_LARGE,
        },
    )
    .with_surface_border(ColorRole::OutlineVariant, 1.0, 1.0)
    .with_layout(Layout {
        padding: SPACING_MD,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children(children)
}

pub fn card(key: &str, children: Vec<View>) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainerLow,
            radius: 24.0,
        },
    )
    .with_layout(Layout {
        padding: SPACING_MD,
        stretch_children: true,
        ..Layout::default()
    })
    .with_children(children)
}

/// FlutterDesign's desktop Material buttons (`FilledButton`, `OutlinedButton`
/// and `TextButton`) after compact density has reduced their 40dp minimum
/// height to 32dp. `AppExpressiveButton` keeps the larger expressive scale.
pub struct MaterialButton {
    key: String,
    label: String,
    style: ButtonStyle,
    icon: Option<MaterialIcon>,
    disabled: bool,
    loading: bool,
}

impl MaterialButton {
    pub fn new(key: impl Into<String>, label: impl Into<String>, style: ButtonStyle) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            style,
            icon: None,
            disabled: false,
            loading: false,
        }
    }

    pub fn icon(mut self, icon: MaterialIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn view(self) -> View {
        let horizontal = if self.style == ButtonStyle::Text {
            10.0
        } else {
            12.0
        };
        let (label_size, label_line) = AppDesktopDensity::BODY;
        let mut view = View::button(self.key, self.label, self.style)
            .with_layout(Layout {
                height: Some(32.0),
                min_height: 32.0,
                ..Layout::default()
            })
            .with_text_format(TextFormat {
                font_size: Some(label_size),
                weight: 400.0,
                line_height: Some(label_line / label_size),
                platform_even_leading: true,
                overflow: TextOverflow::Ellipsis,
                ..TextFormat::default()
            });
        view.button_inset = Some(horizontal);
        if let Some(icon) = self.icon {
            view.button_leading_icon = Some(icon);
        }
        if self.loading {
            view.button_loading = true;
        }
        view.disabled(self.disabled || self.loading)
    }
}

/// Material `IconButton` at the desktop density used by FlutterDesign.
pub struct MaterialIconButton {
    key: String,
    tooltip: String,
    icon: MaterialIcon,
    disabled: bool,
}

impl MaterialIconButton {
    pub fn new(
        key: impl Into<String>,
        tooltip: impl Into<String>,
        icon: MaterialIcon,
    ) -> Self {
        Self {
            key: key.into(),
            tooltip: tooltip.into(),
            icon,
            disabled: false,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn view(self) -> View {
        let color = if self.disabled {
            ColorRole::OnSurface
        } else {
            ColorRole::OnSurfaceVariant
        };
        View::new(
            self.key.clone(),
            Widget::HitTarget {
                label: self.tooltip,
            },
        )
        .with_layout(Layout {
            width: Some(48.0),
            height: Some(48.0),
            padding: 12.0,
            ..Layout::default()
        })
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            24.0,
            0.08,
            0.10,
            0.10,
        ))
        .disabled(self.disabled)
        .with_children([View::new(
            format!("{}.icon", self.key),
            Widget::Icon {
                icon: self.icon,
                size: 24.0,
                color,
            },
        )
        .with_semantics_excluded()])
    }
}

/// Shared `GameLauncherStateView` for empty, error and offline states.
pub struct GameLauncherStateView {
    key: String,
    icon: MaterialIcon,
    title: String,
    description: String,
    action: Option<View>,
}

impl GameLauncherStateView {
    pub fn new(
        key: impl Into<String>,
        icon: MaterialIcon,
        title: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            icon,
            title: title.into(),
            description: description.into(),
            action: None,
        }
    }

    pub fn action(mut self, action: View) -> Self {
        self.action = Some(action);
        self
    }

    pub fn view(
        self,
        width: f32,
        height: f32,
        theme: &Theme,
        font: &mut CpuRenderer,
    ) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let content_width = (width - 2.0 * SPACING_LG).clamp(1.0, 680.0);
        let (heading_size, heading_line) = AppDesktopDensity::HEADING;
        let (body_size, body_line) = AppDesktopDensity::BODY;
        let title_format = TextFormat {
            weight: 400.0,
            line_height: Some(heading_line / heading_size),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let description_format = TextFormat {
            weight: 400.0,
            line_height: Some(body_line / body_size),
            platform_even_leading: true,
            ..TextFormat::default()
        };
        let measured_title = measure_styled(
            font,
            theme,
            &self.title,
            heading_size,
            Some(content_width),
            Some(title_format),
        );
        let measured_description = measure_styled(
            font,
            theme,
            &self.description,
            body_size,
            Some(content_width),
            Some(description_format),
        );
        let title_width = f64::from(measured_title.width).clamp(1.0, f64::from(content_width)) as f32;
        let description_width = f64::from(measured_description.width)
            .clamp(1.0, f64::from(content_width)) as f32;
        let content_height = 72.0
            + SPACING_LG
            + f64::from(measured_title.height) as f32
            + SPACING_XS
            + f64::from(measured_description.height) as f32
            + if self.action.is_some() {
                SPACING_LG + 32.0
            } else {
                0.0
            };
        let top = ((height - 2.0 * SPACING_LG - content_height) * 0.5).max(0.0);

        let mut children = vec![
            vertical_spacer(format!("{}.top", self.key), top),
            centered_content(
                format!("{}.icon", self.key),
                content_width,
                View::new(
                    format!("{}.icon.surface", self.key),
                    Widget::Surface {
                        color: ColorRole::SecondaryContainer,
                        radius: 36.0,
                    },
                )
                .with_layout(Layout {
                    width: Some(72.0),
                    height: Some(72.0),
                    ..Layout::default()
                })
                .with_semantics_excluded()
                .with_children([View::new(
                    format!("{}.icon.glyph", self.key),
                    Widget::Icon {
                        icon: self.icon,
                        size: 36.0,
                        color: ColorRole::OnSecondaryContainer,
                    },
                )
                .with_layout(Layout {
                    width: Some(72.0),
                    height: Some(72.0),
                    ..Layout::default()
                })
                .with_semantics_excluded()]),
            ),
            vertical_spacer(format!("{}.gap-icon", self.key), SPACING_LG),
            centered_content(
                format!("{}.title", self.key),
                content_width,
                View::new(
                    format!("{}.title.text", self.key),
                    Widget::Text {
                        text: self.title,
                        size: heading_size,
                        color: ColorRole::OnSurface,
                        heading: true,
                    },
                )
                .with_text_format(title_format)
                .with_layout(Layout {
                    width: Some(title_width),
                    ..Layout::default()
                }),
            ),
            vertical_spacer(format!("{}.gap-title", self.key), SPACING_XS),
            centered_content(
                format!("{}.description", self.key),
                content_width,
                View::new(
                    format!("{}.description.text", self.key),
                    Widget::Text {
                        text: self.description,
                        size: body_size,
                        color: ColorRole::OnSurfaceVariant,
                        heading: false,
                    },
                )
                .with_text_format(description_format)
                .with_layout(Layout {
                    width: Some(description_width),
                    ..Layout::default()
                }),
            ),
        ];
        if let Some(action) = self.action {
            children.push(vertical_spacer(format!("{}.gap-action", self.key), SPACING_LG));
            children.push(centered_content(format!("{}.action", self.key), content_width, action));
        }
        let content = View::group(format!("{}.content", self.key), children).with_layout(Layout {
            width: Some(content_width),
            ..Layout::default()
        });
        let centered = centered_content(
            format!("{}.center", self.key),
            (width - 2.0 * SPACING_LG).max(1.0),
            content,
        );
        View::group(self.key, [centered]).with_layout(Layout {
            width: Some(width),
            height: Some(height),
            padding: SPACING_LG,
            ..Layout::default()
        })
    }
}

fn centered_content(key: String, width: f32, child: View) -> View {
    View::group(
        key.clone(),
        [
            View::group(format!("{key}.leading"), []).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
            child,
            View::group(format!("{key}.trailing"), []).with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            }),
        ],
    )
    .with_layout(Layout {
        width: Some(width),
        direction: Direction::Row,
        ..Layout::default()
    })
}

/// Shared Material `CircularProgressIndicator` rendering through the button
/// spinner path, with the same 4dp stroke and animated arc as Flutter.
pub fn circular_progress(key: &str, size: f32) -> View {
    AppExpressiveButton::new("", ButtonStyle::Text)
        .loading(true)
        .width(size)
        .view(key)
        .with_scale(size / 18.0, size / 18.0, 24.0, 24.0)
}
