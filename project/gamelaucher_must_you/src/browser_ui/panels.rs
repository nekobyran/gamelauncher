//! State and commands for the browser's adaptive menu and detail workspace.
use super::*;
use crate::{
    download_manager_ui::{DownloadManagerUi, DownloadsOutcome},
    game_launcher_layout::{ContentSwitcher, DESKTOP_LAYOUT},
    resource_catalog_service::BrowserLinkRow,
};
use rustui::{
    core::MaterialIcon,
    flutterdesign::{
        action_menu::{
            AppActionMenuEntry, AppActionMenuEvent, AppActionMenuItem, AppAdaptiveActionMenu,
            AppMenuPlatform, AppMenuTrigger,
        },
        motion::{AppMotionController, AppMotionCurve, AppMotionSpec},
    },
    platform::webview::{StorageAction, WebViewId},
    render::Rect,
};
use std::time::Duration;

pub(super) const MENU: &str = "browser-actions";
pub(super) const CLOSE: &str = "browser-close-panel";
pub(super) const SCRIM: &str = "browser-dismiss-panel";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    History,
    Favorites,
    Downloads,
    Storage,
}

impl Panel {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::History => "历史",
            Self::Favorites => "收藏夹",
            Self::Downloads => "下载",
            Self::Storage => "缓存与登录",
        }
    }
}

#[derive(Default)]
pub(super) struct Links {
    pub rows: Vec<BrowserLinkRow>,
    pub loading: Option<Pending<Vec<BrowserLinkRow>>>,
    pub error: Option<String>,
}

impl Links {
    fn poll(&mut self) -> bool {
        let Some(result) = self.loading.as_mut().and_then(Pending::try_take) else {
            return false;
        };
        self.loading = None;
        match result {
            Ok(rows) => {
                self.rows = rows;
                self.error = None;
            }
            Err(error) => self.error = Some(error.message),
        }
        true
    }
}

#[derive(Copy, Clone)]
pub(super) enum Clear {
    Engine(StorageAction),
    SharedHistory,
    Session,
}

impl Clear {
    pub(super) fn available(self) -> bool {
        match self {
            Self::Engine(StorageAction::Cookies) => cfg!(any(windows, target_os = "android")),
            Self::Engine(_) => cfg!(target_os = "android"),
            _ => true,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Engine(StorageAction::Cookies) => "清除 Cookie 与登录状态",
            Self::Engine(StorageAction::SessionCookies) => "只清除会话 Cookie",
            Self::Engine(StorageAction::Cache) => "清除网页缓存",
            Self::Engine(StorageAction::History) => "清除引擎浏览历史",
            Self::SharedHistory => "清除共享浏览历史",
            Self::Session => "清除原生登录信息",
        }
    }
}

pub(super) const STORAGE_ROWS: [(&str, MaterialIcon, Clear); 6] = [
    (
        "browser-clear-cache",
        MaterialIcon::CleaningServicesOutlined,
        Clear::Engine(StorageAction::Cache),
    ),
    (
        "browser-clear-cookies",
        MaterialIcon::Logout,
        Clear::Engine(StorageAction::Cookies),
    ),
    (
        "browser-clear-session-cookies",
        MaterialIcon::TimerOffOutlined,
        Clear::Engine(StorageAction::SessionCookies),
    ),
    (
        "browser-clear-engine-history",
        MaterialIcon::RestoreOutlined,
        Clear::Engine(StorageAction::History),
    ),
    (
        "browser-clear-history",
        MaterialIcon::DeleteSweepOutlined,
        Clear::SharedHistory,
    ),
    (
        "browser-clear-session",
        MaterialIcon::KeyOffOutlined,
        Clear::Session,
    ),
];

pub(super) struct BrowserPanels {
    pub menu: AppAdaptiveActionMenu,
    pub anchor: Rect,
    pub active: Option<Panel>,
    pub open: AppMotionController,
    pub detail: ContentSwitcher,
    pub status: ContentSwitcher,
    pub history: Links,
    pub links_list: rustui::flutterdesign::data_ext::AppDataList,
    pub link_scroll: f64,
    links_changed: bool,
    pub favorites: Links,
    pub downloads: DownloadManagerUi,
    pub notice: Option<String>,
    pub reduced: bool,
    pub hidden_host: Option<WebViewId>,
    pub import: Option<Option<String>>,
    bookmark_write: Option<Pending<serde_json::Value>>,
    clearing: Option<(Clear, Pending<serde_json::Value>)>,
    native_clear: Option<(WebViewId, StorageAction)>,
}

