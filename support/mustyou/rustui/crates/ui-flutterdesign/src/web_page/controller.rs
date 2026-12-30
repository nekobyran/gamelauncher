use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::workspace::{
    AppSessionIdentity, AppTabbedWorkspaceController, AppWorkspaceCloseReason, AppWorkspaceFailure,
    AppWorkspaceHostIdentity, AppWorkspaceReorderReceipt, AppWorkspaceTab, AppWorkspaceTabIdentity,
    AppWorkspaceWindowConstraints, AppWorkspaceWindowSize, WorkspaceCommand, WorkspaceOutcome,
    WorkspaceProtocolError, WorkspaceResponse, WorkspaceUpdate,
};

use super::model::{
    AppWebHostStatus, AppWebPageEffect, AppWebPageSnapshot, AppWebTabHandle, AppWebTabState,
    AppWebViewHostCommand, AppWebViewHostEvent, AppWebViewInstance,
};

/// Owns stable workspace identities and emits commands for an injected host.
/// A new controller contains a tab but does not create a WebView or contact a URL.
pub struct AppWebPageController {
    pub home_url: String,
    workspace: AppTabbedWorkspaceController<AppWebTabHandle>,
    sessions: HashMap<AppSessionIdentity, AppWebTabHandle>,
    favorites: HashSet<String>,
    effects: Vec<AppWebPageEffect>,
    workspace_failure: Option<AppWorkspaceFailure>,
    next_identity: u64,
    next_window: u64,
    next_instance: u64,
    host_enabled: bool,
}

impl Default for AppWebPageController {
    fn default() -> Self {
        Self::new("https://example.org")
    }
}

impl AppWebPageController {
    pub fn new(home_url: impl Into<String>) -> Self {
        Self::with_initial(home_url, Vec::new(), HashSet::new())
    }

    pub fn with_initial(
        home_url: impl Into<String>,
        initial_urls: Vec<String>,
        favorites: HashSet<String>,
    ) -> Self {
        let mut this = Self {
            home_url: home_url.into(),
            workspace: AppTabbedWorkspaceController::new(),
            sessions: HashMap::new(),
            favorites,
            effects: Vec::new(),
            workspace_failure: None,
            next_identity: 1,
            next_window: 1,
            next_instance: 1,
            host_enabled: false,
        };
        if initial_urls.is_empty() {
            this.open_new_tab(None, None, true)
                .expect("fresh workspace identity");
        } else {
            for (index, url) in initial_urls.into_iter().enumerate() {
                this.open_new_tab(Some(url), None, index == 0)
                    .expect("fresh workspace identity");
            }
        }
        this
    }

    pub fn from_snapshot(snapshot: AppWebPageSnapshot) -> Self {
        let this = Self::with_initial(snapshot.home_url, vec![snapshot.url], HashSet::new());
        if let Some(tab) = this.workspace.selected_tab() {
            tab.source.borrow_mut().title = snapshot.title;
        }
        this
    }

    pub fn workspace(&self) -> &AppTabbedWorkspaceController<AppWebTabHandle> {
        &self.workspace
    }
    pub fn tabs(&self) -> Vec<&AppWorkspaceTab<AppWebTabHandle>> {
        self.workspace.tabs()
    }
    pub fn active_tab(&self) -> Option<&AppWorkspaceTab<AppWebTabHandle>> {
        self.workspace.selected_tab()
    }
    pub fn active_state(&self) -> Option<AppWebTabHandle> {
        self.active_tab().map(|tab| tab.source.clone())
    }
    pub fn state(&self, session: &AppSessionIdentity) -> Option<AppWebTabHandle> {
        self.sessions.get(session).cloned()
    }
    pub fn is_favorite(&self, url: &str) -> bool {
        self.favorites.contains(url)
    }
    /// Hydrate from the application's store without re-emitting user edits.
    pub fn sync_favorites(&mut self, urls: impl IntoIterator<Item = String>) {
        self.favorites = urls.into_iter().collect();
    }

    pub fn favorites(&self) -> &HashSet<String> {
        &self.favorites
    }
    pub fn take_effects(&mut self) -> Vec<AppWebPageEffect> {
        std::mem::take(&mut self.effects)
    }

