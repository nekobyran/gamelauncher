//! Connect an `AppWebPage` to native `ui-platform` child WebViews.
//!
//! Keep one adapter for one page controller and one platform window. Call
//! `consume_effects` after page actions and again after accepted native events.
//! Returned effects remain the application's responsibility. The adapter does
//! not enable the optional script or message bridge.

use std::collections::HashMap;

use ui_flutterdesign::{
    web_page::{
        AppWebPage, AppWebPageEffect, AppWebViewHostCommand, AppWebViewHostEvent,
        AppWebViewInstance,
    },
    workspace::AppSessionIdentity,
};
use ui_platform::{
    AppContext, WindowId,
    webview::{Bounds, WebViewEvent, WebViewId, WebViewOptions},
};

#[derive(Clone)]
struct Binding {
    session: AppSessionIdentity,
    instance: AppWebViewInstance,
}

/// Maps one page's stable session generations to native WebView instances.
pub struct AppWebPagePlatformAdapter {
    window: WindowId,
    bounds: Bounds,
    bindings: HashMap<WebViewId, Binding>,
}

impl AppWebPagePlatformAdapter {
    pub fn new(window: WindowId, bounds: Bounds) -> Self {
        Self {
            window,
            bounds,
            bindings: HashMap::new(),
        }
    }

    /// Execute host effects and return all other effects, including a Host
    /// effect whose session generation is not bound. No effect is discarded.
    pub fn consume_effects(
        &mut self,
        page: &mut AppWebPage,
        context: &mut AppContext,
    ) -> Vec<AppWebPageEffect> {
        self.consume_with_sink(page, context)
    }

    fn consume_with_sink(
        &mut self,
        page: &mut AppWebPage,
        sink: &mut impl WebViewSink,
    ) -> Vec<AppWebPageEffect> {
        let mut remaining = Vec::new();
        for effect in page.controller.take_effects() {
            match effect {
                AppWebPageEffect::Host {
                    session,
                    instance,
                    command,
                } => {
                    if !self.execute(sink, &session, instance, &command) {
                        remaining.push(AppWebPageEffect::Host {
                            session,
                            instance,
                            command,
                        });
                    }
                }
                other => remaining.push(other),
            }
        }
        remaining
    }

    fn execute(
        &mut self,
        sink: &mut impl WebViewSink,
        session: &AppSessionIdentity,
        instance: AppWebViewInstance,
        command: &AppWebViewHostCommand,
    ) -> bool {
        if let AppWebViewHostCommand::Create { url, .. } = command {
            if self.view_for(session, instance).is_some() {
                return false;
            }
            let view = sink.create(
                self.window,
                WebViewOptions {
                    url: url.clone(),
                    bounds: self.bounds,
                    bridge: None,
                },
            );
            self.bindings.insert(
                view,
                Binding {
                    session: session.clone(),
                    instance,
                },
            );
            // The selected tab can change while the native child is creating.
            // Created causes the controller to emit its current visibility.
            sink.command(self.window, view, HostOperation::Visible(false));
            return true;
        }
        let Some(view) = self.view_for(session, instance) else {
            return false;
        };
        let operation = match command {
            AppWebViewHostCommand::Navigate { url } => HostOperation::Navigate(url.clone()),
            AppWebViewHostCommand::GoBack => HostOperation::Back,
            AppWebViewHostCommand::GoForward => HostOperation::Forward,
            AppWebViewHostCommand::Reload => HostOperation::Reload,
            AppWebViewHostCommand::SetVisible(visible) => HostOperation::Visible(*visible),
            AppWebViewHostCommand::Close => {
                self.bindings.remove(&view);
                HostOperation::Close
            }
            AppWebViewHostCommand::Create { .. } => unreachable!(),
        };
        sink.command(self.window, view, operation);
        true
    }