impl BrowserPanels {
    pub(super) fn new(service: &CatalogService) -> Self {
        let platform = if DESKTOP_LAYOUT {
            AppMenuPlatform::Windows
        } else {
            AppMenuPlatform::Android
        };
        let mut menu = AppAdaptiveActionMenu::new(Vec::new(), platform);
        menu.semantic_label = Some("更多".into());
        Self {
            menu,
            anchor: Rect::default(),
            active: None,
            open: AppMotionController::new(
                AppMotionSpec::new(
                    Duration::from_millis(220),
                    AppMotionCurve::Cubic(0.215, 0.61, 0.355, 1.0),
                ),
                0.0,
                false,
            ),
            detail: ContentSwitcher::section(),
            status: ContentSwitcher::section(),
            history: Links::default(),
            links_list: rustui::flutterdesign::data_ext::AppDataList::new(0.0, 2),
            link_scroll: 0.0,
            links_changed: false,
            favorites: Links {
                loading: Some(service.browser_bookmark_list()),
                ..Default::default()
            },
            downloads: DownloadManagerUi::new(service.clone()),
            reduced: false,
            hidden_host: None,
            import: None,
            notice: None,
            bookmark_write: None,
            clearing: None,
            native_clear: None,
        }
    }

    pub(super) fn bookmark_ready(&self) -> bool {
        self.favorites.loading.is_none()
            && self.bookmark_write.is_none()
            && self.favorites.error.is_none()
    }

    pub(super) fn saving_bookmark(&mut self, result: Pending<serde_json::Value>) {
        self.bookmark_write = Some(result);
    }

    pub(super) fn storage_busy(&self) -> bool {
        self.clearing.is_some() || self.native_clear.is_some()
    }

    pub(super) fn is_busy(&self) -> bool {
        self.menu.needs_animation()
            || self.open.is_animating()
            || self.detail.is_animating()
            || self.status.is_animating()
            || self.favorites.loading.is_some()
            || self.history.loading.is_some()
            || self.bookmark_write.is_some()
            || self.clearing.is_some()
            || (self.active == Some(Panel::Downloads) && self.downloads.is_busy())
    }

    pub(super) fn sync_link_scroll(&mut self, snapshot: &rustui::core::Snapshot) -> bool {
        let (key, entries) = match self.active {
            Some(Panel::History) => ("browser-history", &self.history),
            Some(Panel::Favorites) => ("browser-bookmarks", &self.favorites),
            _ => return false,
        };
        let Some(list) = snapshot.nodes.iter().find(|node| node.key == key) else {
            return false;
        };
        let top = f64::from(list.scroll_dp);
        let old = std::mem::replace(&mut self.link_scroll, top);
        let range = |offset| {
            self.links_list
                .visible_range(entries.rows.len(), offset, list.bounds.height.into())
        };
        let changed = old != top && range(old) != range(top);
        self.links_changed |= changed;
        changed
    }

    pub(super) fn dismiss(&mut self) {
        self.active = None;
        self.open.jump_to(0.0);
        self.detail = ContentSwitcher::section();
    }

    fn show(&mut self, panel: Panel, service: &CatalogService) {
        if self.active == Some(panel) {
            self.dismiss();
            return;
        }
        if self.active.is_none() {
            self.open.set_reduce_motion(self.reduced);
            self.open.animate_to(1.0);
        }
        self.active = Some(panel);
        self.link_scroll = 0.0;
        self.notice = None;
        match panel {
            Panel::History => self.history.loading = Some(service.browser_history_list()),
            Panel::Favorites if self.bookmark_write.is_none() => {
                self.favorites.loading = Some(service.browser_bookmark_list());
            }
            Panel::Downloads => self.downloads.activate(),
            _ => {}
        }
    }