    pub fn take_workspace_failure(&mut self) -> Option<AppWorkspaceFailure> {
        self.workspace_failure.take()
    }

    pub fn snapshot_for_tab(
        &self,
        identity: &AppWorkspaceTabIdentity,
    ) -> Option<AppWebPageSnapshot> {
        let tab = self.workspace.tab(identity)?;
        let state = tab.source.borrow();
        Some(AppWebPageSnapshot {
            url: state.url.clone(),
            title: if state.title.is_empty() {
                tab.title.clone()
            } else {
                state.title.clone()
            },
            home_url: self.home_url.clone(),
        })
    }

    pub fn snapshot_for_session(&self, session: &AppSessionIdentity) -> Option<AppWebPageSnapshot> {
        let state = self.sessions.get(session)?.borrow();
        Some(AppWebPageSnapshot {
            url: state.url.clone(),
            title: state.title.clone(),
            home_url: self.home_url.clone(),
        })
    }

    pub fn open_new_tab(
        &mut self,
        url: Option<String>,
        title: Option<String>,
        select: bool,
    ) -> Result<AppWorkspaceTabIdentity, AppWorkspaceFailure> {
        let number = self.next_identity;
        self.next_identity += 1;
        let identity = AppWorkspaceTabIdentity(format!("web_tab_{number}"));
        let session = AppSessionIdentity(format!("web_session_{number}"));
        let title = title.unwrap_or_else(|| "新标签页".into());
        let state = Rc::new(RefCell::new(AppWebTabState {
            tab_identity: identity.clone(),
            session_identity: session.clone(),
            url: url.unwrap_or_else(|| self.home_url.clone()),
            title: title.clone(),
            favicon_url: None,
            is_loading: false,
            progress: 0.0,
            can_go_back: false,
            can_go_forward: false,
            error_message: None,
            host_status: AppWebHostStatus::Unmounted,
            host_instance: None,
            visible: false,
            pending_url: None,
        }));
        self.workspace.open_tab(
            AppWorkspaceTab {
                identity: identity.clone(),
                session_identity: session.clone(),
                title,
                source_id: format!("web_tab_source_{number}"),
                source: state.clone(),
                has_unsaved_changes: false,
            },
            select,
        )?;
        self.sessions.insert(session, state);
        self.sync_visibility();
        if self.host_enabled {
            self.mount_tab(&identity);
        }
        Ok(identity)
    }

    /// Explicitly opts this controller into host activity and mounts each tab.
    pub fn mount(&mut self) {
        self.host_enabled = true;
        let ids: Vec<_> = self
            .workspace
            .tabs()
            .iter()
            .map(|tab| tab.identity.clone())
            .collect();
        for id in ids {
            self.mount_tab(&id);
        }
    }

    pub fn mount_tab(&mut self, identity: &AppWorkspaceTabIdentity) -> bool {
        let Some(tab) = self.workspace.tab(identity) else {
            return false;
        };
        let handle = tab.source.clone();
        let visible = self.workspace.selected_identity() == Some(identity);
        let mut state = handle.borrow_mut();
        if !matches!(
            &state.host_status,
            AppWebHostStatus::Unmounted | AppWebHostStatus::Unavailable(_)
        ) {
            return false;
        }
        state.host_status = AppWebHostStatus::Creating;
        let instance = AppWebViewInstance(self.next_instance);
        self.next_instance += 1;
        state.host_instance = Some(instance);
        state.visible = visible;
        state.error_message = None;
        // Create already carries the current URL. Only navigation requested
        // after this point belongs to the new native instance.
        state.pending_url = None;
        state.can_go_back = false;
        state.can_go_forward = false;
        state.progress = 0.0;
        state.favicon_url = None;
        self.effects.push(AppWebPageEffect::Host {
            session: state.session_identity.clone(),
            instance,
            command: AppWebViewHostCommand::Create {
                url: state.url.clone(),
                visible,
            },
        });
        true
    }

    pub fn select_tab(&mut self, identity: &AppWorkspaceTabIdentity) -> bool {
        let selected = self.workspace.select_tab(identity);
        if selected {
            self.sync_visibility();
        }
        selected
    }

