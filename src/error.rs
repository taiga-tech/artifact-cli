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
        retry: Retry,
    },
    /// The service answered that it refused the request for now or a limit was reached.
    #[error("{}", .kind.message())]
    Refused {
        kind: Refusal,
        retry_after: Option<u64>,
    },
    #[error("A file belongs to the artifact's type and cannot be changed here.")]
    TypeFileLocked,
    #[error(
        "The artifact's published version does not declare the capability this operation needs."
    )]
    NotDeclared,
    /// `retried`: the refused reply resent an `--id`, so the first send may have posted.
    #[error("Claude has already answered every request on this thread. A person must send it to Claude again before another reply.")]
    AlreadyAnswered { retried: bool },
    #[error("The document changed since --if-version, or it exists and the write needs --if-version. Read it with db get, then retry with its version.")]
    DocumentConflict,
    /// A change split into several writes stopped part-way. The earlier parts are live.
    #[error("{cause} The change was split into several writes and stopped part-way. Already live (in order): {}. {} paths are not confirmed; --json lists them.", applied_versions.join(", "), pending_paths.len())]
    SplitStopped {
        cause: Box<Error>,
        applied_versions: Vec<String>,
        pending_paths: Vec<String>,
    },
    /// A create that staged its files failed after the service reserved an ID.
    #[error("{cause} The service reserved the artifact ID {artifact_id} for this create. Run info {artifact_id} to see whether it was created; do not rerun create until you know.")]
    StagedCreate {
        cause: Box<Error>,
        artifact_id: String,
    },
    /// The remote write succeeded but the local project state could not be saved.
    #[error("{0}")]
    LocalStateNotSaved(Box<Error>),
    #[error("The resent attempt had already been applied, but its files could not be confirmed to match the local source.")]
    ReplayDiffers,
    /// A command stopped part-way. `result` holds the work already done.
    /// `created` marks a failure after an artifact was created: rerunning would
    /// create another one, so the exit code never invites a retry.
    #[error("{}", if *created { format!("The artifact was created, but a follow-up step failed ({}). Do not rerun create.", cause.code()) } else { cause.to_string() })]
    Partial {
        cause: Box<Error>,
        result: Value,
        created: bool,
    },
}

/// How a write with an unknown outcome can be retried safely.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retry {
    /// Not resendable: check state before acting again.
    None,
    /// `push --resend-attempt <attempt_id>` resends the same deploy attempt.
    PushResend,
    /// `comments reply --id <attempt_id>` resends the same reply.
    CommentId,
    /// Not resendable; `assets list` shows whether the change was applied.
    CheckAssets,
    /// Not resendable; `db get` shows whether the write was applied.
    CheckDocument,
    /// `db edit --idem <attempt_id>` with the same arguments replays the edit.
    DbEditIdem,
    /// Not resendable; `history` and `file list` show whether the change was applied.
    CheckFiles,
    /// Not resendable; `info` on the reserved artifact ID shows whether it was created.
    CheckInfo,
}

