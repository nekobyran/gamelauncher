use crate::ui;
use ui_core::{
    ColorRole, Direction, Layout, Size, TextFormat, View, Widget, WindowClass, model::ButtonStyle,
};
use ui_flutterdesign::consistent_size::AppConsistentSize;
use ui_flutterdesign::controls::AppSwitch;
use ui_material3::Density;

use super::{Route, Settings};

const NAVIGATION_WIDTH: f32 = 218.0;
const CARD_PADDING: f32 = 20.0;

fn content_padding(compact: bool) -> f32 {
    if compact { 16.0 } else { 28.0 }
}

pub(super) fn component_card_width(width: f32) -> f32 {
    let compact = WindowClass::from_width(width) == WindowClass::Compact;
    let rail = if compact { 0.0 } else { NAVIGATION_WIDTH };
    (width - rail - 2.0 * (content_padding(compact) + CARD_PADDING)).max(0.0)
}

pub const SEEDS: [(&str, [u8; 3]); 4] = [
    ("Iris", [0x67, 0x50, 0xa4]),
    ("Lagoon", [0x00, 0x66, 0x7a]),
    ("Fern", [0x3a, 0x65, 0x4e]),
    ("Clay", [0xa2, 0x48, 0x32]),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsSyntax {
    Constructors,
    Declarative,
    #[default]
    Mixed,
}

impl SettingsSyntax {
    pub const ALL: [Self; 3] = [Self::Constructors, Self::Declarative, Self::Mixed];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Constructors => "constructors",
            Self::Declarative => "declarative",
            Self::Mixed => "mixed",
        }
    }
}

pub fn build(
    settings: &Settings,
    route: Route,
    size: Size,
    touch: bool,
    notice: Option<&str>,
    preferences: impl FnOnce() -> (View, View),
    size_metrics: AppConsistentSize,
    settings_syntax: SettingsSyntax,
) -> View {
    let compact = WindowClass::from_width(size.width) == WindowClass::Compact;
    let density = settings.theme.density.effective(touch);
    let padding = content_padding(compact);
    // The root already tracks the live viewport. Let the row stretch its children
    // so a retained settings tree can resize after a property-only IR patch.
    let nav = navigation(route, compact);
    let page = match route {
        Route::Preferences => {
            let (appearance, text_scale) = preferences();
            settings_page(
                settings,
                compact,
                density,
                appearance,
                text_scale,
                settings_syntax,
            )
        }
        Route::Components => components(size_metrics),
        Route::Capabilities => capabilities(),
    };
    let message = notice.map(|text| description("status.notice", text));
    let body = View::new("content", Widget::Scroll)
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
        .with_children([
            View::group("content.stack", message.into_iter().chain([page])).with_layout(Layout {
                padding,
                gap: 16.0,
                ..Layout::default()
            }),
        ]);
    View::new("rustui", Widget::Group)
        .with_layout(Layout {
            stretch_children: !compact,
            direction: if compact {
                Direction::Column
            } else {
                Direction::Row
            },
            ..Layout::default()
        })
        .with_children([nav, body])
}

fn navigation(selected: Route, compact: bool) -> View {
    let buttons = [
        ("nav.preferences", "Preferences", Route::Preferences),
        ("nav.components", "Components", Route::Components),
        ("nav.capabilities", "Capabilities", Route::Capabilities),
    ]
    .map(|(id, title, route)| {
        let style = if selected == route {
            ButtonStyle::Tonal
        } else {
            ButtonStyle::Text
        };
        button(id, title, style).with_layout(Layout {
            grow: if compact { 1.0 } else { 0.0 },
            ..Layout::default()
        })
    });
    let links = ui! {
        if compact {
            Row {
                key: "nav.items",
                gap: 4.0,
                for link in buttons { link }
            }
        } else {
            Column {
                key: "nav.items",
                gap: 4.0,
                for link in buttons { link }
            }
        }
    };
    let label = heading("nav.brand", "Must You", if compact { 26.0 } else { 20.0 });
    let rail = View::new(
        "nav",
        Widget::Surface {
            color: ColorRole::SurfaceContainer,
            radius: 0.0,
        },
    )
    .with_layout(Layout {
        width: (!compact).then_some(NAVIGATION_WIDTH),
        padding: if compact { 12.0 } else { 20.0 },
        gap: if compact { 8.0 } else { 24.0 },
        ..Layout::default()
    });
    ui! { rail { label, links } }
}