    pub fn reorder_tab(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
        index: usize,
    ) -> Result<AppWorkspaceReorderReceipt, AppWorkspaceFailure> {
        self.workspace.reorder_tab(identity, index)
    }

    fn sync_visibility(&mut self) {
        let selected = self.workspace.selected_identity().cloned();
        for tab in self.workspace.tabs() {
            let mut state = tab.source.borrow_mut();
            let visible = selected.as_ref() == Some(&tab.identity);
            if state.visible != visible {
                state.visible = visible;
                if state.host_status == AppWebHostStatus::Ready {
                    self.effects.push(AppWebPageEffect::Host {
                        session: state.session_identity.clone(),
                        instance: state.host_instance.expect("ready WebView has an instance"),
                        command: AppWebViewHostCommand::SetVisible(visible),
                    });
                }
            }
        }
    }

    pub fn load_url(&mut self, url: impl Into<String>) -> bool {
        let Some(handle) = self.active_state() else {
            return false;
        };
        let mut state = handle.borrow_mut();
        if state.is_disposed() {
            return false;
        }
        let url = url.into();
        state.url = url.clone();
        state.error_message = None;
        if state.host_status == AppWebHostStatus::Ready {
            self.effects.push(AppWebPageEffect::Host {
                session: state.session_identity.clone(),
                instance: state.host_instance.expect("ready WebView has an instance"),
                command: AppWebViewHostCommand::Navigate { url },
            });
        } else if state.host_status == AppWebHostStatus::Creating {
            state.pending_url = Some(url);
        }
        true
    }

    fn active_command(&mut self, command: AppWebViewHostCommand, allowed: bool) -> bool {
        let Some(handle) = self.active_state() else {
            return false;
        };
        let state = handle.borrow();
        if !allowed || state.host_status != AppWebHostStatus::Ready {
            return false;
        }
        self.effects.push(AppWebPageEffect::Host {
            session: state.session_identity.clone(),
            instance: state.host_instance.expect("ready WebView has an instance"),
            command,
        });
        true
    }
    pub fn go_back(&mut self) -> bool {
        let allowed = self
            .active_state()
            .is_some_and(|state| state.borrow().can_go_back);
        self.active_command(AppWebViewHostCommand::GoBack, allowed)
    }
    pub fn go_forward(&mut self) -> bool {
        let allowed = self
            .active_state()
            .is_some_and(|state| state.borrow().can_go_forward);
        self.active_command(AppWebViewHostCommand::GoForward, allowed)
    }
    pub fn reload(&mut self) -> bool {
        self.active_command(AppWebViewHostCommand::Reload, true)
    }
    pub fn go_home(&mut self) -> bool {
        self.load_url(self.home_url.clone())
    }

    pub fn toggle_favorite(&mut self) -> bool {
        let Some(handle) = self.active_state() else {
            return false;
        };
        let url = handle.borrow().url.clone();
        let is_favorite = if self.favorites.remove(&url) {
            false
        } else {
            self.favorites.insert(url.clone());
            true
        };
        self.effects
            .push(AppWebPageEffect::FavoriteChanged { url, is_favorite });
        true
    }

    pub fn set_favorite(&mut self, url: String, value: bool) {
        let changed = if value {
            self.favorites.insert(url.clone())
        } else {
            self.favorites.remove(&url)
        };
        if changed {
            self.effects.push(AppWebPageEffect::FavoriteChanged {
                url,
                is_favorite: value,
            });
        }
    }
    pub fn copy_link(&mut self) {
        if let Some(handle) = self.active_state() {
            self.effects
                .push(AppWebPageEffect::CopyLink(handle.borrow().url.clone()));
        }
    }
    pub fn open_external(&mut self) {
        if let Some(handle) = self.active_state() {
            self.effects
                .push(AppWebPageEffect::OpenExternal(handle.borrow().url.clone()));
        }
    }
    pub fn exit_page(&mut self) {
        self.effects.push(AppWebPageEffect::ExitPage);
    }

