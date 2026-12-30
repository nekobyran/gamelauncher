//! The launcher's built-in browser, hosted by FlutterDesign's AppWebPage.
//!
//! Chrome, address editing, history state and navigation remain owned by the
//! shared component. This module only connects the component's explicit host
//! effects and native WebView events to the launcher's Rust services.

mod panel_view;
mod panels;

use panels::{BrowserPanels, Panel};
use rustui::{
    core::Size,
    material::Theme,
    render::{CpuRenderer, Rect},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustui::{
    core::{ColorRole, Command, Layout, View, Widget},
    flutterdesign::web_page::{AppWebPage, AppWebPageController, AppWebPageEffect},
    platform::{
        AppContext, Key, WindowId,
        webview::{Bounds, WebViewEvent},
    },
    web_page_adapter::AppWebPagePlatformAdapter,
};

use crate::resource_catalog_service::{BrowserNavigationResolution, CatalogService, Pending};

pub enum BrowserOutcome {
    Unchanged,
    Changed,
    Close,
}

pub fn is_browsable_url(raw: &str) -> bool {
    url::Url::parse(raw.trim()).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

pub struct BrowserUi {
    page: AppWebPage,
    panels: Box<BrowserPanels>,
    service: CatalogService,
    adapter: Option<AppWebPagePlatformAdapter>,
    pending_navigation: Option<Pending<BrowserNavigationResolution>>,
    background: Vec<Pending<serde_json::Value>>,
    address_focused: bool,
    notice: Option<String>,
    last_history: Option<(String, String)>,
}

impl BrowserUi {
    pub fn new(initial_url: String, service: CatalogService) -> Self {
        let controller = AppWebPageController::new(initial_url);
        let mut page = AppWebPage::new(controller);
        page.show_tabs = false;
        page.can_pop = true;
        page.controller.mount();
        Self {
            page,
            panels: Box::new(BrowserPanels::new(&service)),
            service,
            adapter: None,
            pending_navigation: None,
            background: Vec::new(),
            address_focused: false,
            notice: None,
            last_history: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.pending_navigation.is_some() || !self.background.is_empty() || self.panels.is_busy()
    }

    pub fn address_focused(&self) -> bool {
        self.address_focused
    }

    pub fn take_import(&mut self) -> Option<Option<String>> {
        self.panels.import.take()
    }

    pub fn advance(&mut self, elapsed: Duration, wall: Duration, reduced: bool) -> bool {
        let changed = self.poll();
        self.panels
            .advance(elapsed, wall, reduced, &mut self.page, &self.service)
            || changed
    }

    pub fn view(&mut self, width: f32, height: f32, theme: &Theme, font: &mut CpuRenderer) -> View {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let size = Size::new(width, height);
        let ready = self.active_view().is_some();
        let panels = &mut self.panels;
        panels.reduced = theme.config.reduce_motion;
        self.page.favorites_enabled = panels.bookmark_ready();
        let text = if panels.active == Some(Panel::Storage) {
            None
        } else {
            panels.notice.clone().or_else(|| self.notice.clone())
        };
        let mut page = self.page.view_with_workspace(width, |slot, chrome| {
            let area = Size::new(width, (height - chrome).max(1.0));
            let mut children = vec![slot, panels.status_view(text.as_deref(), width)];
            if let Some(panel) = panels.active {
                children.push(panels.overlay(panel, area, theme, font, ready));
            }
            View::group("browser-workspace", children).with_layout(Layout {
                width: Some(width),
                height: Some(area.height),
                gap: 0.0,
                ..Default::default()
            })
        });
        page.layout.grow = 1.0;
        page.layout.width = Some(width);
        let base = View::new(
            "browser-page",
            Widget::Surface {
                color: ColorRole::Surface,
                radius: 0.0,
            },
        )
        .with_layout(Layout {
            width: Some(width),
            height: Some(height),
            ..Default::default()
        })
        .with_children([page]);
        panels.mount_menu(base, size, theme, font)
    }

    pub fn handle_command(
        &mut self,
        window: WindowId,
        command: Command,
        ctx: &mut AppContext,
    ) -> BrowserOutcome {
        if let Some(outcome) = self.panel_command(&command, window, ctx) {
            return outcome;
        }
        let handled = match self.page.handle_command(&command) {
            Ok(handled) => handled,
            Err(_) => {
                self.notice = Some("无法完成页面操作，请重试".into());
                return BrowserOutcome::Changed;
            }
        };
        if !handled {
            return BrowserOutcome::Unchanged;
        }
        if self.consume_effects(window, ctx) {
            BrowserOutcome::Close
        } else {
            BrowserOutcome::Changed
        }
    }

    /// Resolves typed address-bar input through the shared browser policy:
    /// URLs load directly, bare hosts gain HTTPS, and free text becomes search.
    pub fn submit_address(&mut self) {
        if self.pending_navigation.is_some() {
            return;
        }
        self.panels.dismiss();
        self.panels.notice = None;
        let input = self.page.address().to_string();
        self.notice = None;
        self.pending_navigation = Some(self.service.resolve_browser_input(&input));
    }

    pub fn handle_key(&mut self, key: &Key) -> bool {
        if self.address_focused && matches!(key, Key::Named(name) if name == "Enter") {
            self.submit_address();
            return true;
        }
        false
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let resolved = self.pending_navigation.as_mut().and_then(Pending::try_take);
        if let Some(result) = resolved {
            self.pending_navigation = None;
            changed = true;
            match result {
                Ok(resolution) if resolution.route == "webView" => {
                    self.page.set_address_focused(false);
                    self.address_focused = false;
                    self.page.controller.load_url(resolution.url);
                }
                Ok(resolution) => {
                    self.notice = Some(format!(
                        "地址栏输入被判定为 {}，请在页面里直接点击该链接",
                        resolution.route
                    ));
                }
                Err(error) => {
                    self.notice = Some(format!("无法解析地址：{}", error.message));
                }
            }
        }
        let mut pending = std::mem::take(&mut self.background);
        let mut remaining = Vec::with_capacity(pending.len());
        for mut request in pending.drain(..) {
            match request.try_take() {
                Some(Ok(_)) => changed = true,
                Some(Err(error)) => {
                    self.notice = Some(format!("浏览器记录写入失败：{}", error.message));
                    changed = true;
                }
                None => remaining.push(request),
            }
        }
        self.background = remaining;
        changed
    }

    pub fn handle_web_event(
        &mut self,
        window: WindowId,
        event: &WebViewEvent,
        ctx: &mut AppContext,
    ) -> BrowserOutcome {
        let Some(adapter) = self.adapter.as_mut() else {
            return BrowserOutcome::Unchanged;
        };
        if let WebViewEvent::StorageResult {
            view,
            action,
            result,
        } = event
        {
            return if self.panels.native_result(*view, *action, result) {
                BrowserOutcome::Changed
            } else {
                BrowserOutcome::Unchanged
            };
        }
        if let WebViewEvent::CloseRequested { view } = event {
            let active = self.page.controller.active_state().is_some_and(|tab| {
                let state = tab.borrow();
                state.host_instance().is_some_and(|instance| {
                    adapter.session_for(*view) == Some((state.session_identity(), instance))
                })
            });
            return if active {
                BrowserOutcome::Close
            } else {
                BrowserOutcome::Unchanged
            };
        }
        if !adapter.handle_event(&mut self.page, window, event) {
            return BrowserOutcome::Unchanged;
        }
        match event {
            WebViewEvent::Created { .. } => self.panels.hidden_host = None,
            WebViewEvent::Closed { view } => self.panels.host_closed(*view),
            WebViewEvent::NavigationFinished { .. } | WebViewEvent::TitleChanged { .. } => {
                self.record_visit();
            }
            _ => {}
        }
        // Created can make the host visible before any further pointer event or frame.
        if self.consume_effects(window, ctx) {
            BrowserOutcome::Close
        } else {
            BrowserOutcome::Changed
        }
    }

    pub fn sync_host(
        &mut self,
        window: WindowId,
        snapshot: &rustui::core::Snapshot,
        ctx: &mut AppContext,
    ) -> bool {
        let focused = snapshot
            .nodes
            .iter()
            .any(|node| node.key == AppWebPage::ADDRESS_KEY && node.focused);
        if focused != self.address_focused {
            self.page.set_address_focused(focused);
            self.address_focused = focused;
        }
        if self.panels.sync_link_scroll(snapshot) {
            ctx.request_redraw(window);
        }
        let node = |key: &str| snapshot.nodes.iter().find(|n| n.key == key);
        if let (Some(page), Some(trigger)) = (node("browser-page"), node(AppWebPage::MENU_KEY)) {
            let x = trigger.bounds.x - page.bounds.x;
            let y = trigger.bounds.y - page.bounds.y;
            self.panels.anchor = Rect::new(
                x.into(),
                y.into(),
                (x + trigger.bounds.width).into(),
                (y + trigger.bounds.height).into(),
            );
        }
        if let Some(slot) = snapshot
            .nodes
            .iter()
            .find(|node| node.key == AppWebPage::WEBVIEW_SLOT_KEY)
        {
            let rect = slot.bounds.intersection(slot.clip);
            let bounds = Bounds {
                x: f64::from(rect.x),
                y: f64::from(rect.y),
                width: f64::from(rect.width),
                height: f64::from(rect.height),
            };
            if let Some(adapter) = self.adapter.as_mut() {
                adapter.set_bounds(ctx, bounds);
            } else if rect.width > 0.0 && rect.height > 0.0 {
                self.adapter = Some(AppWebPagePlatformAdapter::new(window, bounds));
            }
        }
        let close = self.consume_effects(window, ctx);
        // Native child windows draw above RustUI. Suspend presentation while a
        // launcher panel is in front, keeping the page and its session alive.
        if let Some(view) = self.active_view() {
            let covered = self.panels.menu.is_visible() || self.panels.active.is_some();
            if covered != (self.panels.hidden_host == Some(view)) {
                ctx.webview_set_visible(window, view, !covered);
                self.panels.hidden_host = covered.then_some(view);
            }
        }
        close
    }

    pub fn dispose(&mut self, window: WindowId, ctx: &mut AppContext) {
        self.page.controller.dispose();
        let service = self.service.clone();
        if let Some(adapter) = self.adapter.as_mut() {
            let effects = adapter.consume_effects(&mut self.page, ctx);
            self.apply_non_host_effects(effects, window, ctx, &service);
        }
    }

    fn consume_effects(&mut self, window: WindowId, ctx: &mut AppContext) -> bool {
        let service = self.service.clone();
        let Some(adapter) = self.adapter.as_mut() else {
            return false;
        };
        let effects = adapter.consume_effects(&mut self.page, ctx);
        self.apply_non_host_effects(effects, window, ctx, &service)
    }

    fn apply_non_host_effects(
        &mut self,
        effects: Vec<AppWebPageEffect>,
        window: WindowId,
        ctx: &mut AppContext,
        service: &CatalogService,
    ) -> bool {
        let mut close = false;
        for effect in effects {
            match effect {
                AppWebPageEffect::ExitPage => close = true,
                AppWebPageEffect::CopyLink(url) => {
                    ctx.write_clipboard_text(window, url);
                }
                AppWebPageEffect::OpenExternal(url) => match open_external_url(&url) {
                    Ok(()) => self.notice = None,
                    Err(error) => self.notice = Some(error),
                },
                AppWebPageEffect::FavoriteChanged { url, is_favorite } => {
                    if is_favorite {
                        let title = self
                            .page
                            .controller
                            .active_state()
                            .map(|state| state.borrow().title().to_string())
                            .unwrap_or_default();
                        self.panels
                            .saving_bookmark(service.browser_bookmark_upsert(&url, &title));
                    } else {
                        self.panels
                            .saving_bookmark(service.browser_bookmark_remove_by_url(&url));
                    }
                }
                AppWebPageEffect::Host { .. } => {
                    self.page.window_error = Some("浏览器会话已失效，请重新打开网页".into());
                }
                AppWebPageEffect::Workspace(_) => {
                    self.page.window_error = Some("该网页操作需要多窗口工作区".into());
                }
            }
        }
        close
    }

    fn record_visit(&mut self) {
        let Some(state) = self.page.controller.active_state() else {
            return;
        };
        let state = state.borrow();
        if state.is_loading()
            || !matches!(
                state.host_status(),
                rustui::flutterdesign::web_page::AppWebHostStatus::Ready
            )
        {
            return;
        }
        let url = state.url().to_string();
        let title = state.title().to_string();
        if !is_browsable_url(&url)
            || self
                .last_history
                .as_ref()
                .is_some_and(|(old_url, old_title)| old_url == &url && old_title == &title)
        {
            return;
        }
        let visited_at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or_default();
        self.background.push(
            self.service
                .browser_history_upsert(&url, &title, visited_at_ms),
        );
        self.last_history = Some((url, title));
    }

    #[cfg(test)]
    pub fn active_url(&self) -> Option<String> {
        self.page
            .controller
            .active_state()
            .map(|state| state.borrow().url().to_string())
    }

    #[cfg(test)]
    pub fn push_address(&mut self, value: &str) {
        let _ = self.page.handle_command(&Command::ChangeText {
            key: AppWebPage::ADDRESS_KEY.into(),
            value: value.into(),
        });
    }
}

impl Drop for BrowserUi {
    fn drop(&mut self) {
        self.page.controller.dispose();
    }
}

#[cfg(target_os = "windows")]
fn open_external_url(url: &str) -> Result<(), String> {
    if !is_browsable_url(url) {
        return Err("外部浏览器只接受 HTTP 或 HTTPS 地址".into());
    }
    std::process::Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法在外部浏览器打开网页：{error}"))
}

#[cfg(target_os = "android")]
fn open_external_url(url: &str) -> Result<(), String> {
    if !is_browsable_url(url) {
        return Err("外部浏览器只接受 HTTP 或 HTTPS 地址".into());
    }
    crate::android_host::open_external_url(url)
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn open_external_url(_url: &str) -> Result<(), String> {
    Err("当前平台尚未接入外部浏览器".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn service() -> CatalogService {
        CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).expect("request JSON");
            match request["method"].as_str().unwrap_or_default() {
                "browser.navigation.resolve" => {
                    let input = request["arguments"]["input"].as_str().unwrap_or_default();
                    let url = if input.contains(' ') {
                        format!("https://www.bing.com/search?q={}", input.replace(' ', "+"))
                    } else if input.starts_with("http") {
                        input.to_string()
                    } else {
                        format!("https://{input}")
                    };
                    json!({
                        "ok": true,
                        "error": null,
                        "result": {
                            "route": "webView",
                            "url": url,
                            "reason": "web_document",
                            "displayHost": "example.test"
                        }
                    })
                    .to_string()
                }
                "browser.bookmark.list" => json!({
                    "ok": true, "result": {"entries": [], "total": 0}
                })
                .to_string(),
                "browser.history.upsert" => json!({
                    "ok": true,
                    "error": null,
                    "result": { "id": "history-1" }
                })
                .to_string(),
                other => panic!("unexpected method {other}"),
            }
        })
    }

    fn contains_key(view: &View, key: &str) -> bool {
        view.key == key || view.children.iter().any(|child| contains_key(child, key))
    }

    #[test]
    fn browser_panels_preserve_the_webview_and_switch_only_the_detail() {
        use rustui::core::UiTree;

        let service = CatalogService::from_fn(|raw| {
            let request: Value = serde_json::from_str(raw).unwrap();
            let result = match request["method"].as_str().unwrap() {
                "browser.history.list" => json!({
                    "total": 1, "entries":[{"id":"visit", "title":"History", "url":"https://example.test/a", "host":"example.test"}]
                }),
                "browser.bookmark.list" => json!({
                    "total": 1, "entries":[{"id":"saved", "title":"Saved", "url":"https://example.test/", "host":"example.test"}]
                }),
                "browser.download.list" => json!({"total": 0, "tasks": []}),
                method => panic!("unexpected browser write or navigation: {method}"),
            };
            json!({"ok":true, "result":result}).to_string()
        });
        let mut ui = BrowserUi::new("https://example.test/".into(), service);
        let mut ctx = AppContext::default();
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let theme = Theme::new(Default::default());
        let reduced = Theme::new(rustui::material::ThemeConfig {
            reduce_motion: true,
            ..Default::default()
        });
        let click = |ui: &mut BrowserUi, ctx: &mut AppContext, key: &str| {
            assert!(matches!(
                ui.handle_command(WindowId(1), Command::Click { key: key.into() }, ctx),
                BrowserOutcome::Changed
            ));
        };
        let settle = |ui: &mut BrowserUi| {
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while ui.is_busy() {
                assert!(std::time::Instant::now() < deadline);
                ui.advance(Duration::from_millis(40), Duration::from_millis(40), false);
                std::thread::yield_now();
            }
        };
        settle(&mut ui);
        assert!(ui.page.controller.is_favorite("https://example.test/"));
        let mut tree = UiTree::default();
        tree.reconcile(ui.view(1280.0, 820.0, &theme, &mut font))
            .unwrap();
        for (index, key) in [
            (0, "browser-open-visit"),
            (1, "browser-remove-saved"),
            (2, "downloads-import"),
            (3, "browser-clear-history"),
        ] {
            click(&mut ui, &mut ctx, AppWebPage::MENU_KEY);
            let menu = ui.view(1280.0, 820.0, &theme, &mut font);
            let pick = format!("browser-actions.menu.0.row.{index}");
            assert!(contains_key(&menu, &pick));
            tree.reconcile(menu).unwrap();
            click(&mut ui, &mut ctx, &pick);
            let start = ui.view(1280.0, 820.0, &theme, &mut font);
            assert!(contains_key(&start, AppWebPage::WEBVIEW_SLOT_KEY));
            tree.reconcile(start).unwrap();
            if index > 0 {
                assert!(ui.panels.detail.is_animating());
                ui.advance(Duration::from_millis(90), Duration::from_millis(90), false);
                let mid = ui.view(1280.0, 820.0, &theme, &mut font);
                assert!(contains_key(&mid, "browser-panel-switch"));
                tree.reconcile(mid).unwrap();
            }
            settle(&mut ui);
            let end = ui.view(1280.0, 820.0, &theme, &mut font);
            assert!(contains_key(&end, key), "missing {key}");
            tree.reconcile(end).unwrap();
        }
        ui.view(320.0, 560.0, &reduced, &mut font);
        click(&mut ui, &mut ctx, AppWebPage::MENU_KEY);
        click(&mut ui, &mut ctx, "browser-actions.menu.0.row.0");
        let compact = ui.view(320.0, 560.0, &reduced, &mut font);
        assert!(!ui.panels.detail.is_animating());
        tree.reconcile(compact).unwrap();
        assert!(matches!(
            ui.handle_command(WindowId(1), Command::Back, &mut ctx),
            BrowserOutcome::Changed
        ));
        assert!(ui.panels.active.is_none());
    }

    #[test]
    fn browser_history_builds_only_the_scrolled_window() {
        use crate::resource_catalog_service::BrowserLinkRow;
        use rustui::core::UiTree;

        let mut ui = BrowserUi::new("https://example.test/".into(), service());
        ui.panels.active = Some(Panel::History);
        ui.panels.history.rows = (0..240)
            .map(|index| BrowserLinkRow {
                id: format!("visit-{index}"),
                title: format!("Page {index}"),
                url: format!("https://example.test/{index}"),
                host: "example.test".into(),
            })
            .collect();
        let theme = Theme::new(rustui::material::ThemeConfig {
            reduce_motion: true,
            ..Default::default()
        });
        let mut font = CpuRenderer::new().with_windows_ui_fonts();
        let mut tree = UiTree::default();
        let view = ui.view(1280.0, 820.0, &theme, &mut font);
        assert!(contains_key(&view, "browser-open-visit-0"));
        assert!(!contains_key(&view, "browser-open-visit-100"));
        tree.reconcile(view).unwrap();
        tree.layout(Size::new(1280.0, 820.0), |_, size, _| Size::new(size, 18.0))
            .unwrap();
        tree.scroll_node(
            "browser-history",
            ui.panels.links_list.row_height as f32 * 100.0,
        )
        .unwrap();
        assert!(ui.panels.sync_link_scroll(&tree.snapshot(1)));
        let scrolled = ui.view(1280.0, 820.0, &theme, &mut font);
        assert!(contains_key(&scrolled, "browser-open-visit-100"));
        assert!(!contains_key(&scrolled, "browser-open-visit-0"));
    }

    #[test]
    fn standalone_browser_uses_shared_page_without_workspace_tabs() {
        let mut ui = BrowserUi::new("https://example.test/".into(), service());
        let view = ui.view(
            1280.0,
            820.0,
            &Theme::new(Default::default()),
            &mut CpuRenderer::new(),
        );
        assert!(contains_key(&view, "web-page"));
        assert!(contains_key(&view, "web-page:content"));
        assert!(!contains_key(&view, "web-page:tabs"));
        assert!(!contains_key(&view, "web-page:new-tab"));
        assert!(!ui.page.show_tabs);
        assert!(ui.page.can_pop);
    }

    #[test]
    fn typed_address_is_resolved_by_shared_browser_policy() {
        let mut ui = BrowserUi::new("https://example.test/".into(), service());
        ui.push_address("search words");
        ui.submit_address();
        for _ in 0..2000 {
            if ui.poll() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(
            ui.active_url().as_deref(),
            Some("https://www.bing.com/search?q=search+words")
        );
    }

    #[test]
    fn only_http_documents_open_in_the_embedded_browser() {
        assert!(is_browsable_url("https://example.test/path"));
        assert!(is_browsable_url("http://127.0.0.1:8080/"));
        assert!(!is_browsable_url("javascript:alert(1)"));
        assert!(!is_browsable_url("file:///C:/secret.txt"));
        assert!(!is_browsable_url("not a url"));
    }
}