    /// Forward only a native event belonging to this adapter. `false` leaves
    /// the original event with the caller, including close requests, bridge
    /// messages, stale generations and events from another window.
    pub fn handle_event(
        &mut self,
        page: &mut AppWebPage,
        window: WindowId,
        event: &WebViewEvent,
    ) -> bool {
        if window != self.window {
            return false;
        }
        let (view, translated, remove) = match event {
            WebViewEvent::Created { view } => (*view, AppWebViewHostEvent::Created, false),
            WebViewEvent::NavigationStarted { view, url } => (
                *view,
                AppWebViewHostEvent::LoadStarted { url: url.clone() },
                false,
            ),
            WebViewEvent::NavigationFinished { view, url } => (
                *view,
                AppWebViewHostEvent::LoadFinished {
                    url: (!url.is_empty()).then(|| url.clone()),
                },
                false,
            ),
            WebViewEvent::TitleChanged { view, title } => (
                *view,
                AppWebViewHostEvent::TitleChanged(title.clone()),
                false,
            ),
            WebViewEvent::Progress { view, percent } => (
                *view,
                AppWebViewHostEvent::Progress(f32::from(*percent) / 100.0),
                false,
            ),
            WebViewEvent::HistoryChanged {
                view,
                can_go_back,
                can_go_forward,
            } => (
                *view,
                AppWebViewHostEvent::History {
                    can_go_back: *can_go_back,
                    can_go_forward: *can_go_forward,
                },
                false,
            ),
            WebViewEvent::NavigationBlocked { view, url } => (
                *view,
                AppWebViewHostEvent::NavigationBlocked { url: url.clone() },
                false,
            ),
            WebViewEvent::Closed { view } => (*view, AppWebViewHostEvent::Closed, true),
            WebViewEvent::Error {
                view,
                operation,
                message,
            } => {
                let error = format!("{operation}: {message}");
                if *operation == "create" {
                    (*view, AppWebViewHostEvent::Unavailable(error), true)
                } else {
                    (*view, AppWebViewHostEvent::Error(error), false)
                }
            }
            WebViewEvent::Message { .. }
            | WebViewEvent::StorageResult { .. }
            | WebViewEvent::CloseRequested { .. } => return false,
        };
        let Some(binding) = self.bindings.get(&view).cloned() else {
            return false;
        };
        let accepted = page.host_event(&binding.session, binding.instance, translated);
        if remove {
            self.bindings.remove(&view);
        }
        accepted
    }

    /// Set the content slot in logical pixels for every retained native view.
    pub fn set_bounds(&mut self, context: &mut AppContext, bounds: Bounds) {
        self.set_bounds_with_sink(context, bounds);
    }

    fn set_bounds_with_sink(&mut self, sink: &mut impl WebViewSink, bounds: Bounds) {
        if self.bounds == bounds {
            return;
        }
        self.bounds = bounds;
        for view in self.bindings.keys().copied() {
            sink.command(self.window, view, HostOperation::Bounds(bounds));
        }
    }

    pub fn view_for(
        &self,
        session: &AppSessionIdentity,
        instance: AppWebViewInstance,
    ) -> Option<WebViewId> {
        self.bindings.iter().find_map(|(view, binding)| {
            (&binding.session == session && binding.instance == instance).then_some(*view)
        })
    }

    /// Resolve a platform view for close-request and other host-owned events.
    pub fn session_for(
        &self,
        view: WebViewId,
    ) -> Option<(&AppSessionIdentity, AppWebViewInstance)> {
        self.bindings
            .get(&view)
            .map(|binding| (&binding.session, binding.instance))
    }
}

#[derive(Debug, PartialEq)]
enum HostOperation {
    Navigate(String),
    Back,
    Forward,
    Reload,
    Visible(bool),
    Bounds(Bounds),
    Close,
}

trait WebViewSink {
    fn create(&mut self, window: WindowId, options: WebViewOptions) -> WebViewId;
    fn command(&mut self, window: WindowId, view: WebViewId, operation: HostOperation);
}

impl WebViewSink for AppContext {
    fn create(&mut self, window: WindowId, options: WebViewOptions) -> WebViewId {
        self.create_webview(window, options)
    }