    /// Events for disposed or unknown sessions are rejected. The adapter must
    /// forward its own navigation-blocked result and enforce platform policy.
    pub fn host_event(
        &mut self,
        session: &AppSessionIdentity,
        instance: AppWebViewInstance,
        event: AppWebViewHostEvent,
    ) -> bool {
        let Some(handle) = self.sessions.get(session).cloned() else {
            return false;
        };
        let mut state = handle.borrow_mut();
        if state.is_disposed() || state.host_instance != Some(instance) {
            return false;
        }
        match event {
            AppWebViewHostEvent::Created => {
                if state.host_status != AppWebHostStatus::Creating {
                    return false;
                }
                state.host_status = AppWebHostStatus::Ready;
                if let Some(url) = state.pending_url.take() {
                    self.effects.push(AppWebPageEffect::Host {
                        session: session.clone(),
                        instance,
                        command: AppWebViewHostCommand::Navigate { url },
                    });
                }
                self.effects.push(AppWebPageEffect::Host {
                    session: session.clone(),
                    instance,
                    command: AppWebViewHostCommand::SetVisible(state.visible),
                });
            }
            AppWebViewHostEvent::Unavailable(message) => {
                state.host_status = AppWebHostStatus::Unavailable(message.clone());
                state.host_instance = None;
                state.error_message = Some(message);
                state.is_loading = false;
            }
            AppWebViewHostEvent::LoadStarted { url } => {
                state.url = url;
                state.is_loading = true;
                state.progress = 0.0;
                state.favicon_url = None;
                state.error_message = None;
            }
            AppWebViewHostEvent::LoadFinished { url } => {
                if let Some(url) = url {
                    state.url = url;
                }
                state.is_loading = false;
                state.progress = 1.0;
            }
            AppWebViewHostEvent::UrlChanged(url) => state.url = url,
            AppWebViewHostEvent::TitleChanged(title) => state.title = title,
            AppWebViewHostEvent::FaviconChanged(url) => state.favicon_url = url,
            AppWebViewHostEvent::Progress(progress) if progress.is_finite() => {
                state.progress = progress.clamp(0.0, 1.0)
            }
            AppWebViewHostEvent::Progress(_) => return false,
            AppWebViewHostEvent::History {
                can_go_back,
                can_go_forward,
            } => {
                state.can_go_back = can_go_back;
                state.can_go_forward = can_go_forward;
            }
            AppWebViewHostEvent::Error(message) => {
                if state.host_status == AppWebHostStatus::Creating {
                    state.host_status = AppWebHostStatus::Unavailable(message.clone());
                    state.host_instance = None;
                }
                state.error_message = Some(message);
                state.is_loading = false;
            }
            AppWebViewHostEvent::NavigationBlocked { .. } => {
                state.error_message = Some("导航被宿主安全策略阻止".into());
                state.is_loading = false;
            }
            AppWebViewHostEvent::Closed => {
                state.host_status = AppWebHostStatus::Unmounted;
                state.host_instance = None;
                state.is_loading = false;
            }
        }
        true
    }

    pub fn request_close_tab(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
    ) -> Result<(), AppWorkspaceFailure> {
        let update = self
            .workspace
            .request_close_tab(identity, AppWorkspaceCloseReason::Tab)?;
        self.apply_workspace_update(update);
        Ok(())
    }

    pub fn detach_tab_to_window(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
        size: AppWorkspaceWindowSize,
        constraints: AppWorkspaceWindowConstraints,
    ) -> Result<(), AppWorkspaceFailure> {
        let target = AppWorkspaceHostIdentity(format!("web-window-{}", self.next_window));
        self.next_window += 1;
        let update = self
            .workspace
            .detach_tab_to_window(identity, target, size, constraints)?;
        self.apply_workspace_update(update);
        Ok(())
    }

    pub fn request_close_detached_window(
        &mut self,
        session: &AppSessionIdentity,
    ) -> Result<(), AppWorkspaceFailure> {
        let update = self
            .workspace
            .request_close_detached_window(session, AppWorkspaceCloseReason::DetachedWindow)?;
        self.apply_workspace_update(update);
        Ok(())
    }

