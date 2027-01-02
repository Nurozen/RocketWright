use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Why a CAD request failed. Codes keep their meaning once released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CadErrorCode {
    // ---- raised by the parent ----
    /// No worker program is installed, or it cannot be started.
    #[serde(rename = "cad_unavailable")]
    Unavailable,
    /// The request ran past its deadline and the worker was killed.
    #[serde(rename = "cad_deadline")]
    Deadline,
    /// The worker went over its memory limit and was killed.
    #[serde(rename = "cad_memory")]
    Memory,
    /// The worker ended (a panic, a crash, a signal) before it answered.
    #[serde(rename = "cad_worker_died")]
    WorkerDied,
    /// The worker answered something that is not a reply to the request, or has
    /// no answer it could send: one with a number that is not finite.
    #[serde(rename = "cad_bad_reply")]
    BadReply,
    /// A newer preview took this one's place before it started.
    #[serde(rename = "cad_superseded")]
    Superseded,
    // ---- raised by either side ----
    #[serde(rename = "cad_protocol_mismatch")]
    ProtocolMismatch,
    #[serde(rename = "cad_pin_mismatch")]
    PinMismatch,
    /// A request or a result is larger than a frame may be.
    #[serde(rename = "cad_too_large")]
    TooLarge,
    // ---- raised by the worker ----
    /// The worker cannot read the request or does not know its kind.
    #[serde(rename = "cad_bad_request")]
    BadRequest,
}

impl CadErrorCode {
    /// The code on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            CadErrorCode::Unavailable => "cad_unavailable",
            CadErrorCode::Deadline => "cad_deadline",
            CadErrorCode::Memory => "cad_memory",
            CadErrorCode::WorkerDied => "cad_worker_died",
            CadErrorCode::BadReply => "cad_bad_reply",
            CadErrorCode::Superseded => "cad_superseded",
            CadErrorCode::ProtocolMismatch => "cad_protocol_mismatch",
            CadErrorCode::PinMismatch => "cad_pin_mismatch",
            CadErrorCode::TooLarge => "cad_too_large",
            CadErrorCode::BadRequest => "cad_bad_request",
        }
    }
}

impl fmt::Display for CadErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A coded failure, from the worker or from the parent that runs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct CadError {
    pub code: CadErrorCode,
    pub message: String,
    /// What the reader can do about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Facts for a bug report or a program (exit status, stderr, ids).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Box<Value>>,
}

impl CadError {
    /// The hint on every error that a (re)built worker fixes.
    pub const BUILD_HINT: &str =
        "build the CAD worker with `make cad-worker`, or set RW_CAD_WORKER to its path";

    pub fn new(code: CadErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
            detail: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn with_detail(mut self, detail: Value) -> Self {
        self.detail = Some(Box::new(detail));
        self
    }
}
