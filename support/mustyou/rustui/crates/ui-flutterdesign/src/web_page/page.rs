use ui_core::{
    AbsolutePosition, ColorRole, Command, CornerRadii, Direction, Layout, MaterialIcon, TextFormat,
    TextOverflow, View, Widget,
    model::{ButtonStyle, HitTargetStyle},
};

use crate::workspace::{
    AppWorkspaceFailure, AppWorkspaceTabBar, AppWorkspaceTabIdentity,
    AppWorkspaceWindowConstraints, AppWorkspaceWindowSize, WorkspaceProtocolError,
    WorkspaceResponse,
};

use super::{
    AppWebHostStatus, AppWebPageController, AppWebPageSnapshot, AppWebViewHostEvent,
    AppWebViewInstance, normalize_web_address,
};
use crate::workspace::AppSessionIdentity;

/// Native browser slot for the currently selected tab. The host executes
/// controller effects and attaches the platform view to `{key}:content`.
/// Constructing a slot does not start networking or create a second session.
#[derive(Clone)]
pub struct AppWebView {
    tab: Option<super::AppWebTabHandle>,
}

impl AppWebView {
    pub fn new(controller: &AppWebPageController) -> Self {
        Self {
            tab: controller.active_state(),
        }
    }

    pub fn instance(&self) -> Option<AppWebViewInstance> {
        self.tab
            .as_ref()
            .and_then(|tab| tab.borrow().host_instance())
    }

    /// A stale retry must not navigate the newly selected tab.
    pub fn retry(&self, controller: &mut AppWebPageController) -> bool {
        let Some(tab) = &self.tab else { return false };
        if !controller
            .active_state()
            .is_some_and(|active| std::rc::Rc::ptr_eq(&active, tab))
        {
            return false;
        }
        let identity = tab.borrow().tab_identity().clone();
        controller.reload() || controller.mount_tab(&identity)
    }

    pub fn view(&self, key: &str) -> View {
        let state = self.tab.as_ref().map(|tab| tab.borrow());
        Self::from_state(key, state.as_deref())
    }

    fn from_state(key: &str, current: Option<&super::AppWebTabState>) -> View {
        let mut content = Vec::new();
        if let Some(state) = current {
            if let Some(error) = state.error_message() {
                content.push(View::text(format!("{key}:load-error"), error, 14.0));
                let retry = matches!(state.host_status(), AppWebHostStatus::Unavailable(_));
                content.push(
                    View::button(format!("{key}:error-reload"), "重新加载", ButtonStyle::Text)
                        .disabled(!state.is_available() && !retry),
                );
            } else if matches!(state.host_status(), AppWebHostStatus::Unavailable(_)) {
                content.push(View::text(
                    format!("{key}:unavailable"),
                    "当前平台无法显示网页",
                    14.0,
                ));
            }
        } else {
            content.push(View::text(format!("{key}:empty"), "无打开的标签页", 16.0));
        }
        View::new(
            format!("{key}:content"),
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            grow: 1.0,
            min_height: 80.0,
            gap: 8.0,
            ..Layout::default()
        })
        .with_children(content)
    }
}

/// Responsive page around a session controller. The WebView is hosted in the
/// `WEBVIEW_SLOT_KEY` bounds; the adapter owns the native child or browser iframe.
pub struct AppWebPage {
    pub controller: AppWebPageController,
    /// Exposes the shared tab bar for hosts that support its custom painting,
    /// scrolling and drag gestures. The View also provides accessible actions.
    pub tab_bar: AppWorkspaceTabBar,
    /// Shows the workspace tab strip. Flutter's `AppWebPage(showTabs: false)`
    /// uses the same page chrome for a standalone launcher browser.
    pub show_tabs: bool,
    /// The owner can suspend toggles while shared favorites are being loaded or saved.
    pub favorites_enabled: bool,
    address: String,
    address_focused: bool,
    address_tab: Option<AppWorkspaceTabIdentity>,
    menu_open: bool,
    pub can_pop: bool,
    pub allow_tear_off: bool,
    pub window_error: Option<String>,
}

impl Default for AppWebPage {
    fn default() -> Self {
        Self::new(AppWebPageController::default())
    }
}

