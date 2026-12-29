//! FlutterDesign 1.5.10+4054 standard page and settings composition contracts.
//! Header behavior is independently implemented against the active FlutterDesign
//! checkout's `app_page_header`, `app_master_detail_pane_header`, and
//! `app_auto_page_back_button` public contracts.

use ui_core::{
    AbsolutePosition, ColorRole, Command, Direction, Layout, MaterialIcon, PopOutcome, Router,
    TextFormat, TextOverflow, View, Widget, model::HitTargetStyle,
};

pub const SETTINGS_ACTION_BREAKPOINT_DP: f32 = 720.0;

/// Values supplied by the host for one header's current presentation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppHeaderEnvironment {
    pub desktop: bool,
    pub safe_left: f32,
    pub safe_top: f32,
    pub safe_right: f32,
    /// Finite height offered by an enclosing viewport. A scrolling column supplies None.
    pub max_height: Option<f32>,
    /// True when the current route implies dismissal, including local history.
    pub route_can_dismiss: bool,
    pub rtl: bool,
}

impl Default for AppHeaderEnvironment {
    fn default() -> Self {
        Self {
            desktop: true,
            safe_left: 0.0,
            safe_top: 0.0,
            safe_right: 0.0,
            max_height: None,
            route_can_dismiss: false,
            rtl: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppPaneHeaderOptions {
    pub environment: AppHeaderEnvironment,
    pub automatically_imply_leading: bool,
    pub safe_area_left: bool,
    pub safe_area_top: bool,
    pub safe_area_right: bool,
}

impl Default for AppPaneHeaderOptions {
    fn default() -> Self {
        Self {
            environment: AppHeaderEnvironment::default(),
            automatically_imply_leading: false,
            safe_area_left: true,
            safe_area_top: true,
            safe_area_right: true,
        }
    }
}

#[derive(Clone)]
pub struct AppPageHeader {
    pub title: String,
    pub subtitle: Option<String>,
    pub leading: Option<View>,
    pub actions: Vec<View>,
    pub automatically_imply_leading: bool,
}

impl AppPageHeader {
    /// Keep the safe area outside the scroll viewport. The page background
    /// still extends behind the caption. An inner header then takes zero inset.
    pub fn below_safe_top(key: &str, mut body: View, inset: f32) -> View {
        if inset <= 0.0 {
            return body;
        }
        body.layout.grow = 1.0;
        View::group(
            key,
            [
                header_spacer(&format!("{key}.safe-top"), None, Some(inset)),
                body.with_hard_clip_rect(),
            ],
        )
        .with_layout(Layout {
            grow: 1.0,
            ..Layout::default()
        })
    }

    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            leading: None,
            actions: Vec::new(),
            automatically_imply_leading: true,
        }
    }

    pub fn view(&self, key: &str, desktop: bool, safe_top: f32, can_pop: bool) -> View {
        self.view_with_options(
            key,
            AppHeaderEnvironment {
                desktop,
                safe_top,
                route_can_dismiss: can_pop,
                ..AppHeaderEnvironment::default()
            },
        )
    }

    /// For a live window material the host can set the returned mobile surface's
    /// alpha to the current window-fill opacity via `View::with_surface_alpha`.
    pub fn view_with_options(&self, key: &str, environment: AppHeaderEnvironment) -> View {
        let leading = self.leading.clone().or_else(|| {
            (self.automatically_imply_leading && environment.route_can_dismiss).then(|| {
                let size = if environment.desktop { 32.0 } else { 48.0 };
                AppAutoPageBackButton.view_for_route(
                    &format!("{key}.back"),
                    size,
                    true,
                    "返回",
                    environment.rtl,
                )
            })
        });
        header_view(
            key,
            &self.title,
            self.subtitle.as_deref(),
            leading,
            &self.actions,
            environment,
            environment.desktop,
        )
    }

    /// Derive automatic-leading visibility from the current router state.
    pub fn view_for_router<R>(
        &self,
        key: &str,
        mut environment: AppHeaderEnvironment,
        router: &Router<R>,
    ) -> View {
        environment.route_can_dismiss = router.implies_app_bar_dismissal();
        self.view_with_options(key, environment)
    }
}

pub struct AppAutoPageBackButton;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppPageBackOutcome<R> {
    Override,
    Navigation(PopOutcome<R>),
}

impl AppAutoPageBackButton {
    pub fn view(&self, key: &str, size: f32) -> View {
        self.view_for_route(key, size, true, "返回", false)
    }

