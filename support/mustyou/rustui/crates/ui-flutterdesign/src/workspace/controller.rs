use super::model::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceProtocolError {
    UnknownOperation,
    UnexpectedResponse,
}

#[derive(Clone, Debug)]
enum DetachStage {
    Opening,
    Attaching,
    RollingBack(AppWorkspaceFailure),
}

#[derive(Clone, Debug)]
struct DetachOperation<T> {
    request: AppWorkspacePendingHostRequest<T>,
    host: Option<AppWorkspacePendingHost>,
    original_index: usize,
    original_selection: Option<AppWorkspaceTabIdentity>,
    stage: DetachStage,
}

#[derive(Clone, Debug)]
enum PendingOperation<T> {
    Detach(DetachOperation<T>),
    Reattach {
        session: AppSessionIdentity,
        tab_identity: AppWorkspaceTabIdentity,
        source_id: String,
        source: T,
        select: bool,
        host: AppWorkspacePendingHost,
    },
    CloseTab {
        tab: AppWorkspaceTab<T>,
    },
    CloseDetached {
        tab: AppWorkspaceTab<T>,
        host: AppWorkspacePendingHost,
        reason: AppWorkspaceCloseReason,
        waiting_guard: bool,
    },
}

/// One owner for the visible order, selection and detached-session ownership.
/// Host actions are split-phase commands so callers can use any async runtime.
/// Use a shared source handle such as `Arc<T>` when source identity carries
/// state; clones passed in host commands must refer to the same resource.
#[derive(Debug)]
pub struct AppTabbedWorkspaceController<T> {
    pub sessions: AppDetachableSessionRegistry<T>,
    /// When false, unsaved tabs are vetoed without asking a host guard.
    pub has_close_guard: bool,
    order: Vec<AppWorkspaceTabIdentity>,
    tabs: HashMap<AppWorkspaceTabIdentity, AppWorkspaceTab<T>>,
    detached: HashMap<AppSessionIdentity, AppWorkspaceTab<T>>,
    detached_order: Vec<AppSessionIdentity>,
    hosts: HashMap<AppSessionIdentity, AppWorkspacePendingHost>,
    active_sessions: HashSet<AppSessionIdentity>,
    active_tabs: HashSet<AppWorkspaceTabIdentity>,
    reserved_targets: HashSet<AppWorkspaceHostIdentity>,
    committed_targets: HashSet<AppWorkspaceHostIdentity>,
    disposed_sources: HashSet<AppSessionIdentity>,
    pending: HashMap<AppWorkspaceTransferIdentity, PendingOperation<T>>,
    selected: Option<AppWorkspaceTabIdentity>,
    next_operation: u64,
    disposed: bool,
    revision: u64,
}

impl<T: Clone> Default for AppTabbedWorkspaceController<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> AppTabbedWorkspaceController<T> {
    pub fn new() -> Self {
        Self {
            sessions: AppDetachableSessionRegistry::new(),
            has_close_guard: false,
            order: Vec::new(),
            tabs: HashMap::new(),
            detached: HashMap::new(),
            detached_order: Vec::new(),
            hosts: HashMap::new(),
            active_sessions: HashSet::new(),
            active_tabs: HashSet::new(),
            reserved_targets: HashSet::new(),
            committed_targets: HashSet::new(),
            disposed_sources: HashSet::new(),
            pending: HashMap::new(),
            selected: None,
            next_operation: 1,
            disposed: false,
            revision: 0,
        }
    }

    pub fn with_initial(
        initial: impl IntoIterator<Item = AppWorkspaceTab<T>>,
        selected: Option<AppWorkspaceTabIdentity>,
        sessions: Option<AppDetachableSessionRegistry<T>>,
    ) -> AppWorkspaceOperationResult<Self> {
        let mut controller = Self::new();
        if let Some(sessions) = sessions {
            controller.sessions = sessions;
        }
        for tab in initial {
            controller.open_tab(tab, false)?;
        }
        if let Some(selected) = selected {
            if !controller.tabs.contains_key(&selected) {
                return Err(AppWorkspaceFailure::new(
                    AppWorkspaceFailureCode::InvalidSelectedIdentity,
                ));
            }
            controller.selected = Some(selected);
        }
        Ok(controller)
    }