struct PreferencesStyle {
    compact: bool,
    title_size: f32,
    title_format: Option<TextFormat>,
    group_size: f32,
    group_format: Option<TextFormat>,
    title_gap: f32,
    section_gap: f32,
    card_gap: f32,
}

impl PreferencesStyle {
    fn new(compact: bool, density: Density) -> Self {
        let card_gap = if density == Density::Compact {
            12.0
        } else {
            16.0
        };
        if compact {
            Self {
                compact,
                title_size: 36.0,
                title_format: None,
                group_size: 22.0,
                group_format: None,
                title_gap: 18.0,
                section_gap: 18.0,
                card_gap,
            }
        } else {
            Self {
                compact,
                title_size: 20.0,
                title_format: Some(TextFormat {
                    weight: 600.0,
                    line_height: Some(28.0 / 20.0),
                    platform_even_leading: true,
                    ..TextFormat::default()
                }),
                group_size: 14.0,
                group_format: Some(TextFormat {
                    weight: 600.0,
                    line_height: Some(20.0 / 14.0),
                    platform_even_leading: true,
                    ..TextFormat::default()
                }),
                title_gap: 8.0,
                section_gap: 24.0,
                card_gap,
            }
        }
    }
}

struct PreferencesParts {
    title: View,
    appearance_title: View,
    accessibility_title: View,
    workspace_title: View,
    density_options: View,
    input: View,
    appearance: View,
    text_scale: View,
    dark: bool,
    reduce_motion: bool,
}

impl PreferencesParts {
    fn new(
        settings: &Settings,
        style: &PreferencesStyle,
        appearance: View,
        text_scale: View,
    ) -> Self {
        let controls = if style.compact {
            Layout {
                direction: Direction::Grid,
                columns: 2,
                gap: 8.0,
                ..Layout::default()
            }
        } else {
            Layout {
                direction: Direction::Row,
                gap: 8.0,
                ..Layout::default()
            }
        };
        let density_options = Density::CHOICES.map(|(value, label)| {
            let button_style = if settings.theme.density == value {
                ButtonStyle::Filled
            } else {
                ButtonStyle::Outlined
            };
            button(
                format!("density.{}", label.to_ascii_lowercase()),
                label,
                button_style,
            )
            .with_layout(Layout {
                grow: 1.0,
                ..Layout::default()
            })
        });
        Self {
            title: styled_text(
                "prefs.title",
                "Preferences",
                style.title_size,
                ColorRole::OnSurface,
                true,
                style.title_format.as_ref(),
            ),
            appearance_title: styled_text(
                "prefs.appearance.title",
                "Appearance",
                style.group_size,
                ColorRole::OnSurface,
                true,
                style.group_format.as_ref(),
            ),
            accessibility_title: styled_text(
                "prefs.accessibility.title",
                "Accessibility",
                style.group_size,
                ColorRole::OnSurface,
                true,
                style.group_format.as_ref(),
            ),
            workspace_title: styled_text(
                "prefs.workspace.title",
                "Workspace",
                style.group_size,
                ColorRole::OnSurface,
                true,
                style.group_format.as_ref(),
            ),
            density_options: View::group("prefs.density.options", density_options)
                .with_layout(controls),
            input: View::new(
                "settings.name",
                Widget::Input {
                    label: "Workspace name".to_owned(),
                    value: settings.name.clone(),
                    hint: "Enter a workspace name".to_owned(),
                    multiline: false,
                },
            ),
            appearance,
            text_scale,
            dark: settings.theme.dark,
            reduce_motion: settings.theme.reduce_motion,
        }
    }
}

fn styled_text(
    key: &str,
    text: &str,
    size: f32,
    color: ColorRole,
    heading: bool,
    format: Option<&TextFormat>,
) -> View {
    let mut view = View::new(
        key,
        Widget::Text {
            text: text.to_owned(),
            size,
            color,
            heading,
        },
    );
    if let Some(format) = format {
        view = view.with_text_format(format.clone());
    }
    view
}