    /// The caller may handle the resulting click instead of its usual route pop.
    pub fn view_for_route(
        &self,
        key: &str,
        size: f32,
        route_can_dismiss: bool,
        tooltip: &str,
        rtl: bool,
    ) -> View {
        if !route_can_dismiss {
            return View::group(key, []);
        }
        let icon_size = size.min(24.0);
        let icon = View::new(
            format!("{key}.icon"),
            Widget::Icon {
                icon: MaterialIcon::ArrowBackRounded,
                size: icon_size,
                color: ColorRole::OnSurfaceVariant,
            },
        )
        .with_layout(Layout {
            absolute: Some(AbsolutePosition {
                left: (size - icon_size) / 2.0,
                top: (size - icon_size) / 2.0,
            }),
            rtl,
            ..Layout::default()
        })
        .with_semantics_excluded();
        View::new(
            key,
            Widget::HitTarget {
                label: tooltip.to_owned(),
            },
        )
        .with_layout(Layout {
            width: Some(size),
            height: Some(size),
            ..Layout::default()
        })
        .with_hit_target_style(HitTargetStyle::new(
            ColorRole::OnSurface,
            size / 2.0,
            0.08,
            0.10,
            0.10,
        ))
        .with_children([icon])
    }

    pub fn requests_back(&self, key: &str, action: &Command, can_pop: bool) -> bool {
        can_pop && matches!(action, Command::Click { key: id } if key == id)
    }

    /// Use route and local-history state to decide whether the button exists.
    pub fn view_for_router<R>(
        &self,
        key: &str,
        size: f32,
        router: &Router<R>,
        tooltip: &str,
        rtl: bool,
    ) -> View {
        self.view_for_route(key, size, router.implies_app_bar_dismissal(), tooltip, rtl)
    }

    /// A caller-supplied action takes precedence over the router's maybe-pop.
    pub fn dispatch_for_router<R>(
        &self,
        key: &str,
        action: &Command,
        router: &mut Router<R>,
        on_pressed: Option<&mut dyn FnMut(&mut Router<R>)>,
    ) -> Option<AppPageBackOutcome<R>> {
        if !self.requests_back(key, action, router.implies_app_bar_dismissal()) {
            return None;
        }
        Some(if let Some(callback) = on_pressed {
            callback(router);
            AppPageBackOutcome::Override
        } else {
            AppPageBackOutcome::Navigation(router.maybe_pop())
        })
    }
}

#[derive(Clone)]
pub struct AppMasterDetailPaneHeader {
    pub title: String,
    pub subtitle: Option<String>,
    pub leading: Option<View>,
    pub actions: Vec<View>,
}

impl AppMasterDetailPaneHeader {
    pub fn view(&self, key: &str, safe_top: f32) -> View {
        self.view_with_options(
            key,
            AppPaneHeaderOptions {
                environment: AppHeaderEnvironment {
                    safe_top,
                    ..AppHeaderEnvironment::default()
                },
                ..AppPaneHeaderOptions::default()
            },
        )
    }

    pub fn view_with_options(&self, key: &str, options: AppPaneHeaderOptions) -> View {
        let mut environment = options.environment;
        if !options.safe_area_left {
            environment.safe_left = 0.0;
        }
        if !options.safe_area_top {
            environment.safe_top = 0.0;
        }
        if !options.safe_area_right {
            environment.safe_right = 0.0;
        }
        let leading = self.leading.clone().or_else(|| {
            (options.automatically_imply_leading && environment.route_can_dismiss).then(|| {
                let size = if environment.desktop { 32.0 } else { 48.0 };
                AppAutoPageBackButton.view_for_route(
                    &format!("{key}.back"),
                    size,
                    true,
                    "返回",
                    environment.rtl,
                )
            })
        });
        header_view(
            key,
            &self.title,
            self.subtitle.as_deref(),
            leading,
            &self.actions,
            environment,
            true,
        )
    }