    pub fn tabs(&self) -> Vec<&AppWorkspaceTab<T>> {
        self.order
            .iter()
            .filter_map(|id| self.tabs.get(id))
            .collect()
    }
    pub fn tab(&self, identity: &AppWorkspaceTabIdentity) -> Option<&AppWorkspaceTab<T>> {
        self.tabs.get(identity)
    }
    pub fn selected_identity(&self) -> Option<&AppWorkspaceTabIdentity> {
        self.selected.as_ref()
    }
    pub fn selected_tab(&self) -> Option<&AppWorkspaceTab<T>> {
        self.selected.as_ref().and_then(|id| self.tabs.get(id))
    }
    pub fn detached_sessions(&self) -> impl Iterator<Item = &AppDetachableSession<T>> {
        self.detached_order
            .iter()
            .filter_map(|id| self.sessions.get(id))
            .filter(|session| session.attachment() == AppSessionAttachment::Detached)
    }
    pub fn is_disposed(&self) -> bool {
        self.disposed
    }

    /// 标签、选择或窗口归属发生变化时递增，供宿主刷新视图。
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn ensure_active(&self) -> AppWorkspaceOperationResult<()> {
        if self.disposed {
            Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::ControllerDisposed,
            ))
        } else {
            Ok(())
        }
    }
    fn next_id(&mut self) -> AppWorkspaceTransferIdentity {
        let id = AppWorkspaceTransferIdentity(self.next_operation);
        self.next_operation += 1;
        id
    }
    fn source_in_use(&self, source: &str, except: Option<&AppSessionIdentity>) -> bool {
        self.tabs
            .values()
            .chain(self.detached.values())
            .any(|tab| tab.source_id == source && except != Some(&tab.session_identity))
    }
    fn session_in_use(&self, session: &AppSessionIdentity) -> bool {
        self.detached.contains_key(session)
            || self
                .tabs
                .values()
                .any(|tab| &tab.session_identity == session)
    }

    pub fn open_tab(
        &mut self,
        tab: AppWorkspaceTab<T>,
        select: bool,
    ) -> AppWorkspaceOperationResult<AppWorkspaceTab<T>> {
        self.ensure_active()?;
        if self.tabs.contains_key(&tab.identity) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::DuplicateTabIdentity,
            ));
        }
        if self.session_in_use(&tab.session_identity)
            || self.sessions.get(&tab.session_identity).is_some()
        {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::DuplicateSessionIdentity,
            ));
        }
        if self.source_in_use(&tab.source_id, None) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::DuplicateSourceId,
            ));
        }
        self.sessions.attach(
            tab.session_identity.clone(),
            tab.source_id.clone(),
            tab.source.clone(),
        );
        self.order.push(tab.identity.clone());
        self.tabs.insert(tab.identity.clone(), tab.clone());
        if select || self.selected.is_none() {
            self.selected = Some(tab.identity.clone());
        }
        self.revision = self.revision.wrapping_add(1);
        Ok(tab)
    }

    pub fn select_tab(&mut self, identity: &AppWorkspaceTabIdentity) -> bool {
        if self.disposed || !self.tabs.contains_key(identity) {
            return false;
        }
        if self.selected.as_ref() != Some(identity) {
            self.selected = Some(identity.clone());
            self.revision = self.revision.wrapping_add(1);
        }
        true
    }

    pub fn set_tab_unsaved(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
        unsaved: bool,
    ) -> AppWorkspaceOperationResult<AppWorkspaceTab<T>> {
        self.ensure_active()?;
        let session = self
            .tabs
            .get(identity)
            .map(|tab| tab.session_identity.clone())
            .or_else(|| {
                self.detached
                    .iter()
                    .find(|(_, tab)| &tab.identity == identity)
                    .map(|(session, _)| session.clone())
            })
            .ok_or_else(|| AppWorkspaceFailure::new(AppWorkspaceFailureCode::TabNotFound))?;
        if self.active_sessions.contains(&session) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::TransferInProgress,
            ));
        }
        if let Some(tab) = self.tabs.get_mut(identity) {
            tab.has_unsaved_changes = unsaved;
            self.revision = self.revision.wrapping_add(1);
            return Ok(tab.clone());
        }
        let tab = self.detached.get_mut(&session).expect("session was found");
        tab.has_unsaved_changes = unsaved;
        self.revision = self.revision.wrapping_add(1);
        Ok(tab.clone())
    }

    pub fn reorder_tab(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
        target_index: usize,
    ) -> AppWorkspaceOperationResult<AppWorkspaceReorderReceipt> {
        self.ensure_active()?;
        let tab = self
            .tabs
            .get(identity)
            .ok_or_else(|| AppWorkspaceFailure::new(AppWorkspaceFailureCode::TabNotFound))?;
        if self.active_sessions.contains(&tab.session_identity) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::TransferInProgress,
            ));
        }
        if target_index >= self.order.len() {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::InvalidReorderIndex,
            ));
        }
        let from = self
            .order
            .iter()
            .position(|id| id == identity)
            .expect("tab occurs in order");
        if from != target_index {
            let id = self.order.remove(from);
            self.order.insert(target_index, id);
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(AppWorkspaceReorderReceipt {
            from_index: from,
            to_index: target_index,
            changed: from != target_index,
        })
    }

    pub fn detach_tab_to_window(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
        target: AppWorkspaceHostIdentity,
        requested: AppWorkspaceWindowSize,
        constraints: AppWorkspaceWindowConstraints,
    ) -> AppWorkspaceOperationResult<WorkspaceUpdate<T>> {
        let reserve =
            |code| AppWorkspaceFailure::new(code).phase(AppWorkspaceTransferPhase::Reserve);
        if self.disposed {
            return Err(reserve(AppWorkspaceFailureCode::ControllerDisposed));
        }
        if self.active_tabs.contains(identity) {
            return Err(reserve(AppWorkspaceFailureCode::TransferInProgress));
        }
        let tab = self
            .tabs
            .get(identity)
            .cloned()
            .ok_or_else(|| reserve(AppWorkspaceFailureCode::TabNotFound))?;
        if self.sessions.get(&tab.session_identity).is_none() {
            return Err(reserve(AppWorkspaceFailureCode::SessionNotFound));
        }
        if self.active_sessions.contains(&tab.session_identity) {
            return Err(reserve(AppWorkspaceFailureCode::TransferInProgress));
        }
        if self.reserved_targets.contains(&target) || self.committed_targets.contains(&target) {
            return Err(reserve(AppWorkspaceFailureCode::DuplicateTarget));
        }
        let operation = self.next_id();
        let request = AppWorkspacePendingHostRequest {
            transfer_identity: operation,
            target_identity: target.clone(),
            tab: tab.clone(),
            window_size: requested.clamp_to(constraints),
            constraints,
        };
        let original_index = self
            .order
            .iter()
            .position(|id| id == identity)
            .expect("tab occurs in order");
        self.active_sessions.insert(tab.session_identity.clone());
        self.active_tabs.insert(identity.clone());
        self.reserved_targets.insert(target);
        self.pending.insert(
            operation,
            PendingOperation::Detach(DetachOperation {
                request: request.clone(),
                host: None,
                original_index,
                original_selection: self.selected.clone(),
                stage: DetachStage::Opening,
            }),
        );
        Ok(WorkspaceUpdate::command(WorkspaceCommand::OpenPendingHost(
            request,
        )))
    }

    pub fn reattach_window(
        &mut self,
        session: &AppSessionIdentity,
        tab_identity: AppWorkspaceTabIdentity,
        source_id: String,
        source: T,
        select: bool,
    ) -> AppWorkspaceOperationResult<WorkspaceUpdate<T>> {
        self.ensure_active()?;
        if !self.detached.contains_key(session) || !self.hosts.contains_key(session) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::DetachedSessionNotFound,
            ));
        }
        if self.active_sessions.contains(session) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::TransferInProgress,
            ));
        }
        if self.tabs.contains_key(&tab_identity) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::DuplicateTabIdentity,
            ));
        }
        if self.source_in_use(&source_id, Some(session)) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::DuplicateSourceId,
            ));
        }
        let host = self.hosts[session].clone();
        let operation = self.next_id();
        self.active_sessions.insert(session.clone());
        self.pending.insert(
            operation,
            PendingOperation::Reattach {
                session: session.clone(),
                tab_identity,
                source_id,
                source,
                select,
                host: host.clone(),
            },
        );
        Ok(WorkspaceUpdate::command(
            WorkspaceCommand::RequestCloseHost {
                operation,
                host,
                reason: AppWorkspaceCloseReason::Reattach,
            },
        ))
    }

    pub fn request_close_tab(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
        reason: AppWorkspaceCloseReason,
    ) -> AppWorkspaceOperationResult<WorkspaceUpdate<T>> {
        self.ensure_active()?;
        let tab = self
            .tabs
            .get(identity)
            .cloned()
            .ok_or_else(|| AppWorkspaceFailure::new(AppWorkspaceFailureCode::TabNotFound))?;
        if self.active_sessions.contains(&tab.session_identity) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::TransferInProgress,
            ));
        }
        if !self.has_close_guard {
            if tab.has_unsaved_changes {
                return Err(AppWorkspaceFailure::new(
                    AppWorkspaceFailureCode::CloseVetoed,
                ));
            }
            return Ok(self.finish_close_tab(tab));
        }
        let operation = self.next_id();
        self.active_sessions.insert(tab.session_identity.clone());
        self.active_tabs.insert(tab.identity.clone());
        self.pending
            .insert(operation, PendingOperation::CloseTab { tab: tab.clone() });
        Ok(WorkspaceUpdate::command(
            WorkspaceCommand::EvaluateCloseGuard {
                operation,
                tab,
                reason,
            },
        ))
    }

    pub fn request_close_detached_window(
        &mut self,
        session: &AppSessionIdentity,
        reason: AppWorkspaceCloseReason,
    ) -> AppWorkspaceOperationResult<WorkspaceUpdate<T>> {
        self.ensure_active()?;
        let tab = self.detached.get(session).cloned().ok_or_else(|| {
            AppWorkspaceFailure::new(AppWorkspaceFailureCode::DetachedSessionNotFound)
        })?;
        let host = self.hosts.get(session).cloned().ok_or_else(|| {
            AppWorkspaceFailure::new(AppWorkspaceFailureCode::DetachedSessionNotFound)
        })?;
        if self.active_sessions.contains(session) {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::TransferInProgress,
            ));
        }
        if !self.has_close_guard && tab.has_unsaved_changes {
            return Err(AppWorkspaceFailure::new(
                AppWorkspaceFailureCode::CloseVetoed,
            ));
        }
        let operation = self.next_id();
        self.active_sessions.insert(session.clone());
        self.pending.insert(
            operation,
            PendingOperation::CloseDetached {
                tab: tab.clone(),
                host: host.clone(),
                reason,
                waiting_guard: self.has_close_guard,
            },
        );
        Ok(if self.has_close_guard {
            WorkspaceUpdate::command(WorkspaceCommand::EvaluateCloseGuard {
                operation,
                tab,
                reason,
            })
        } else {
            WorkspaceUpdate::command(WorkspaceCommand::RequestCloseHost {
                operation,
                host,
                reason,
            })
        })
    }

    fn select_after_removal(
        &mut self,
        identity: &AppWorkspaceTabIdentity,
        index: usize,
        previous: Option<AppWorkspaceTabIdentity>,
    ) {
        self.revision = self.revision.wrapping_add(1);
        if previous.as_ref() != Some(identity) {
            self.selected = previous;
        } else {
            self.selected = if self.order.is_empty() {
                None
            } else {
                Some(self.order[index.min(self.order.len() - 1)].clone())
            };
        }
    }

    fn dispose_source(&mut self, tab: &AppWorkspaceTab<T>) -> Option<WorkspaceCommand<T>> {
        self.disposed_sources
            .insert(tab.session_identity.clone())
            .then(|| WorkspaceCommand::DisposeSource {
                session: tab.session_identity.clone(),
                source: tab.source.clone(),
            })
    }

    fn finish_close_tab(&mut self, tab: AppWorkspaceTab<T>) -> WorkspaceUpdate<T> {
        let index = self
            .order
            .iter()
            .position(|id| id == &tab.identity)
            .expect("tab occurs in order");
        let selection = self.selected.clone();
        self.tabs.remove(&tab.identity);
        self.order.remove(index);
        self.sessions.close(&tab.session_identity);
        self.select_after_removal(&tab.identity, index, selection);
        self.active_sessions.remove(&tab.session_identity);
        self.active_tabs.remove(&tab.identity);
        let mut update =
            WorkspaceUpdate::outcome(WorkspaceOutcome::Closed(tab.session_identity.clone()));
        if let Some(command) = self.dispose_source(&tab) {
            update.commands.push(command);
        }
        update
    }

    fn finish_close_detached(
        &mut self,
        tab: AppWorkspaceTab<T>,
        host: AppWorkspacePendingHost,
    ) -> WorkspaceUpdate<T> {
        self.sessions.close_detached_window(&tab.session_identity);
        self.detached.remove(&tab.session_identity);
        self.detached_order
            .retain(|identity| identity != &tab.session_identity);
        self.hosts.remove(&tab.session_identity);
        self.committed_targets.remove(&host.identity);
        self.active_sessions.remove(&tab.session_identity);
        self.revision = self.revision.wrapping_add(1);
        let mut update =
            WorkspaceUpdate::outcome(WorkspaceOutcome::Closed(tab.session_identity.clone()));
        if let Some(command) = self.dispose_source(&tab) {
            update.commands.push(command);
        }
        update
    }

    fn release_detach(&mut self, operation: &DetachOperation<T>) {
        self.active_sessions
            .remove(&operation.request.tab.session_identity);
        self.active_tabs.remove(&operation.request.tab.identity);
        self.reserved_targets
            .remove(&operation.request.target_identity);
    }

    fn restore_detach(&mut self, operation: &DetachOperation<T>) {
        let tab = &operation.request.tab;
        self.detached.remove(&tab.session_identity);
        self.detached_order
            .retain(|identity| identity != &tab.session_identity);
        self.sessions.reattach(
            &tab.session_identity,
            tab.source_id.clone(),
            tab.source.clone(),
        );
        self.tabs.insert(tab.identity.clone(), tab.clone());
        self.order.insert(
            operation.original_index.min(self.order.len()),
            tab.identity.clone(),
        );
        self.selected = operation.original_selection.clone();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn respond(
        &mut self,
        response: WorkspaceResponse,
    ) -> Result<WorkspaceUpdate<T>, WorkspaceProtocolError> {
        let id = match &response {
            WorkspaceResponse::PendingHostOpened { operation, .. }
            | WorkspaceResponse::PendingHostAttached { operation, .. }
            | WorkspaceResponse::PendingHostRolledBack { operation, .. }
            | WorkspaceResponse::CloseGuardEvaluated { operation, .. }
            | WorkspaceResponse::HostCloseRequested { operation, .. } => *operation,
        };
        let operation = self
            .pending
            .remove(&id)
            .ok_or(WorkspaceProtocolError::UnknownOperation)?;
        match (operation, response) {
            (
                PendingOperation::Detach(mut op),
                WorkspaceResponse::PendingHostOpened { result, .. },
            ) if matches!(&op.stage, DetachStage::Opening) => match result {
                Err(error) => {
                    self.release_detach(&op);
                    Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::HostOpenFailed)
                            .phase(AppWorkspaceTransferPhase::OpenPendingHost)
                            .error(error),
                    )))
                }
                Ok(host) if self.disposed || host.identity != op.request.target_identity => {
                    let code = if self.disposed {
                        AppWorkspaceFailureCode::ControllerDisposed
                    } else {
                        AppWorkspaceFailureCode::HostTargetMismatch
                    };
                    let phase = if self.disposed {
                        AppWorkspaceTransferPhase::Rollback
                    } else {
                        AppWorkspaceTransferPhase::OpenPendingHost
                    };
                    op.stage =
                        DetachStage::RollingBack(AppWorkspaceFailure::new(code).phase(phase));
                    op.host = Some(host.clone());
                    self.pending.insert(id, PendingOperation::Detach(op));
                    Ok(WorkspaceUpdate::command(
                        WorkspaceCommand::RollbackPendingHost {
                            operation: id,
                            host,
                        },
                    ))
                }
                Ok(host) => {
                    let tab = &op.request.tab;
                    let index = self
                        .order
                        .iter()
                        .position(|entry| entry == &tab.identity)
                        .expect("reserved tab occurs in order");
                    let selection = op.original_selection.clone();
                    self.tabs.remove(&tab.identity);
                    self.order.remove(index);
                    self.detached
                        .insert(tab.session_identity.clone(), tab.clone());
                    self.detached_order.push(tab.session_identity.clone());
                    self.sessions.detach(&tab.session_identity);
                    self.sessions.remove_source(&tab.source_id);
                    self.select_after_removal(&tab.identity, op.original_index, selection);
                    op.stage = DetachStage::Attaching;
                    op.host = Some(host.clone());
                    let request = op.request.clone();
                    self.pending.insert(id, PendingOperation::Detach(op));
                    Ok(WorkspaceUpdate::command(
                        WorkspaceCommand::AttachPendingHost { host, request },
                    ))
                }
            },
            (
                PendingOperation::Detach(mut op),
                WorkspaceResponse::PendingHostAttached { result, .. },
            ) if matches!(&op.stage, DetachStage::Attaching) => {
                let host = op.host.clone().expect("attaching has a host");
                match result {
                    Ok(()) if !self.disposed => {
                        let session = op.request.tab.session_identity.clone();
                        self.hosts.insert(session.clone(), host.clone());
                        self.committed_targets.insert(host.identity.clone());
                        self.release_detach(&op);
                        Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Detached {
                            session,
                            host,
                            transfer: id,
                        }))
                    }
                    result => {
                        if !self.disposed {
                            self.restore_detach(&op);
                        }
                        let failure = match result {
                            Err(error) => {
                                AppWorkspaceFailure::new(AppWorkspaceFailureCode::HostAttachFailed)
                                    .phase(AppWorkspaceTransferPhase::Attach)
                                    .error(error)
                            }
                            Ok(()) => AppWorkspaceFailure::new(
                                AppWorkspaceFailureCode::ControllerDisposed,
                            )
                            .phase(AppWorkspaceTransferPhase::Rollback),
                        };
                        op.stage = DetachStage::RollingBack(failure);
                        self.pending.insert(id, PendingOperation::Detach(op));
                        Ok(WorkspaceUpdate::command(
                            WorkspaceCommand::RollbackPendingHost {
                                operation: id,
                                host,
                            },
                        ))
                    }
                }
            }
            (PendingOperation::Detach(op), WorkspaceResponse::PendingHostAttached { .. })
                if matches!(&op.stage, DetachStage::RollingBack(_)) =>
            {
                // Disposal may request rollback while the host's attach is still in flight.
                self.pending.insert(id, PendingOperation::Detach(op));
                Ok(WorkspaceUpdate::default())
            }
            (
                PendingOperation::Detach(op),
                WorkspaceResponse::PendingHostRolledBack { result, .. },
            ) if matches!(&op.stage, DetachStage::RollingBack(_)) => {
                let mut failure = match &op.stage {
                    DetachStage::RollingBack(failure) => failure.clone(),
                    _ => unreachable!(),
                };
                if let Err(error) = result {
                    failure.rollback_error = Some(error);
                }
                self.release_detach(&op);
                Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(failure)))
            }
            (
                PendingOperation::Reattach {
                    session,
                    tab_identity,
                    source_id,
                    source,
                    select,
                    host,
                },
                WorkspaceResponse::HostCloseRequested { result, .. },
            ) => {
                self.active_sessions.remove(&session);
                if self.disposed {
                    return Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::ControllerDisposed),
                    )));
                }
                match result {
                    Err(error) => Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::HostCloseFailed)
                            .error(error),
                    ))),
                    Ok(false) => Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::HostCloseVetoed),
                    ))),
                    Ok(true) => {
                        let old = self
                            .detached
                            .remove(&session)
                            .expect("reserved detached session exists");
                        self.detached_order.retain(|identity| identity != &session);
                        self.sessions
                            .reattach(&session, source_id.clone(), source.clone());
                        self.hosts.remove(&session);
                        self.committed_targets.remove(&host.identity);
                        let tab = AppWorkspaceTab {
                            identity: tab_identity.clone(),
                            session_identity: session,
                            title: old.title,
                            source_id,
                            source,
                            has_unsaved_changes: old.has_unsaved_changes,
                        };
                        self.order.push(tab_identity.clone());
                        self.tabs.insert(tab_identity.clone(), tab.clone());
                        if select || self.selected.is_none() {
                            self.selected = Some(tab_identity);
                        }
                        self.revision = self.revision.wrapping_add(1);
                        Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Reattached(tab)))
                    }
                }
            }
            (
                PendingOperation::CloseTab { tab },
                WorkspaceResponse::CloseGuardEvaluated { result, .. },
            ) => {
                self.active_sessions.remove(&tab.session_identity);
                self.active_tabs.remove(&tab.identity);
                if self.disposed {
                    return Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::ControllerDisposed),
                    )));
                }
                match result {
                    Ok(true) => Ok(self.finish_close_tab(tab)),
                    Ok(false) => Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::CloseVetoed),
                    ))),
                    Err(error) => Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::CloseGuardFailed)
                            .error(error),
                    ))),
                }
            }
            (
                PendingOperation::CloseDetached {
                    tab,
                    host,
                    reason,
                    waiting_guard: true,
                },
                WorkspaceResponse::CloseGuardEvaluated { result, .. },
            ) => {
                if self.disposed {
                    self.active_sessions.remove(&tab.session_identity);
                    return Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::ControllerDisposed),
                    )));
                }
                match result {
                    Ok(true) => {
                        self.pending.insert(
                            id,
                            PendingOperation::CloseDetached {
                                tab,
                                host: host.clone(),
                                reason,
                                waiting_guard: false,
                            },
                        );
                        Ok(WorkspaceUpdate::command(
                            WorkspaceCommand::RequestCloseHost {
                                operation: id,
                                host,
                                reason,
                            },
                        ))
                    }
                    Ok(false) => {
                        self.active_sessions.remove(&tab.session_identity);
                        Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                            AppWorkspaceFailure::new(AppWorkspaceFailureCode::CloseVetoed),
                        )))
                    }
                    Err(error) => {
                        self.active_sessions.remove(&tab.session_identity);
                        Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                            AppWorkspaceFailure::new(AppWorkspaceFailureCode::CloseGuardFailed)
                                .error(error),
                        )))
                    }
                }
            }
            (
                PendingOperation::CloseDetached {
                    tab,
                    host,
                    waiting_guard: false,
                    ..
                },
                WorkspaceResponse::HostCloseRequested { result, .. },
            ) => {
                self.active_sessions.remove(&tab.session_identity);
                if self.disposed {
                    return Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::ControllerDisposed),
                    )));
                }
                match result {
                    Ok(true) => Ok(self.finish_close_detached(tab, host)),
                    Ok(false) => Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::HostCloseVetoed),
                    ))),
                    Err(error) => Ok(WorkspaceUpdate::outcome(WorkspaceOutcome::Failed(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::HostCloseFailed)
                            .error(error),
                    ))),
                }
            }
            (operation, _) => {
                self.pending.insert(id, operation);
                Err(WorkspaceProtocolError::UnexpectedResponse)
            }
        }
    }

    /// The host must execute the returned cleanup commands. Pending open-host
    /// results can still be fed to `respond`, which requests rollback.
    pub fn dispose(&mut self) -> WorkspaceUpdate<T> {
        if self.disposed {
            return WorkspaceUpdate::default();
        }
        self.disposed = true;
        self.revision = self.revision.wrapping_add(1);
        let mut update = WorkspaceUpdate::default();
        let tabs: Vec<_> = self
            .tabs
            .values()
            .chain(self.detached.values())
            .cloned()
            .collect();
        for tab in tabs {
            if let Some(command) = self.dispose_source(&tab) {
                update.commands.push(command);
            }
            self.sessions.close(&tab.session_identity);
        }
        for host in self.hosts.values() {
            update
                .commands
                .push(WorkspaceCommand::DisposeHost(host.clone()));
        }
        for (id, operation) in self.pending.iter_mut() {
            if let PendingOperation::Detach(op) = operation {
                if matches!(&op.stage, DetachStage::Attaching) {
                    if let Some(host) = &op.host {
                        update.commands.push(WorkspaceCommand::RollbackPendingHost {
                            operation: *id,
                            host: host.clone(),
                        });
                    }
                    op.stage = DetachStage::RollingBack(
                        AppWorkspaceFailure::new(AppWorkspaceFailureCode::ControllerDisposed)
                            .phase(AppWorkspaceTransferPhase::Rollback),
                    );
                }
            }
        }
        self.tabs.clear();
        self.order.clear();
        self.detached.clear();
        self.detached_order.clear();
        self.hosts.clear();
        self.committed_targets.clear();
        self.selected = None;
        update
    }
}
