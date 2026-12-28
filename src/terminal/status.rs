//! What a session reports about itself. Kept as data and rendered to text
//! only where it is shown, so no logic depends on a translated string.
use crate::i18n::Text;

/// How a status should be coloured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Busy,
    Error,
}

/// A short message for the status line of the attached terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub tone: Tone,
    pub text: String,
}
impl Notice {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            tone: Tone::Ok,
            text: text.into(),
        }
    }
    pub fn busy(text: impl Into<String>) -> Self {
        Self {
            tone: Tone::Busy,
            text: text.into(),
        }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            tone: Tone::Error,
            text: text.into(),
        }
    }
}

/// The state of a session as listed in the dashboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionStatus {
    Waiting,
    /// Asking the remote agent whether the saved shell still exists.
    Checking,
    EndedOnServer,
    Running,
    /// `ssh` exited; carries its exit status.
    Exited(String),
    /// An operating-system error while watching the process.
    Io(String),
    /// Seconds until the next reconnection attempt.
    RetryIn(u64),
    Saved,
    /// Detached from the terminal while its SSH transport stays open.
    SavedConnected,
    RestorePaused,
    CheckFailed(String),
    ResumeFailed {
        code: Option<u32>,
        detail: String,
    },
}
impl SessionStatus {
    pub fn tone(&self) -> Tone {
        match self {
            Self::Exited(_) | Self::Io(_) | Self::CheckFailed(_) | Self::ResumeFailed { .. } => {
                Tone::Error
            }
            Self::Checking | Self::RetryIn(_) => Tone::Busy,
            _ => Tone::Ok,
        }
    }
    pub fn text(&self, text: &Text) -> String {
        let t = &text.status;
        match self {
            Self::Waiting => t.waiting.into(),
            Self::Checking => t.checking.into(),
            Self::EndedOnServer => t.ended_on_server.into(),
            Self::Running => t.running.into(),
            Self::Exited(status) => format!("ssh: {status}"),
            Self::Io(error) => error.clone(),
            Self::RetryIn(seconds) => (t.session_retry_in)(*seconds),
            Self::Saved => t.saved.into(),
            Self::SavedConnected => t.saved_connected.into(),
            Self::RestorePaused => t.restore_paused.into(),
            Self::CheckFailed(error) => (t.check_failed)(error),
            Self::ResumeFailed { code, detail } => (t.resume_failed)(*code, detail),
        }
    }
}