fn preferences_constructors(parts: PreferencesParts, style: &PreferencesStyle) -> View {
    let PreferencesParts {
        title,
        appearance_title,
        accessibility_title,
        workspace_title,
        density_options,
        input,
        appearance,
        text_scale,
        dark,
        reduce_motion,
    } = parts;
    let appearance_card = card("prefs.appearance", style.card_gap).with_children([
        appearance_title,
        AppSwitch::new("Dark theme", dark).labeled_view("settings.dark_mode"),
        appearance,
    ]);
    let accessibility_card = card("prefs.accessibility", style.card_gap).with_children([
        accessibility_title,
        AppSwitch::new("Reduce motion", reduce_motion).labeled_view("settings.reduce_motion"),
        text_scale,
        description("prefs.density.label", "Interface density"),
        density_options,
    ]);
    let workspace_card =
        card("prefs.workspace", style.card_gap).with_children([workspace_title, input]);
    let groups = View::group(
        "prefs.groups",
        [appearance_card, accessibility_card, workspace_card],
    )
    .with_layout(Layout {
        gap: style.section_gap,
        ..Layout::default()
    });
    View::group("prefs.page", [title, groups]).with_layout(Layout {
        gap: style.title_gap,
        ..Layout::default()
    })
}

fn preferences_declarative(parts: PreferencesParts, style: &PreferencesStyle) -> View {
    let PreferencesParts {
        title,
        appearance_title,
        accessibility_title,
        workspace_title,
        density_options,
        input,
        appearance,
        text_scale,
        dark,
        reduce_motion,
    } = parts;
    ui! {
        Column {
            key: "prefs.page",
            gap: style.title_gap,
            title,
            Column {
                key: "prefs.groups",
                gap: style.section_gap,
                card("prefs.appearance", style.card_gap) {
                    appearance_title,
                    AppSwitch {
                        key: "settings.dark_mode",
                        label: "Dark theme",
                        value: dark,
                        labeled: true,
                    },
                    appearance,
                },
                card("prefs.accessibility", style.card_gap) {
                    accessibility_title,
                    AppSwitch {
                        key: "settings.reduce_motion",
                        label: "Reduce motion",
                        value: reduce_motion,
                        labeled: true,
                    },
                    text_scale,
                    Text {
                        key: "prefs.density.label",
                        "Interface density",
                        size: 14.0,
                        color: ColorRole::OnSurfaceVariant,
                    },
                    density_options,
                },
                card("prefs.workspace", style.card_gap) {
                    workspace_title,
                    input,
                },
            },
        }
    }
}

fn preferences_mixed(parts: PreferencesParts, style: &PreferencesStyle) -> View {
    let PreferencesParts {
        title,
        appearance_title,
        accessibility_title,
        workspace_title,
        density_options,
        input,
        appearance,
        text_scale,
        dark,
        reduce_motion,
    } = parts;
    ui! {
        Column {
            key: "prefs.page",
            gap: style.title_gap,
            title,
            Column {
                key: "prefs.groups",
                gap: style.section_gap,
                card("prefs.appearance", style.card_gap) {
                    appearance_title,
                    AppSwitch::new("Dark theme", dark).labeled_view("settings.dark_mode"),
                    appearance,
                },
                card("prefs.accessibility", style.card_gap) {
                    accessibility_title,
                    AppSwitch::new("Reduce motion", reduce_motion).labeled_view("settings.reduce_motion"),
                    text_scale,
                    description("prefs.density.label", "Interface density"),
                    density_options,
                },
                card("prefs.workspace", style.card_gap) {
                    workspace_title,
                    input,
                },
            },
        }
    }
}

/// Builds the Gallery Preferences page from the live settings and host-owned controls.
pub fn settings_page(
    settings: &Settings,
    compact: bool,
    density: Density,
    appearance: View,
    text_scale: View,
    syntax: SettingsSyntax,
) -> View {
    let style = PreferencesStyle::new(compact, density);
    let parts = PreferencesParts::new(settings, &style, appearance, text_scale);
    match syntax {
        SettingsSyntax::Constructors => preferences_constructors(parts, &style),
        SettingsSyntax::Declarative => preferences_declarative(parts, &style),
        SettingsSyntax::Mixed => preferences_mixed(parts, &style),
    }
}