    pub fn view_for_router<R>(
        &self,
        key: &str,
        mut options: AppPaneHeaderOptions,
        router: &Router<R>,
    ) -> View {
        options.environment.route_can_dismiss = router.implies_app_bar_dismissal();
        self.view_with_options(key, options)
    }
}

fn header_view(
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    leading: Option<View>,
    actions: &[View],
    environment: AppHeaderEnvironment,
    pane: bool,
) -> View {
    let desktop = environment.desktop;
    let (title_size, title_line, subtitle_size, subtitle_line, subtitle_gap) = if pane {
        if desktop {
            let (size, line) = crate::theme::AppDesktopDensity::TITLE_LARGE;
            let (caption, caption_line) = crate::theme::AppDesktopDensity::SUPPORTING;
            (size, line, caption, caption_line, 2.0)
        } else {
            (22.0, 28.0, 12.0, 16.0, 2.0)
        }
    } else {
        (28.0, 36.0, 14.0, 20.0, 4.0)
    };
    let overflow = if pane {
        TextOverflow::Ellipsis
    } else {
        TextOverflow::Wrap
    };
    let title = heading(&format!("{key}.title"), title, title_size)
        .with_layout(Layout {
            rtl: environment.rtl,
            ..Layout::default()
        })
        .with_text_format(TextFormat {
            weight: if pane { 600.0 } else { 700.0 },
            line_height: Some(title_line / title_size),
            overflow,
            rtl: Some(environment.rtl),
            // Material 3 headlineMedium and titleLarge use even leading
            // for the mobile dense text theme as well as desktop.
            platform_even_leading: true,
            ..TextFormat::default()
        });
    let mut labels = vec![title];
    if let Some(subtitle) = subtitle {
        labels.push(
            View::new(
                format!("{key}.subtitle"),
                Widget::Text {
                    text: subtitle.to_owned(),
                    size: subtitle_size,
                    color: ColorRole::OnSurfaceVariant,
                    heading: false,
                },
            )
            .with_layout(Layout {
                rtl: environment.rtl,
                ..Layout::default()
            })
            .with_text_format(TextFormat {
                letter_spacing: if desktop {
                    0.0
                } else if pane {
                    0.4
                } else {
                    0.25
                },
                platform_even_leading: true,
                line_height: Some(subtitle_line / subtitle_size),
                overflow,
                rtl: Some(environment.rtl),
                ..TextFormat::default()
            }),
        );
    }
    let (left, top, right, bottom, min_height) = if pane {
        (
            8.0,
            if desktop { 4.0 } else { 8.0 },
            8.0,
            if desktop { 4.0 } else { 8.0 },
            if desktop {
                if subtitle.is_some() { 56.0 } else { 40.0 }
            } else if subtitle.is_some() {
                84.0
            } else {
                72.0
            },
        )
    } else {
        (24.0, 16.0, 16.0, 18.0, 0.0)
    };
    // Flutter's page title column fills finite vertical constraints. A pane
    // always uses MainAxisSize.min, even when hosted in a full-height route.
    let height = if pane {
        None
    } else {
        environment
            .max_height
            .map(|limit| (limit - environment.safe_top.max(0.0) - top - bottom).max(0.0))
    };
    let labels = View::group(format!("{key}.labels"), labels).with_layout(Layout {
        height,
        grow: 1.0,
        gap: subtitle_gap,
        ..Layout::default()
    });
    let mut children = Vec::new();
    if pane || leading.is_some() {
        let size = if desktop { 32.0 } else { 48.0 };
        let slot = leading.map(|mut view| {
            view.layout.width = Some(size);
            view.layout.height = Some(size);
            view
        });
        children.push(
            View::group(format!("{key}.leading-slot"), slot).with_layout(Layout {
                width: Some(size),
                height: Some(size),
                ..Layout::default()
            }),
        );
        children.push(header_spacer(
            &format!("{key}.leading-gap"),
            Some(if pane { 4.0 } else { 12.0 }),
            None,
        ));
    }
    children.push(labels);
    children.extend(actions.iter().cloned());
    let row = View::group(format!("{key}.row"), children).with_layout(Layout {
        direction: Direction::Row,
        rtl: environment.rtl,
        grow: 1.0,
        ..Layout::default()
    });
    let horizontal = View::group(
        format!("{key}.horizontal"),
        [
            header_spacer(&format!("{key}.padding-left"), Some(left), None),
            row,
            header_spacer(&format!("{key}.padding-right"), Some(right), None),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        grow: 1.0,
        ..Layout::default()
    });
    let content = View::group(
        format!("{key}.content"),
        [
            header_spacer(&format!("{key}.padding-top"), None, Some(top)),
            horizontal,
            header_spacer(&format!("{key}.padding-bottom"), None, Some(bottom)),
        ],
    )
    .with_layout(Layout {
        min_height,
        grow: 1.0,
        ..Layout::default()
    });
    let inset_row = View::group(
        format!("{key}.safe-sides"),
        [
            header_spacer(
                &format!("{key}.safe-left"),
                Some(environment.safe_left.max(0.0)),
                None,
            ),
            content,
            header_spacer(
                &format!("{key}.safe-right"),
                Some(environment.safe_right.max(0.0)),
                None,
            ),
        ],
    )
    .with_layout(Layout {
        direction: Direction::Row,
        ..Layout::default()
    });
    let top_inset = header_spacer(
        &format!("{key}.inset"),
        None,
        Some(environment.safe_top.max(0.0)),
    );
    View::new(
        key,
        if pane {
            Widget::Group
        } else {
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            }
        },
    )
    .with_children([top_inset, inset_row])
}

