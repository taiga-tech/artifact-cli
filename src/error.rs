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
    /// A write was sent but its result is unknown; it may or may not have been applied.
    #[error("The write may or may not have been applied. Check artifact history before retrying.")]
    OutcomeUnknown {
        attempt_id: Option<String>,
        resendable: bool,
    },
    /// The service answered that it refused the request for now or a limit was reached.
    #[error("{}", .kind.message())]
    Refused {
        kind: Refusal,
        retry_after: Option<u64>,
    },
    #[error("A file belongs to the artifact's type and cannot be changed here.")]
    TypeFileLocked,
}

/// Why the service refused a request without applying it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// An earlier send of the same publish landed and is still being stored.
    PublishSettling,
    /// A plan cap such as `daily_new`, `daily_pushes`, `rate_limited` or `contract_rollout`.
    PlanLimit(String),
    RateLimited,
    ServiceUnavailable,
}

impl Refusal {
    fn code(&self) -> &'static str {
        match self {
            Self::PublishSettling => "publish_settling",
            Self::PlanLimit(_) => "plan_limit",
            Self::RateLimited => "rate_limited",
            Self::ServiceUnavailable => "service_unavailable",
        }
    }

    fn message(&self) -> String {
        match self {
            Self::PublishSettling => "An earlier send of this publish reached the service and is still being stored. Wait, then check artifact history or resend the same attempt.".into(),
            Self::PlanLimit(limit) => format!("The service refused the request because a plan limit was reached ({limit})."),
            Self::RateLimited => "The service is rate limiting requests. Wait, then retry.".into(),
            Self::ServiceUnavailable => "The service is temporarily unavailable. Wait, then retry.".into(),
        }
    }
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
            Self::OutcomeUnknown { .. } => "outcome_unknown",
            Self::Refused { kind, .. } => kind.code(),
            Self::TypeFileLocked => "type_file_locked",
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Validation(_) | Self::Config(_) | Self::TypeFileLocked => 2,
            Self::Auth(_) | Self::Http { status: 401 } => 3,
            Self::Conflict => 4,
            Self::OutcomeUnknown { .. } => 5,
            Self::Refused { .. } => 6,
            _ => 1,
        }
    }

    pub fn as_json(&self) -> Value {
        let mut value =
            json!({"ok": false, "error": {"code": self.code(), "message": self.to_string()}});
        if matches!(self, Self::Auth(_) | Self::Http { status: 401 }) {
            value["error"]["hint"] = json!("Run claude auth login using the same CLAUDE_CONFIG_DIR, then retry. This CLI does not refresh credentials.");
        }
        match self {
            Self::OutcomeUnknown {
                attempt_id,
                resendable,
            } => {
                value["error"]["attempt_id"] = json!(attempt_id);
                value["error"]["hint"] = json!(if *resendable {
                    "Do not rerun the same command. Check artifact history, or run push again with --resend-attempt <attempt_id> to resend this attempt safely."
                } else {
                    "Do not rerun the same command. Check artifact info, share, list or history to see whether the write was applied."
                });
            }
            Self::Refused { kind, retry_after } => {
                value["error"]["retry_after_seconds"] = json!(retry_after);
                if let Refusal::PlanLimit(limit) = kind {
                    value["error"]["limit"] = json!(limit);
                }
            }
            _ => {}
        }
        value
    }
}