impl AppWebPage {
    pub(crate) const DESKTOP_BREAKPOINT: f32 = 600.0;
    pub(crate) const COMPACT_BUTTON_WIDTH: f32 = 48.0;
    pub const ADDRESS_KEY: &'static str = "web-page:address";
    pub const WEBVIEW_SLOT_KEY: &'static str = "web-page:content";
    pub const BACK_KEY: &'static str = "web-page:back";
    pub const FORWARD_KEY: &'static str = "web-page:forward";
    pub const HOME_KEY: &'static str = "web-page:home";
    pub const RELOAD_KEY: &'static str = "web-page:reload";
    pub const FAVORITE_KEY: &'static str = "web-page:favorite";
    pub const MENU_KEY: &'static str = "web-page:menu";

    pub fn new(controller: AppWebPageController) -> Self {
        let mut page = Self {
            controller,
            tab_bar: AppWorkspaceTabBar::default(),
            show_tabs: true,
            favorites_enabled: true,
            address: String::new(),
            address_focused: false,
            address_tab: None,
            menu_open: false,
            can_pop: false,
            allow_tear_off: false,
            window_error: None,
        };
        page.sync_address();
        page
    }

    pub fn from_snapshot(snapshot: AppWebPageSnapshot) -> Self {
        Self::new(AppWebPageController::from_snapshot(snapshot))
    }

    pub fn address(&self) -> &str {
        &self.address
    }
    pub fn address_focused(&self) -> bool {
        self.address_focused
    }

    /// Call on focus transitions. Updates from the WebView do not overwrite a
    /// focused draft; changing tab or blurring restores the current URL.
    pub fn set_address_focused(&mut self, focused: bool) {
        self.sync_address();
        self.address_focused = focused;
        if !focused {
            self.sync_address();
        }
    }

    pub fn set_address(&mut self, address: impl Into<String>) {
        self.address = address.into();
    }

    pub fn submit_address(&mut self) -> bool {
        let Some(url) = normalize_web_address(&self.address) else {
            return false;
        };
        let loaded = self.controller.load_url(url);
        self.address_focused = false;
        self.sync_address();
        loaded
    }

    pub fn host_event(
        &mut self,
        session: &AppSessionIdentity,
        instance: AppWebViewInstance,
        event: AppWebViewHostEvent,
    ) -> bool {
        let accepted = self.controller.host_event(session, instance, event);
        self.sync_address();
        accepted
    }

    pub fn workspace_response(
        &mut self,
        response: WorkspaceResponse,
    ) -> Result<(), WorkspaceProtocolError> {
        self.controller.workspace_response(response)?;
        if self.controller.take_workspace_failure().is_some() {
            self.window_error = Some("无法完成窗口操作，请重试。".into());
        }
        self.sync_address();
        Ok(())
    }

    fn sync_address(&mut self) {
        let current = self.controller.active_tab().map(|tab| tab.identity.clone());
        if self.address_tab != current {
            self.address_tab = current;
            self.address_focused = false;
        }
        if !self.address_focused {
            self.address = self
                .controller
                .active_state()
                .map(|state| state.borrow().url.clone())
                .unwrap_or_default();
        }
    }

    /// Produces a working UiTree. Hosts can replace the basic wrapped tab
    /// actions with `tab_bar`'s custom layout/paint and drag interaction.
    pub fn view(&mut self, width: f32) -> View {
        self.view_with_workspace(width, |slot, _| slot)
    }

