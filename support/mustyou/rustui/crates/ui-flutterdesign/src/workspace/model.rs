use std::collections::HashMap;

macro_rules! identity {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct $name(pub String);
        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.into())
            }
        }
    };
}
identity!(AppSessionIdentity);
identity!(AppWorkspaceTabIdentity);
identity!(AppWorkspaceHostIdentity);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AppWorkspaceTransferIdentity(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppSessionAttachment {
    Attached,
    Detached,
    Closed,
}

#[derive(Debug)]
pub struct AppDetachableSession<T> {
    pub identity: AppSessionIdentity,
    source_id: String,
    source: Option<T>,
    attachment: AppSessionAttachment,
    revision: u64,
}

impl<T> AppDetachableSession<T> {
    pub fn new(identity: AppSessionIdentity, source_id: String, source: T) -> Self {
        Self {
            identity,
            source_id,
            source: Some(source),
            attachment: AppSessionAttachment::Attached,
            revision: 0,
        }
    }
    pub fn source_id(&self) -> &str {
        &self.source_id
    }
    pub fn source(&self) -> Option<&T> {
        self.source.as_ref()
    }
    pub fn attachment(&self) -> AppSessionAttachment {
        self.attachment
    }
    pub fn source_available(&self) -> bool {
        self.source.is_some()
    }
    /// 会话变化时递增，供宿主在需要时刷新对应视图。
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn detach(&mut self) {
        if self.attachment != AppSessionAttachment::Closed {
            self.attachment = AppSessionAttachment::Detached;
            self.revision = self.revision.wrapping_add(1);
        }
    }
    pub fn mark_source_removed(&mut self) {
        if self.attachment != AppSessionAttachment::Closed && self.source.is_some() {
            self.source = None;
            self.revision = self.revision.wrapping_add(1);
        }
    }
    pub fn reattach(&mut self, source_id: String, source: T) {
        if self.attachment != AppSessionAttachment::Closed {
            self.source_id = source_id;
            self.source = Some(source);
            self.attachment = AppSessionAttachment::Attached;
            self.revision = self.revision.wrapping_add(1);
        }
    }
    pub fn close_detached_window(&mut self) {
        if self.attachment == AppSessionAttachment::Detached {
            self.close();
        }
    }
    pub fn close(&mut self) {
        if self.attachment == AppSessionAttachment::Closed {
            return;
        }
        self.attachment = AppSessionAttachment::Closed;
        self.source = None;
        self.revision = self.revision.wrapping_add(1);
    }
}

#[derive(Debug)]
pub struct AppDetachableSessionRegistry<T> {
    sessions: HashMap<AppSessionIdentity, AppDetachableSession<T>>,
    order: Vec<AppSessionIdentity>,
    revision: u64,
}

impl<T> Default for AppDetachableSessionRegistry<T> {
    fn default() -> Self {
        Self {
            sessions: HashMap::new(),
            order: Vec::new(),
            revision: 0,
        }
    }
}
impl<T> AppDetachableSessionRegistry<T> {
    pub fn new() -> Self {
        Self::default()
    }
    /// 对应 Flutter 注册表的变更通知，宿主可比较版本以发现更新。
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn sessions(&self) -> impl Iterator<Item = &AppDetachableSession<T>> {
        self.order
            .iter()
            .filter_map(|identity| self.sessions.get(identity))
    }
    pub fn get(&self, identity: &AppSessionIdentity) -> Option<&AppDetachableSession<T>> {
        self.sessions.get(identity)
    }
    pub fn attach(
        &mut self,
        identity: AppSessionIdentity,
        source_id: String,
        source: T,
    ) -> &AppDetachableSession<T> {
        use std::collections::hash_map::Entry;
        self.revision = self.revision.wrapping_add(1);
        if !self.sessions.contains_key(&identity) {
            self.order.push(identity.clone());
        }
        match self.sessions.entry(identity.clone()) {
            Entry::Occupied(mut entry) => {
                entry.get_mut().reattach(source_id, source);
                entry.into_mut()
            }
            Entry::Vacant(entry) => {
                entry.insert(AppDetachableSession::new(identity, source_id, source))
            }
        }
    }
    pub fn detach(&mut self, identity: &AppSessionIdentity) {
        if let Some(session) = self.sessions.get_mut(identity) {
            session.detach();
        }
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn remove_source(&mut self, source_id: &str) {
        for session in self.sessions.values_mut() {
            if session.source_id == source_id {
                session.mark_source_removed();
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn reattach(
        &mut self,
        identity: &AppSessionIdentity,
        source_id: String,
        source: T,
    ) -> Option<&AppDetachableSession<T>> {
        let session = self.sessions.get_mut(identity)?;
        session.reattach(source_id, source);
        self.revision = self.revision.wrapping_add(1);
        Some(session)
    }
    pub fn close_detached_window(&mut self, identity: &AppSessionIdentity) -> bool {
        if self
            .sessions
            .get(identity)
            .is_none_or(|session| session.attachment != AppSessionAttachment::Detached)
        {
            return false;
        }
        if let Some(mut session) = self.sessions.remove(identity) {
            session.close_detached_window();
            self.order.retain(|entry| entry != identity);
        }
        self.revision = self.revision.wrapping_add(1);
        true
    }
    pub fn close(&mut self, identity: &AppSessionIdentity) -> bool {
        if let Some(mut session) = self.sessions.remove(identity) {
            session.close();
            self.order.retain(|entry| entry != identity);
            self.revision = self.revision.wrapping_add(1);
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppWorkspaceWindowSize {
    pub width: f64,
    pub height: f64,
}
impl Default for AppWorkspaceWindowSize {
    fn default() -> Self {
        Self {
            width: 1301.0,
            height: 855.0,
        }
    }
}
impl AppWorkspaceWindowSize {
    pub fn clamp_to(self, constraints: AppWorkspaceWindowConstraints) -> Self {
        Self {
            width: self.width.max(constraints.minimum_width),
            height: self.height.max(constraints.minimum_height),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AppWorkspaceWindowConstraints {
    pub minimum_width: f64,
    pub minimum_height: f64,
}
impl Default for AppWorkspaceWindowConstraints {
    fn default() -> Self {
        Self {
            minimum_width: 720.0,
            minimum_height: 560.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWorkspaceTab<T> {
    pub identity: AppWorkspaceTabIdentity,
    pub session_identity: AppSessionIdentity,
    pub title: String,
    pub source_id: String,
    /// This is an identity-preserving handle. Use `Arc<T>` for mutable or
    /// stateful sources so tab/session/host clones refer to the same resource.
    pub source: T,
    pub has_unsaved_changes: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppWorkspaceTransferPhase {
    Reserve,
    OpenPendingHost,
    SourceRemove,
    Attach,
    Rollback,
    Committed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppWorkspaceFailureCode {
    ControllerDisposed,
    TabNotFound,
    SessionNotFound,
    DetachedSessionNotFound,
    DuplicateTabIdentity,
    DuplicateSessionIdentity,
    DuplicateSourceId,
    InvalidSelectedIdentity,
    DuplicateTarget,
    HostTargetMismatch,
    TransferInProgress,
    InvalidReorderIndex,
    CloseVetoed,
    CloseGuardFailed,
    HostOpenFailed,
    HostAttachFailed,
    HostCloseVetoed,
    HostCloseFailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppWorkspaceCloseReason {
    Tab,
    DetachedWindow,
    Reattach,
    ApplicationShutdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWorkspaceFailure {
    pub code: AppWorkspaceFailureCode,
    pub phase: Option<AppWorkspaceTransferPhase>,
    pub error: Option<String>,
    pub rollback_error: Option<String>,
}
impl AppWorkspaceFailure {
    pub fn new(code: AppWorkspaceFailureCode) -> Self {
        Self {
            code,
            phase: None,
            error: None,
            rollback_error: None,
        }
    }
    pub fn phase(mut self, phase: AppWorkspaceTransferPhase) -> Self {
        self.phase = Some(phase);
        self
    }
    pub fn error(mut self, error: String) -> Self {
        self.error = Some(error);
        self
    }
}
pub type AppWorkspaceOperationResult<V> = Result<V, AppWorkspaceFailure>;

#[derive(Clone, Debug, PartialEq)]
pub struct AppWorkspacePendingHostRequest<T> {
    pub transfer_identity: AppWorkspaceTransferIdentity,
    pub target_identity: AppWorkspaceHostIdentity,
    pub tab: AppWorkspaceTab<T>,
    pub window_size: AppWorkspaceWindowSize,
    pub constraints: AppWorkspaceWindowConstraints,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppWorkspacePendingHost {
    pub identity: AppWorkspaceHostIdentity,
    pub token: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppWorkspaceReorderReceipt {
    pub from_index: usize,
    pub to_index: usize,
    pub changed: bool,
}

#[derive(Clone, Debug)]
pub enum WorkspaceCommand<T> {
    OpenPendingHost(AppWorkspacePendingHostRequest<T>),
    AttachPendingHost {
        host: AppWorkspacePendingHost,
        request: AppWorkspacePendingHostRequest<T>,
    },
    RollbackPendingHost {
        operation: AppWorkspaceTransferIdentity,
        host: AppWorkspacePendingHost,
    },
    RequestCloseHost {
        operation: AppWorkspaceTransferIdentity,
        host: AppWorkspacePendingHost,
        reason: AppWorkspaceCloseReason,
    },
    EvaluateCloseGuard {
        operation: AppWorkspaceTransferIdentity,
        tab: AppWorkspaceTab<T>,
        reason: AppWorkspaceCloseReason,
    },
    DisposeHost(AppWorkspacePendingHost),
    DisposeSource {
        session: AppSessionIdentity,
        source: T,
    },
}

#[derive(Clone, Debug)]
pub enum WorkspaceResponse {
    PendingHostOpened {
        operation: AppWorkspaceTransferIdentity,
        result: Result<AppWorkspacePendingHost, String>,
    },
    PendingHostAttached {
        operation: AppWorkspaceTransferIdentity,
        result: Result<(), String>,
    },
    PendingHostRolledBack {
        operation: AppWorkspaceTransferIdentity,
        result: Result<(), String>,
    },
    CloseGuardEvaluated {
        operation: AppWorkspaceTransferIdentity,
        result: Result<bool, String>,
    },
    HostCloseRequested {
        operation: AppWorkspaceTransferIdentity,
        result: Result<bool, String>,
    },
}

#[derive(Clone, Debug)]
pub enum WorkspaceOutcome<T> {
    Detached {
        session: AppSessionIdentity,
        host: AppWorkspacePendingHost,
        transfer: AppWorkspaceTransferIdentity,
    },
    Reattached(AppWorkspaceTab<T>),
    Closed(AppSessionIdentity),
    Failed(AppWorkspaceFailure),
}

#[derive(Clone, Debug)]
pub struct WorkspaceUpdate<T> {
    pub commands: Vec<WorkspaceCommand<T>>,
    pub outcome: Option<WorkspaceOutcome<T>>,
}
impl<T> Default for WorkspaceUpdate<T> {
    fn default() -> Self {
        Self {
            commands: Vec::new(),
            outcome: None,
        }
    }
}
impl<T> WorkspaceUpdate<T> {
    pub(crate) fn command(command: WorkspaceCommand<T>) -> Self {
        Self {
            commands: vec![command],
            outcome: None,
        }
    }
    pub(crate) fn outcome(outcome: WorkspaceOutcome<T>) -> Self {
        Self {
            commands: Vec::new(),
            outcome: Some(outcome),
        }
    }
}