fn header_spacer(key: &str, width: Option<f32>, height: Option<f32>) -> View {
    View::group(key, [])
        .with_layout(Layout {
            width,
            height,
            ..Layout::default()
        })
        .with_semantics_excluded()
}

mod navigation;
pub use navigation::{AppBackgroundSettings, AppNavigationPreferences, AppNavigationSettings};
mod nexus;
pub use nexus::AppNexusSettingsPage;
mod page;
mod selection;
pub use page::*;
pub use selection::*;

fn heading(key: &str, text: &str, size: f32) -> View {
    View::new(
        key,
        Widget::Text {
            text: text.to_owned(),
            size,
            heading: true,
            color: ColorRole::OnSurface,
        },
    )
}

#[cfg(test)]
mod header_contract_tests {
    use super::*;
    use ui_core::{
        Input, KeyInput, Phase, Role, Size, Snapshot, TextOverflow, UiTree, model::ButtonStyle,
    };

    fn layout(header: View) -> (UiTree, Snapshot) {
        let mut tree = UiTree::default();
        tree.reconcile(View::group("root", [header])).unwrap();
        tree.layout(Size::new(400.0, 400.0), |_, size, _| {
            let height = match size as u32 {
                28 => 36.0,
                22 => 28.0,
                18 => 24.0,
                14 => 20.0,
                12 => 16.0,
                _ => size,
            };
            Size::new(80.0, height)
        })
        .unwrap();
        let snapshot = tree.snapshot(1);
        (tree, snapshot)
    }