    /// Keep the shared toolbar and URL entry when hosting a custom browser workspace.
    pub fn view_with_workspace(&mut self, width: f32, workspace: impl FnOnce(View, f32) -> View) -> View {
        self.sync_address();
        self.tab_bar.allow_tear_off = self.allow_tear_off;
        for tab in self.controller.tabs() {
            let title = tab.source.borrow().title.clone();
            self.tab_bar
                .set_title_override(tab.identity.clone(), (!title.is_empty()).then_some(title));
        }
        let desktop = width >= Self::DESKTOP_BREAKPOINT;
        let state = self
            .controller
            .active_state()
            .map(|value| value.borrow().clone());
        let current = state.as_ref();
        let ready = current.is_some_and(|state| state.is_available());
        let can_back = current.is_some_and(|state| state.can_go_back && ready);
        let can_forward = current.is_some_and(|state| state.can_go_forward && ready);
        let favorite = current.is_some_and(|state| self.controller.is_favorite(&state.url));
        let title = current
            .map(|state| state.title.as_str())
            .filter(|title| !title.is_empty())
            .unwrap_or("新标签页");
        let button = |key: &str, label: &str, disabled: bool| {
            View::button(key, label, ButtonStyle::Text).disabled(disabled)
        };
        let compact_button = |key: &str, label: &str, icon, disabled: bool| {
            let target = if desktop {
                32.0
            } else {
                Self::COMPACT_BUTTON_WIDTH
            };
            let tint = if disabled {
                ColorRole::Disabled
            } else if favorite && key == Self::FAVORITE_KEY {
                ColorRole::Primary
            } else {
                ColorRole::OnSurfaceVariant
            };
            View::new(
                key,
                Widget::HitTarget {
                    label: label.into(),
                },
            )
            .with_layout(Layout {
                width: Some(target),
                height: Some(target),
                padding: (target - 20.0) / 2.0,
                ..Layout::default()
            })
            .with_hit_target_style(HitTargetStyle::new(
                ColorRole::OnSurface,
                target / 2.0,
                0.08,
                0.10,
                0.10,
            ))
            .disabled(disabled)
            .with_children([View::new(
                format!("{key}:icon"),
                Widget::Icon {
                    icon,
                    size: 20.0,
                    color: tint,
                },
            )
            .with_semantics_excluded()])
        };
        let back = || {
            compact_button(
                Self::BACK_KEY,
                "后退",
                MaterialIcon::ArrowBack,
                !can_back && !self.can_pop,
            )
        };
        let forward = || {
            compact_button(
                Self::FORWARD_KEY,
                "前进",
                MaterialIcon::ArrowForward,
                !can_forward,
            )
        };
        let home = || {
            compact_button(
                Self::HOME_KEY,
                "主页",
                MaterialIcon::HomeOutlined,
                current.is_none(),
            )
        };
        let reload = || compact_button(Self::RELOAD_KEY, "刷新", MaterialIcon::Refresh, !ready);
        let favorite_button = || {
            compact_button(
                Self::FAVORITE_KEY,
                "收藏",
                if favorite {
                    MaterialIcon::Star
                } else {
                    MaterialIcon::StarOutline
                },
                current.is_none() || !self.favorites_enabled,
            )
        };
        let more = || compact_button(Self::MENU_KEY, "更多", MaterialIcon::MoreVert, false);
        let address = || {
            let radius = if desktop { 19.0 } else { 20.0 };
            View::new(
                Self::ADDRESS_KEY,
                Widget::Input {
                    label: String::new(),
                    value: self.address.clone(),
                    hint: "输入网址".into(),
                    multiline: false,
                },
            )
            .with_input_prefix_icon(if desktop {
                MaterialIcon::Public
            } else {
                MaterialIcon::Search
            })
            .with_text_format(TextFormat {
                font_size: Some(14.0),
                line_height: Some(20.0 / 14.0),
                platform_even_leading: true,
                ..TextFormat::default()
            })
            .with_filled_input(CornerRadii {
                top_left: radius,
                top_right: radius,
                bottom_left: radius,
                bottom_right: radius,
            })
            .disabled(current.is_none())
            .with_layout(Layout {
                width: (!desktop).then_some((width - 24.0).max(1.0)),
                height: Some(if desktop { 32.0 } else { 48.0 }),
                absolute: (!desktop).then_some(AbsolutePosition {
                    left: 12.0,
                    top: 6.0,
                }),
                grow: if desktop { 1.0 } else { 0.0 },
                ..Layout::default()
            })
        };
        let title_view = |available: f32| {
            View::text("web-page:title", title, 14.0)
                .with_text_format(TextFormat {
                    weight: 600.0,
                    line_height: Some(20.0 / 14.0),
                    overflow: TextOverflow::Ellipsis,
                    platform_even_leading: true,
                    ..TextFormat::default()
                })
                .with_layout(Layout {
                    width: Some(available.max(1.0)),
                    height: Some(20.0),
                    ..Layout::default()
                })
        };
        let favicon = || {
            View::new(
                "web-page:favicon",
                Widget::Icon {
                    icon: MaterialIcon::Public,
                    size: 16.0,
                    color: ColorRole::OnSurfaceVariant,
                },
            )
            .with_layout(Layout {
                width: Some(16.0),
                height: Some(16.0),
                ..Layout::default()
            })
            .with_semantics_excluded()
        };
        let spacer = |key: &str, extent: f32| {
            View::group(format!("web-page:gap-{key}"), [])
                .with_layout(Layout {
                    width: Some(extent.max(0.0)),
                    ..Layout::default()
                })
                .with_semantics_excluded()
        };
        let toolbar = |key: &str, height: f32, padding: f32, children: Vec<View>| {
            View::new(
                key,
                Widget::Surface {
                    color: ColorRole::SurfaceContainerLow,
                    radius: 0.0,
                },
            )
            .with_layout(Layout {
                direction: Direction::Row,
                width: Some(width),
                height: Some(height),
                gap: 0.0,
                padding,
                ..Layout::default()
            })
            .with_children(children)
        };
        let row = |key: &str, children: Vec<View>| {
            View::group(key, children).with_layout(Layout {
                direction: Direction::Row,
                gap: 4.0,
                ..Layout::default()
            })
        };
        let mut children = Vec::new();
        if desktop && self.show_tabs {
            let tabs = self
                .tab_bar
                .semantics(self.controller.workspace())
                .into_iter()
                .map(|tab| {
                    let identity = tab.identity.0;
                    let mut actions = vec![
                        View::button(
                            format!("web-page:select:{identity}"),
                            tab.label,
                            if tab.selected {
                                ButtonStyle::Tonal
                            } else {
                                ButtonStyle::Text
                            },
                        )
                        .with_layout(Layout {
                            grow: 1.0,
                            ..Layout::default()
                        }),
                        button(&format!("web-page:close:{identity}"), "关闭标签", false),
                    ];
                    if tab.can_tear_off {
                        actions.push(button(
                            &format!("web-page:detach:{identity}"),
                            "独立窗口",
                            false,
                        ));
                    }
                    row(&format!("web-page:tab:{identity}"), actions)
                })
                .collect::<Vec<_>>();
            let columns =
                ((width / if self.allow_tear_off { 340.0 } else { 240.0 }).floor() as u16).max(1);
            children.push(View::group("web-page:tabs", tabs).with_layout(Layout {
                direction: Direction::Grid,
                columns,
                gap: 4.0,
                ..Layout::default()
            }));
            children.push(button("web-page:new-tab", "新建标签", false));
        }
        if desktop {
            children.push(toolbar(
                "web-page:desktop-nav",
                40.0,
                4.0,
                vec![
                    spacer("left", 4.0),
                    back(),
                    forward(),
                    home(),
                    reload(),
                    spacer("pre-address", 8.0),
                    address(),
                    spacer("post-address", 8.0),
                    favorite_button(),
                    more(),
                    spacer("right", 4.0),
                ],
            ));
        } else if width < 380.0 {
            children.push(toolbar(
                "web-page:mobile-title",
                56.0,
                4.0,
                vec![
                    spacer("left", 4.0),
                    favicon(),
                    spacer("title", 8.0),
                    title_view(width - 16.0 - 24.0 - 96.0),
                    favorite_button(),
                    more(),
                    spacer("right", 4.0),
                ],
            ));
            let space = ((width - 16.0 - 4.0 * Self::COMPACT_BUTTON_WIDTH) / 4.0).max(0.0);
            children.push(toolbar(
                "web-page:mobile-controls",
                52.0,
                2.0,
                vec![
                    spacer("start", 6.0 + space / 2.0),
                    back(),
                    spacer("back", space),
                    forward(),
                    spacer("forward", space),
                    home(),
                    spacer("home", space),
                    reload(),
                ],
            ));
        } else {
            children.push(toolbar(
                "web-page:mobile-nav",
                52.0,
                2.0,
                vec![
                    spacer("left", 2.0),
                    back(),
                    forward(),
                    home(),
                    reload(),
                    spacer("before-icon", 4.0),
                    favicon(),
                    spacer("title", 6.0),
                    title_view(width - 8.0 - 26.0 - 6.0 * Self::COMPACT_BUTTON_WIDTH),
                    favorite_button(),
                    more(),
                    spacer("right", 2.0),
                ],
            ));
        }
        if let Some(message) = &self.window_error {
            children.push(row(
                "web-page:window-error-row",
                vec![
                    View::text("web-page:window-error", message, 14.0).with_layout(Layout {
                        grow: 1.0,
                        ..Layout::default()
                    }),
                    button("web-page:dismiss-window-error", "关闭提示", false),
                ],
            ));
        }
        if self.menu_open {
            let mut menu_items = Vec::new();
            if self.show_tabs {
                menu_items.push(button("web-page:new-tab-menu", "新建标签", false));
            }
            menu_items.push(button("web-page:copy", "复制链接", current.is_none()));
            menu_items.push(button(
                "web-page:external",
                "在浏览器中打开",
                current.is_none(),
            ));
            if self.show_tabs {
                menu_items.push(button(
                    "web-page:close-active",
                    "关闭当前标签",
                    current.is_none(),
                ));
            }
            menu_items.push(button("web-page:exit", "退出页面", !self.can_pop));
            children.push(
                View::new(
                    "web-page:menu-items",
                    Widget::Surface {
                        color: ColorRole::SurfaceContainerHigh,
                        radius: 8.0,
                    },
                )
                .with_layout(Layout {
                    gap: 2.0,
                    padding: 4.0,
                    ..Layout::default()
                })
                .with_children(menu_items),
            );
        }
        if let Some(state) = current.filter(|state| state.is_loading) {
            children.push(
                View::new(
                    "web-page:progress",
                    Widget::ProgressBar {
                        label: "网页加载进度".into(),
                        value: (state.progress > 0.0).then_some(state.progress),
                        track: ColorRole::SurfaceContainerHighest,
                        thickness: 2.0,
                    },
                )
                .with_layout(Layout {
                    height: Some(2.0),
                    ..Layout::default()
                }),
            );
        } else {
            children.push(
                View::group("web-page:progress-space", [])
                    .with_layout(Layout {
                        height: Some(2.0),
                        ..Layout::default()
                    })
                    .with_semantics_excluded(),
            );
        }
        let bottom = if desktop { 0.0 } else { 60.0 };
        let chrome = children.iter().filter_map(|view| view.layout.height).sum::<f32>() + bottom;
        children.push(workspace(AppWebView::from_state("web-page", current), chrome));
        if !desktop {
            children.push(toolbar("web-page:bottom", bottom, 0.0, vec![address()]));
        }
        View::group("web-page", children).with_layout(Layout {
            gap: 0.0,
            ..Layout::default()
        })
    }