fn components(size: AppConsistentSize) -> View {
    ui! {
        stack("reference.page", 18.0) {
            heading("reference.title", "Component gallery", 36.0),
            card("reference.toast", 10.0) {
                heading("reference.toast.title", "轻量通知", 22.0),
                description("reference.toast.description", "点击通知可查看详情，向右滑动可关闭。"),
                button("reference.toast.bottom", "底部通知", ButtonStyle::Tonal),
                button("reference.toast.top_right", "右上通知", ButtonStyle::Tonal),
                button("reference.toast.top", "上方通知", ButtonStyle::Tonal),
            },
            card("reference.slider", 12.0) {
                heading("reference.slider.title", "Capsule slider", 22.0),
                View::new("reference.capsule", Widget::Slider {
                    label: "Capsule slider".to_owned(), value: 0.58, min: 0.0, max: 1.0, step: 0.1,
                }).with_layout(Layout { height: Some(48.0), ..Layout::default() }),
            },
            card("reference.feedback", 12.0) {
                heading("reference.feedback.title", "Capacity and progress", 22.0),
                View::new("reference.waves", Widget::Progress {
                    label: "Progress".to_owned(), value: 0.62,
                }).with_layout(Layout { height: Some(32.0), ..Layout::default() }),
                View::new("reference.capacity", Widget::Progress {
                    label: "Capacity 68%".to_owned(), value: 0.68,
                }).with_layout(Layout { height: Some(138.0), ..Layout::default() }),
            },
            card("reference.shapes", 10.0) {
                heading("reference.shapes.title", "Signal and attached surfaces", 22.0),
                View::new("reference.signal", Widget::Progress {
                    label: "Signal 58%".to_owned(), value: 0.58,
                }).with_layout(Layout { height: Some(115.0), ..Layout::default() }),
            },
            card("reference.fixed_size", 10.0) {
                size.title("reference.fixed_size.title", "Consistent size", 24.0),
                size.button("reference.fixed_size.button", "Try button", ButtonStyle::Filled,
                    Size::new(96.0, 36.0), 14.0),
                size.view(View::new("reference.fixed_size.region", Widget::Surface {
                    color: ColorRole::SecondaryContainer, radius: size.logical(6.0),
                }), Some(72.0), Some(24.0)),
            },
        }
    }
}

pub(super) fn category_card(tabs: View, selected: &str) -> View {
    card("reference.category_card", 10.0).with_children([
        heading("reference.category_title", "Category navigation", 22.0),
        tabs,
        description(
            "reference.category_selection",
            &format!("Selected {selected}"),
        ),
    ])
}

fn capabilities() -> View {
    ui! {
        stack("capability.page", 18.0) {
            heading("capability.title", "Capabilities", 36.0),
            card("capability.renderer", 12.0) {
                heading("capability.renderer.title", "Rendering", 22.0),
                description("capability.renderer.note", "One scene drives the desktop window and headless PNG. Set renderer and DPI in the CLI."),
            },
            View::new("capability.color-strip", Widget::Group)
                .with_layout(Layout { height: Some(114.0), ..Layout::default() }),
            card("capability.tools", 12.0) {
                heading("capability.tools.title", "Developer tools", 22.0),
                description("capability.tools.note", "Use component search, preview, inspect and dev to discover the public API and observe a running frame."),
                button("capability.help", "Open native WebView help", ButtonStyle::Outlined)
                    .disabled(!cfg!(any(
                        all(any(feature = "webview", feature = "showcase-bundle"), target_os = "windows"),
                        all(feature = "android-webview", target_os = "android")
                    ))),
            },
        }
    }
}

#[track_caller]
fn heading(key: &str, text: &str, size: f32) -> View {
    View::new(
        key,
        Widget::Text {
            text: text.to_owned(),
            size,
            color: ColorRole::OnSurface,
            heading: true,
        },
    )
}

#[track_caller]
fn description(key: &str, text: &str) -> View {
    View::new(
        key,
        Widget::Text {
            text: text.to_owned(),
            size: 14.0,
            color: ColorRole::OnSurfaceVariant,
            heading: false,
        },
    )
}

#[track_caller]
fn button(key: impl Into<String>, label: &str, style: ButtonStyle) -> View {
    View::button(key, label, style)
}

#[track_caller]
fn stack(key: &str, gap: f32) -> View {
    View::new(key, Widget::Group).with_layout(Layout {
        gap,
        ..Layout::default()
    })
}

#[track_caller]
fn card(key: &str, gap: f32) -> View {
    View::new(
        key,
        Widget::Surface {
            color: ColorRole::SurfaceContainer,
            radius: 22.0,
        },
    )
    .with_layout(Layout {
        padding: CARD_PADDING,
        gap,
        ..Layout::default()
    })
}
