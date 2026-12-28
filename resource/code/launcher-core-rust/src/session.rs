use crate::engine_contract::{EngineError, EngineErrorCode};
use crate::platform::RuntimeAdapter;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineSessionState {
    Created,
    Starting,
    Running,
    Cancelling,
    Completed,
    Failed,
    TimedOut,
    Cancelled,
    CleaningUp,
    CleanupFailed,
    Cleaned,
}

impl EngineSessionState {
    pub const fn is_terminal_before_cleanup(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::TimedOut | Self::Cancelled | Self::CleanupFailed
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum EngineEventKind {
    StateChanged {
        from: EngineSessionState,
        to: EngineSessionState,
    },
    CancelRequested,
    Timeout {
        timeout_ms: u64,
    },
    Error(EngineError),
    CleanupStarted,
    CleanupFinished,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct EngineEvent {
    pub sequence: u64,
    pub session_id: String,
    pub kind: EngineEventKind,
}

#[derive(Clone, Debug)]
pub struct EngineSession {
    id: String,
    state: EngineSessionState,
    events: Vec<EngineEvent>,
    next_sequence: u64,
}

impl EngineSession {
    pub fn new(id: impl Into<String>) -> Result<Self, EngineError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(EngineError::lifecycle("session id must be non-empty"));
        }
        Ok(Self {
            id,
            state: EngineSessionState::Created,
            events: Vec::new(),
            next_sequence: 1,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub const fn state(&self) -> EngineSessionState {
        self.state
    }

    pub fn events(&self) -> &[EngineEvent] {
        &self.events
    }

    pub fn start(&mut self) -> Result<(), EngineError> {
        self.transition(EngineSessionState::Created, EngineSessionState::Starting)
    }

    pub fn mark_running(&mut self) -> Result<(), EngineError> {
        self.transition(EngineSessionState::Starting, EngineSessionState::Running)
    }

    pub fn request_cancel(&mut self) -> Result<(), EngineError> {
        if !matches!(
            self.state,
            EngineSessionState::Starting | EngineSessionState::Running
        ) {
            return Err(self.invalid_transition("request_cancel"));
        }
        self.push(EngineEventKind::CancelRequested);
        self.set_state(EngineSessionState::Cancelling);
        Ok(())
    }

    pub fn mark_cancelled(&mut self) -> Result<(), EngineError> {
        self.transition(
            EngineSessionState::Cancelling,
            EngineSessionState::Cancelled,
        )
    }

    pub fn mark_timeout(&mut self, timeout_ms: u64) -> Result<(), EngineError> {
        if timeout_ms == 0
            || !matches!(
                self.state,
                EngineSessionState::Starting
                    | EngineSessionState::Running
                    | EngineSessionState::Cancelling
            )
        {
            return Err(self.invalid_transition("mark_timeout"));
        }
        self.push(EngineEventKind::Timeout { timeout_ms });
        self.set_state(EngineSessionState::TimedOut);
        Ok(())
    }

    pub fn complete(&mut self) -> Result<(), EngineError> {
        self.transition(EngineSessionState::Running, EngineSessionState::Completed)
    }

    pub fn fail(&mut self, error: EngineError) -> Result<(), EngineError> {
        if !matches!(
            self.state,
            EngineSessionState::Starting
                | EngineSessionState::Running
                | EngineSessionState::Cancelling
        ) {
            return Err(self.invalid_transition("fail"));
        }
        self.push(EngineEventKind::Error(error));
        self.set_state(EngineSessionState::Failed);
        Ok(())
    }

    pub fn cleanup(&mut self, runtime: &mut impl RuntimeAdapter) -> Result<(), EngineError> {
        if self.state == EngineSessionState::Cleaned {
            return Ok(());
        }
        if !self.state.is_terminal_before_cleanup() {
            return Err(self.invalid_transition("cleanup"));
        }
        self.push(EngineEventKind::CleanupStarted);
        self.set_state(EngineSessionState::CleaningUp);
        match runtime.cleanup_runtime(&self.id) {
            Ok(()) => {
                self.push(EngineEventKind::CleanupFinished);
                self.set_state(EngineSessionState::Cleaned);
                Ok(())
            }
            Err(error) => {
                let cleanup_error = EngineError::new(
                    EngineErrorCode::Cleanup,
                    format!("session {} cleanup failed: {}", self.id, error.message),
                );
                self.push(EngineEventKind::Error(cleanup_error.clone()));
                self.set_state(EngineSessionState::CleanupFailed);
                Err(cleanup_error)
            }
        }
    }

    fn transition(
        &mut self,
        expected: EngineSessionState,
        next: EngineSessionState,
    ) -> Result<(), EngineError> {
        if self.state != expected {
            return Err(self.invalid_transition("transition"));
        }
        self.set_state(next);
        Ok(())
    }

    fn set_state(&mut self, next: EngineSessionState) {
        let from = self.state;
        self.state = next;
        self.push(EngineEventKind::StateChanged { from, to: next });
    }

    fn push(&mut self, kind: EngineEventKind) {
        let event = EngineEvent {
            sequence: self.next_sequence,
            session_id: self.id.clone(),
            kind,
        };
        self.next_sequence += 1;
        self.events.push(event);
    }

    fn invalid_transition(&self, action: &str) -> EngineError {
        EngineError::lifecycle(format!(
            "session {} cannot {action} from {:?}",
            self.id, self.state
        ))
    }
}
