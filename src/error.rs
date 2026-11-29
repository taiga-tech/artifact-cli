use serde_json::{json, Value};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Auth(String),
    #[error("{0}")]
    Validation(String),
    #[error("{0}")]
    Config(String),
    #[error("File operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Unexpected Artifact API response: {0}")]
    Protocol(String),
    #[error("Network request failed. Check connectivity and retry.")]
    Network,
    #[error("Artifact API returned HTTP {status}.")]
    Http { status: u16 },
    #[error(
        "The remote artifact changed. Pull it to a new directory, compare changes, and retry."
    )]
    Conflict,
    #[error("This artifact contains content written outside your organization. The service serves it only to Claude Code, which isolates that content, so this CLI cannot read it. Open it in the browser or in Claude Code.")]
    OutsideContent,
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Auth(_) => "authentication_required",
            Self::Validation(_) => "invalid_input",
            Self::Config(_) => "configuration_error",
            Self::Io(_) => "filesystem_error",
            Self::Protocol(_) => "unexpected_response",
            Self::Network => "network_error",
            Self::Http { status: 401 } => "authentication_required",
            Self::Http { status: 403 } => "permission_denied",
            Self::Http { status: 404 } => "not_found",
            Self::Http { .. } => "remote_error",
            Self::Conflict => "version_conflict",
            Self::OutsideContent => "outside_content_restricted",
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Validation(_) | Self::Config(_) => 2,
            Self::Auth(_) | Self::Http { status: 401 } => 3,
            Self::Conflict => 4,
            _ => 1,
        }
    }

    pub fn as_json(&self) -> Value {
        let mut value =
            json!({"ok": false, "error": {"code": self.code(), "message": self.to_string()}});
        if matches!(self, Self::Auth(_) | Self::Http { status: 401 }) {
            value["error"]["hint"] = json!("Run claude auth login using the same CLAUDE_CONFIG_DIR, then retry. This CLI does not refresh credentials.");
        }
        value
    }
}