    fn show_menu(&mut self, loading: bool) {
        self.menu.entries.clear();
        let mut item = |id: &str, text: &str, icon| {
            self.menu
                .entries
                .push(AppActionMenuEntry::Item(AppActionMenuItem::new(id, text)));
            self.menu.set_view_icon(id, icon);
        };
        item("history", "历史记录", MaterialIcon::History);
        item("favorites", "收藏夹", MaterialIcon::BookmarksOutlined);
        item("downloads", "下载", MaterialIcon::DownloadOutlined);
        item("storage", "缓存与登录", MaterialIcon::StorageOutlined);
        if loading {
            item("stop", "停止加载", MaterialIcon::Stop);
        }
        let divider = self.menu.entries.len();
        for (id, text, icon) in [
            ("copy", "复制链接", MaterialIcon::ContentCopy),
            ("external", "在浏览器中打开", MaterialIcon::OpenInNew),
            ("exit", "退出页面", MaterialIcon::ExitToApp),
        ] {
            self.menu
                .entries
                .push(AppActionMenuEntry::Item(AppActionMenuItem::new(id, text)));
            self.menu.set_view_icon(id, icon);
        }
        self.menu
            .entries
            .insert(divider, AppActionMenuEntry::Divider);
        self.menu.trigger(AppMenuTrigger::Primary, self.reduced);
    }

    pub(super) fn host_closed(&mut self, view: WebViewId) {
        if self
            .native_clear
            .is_some_and(|(pending, _)| pending == view)
        {
            self.native_clear = None;
            self.notice = Some("网页已关闭，无法确认清除结果".into());
        }
    }

    pub(super) fn native_result(
        &mut self,
        view: WebViewId,
        action: StorageAction,
        result: &Result<(), String>,
    ) -> bool {
        if self.native_clear != Some((view, action)) {
            return false;
        }
        self.native_clear = None;
        self.notice = Some(match result {
            Ok(()) => format!("{}完成", Clear::Engine(action).label()),
            Err(message) => format!("操作失败，{message}"),
        });
        true
    }

    pub(super) fn advance(
        &mut self,
        elapsed: Duration,
        wall: Duration,
        reduced: bool,
        page: &mut AppWebPage,
        service: &CatalogService,
    ) -> bool {
        self.reduced = reduced;
        let mut changed = std::mem::take(&mut self.links_changed)
            || self.menu.needs_animation()
            || self.open.is_animating();
        self.menu.advance(elapsed, reduced);
        self.open.set_reduce_motion(reduced);
        self.open.advance(elapsed);
        changed |= self.detail.advance(elapsed, reduced);
        changed |= self.status.advance(elapsed, reduced);
        changed |= self.history.poll();
        if self.favorites.poll() {
            if self.favorites.error.is_none() {
                page.controller
                    .sync_favorites(self.favorites.rows.iter().map(|row| row.url.clone()));
            }
            changed = true;
        }
        if let Some(result) = self.bookmark_write.as_mut().and_then(Pending::try_take) {
            self.bookmark_write = None;
            if let Err(error) = result {
                self.notice = Some(format!("收藏修改失败，{}", error.message));
            }
            self.favorites.loading = Some(service.browser_bookmark_list());
            changed = true;
        }
        if let Some((kind, pending)) = &mut self.clearing
            && let Some(result) = pending.try_take()
        {
            self.notice = Some(match result {
                Ok(_) => {
                    if matches!(*kind, Clear::SharedHistory) {
                        self.history = Links::default();
                    }
                    format!("{}完成", kind.label())
                }
                Err(error) => format!("清除失败，{}", error.message),
            });
            self.clearing = None;
            changed = true;
        }
        if self.active == Some(Panel::Downloads) {
            changed |= self.downloads.poll(wall);
        }
        changed
    }
}

impl BrowserUi {
    pub(super) fn active_view(&self) -> Option<WebViewId> {
        let tab = self.page.controller.active_state()?;
        let state = tab.borrow();
        self.adapter
            .as_ref()?
            .view_for(state.session_identity(), state.host_instance()?)
    }