    /// Returns true when a command belongs to this page. Enter in the address
    /// field must call `submit_address` because UiTree single-line Input does
    /// not currently emit a separate submit command.
    pub fn handle_command(&mut self, command: &Command) -> Result<bool, AppWorkspaceFailure> {
        if let Command::ChangeText { key, value } = command {
            if key == Self::ADDRESS_KEY {
                self.address = value.clone();
                return Ok(true);
            }
        }
        if matches!(command, Command::Back) {
            if !self.controller.go_back() && self.can_pop {
                self.controller.exit_page();
            }
            return Ok(true);
        }
        let Command::Click { key } = command else {
            return Ok(false);
        };
        match key.as_str() {
            Self::BACK_KEY => {
                if !self.controller.go_back() && self.can_pop {
                    self.controller.exit_page();
                }
            }
            Self::FORWARD_KEY => {
                self.controller.go_forward();
            }
            Self::HOME_KEY => {
                self.controller.go_home();
            }
            Self::RELOAD_KEY => {
                self.controller.reload();
            }
            "web-page:error-reload" => {
                AppWebView::new(&self.controller).retry(&mut self.controller);
            }
            Self::FAVORITE_KEY if self.favorites_enabled => {
                self.controller.toggle_favorite();
            }
            Self::MENU_KEY => self.menu_open = !self.menu_open,
            "web-page:dismiss-window-error" => self.window_error = None,
            "web-page:new-tab" | "web-page:new-tab-menu" if self.show_tabs => {
                self.controller.open_new_tab(None, None, true)?;
                self.menu_open = false;
            }
            "web-page:copy" => {
                self.controller.copy_link();
                self.menu_open = false;
            }
            "web-page:external" => {
                self.controller.open_external();
                self.menu_open = false;
            }
            "web-page:exit" if self.can_pop => {
                self.controller.exit_page();
                self.menu_open = false;
            }
            "web-page:close-active" if self.show_tabs => {
                if let Some(identity) = self.controller.active_tab().map(|tab| tab.identity.clone())
                {
                    self.controller.request_close_tab(&identity)?;
                }
                self.menu_open = false;
            }
            _ if key.starts_with("web-page:select:") => {
                self.controller
                    .select_tab(&AppWorkspaceTabIdentity(key[16..].to_owned()));
            }
            _ if key.starts_with("web-page:close:") => {
                self.controller
                    .request_close_tab(&AppWorkspaceTabIdentity(key[15..].to_owned()))?;
            }
            _ if key.starts_with("web-page:detach:") && self.allow_tear_off => {
                self.window_error = None;
                if let Err(error) = self.controller.detach_tab_to_window(
                    &AppWorkspaceTabIdentity(key[16..].to_owned()),
                    AppWorkspaceWindowSize::default(),
                    AppWorkspaceWindowConstraints::default(),
                ) {
                    self.window_error = Some("无法打开独立窗口，请重试。".into());
                    return Err(error);
                }
            }
            _ => return Ok(false),
        }
        self.sync_address();
        Ok(true)
    }
}