    fn command(&mut self, window: WindowId, view: WebViewId, operation: HostOperation) {
        match operation {
            HostOperation::Navigate(url) => self.webview_navigate(window, view, url),
            HostOperation::Back => self.webview_back(window, view),
            HostOperation::Forward => self.webview_forward(window, view),
            HostOperation::Reload => self.webview_reload(window, view),
            HostOperation::Visible(visible) => self.webview_set_visible(window, view, visible),
            HostOperation::Bounds(bounds) => self.webview_set_bounds(window, view, bounds),
            HostOperation::Close => self.close_webview(window, view),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_flutterdesign::web_page::{AppWebHostStatus, AppWebPageController};
    use ui_platform::{AppContext, PRIMARY_WINDOW};

    #[derive(Debug, PartialEq)]
    enum Recorded {
        Create(WindowId, WebViewId, WebViewOptions),
        Command(WindowId, WebViewId, HostOperation),
    }

    #[derive(Default)]
    struct RecordingSink {
        next_id: u64,
        commands: Vec<Recorded>,
    }

    impl WebViewSink for RecordingSink {
        fn create(&mut self, window: WindowId, options: WebViewOptions) -> WebViewId {
            self.next_id += 1;
            let view = WebViewId(self.next_id);
            self.commands.push(Recorded::Create(window, view, options));
            view
        }

        fn command(&mut self, window: WindowId, view: WebViewId, operation: HostOperation) {
            self.commands
                .push(Recorded::Command(window, view, operation));
        }
    }

    #[test]
    fn two_tabs_keep_native_instances_and_ignore_stale_events() {
        let bounds = Bounds {
            x: 4.0,
            y: 52.0,
            width: 320.0,
            height: 400.0,
        };
        let mut page = AppWebPage::new(AppWebPageController::new("https://example.org"));
        let mut adapter = AppWebPagePlatformAdapter::new(PRIMARY_WINDOW, bounds);
        let mut sink = RecordingSink::default();
        let tab_a = page.controller.active_tab().unwrap().identity.clone();
        let state_a = page.controller.active_state().unwrap();
        let session_a = state_a.borrow().session_identity().clone();
        page.controller.mount();
        let instance_a = state_a.borrow().host_instance().unwrap();
        assert!(adapter.consume_with_sink(&mut page, &mut sink).is_empty());
        let view_a = adapter.view_for(&session_a, instance_a).unwrap();
        assert_eq!(
            sink.commands,
            vec![
                Recorded::Create(
                    PRIMARY_WINDOW,
                    view_a,
                    WebViewOptions {
                        url: "https://example.org".into(),
                        bounds,
                        bridge: None,
                    }
                ),
                Recorded::Command(PRIMARY_WINDOW, view_a, HostOperation::Visible(false)),
            ]
        );

        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::Created { view: view_a }
        ));
        sink.commands.clear();
        assert!(adapter.consume_with_sink(&mut page, &mut sink).is_empty());
        assert_eq!(
            sink.commands,
            vec![Recorded::Command(
                PRIMARY_WINDOW,
                view_a,
                HostOperation::Visible(true)
            )]
        );
        let tab_b = page
            .controller
            .open_new_tab(Some("https://example.net".into()), None, true)
            .unwrap();
        let state_b = page
            .controller
            .tabs()
            .into_iter()
            .find(|tab| tab.identity == tab_b)
            .unwrap()
            .source
            .clone();
        let session_b = state_b.borrow().session_identity().clone();
        let instance_b = state_b.borrow().host_instance().unwrap();
        sink.commands.clear();
        assert!(adapter.consume_with_sink(&mut page, &mut sink).is_empty());
        let view_b = adapter.view_for(&session_b, instance_b).unwrap();
        assert_ne!(view_a, view_b);
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_a,
            HostOperation::Visible(false)
        )));
        assert!(sink.commands.contains(&Recorded::Create(
            PRIMARY_WINDOW,
            view_b,
            WebViewOptions {
                url: "https://example.net".into(),
                bounds,
                bridge: None,
            }
        )));
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_b,
            HostOperation::Visible(false)
        )));
        assert!(page.controller.select_tab(&tab_a));
        sink.commands.clear();
        adapter.consume_with_sink(&mut page, &mut sink);
        assert_eq!(
            sink.commands,
            vec![Recorded::Command(
                PRIMARY_WINDOW,
                view_a,
                HostOperation::Visible(true),
            )]
        );
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::Created { view: view_b }
        ));
        sink.commands.clear();
        adapter.consume_with_sink(&mut page, &mut sink);
        assert_eq!(
            sink.commands,
            vec![Recorded::Command(
                PRIMARY_WINDOW,
                view_b,
                HostOperation::Visible(false)
            )]
        );
        assert!(page.controller.select_tab(&tab_b));
        sink.commands.clear();
        adapter.consume_with_sink(&mut page, &mut sink);
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_a,
            HostOperation::Visible(false)
        )));
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_b,
            HostOperation::Visible(true)
        )));

        assert!(page.controller.load_url("https://example.net/docs"));
        sink.commands.clear();
        adapter.consume_with_sink(&mut page, &mut sink);
        assert_eq!(
            sink.commands,
            vec![Recorded::Command(
                PRIMARY_WINDOW,
                view_b,
                HostOperation::Navigate("https://example.net/docs".into())
            )]
        );
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::NavigationStarted {
                view: view_b,
                url: "https://example.net/docs".into(),
            }
        ));
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::HistoryChanged {
                view: view_b,
                can_go_back: true,
                can_go_forward: false,
            }
        ));
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::TitleChanged {
                view: view_b,
                title: "Documentation".into(),
            }
        ));
        assert_eq!(state_b.borrow().title(), "Documentation");
        assert!(state_b.borrow().can_go_back());
        assert!(state_b.borrow().is_loading());
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::Progress {
                view: view_b,
                percent: 45
            }
        ));
        assert_eq!(state_b.borrow().progress(), 0.45);
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::NavigationFinished {
                view: view_b,
                url: "https://example.net/docs".into(),
            }
        ));
        assert!(!state_b.borrow().is_loading());
        assert!(page.controller.go_back());
        assert!(page.controller.reload());
        sink.commands.clear();
        adapter.consume_with_sink(&mut page, &mut sink);
        assert_eq!(
            sink.commands,
            vec![
                Recorded::Command(PRIMARY_WINDOW, view_b, HostOperation::Back),
                Recorded::Command(PRIMARY_WINDOW, view_b, HostOperation::Reload),
            ]
        );
        assert!(!adapter.handle_event(
            &mut page,
            WindowId(99),
            &WebViewEvent::TitleChanged {
                view: view_b,
                title: "Wrong window".into(),
            }
        ));
        assert!(!adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::CloseRequested { view: view_b }
        ));

        assert!(page.controller.select_tab(&tab_a));
        sink.commands.clear();
        adapter.consume_with_sink(&mut page, &mut sink);
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_a,
            HostOperation::Visible(true)
        )));
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_b,
            HostOperation::Visible(false)
        )));
        assert_eq!(adapter.view_for(&session_a, instance_a), Some(view_a));
        assert_eq!(adapter.view_for(&session_b, instance_b), Some(view_b));
        let next_bounds = Bounds {
            x: 6.0,
            y: 60.0,
            width: 300.0,
            height: 350.0,
        };
        sink.commands.clear();
        adapter.set_bounds_with_sink(&mut sink, next_bounds);
        assert_eq!(sink.commands.len(), 2);
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_a,
            HostOperation::Bounds(next_bounds)
        )));
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_b,
            HostOperation::Bounds(next_bounds)
        )));

        page.controller.request_close_tab(&tab_b).unwrap();
        sink.commands.clear();
        let unhandled = adapter.consume_with_sink(&mut page, &mut sink);
        assert!(
            unhandled
                .iter()
                .all(|effect| !matches!(effect, AppWebPageEffect::Host { .. }))
        );
        assert!(sink.commands.contains(&Recorded::Command(
            PRIMARY_WINDOW,
            view_b,
            HostOperation::Close
        )));
        assert_eq!(adapter.view_for(&session_b, instance_b), None);
        assert!(!adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::TitleChanged {
                view: view_b,
                title: "Stale".into(),
            }
        ));
        assert_eq!(state_a.borrow().host_status(), &AppWebHostStatus::Ready);

        let tab_c = page
            .controller
            .open_new_tab(Some("https://example.com".into()), None, false)
            .unwrap();
        let state_c = page
            .controller
            .tabs()
            .into_iter()
            .find(|tab| tab.identity == tab_c)
            .unwrap()
            .source
            .clone();
        let session_c = state_c.borrow().session_identity().clone();
        let old_instance = state_c.borrow().host_instance().unwrap();
        adapter.consume_with_sink(&mut page, &mut sink);
        let old_view = adapter.view_for(&session_c, old_instance).unwrap();
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::Error {
                view: old_view,
                operation: "create",
                message: "unavailable".into(),
            }
        ));
        assert!(matches!(
            state_c.borrow().host_status(),
            AppWebHostStatus::Unavailable(_)
        ));
        assert_eq!(adapter.view_for(&session_c, old_instance), None);
        assert!(page.controller.mount_tab(&tab_c));
        let new_instance = state_c.borrow().host_instance().unwrap();
        assert_ne!(new_instance, old_instance);
        adapter.consume_with_sink(&mut page, &mut sink);
        let new_view = adapter.view_for(&session_c, new_instance).unwrap();
        assert_ne!(new_view, old_view);
        assert!(!adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::Created { view: old_view }
        ));
        assert!(adapter.handle_event(
            &mut page,
            PRIMARY_WINDOW,
            &WebViewEvent::Created { view: new_view }
        ));
        assert_eq!(state_c.borrow().host_status(), &AppWebHostStatus::Ready);

        let mut page = AppWebPage::default();
        let mut context = AppContext::default();
        let mut adapter = AppWebPagePlatformAdapter::new(PRIMARY_WINDOW, bounds);
        let state = page.controller.active_state().unwrap();
        let session = state.borrow().session_identity().clone();
        page.controller.mount();
        let instance = state.borrow().host_instance().unwrap();
        assert!(adapter.consume_effects(&mut page, &mut context).is_empty());
        assert!(adapter.view_for(&session, instance).is_some());
    }
}