    fn clear(&mut self, kind: Clear, window: WindowId, ctx: &mut AppContext) {
        if self.panels.storage_busy() || !kind.available() {
            return;
        }
        self.panels.notice = None;
        match kind {
            Clear::Engine(action) => {
                if let Some(view) = self.active_view() {
                    self.panels.native_clear = Some((view, action));
                    ctx.webview_clear_storage(window, view, action);
                } else {
                    self.panels.notice = Some("网页引擎尚未就绪".into());
                }
            }
            Clear::SharedHistory => {
                self.panels.clearing = Some((kind, self.service.browser_history_clear()));
                self.last_history = None;
            }
            Clear::Session => {
                self.panels.clearing = Some((kind, self.service.browser_session_clear()));
            }
        }
    }

    pub(super) fn panel_command(
        &mut self,
        command: &Command,
        window: WindowId,
        ctx: &mut AppContext,
    ) -> Option<BrowserOutcome> {
        use BrowserOutcome::{Changed, Close, Unchanged};
        let panels = &mut self.panels;
        if panels.menu.is_visible() {
            match panels.menu.handle_command(MENU, command, panels.reduced) {
                Some(AppActionMenuEvent::Selected(id)) => match id.as_str() {
                    "history" => panels.show(Panel::History, &self.service),
                    "favorites" => panels.show(Panel::Favorites, &self.service),
                    "downloads" => panels.show(Panel::Downloads, &self.service),
                    "storage" => panels.show(Panel::Storage, &self.service),
                    "stop" => {
                        if let Some(view) = self.active_view() {
                            ctx.webview_stop(window, view);
                        }
                    }
                    "copy" => self.page.controller.copy_link(),
                    "external" => self.page.controller.open_external(),
                    "exit" => return Some(Close),
                    _ => return Some(Unchanged),
                },
                Some(_) => return Some(Changed),
                None => return Some(Unchanged),
            }
            return Some(if self.consume_effects(window, ctx) {
                Close
            } else {
                Changed
            });
        }
        if matches!(command, Command::Back) && panels.active.is_some() {
            panels.dismiss();
            return Some(Changed);
        }
        let Command::Click { key } = command else {
            return None;
        };
        if key == AppWebPage::MENU_KEY {
            let loading = self
                .page
                .controller
                .active_state()
                .is_some_and(|tab| tab.borrow().is_loading());
            panels.show_menu(loading);
            return Some(Changed);
        }
        if key == "browser-close-notice" {
            self.notice = None;
            panels.notice = None;
            return Some(Changed);
        }
        let panel = panels.active?;
        if matches!(key.as_str(), CLOSE | SCRIM | AppWebPage::BACK_KEY) {
            panels.dismiss();
            return Some(Changed);
        }
        if panel == Panel::Downloads {
            match panels.downloads.handle_command(command) {
                DownloadsOutcome::Import(path) => panels.import = Some(path),
                DownloadsOutcome::Close => panels.dismiss(),
                DownloadsOutcome::Changed => {}
                DownloadsOutcome::Unchanged => return None,
            }
            return Some(Changed);
        }
        if panel == Panel::Storage
            && let Some((_, _, kind)) = STORAGE_ROWS.iter().find(|(id, _, _)| *id == key)
        {
            self.clear(*kind, window, ctx);
            return Some(Changed);
        }
        if let Some(id) = key.strip_prefix("browser-remove-")
            && panel == Panel::Favorites
            && panels.bookmark_ready()
            && panels.favorites.rows.iter().any(|row| row.id == id)
        {
            panels.saving_bookmark(self.service.browser_bookmark_remove(id));
            return Some(Changed);
        }
        if let Some(id) = key.strip_prefix("browser-open-") {
            let list = match panel {
                Panel::History => &panels.history,
                Panel::Favorites => &panels.favorites,
                _ => return Some(Unchanged),
            };
            if let Some(row) = list.rows.iter().find(|row| row.id == id) {
                if !is_browsable_url(&row.url) {
                    panels.notice = Some("此地址无法在内嵌浏览器中打开".into());
                } else {
                    self.page.controller.load_url(row.url.clone());
                    panels.dismiss();
                    self.consume_effects(window, ctx);
                }
                return Some(Changed);
            }
        }
        None
    }
}