    /// The detached host supplies its current snapshot; a fresh WebView is
    /// created only after the window host agrees to close.
    pub fn reattach_window(
        &mut self,
        session: &AppSessionIdentity,
        snapshot: AppWebPageSnapshot,
    ) -> Result<(), AppWorkspaceFailure> {
        if !self.sessions.contains_key(session) {
            return Err(AppWorkspaceFailure::new(
                crate::workspace::AppWorkspaceFailureCode::DetachedSessionNotFound,
            ));
        }
        let number = self.next_identity;
        self.next_identity += 1;
        let identity = AppWorkspaceTabIdentity(format!("web_tab_{number}"));
        let handle = Rc::new(RefCell::new(AppWebTabState {
            tab_identity: identity.clone(),
            session_identity: session.clone(),
            url: snapshot.url,
            title: snapshot.title,
            favicon_url: None,
            is_loading: false,
            progress: 0.0,
            can_go_back: false,
            can_go_forward: false,
            error_message: None,
            host_status: AppWebHostStatus::Unmounted,
            host_instance: None,
            visible: false,
            pending_url: None,
        }));
        let update = self.workspace.reattach_window(
            session,
            identity,
            format!("web_tab_source_{number}"),
            handle,
            true,
        )?;
        self.apply_workspace_update(update);
        Ok(())
    }

    pub fn workspace_response(
        &mut self,
        response: WorkspaceResponse,
    ) -> Result<(), WorkspaceProtocolError> {
        let update = self.workspace.respond(response)?;
        self.apply_workspace_update(update);
        Ok(())
    }

    /// Drain the resulting host/window cleanup effects before dropping the page.
    pub fn dispose(&mut self) {
        let update = self.workspace.dispose();
        self.host_enabled = false;
        self.apply_workspace_update(update);
    }

    fn apply_workspace_update(&mut self, mut update: WorkspaceUpdate<AppWebTabHandle>) {
        if let Some(WorkspaceOutcome::Failed(failure)) = &update.outcome {
            self.workspace_failure = Some(failure.clone());
        }
        for command in &update.commands {
            if let WorkspaceCommand::DisposeSource { session, source } = command {
                let mut state = source.borrow_mut();
                if matches!(
                    &state.host_status,
                    AppWebHostStatus::Ready | AppWebHostStatus::Creating
                ) {
                    self.effects.push(AppWebPageEffect::Host {
                        session: session.clone(),
                        instance: state
                            .host_instance
                            .expect("mounted WebView has an instance"),
                        command: AppWebViewHostCommand::Close,
                    });
                }
                state.host_status = AppWebHostStatus::Closed;
                state.host_instance = None;
                self.sessions.remove(session);
            }
        }
        update
            .commands
            .retain(|command| !matches!(command, WorkspaceCommand::DisposeSource { .. }));
        let mut reattached = None;
        match &update.outcome {
            Some(WorkspaceOutcome::Detached { session, .. }) => {
                if let Some(handle) = self.sessions.get(session) {
                    let mut state = handle.borrow_mut();
                    if matches!(
                        &state.host_status,
                        AppWebHostStatus::Ready | AppWebHostStatus::Creating
                    ) {
                        self.effects.push(AppWebPageEffect::Host {
                            session: session.clone(),
                            instance: state
                                .host_instance
                                .expect("mounted WebView has an instance"),
                            command: AppWebViewHostCommand::Close,
                        });
                    }
                    state.host_status = AppWebHostStatus::Detached;
                    state.host_instance = None;
                    state.visible = false;
                    state.pending_url = None;
                }
            }
            Some(WorkspaceOutcome::Reattached(tab)) => {
                if let Some(previous) = self
                    .sessions
                    .insert(tab.session_identity.clone(), tab.source.clone())
                {
                    previous.borrow_mut().host_status = AppWebHostStatus::Closed;
                }
                let mut state = tab.source.borrow_mut();
                state.tab_identity = tab.identity.clone();
                state.host_status = AppWebHostStatus::Unmounted;
                state.can_go_back = false;
                state.can_go_forward = false;
                state.is_loading = false;
                state.progress = 0.0;
                reattached = Some(tab.identity.clone());
            }
            _ => (),
        }
        self.effects.push(AppWebPageEffect::Workspace(update));
        self.sync_visibility();
        if self.host_enabled {
            if let Some(identity) = reattached {
                self.mount_tab(&identity);
            }
        }
    }
}