    fn node<'a>(snapshot: &'a Snapshot, key: &str) -> &'a ui_core::NodeSnapshot {
        snapshot.nodes.iter().find(|node| node.key == key).unwrap()
    }

    #[test]
    fn page_header_and_pane_follow_route_geometry_and_semantics() {
        let page = AppPageHeader::new("标题");
        let (_, root) = layout(page.view("page", false, 24.0, false));
        assert!(!root.nodes.iter().any(|node| node.key == "page.back"));
        assert!(matches!(
            node(&root, "page").widget,
            Widget::Surface {
                color: ColorRole::Surface,
                ..
            }
        ));
        assert_eq!(node(&root, "page.title").bounds.x, 24.0);
        assert_eq!(node(&root, "page.title").bounds.y, 40.0);
        assert_eq!(node(&root, "page").bounds.height, 94.0);
        let title_format = node(&root, "page.title").text_format.unwrap();
        assert_eq!(title_format.weight, 700.0);
        assert_eq!(title_format.line_height, Some(36.0 / 28.0));

        let (mut tree, pushed) = layout(page.view("page", false, 24.0, true));
        let back = node(&pushed, "page.back");
        assert_eq!(back.role, Role::Button);
        assert_eq!(back.widget.label(), Some("返回"));
        assert_eq!(back.bounds.width, 48.0);
        assert_eq!(back.bounds.height, 48.0);
        assert_eq!(node(&pushed, "page.title").bounds.x, 84.0);
        let x = back.bounds.x + 24.0;
        let y = back.bounds.y + 24.0;
        assert_eq!(
            tree.input(Input::PointerButton {
                x,
                y,
                phase: Phase::Down
            }),
            None
        );
        let click = tree
            .input(Input::PointerButton {
                x,
                y,
                phase: Phase::Up,
            })
            .unwrap();
        assert!(AppAutoPageBackButton.requests_back("page.back", &click, true));
        assert!(!AppAutoPageBackButton.requests_back("page.back", &click, false));
        tree.focus("page.back").unwrap();
        assert_eq!(
            tree.input(Input::Key {
                key: KeyInput::Enter,
                shift: false,
                shortcut: false
            }),
            Some(click)
        );

        let custom = AppPageHeader {
            leading: Some(View::button("custom-leading", "菜单", ButtonStyle::Text)),
            ..page.clone()
        };
        let (_, custom_snapshot) = layout(custom.view("custom", false, 0.0, true));
        assert!(
            !custom_snapshot
                .nodes
                .iter()
                .any(|node| node.key == "custom.back")
        );
        assert_eq!(node(&custom_snapshot, "custom-leading").bounds.width, 48.0);

        let page_with_content = AppPageHeader {
            subtitle: Some("说明".into()),
            actions: vec![View::group("action", []).with_layout(Layout {
                width: Some(32.0),
                height: Some(32.0),
                ..Layout::default()
            })],
            automatically_imply_leading: false,
            ..page.clone()
        };
        let (_, content) = layout(page_with_content.view_with_options(
            "content",
            AppHeaderEnvironment {
                desktop: false,
                safe_left: 6.0,
                safe_top: 24.0,
                safe_right: 10.0,
                max_height: None,
                route_can_dismiss: true,
                rtl: false,
            },
        ));
        assert!(!content.nodes.iter().any(|node| node.key == "content.back"));
        assert_eq!(node(&content, "content.title").bounds.x, 30.0);
        assert_eq!(node(&content, "action").bounds.right(), 374.0);
        assert_eq!(node(&content, "content.subtitle").bounds.y, 80.0);

        let pane = AppMasterDetailPaneHeader {
            title: "标题".into(),
            subtitle: None,
            leading: None,
            actions: Vec::new(),
        };
        let (_, desktop) = layout(pane.view("pane", 24.0));
        assert_eq!(node(&desktop, "pane.title").bounds.x, 44.0);
        // Desktop heading uses a 28 dp line inside the 32 dp leading row.
        // Four dp top padding plus two dp centering places its bounds at 34.
        assert_eq!(node(&desktop, "pane.title").bounds.y, 34.0);
        assert_eq!(node(&desktop, "pane").bounds.height, 64.0);
        let desktop_format = node(&desktop, "pane.title").text_format.unwrap();
        assert_eq!(desktop_format.weight, 600.0);
        assert_eq!(desktop_format.overflow, TextOverflow::Ellipsis);

        let options = AppPaneHeaderOptions {
            environment: AppHeaderEnvironment {
                desktop: false,
                safe_left: 6.0,
                safe_top: 24.0,
                safe_right: 10.0,
                max_height: None,
                route_can_dismiss: true,
                rtl: false,
            },
            automatically_imply_leading: true,
            safe_area_left: true,
            safe_area_top: true,
            safe_area_right: false,
        };
        let (_, compact) = layout(pane.view_with_options("pane", options));
        assert_eq!(node(&compact, "pane.title").bounds.x, 66.0);
        assert_eq!(node(&compact, "pane.title").bounds.y, 46.0);
        assert_eq!(node(&compact, "pane").bounds.height, 96.0);
        assert_eq!(node(&compact, "pane.back").bounds.x, 14.0);

        let (_, unavailable) = layout(pane.view_with_options(
            "pane",
            AppPaneHeaderOptions {
                environment: AppHeaderEnvironment {
                    route_can_dismiss: false,
                    ..options.environment
                },
                ..options
            },
        ));
        assert!(!unavailable.nodes.iter().any(|node| node.key == "pane.back"));
        assert_eq!(node(&unavailable, "pane.title").bounds.x, 66.0);

        let (_, rtl) = layout(pane.view_with_options(
            "pane",
            AppPaneHeaderOptions {
                environment: AppHeaderEnvironment {
                    rtl: true,
                    ..options.environment
                },
                safe_area_top: false,
                ..options
            },
        ));
        assert_eq!(node(&rtl, "pane.back").bounds.x, 344.0);
        assert_eq!(node(&rtl, "pane").bounds.height, 72.0);

        let with_subtitle = AppMasterDetailPaneHeader {
            subtitle: Some("完整副标题".into()),
            ..pane
        };
        let (_, desktop_subtitle) = layout(with_subtitle.view("pane", 24.0));
        assert_eq!(node(&desktop_subtitle, "pane").bounds.height, 80.0);
        assert_eq!(
            node(&desktop_subtitle, "pane.subtitle").widget.label(),
            Some("完整副标题")
        );
        assert_eq!(
            node(&desktop_subtitle, "pane.subtitle")
                .text_format
                .unwrap()
                .overflow,
            TextOverflow::Ellipsis
        );

        let (_, hidden) =
            layout(AppAutoPageBackButton.view_for_route("back", 48.0, false, "返回上级", false));
        assert!(!hidden.nodes.iter().any(|node| node.role == Role::Button));
        let (_, overridden) =
            layout(AppAutoPageBackButton.view_for_route("back", 48.0, true, "返回上级", true));
        assert_eq!(node(&overridden, "back").widget.label(), Some("返回上级"));
        assert!(node(&overridden, "back.icon").semantics_excluded);
    }
}