impl Retry {
    fn hint(self) -> &'static str {
        match self {
            Self::None => "Do not rerun the same command. Check artifact info, share, list or history to see whether the write was applied.",
            Self::PushResend => "Do not rerun the same command. Check artifact history, or run push again with --resend-attempt <attempt_id> to resend this attempt safely.",
            Self::CheckDocument => "Do not rerun the same command. Read the document with db get to see whether the write was applied; retry only if it was not, and use the version you read. An edit that was applied must not be repeated.",
            Self::DbEditIdem => "Read the document with db get to see whether the edit was applied. To settle it either way, rerun the same db edit command with identical arguments and --idem <attempt_id>: the service answers a repeated token with the first result instead of applying the edit again. Do not rerun it without --idem, and do not change its arguments.",
            Self::CheckFiles => "Do not rerun the same command and do not use push --resend-attempt. Run history and file list to see whether the change was applied, and make the change again from the version you find there only if the change is not already applied; a replacement whose new text still contains the old text must not be applied twice.",
            Self::CheckInfo => "Do not rerun create. Run info on the reserved artifact ID (see reserved_artifact_id) and history to see whether it was created; if it was, use that artifact instead of creating another.",
            Self::CheckAssets => "Do not rerun the same command. Run assets list and compare sha256 values to see whether the change was applied.",
            Self::CommentId => "Do not rerun the same command without --id. Run comments list --thread <thread> to see whether a Claude reply is there. If not, rerun comments reply with --id <attempt_id>; the service is expected to answer a repeated --id with replayed or summon_already_answered instead of posting twice (not confirmed against the live service).",
        }
    }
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
            Self::NotDeclared => "capability_not_declared",
            Self::AlreadyAnswered { .. } => "summon_already_answered",
            Self::DocumentConflict => "version_conflict",
            Self::LocalStateNotSaved(_) => "local_metadata_write_failed",
            Self::ReplayDiffers => "replay_differs",
            Self::SplitStopped { cause, .. }
            | Self::StagedCreate { cause, .. }
            | Self::Partial { cause, .. } => cause.code(),
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Validation(_)
            | Self::Config(_)
            | Self::TypeFileLocked
            | Self::NotDeclared
            | Self::AlreadyAnswered { .. } => 2,
            Self::Auth(_) | Self::Http { status: 401 } => 3,
            Self::Conflict | Self::DocumentConflict => 4,
            Self::OutcomeUnknown { .. } => 5,
            Self::SplitStopped { cause, .. }
            | Self::StagedCreate { cause, .. }
            | Self::Partial {
                cause,
                created: false,
                ..
            } => cause.exit_code(),
            Self::Partial { created: true, .. } => 1,
            Self::Refused { .. } => 6,
            _ => 1,
        }
    }

    /// Wrap this error as the cause of a command that stopped after `result`.
    pub fn partial(self, result: Value) -> Self {
        Self::Partial {
            cause: Box::new(self),
            result,
            created: false,
        }
    }

    /// Wrap this error as a failure after an artifact was created.
    pub fn after_create(self, result: Value) -> Self {
        Self::Partial {
            cause: Box::new(self),
            result,
            created: true,
        }
    }

    pub fn as_json(&self) -> Value {
        if let Self::Partial {
            cause,
            result,
            created,
        } = self
        {
            let mut value = result.clone();
            value["ok"] = json!(false);
            value["error"] = cause.as_json()["error"].clone();
            if *created {
                value["error"]["message"] = json!(self.to_string());
                value["error"]["hint"] = json!("Do not rerun create: the artifact exists. Use artifact_id from this result to finish the remaining step.");
            }
            return value;
        }
        if let Self::SplitStopped {
            cause,
            applied_versions,
            pending_paths,
        } = self
        {
            let mut value = cause.as_json();
            value["error"]["message"] = json!(self.to_string());
            value["error"]["applied_versions"] = json!(applied_versions);
            value["error"]["pending_paths"] = json!(pending_paths);
            return value;
        }
        if let Self::StagedCreate { cause, artifact_id } = self {
            let mut value = cause.as_json();
            value["error"]["message"] = json!(self.to_string());
            value["error"]["reserved_artifact_id"] = json!(artifact_id);
            return value;
        }
        let mut value =
            json!({"ok": false, "error": {"code": self.code(), "message": self.to_string()}});
        if matches!(self, Self::Auth(_) | Self::Http { status: 401 }) {
            value["error"]["hint"] = json!("Run claude auth login using the same CLAUDE_CONFIG_DIR, then retry. This CLI does not refresh credentials.");
        }
        match self {
            Self::NotDeclared => {
                value["error"]["hint"] = json!(
                    "Declare the capability the operation uses (for example push --capability user, or --capability assets for the asset store), then retry."
                );
            }
            Self::AlreadyAnswered { retried: true } => {
                value["error"]["hint"] = json!("This retry may have been refused because the earlier attempt was posted. Run comments list --thread <thread> to see whether a Claude reply is there before acting again.");
            }
            Self::OutcomeUnknown { attempt_id, retry } => {
                value["error"]["attempt_id"] = json!(attempt_id);
                value["error"]["hint"] = json!(retry.hint());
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
