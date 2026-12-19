//! Maps control-plane error responses to CLI errors.
//!
//! Error bodies are untrusted and may echo request data, so only short
//! machine-readable codes are read from them; the body itself is never shown.
use crate::error::{Error, Refusal};
use reqwest::{header::RETRY_AFTER, Response};
use serde_json::Value;
use std::time::Duration;

use super::limits::read_limited;

const ERROR_BODY_LIMIT: usize = 64 * 1024;
const PLAN_LIMITS: [&str; 4] = [
    "daily_new",
    "daily_pushes",
    "rate_limited",
    "contract_rollout",
];
const TYPE_FILE_REFUSAL: &str = "belongs to the artifact's type";

/// A write whose transport or server failed may still have been applied.
/// Report it as an unknown outcome so callers check state instead of retrying.
pub(crate) fn uncertain_write(error: Error) -> Error {
    match error {
        Error::Network | Error::Protocol(_) => Error::OutcomeUnknown {
            attempt_id: None,
            retry: crate::error::Retry::None,
        },
        Error::Http { status } if status == 408 || status >= 500 => Error::OutcomeUnknown {
            attempt_id: None,
            retry: crate::error::Retry::None,
        },
        Error::Refused {
            kind: crate::error::Refusal::ServiceUnavailable,
            ..
        } => Error::OutcomeUnknown {
            attempt_id: None,
            retry: crate::error::Retry::None,
        },
        other => other,
    }
}

/// Convert a non-success response into the matching error.
pub(super) async fn error_for(response: Response, idle: Duration) -> Error {
    let status = response.status().as_u16();
    let retry_after = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let body = read_limited(response, ERROR_BODY_LIMIT, idle)
        .await
        .unwrap_or_default();
    classify(status, retry_after, &body)
}

pub(super) fn classify(status: u16, retry_after: Option<u64>, body: &[u8]) -> Error {
    let codes = codes(body);
    let has = |code: &str| codes.iter().any(|c| c == code);
    match status {
        401 => {
            Error::Auth("Claude Code login was rejected. Run claude auth login, then retry".into())
        }
        403 if has("client_update_required") => Error::OutsideContent,
        403 | 404 if has("not_declared") || has("capability_disabled") => Error::NotDeclared,
        409 if has("summon_already_answered") => Error::AlreadyAnswered { retried: false },
        409 if has("publish_settling") => Error::Refused {
            kind: Refusal::PublishSettling,
            retry_after,
        },
        409 | 412 => Error::Conflict,
        422 if contains(body, TYPE_FILE_REFUSAL) => Error::TypeFileLocked,
        429 => match PLAN_LIMITS.iter().find(|limit| has(limit)) {
            Some(limit) => Error::Refused {
                kind: Refusal::PlanLimit((*limit).to_owned()),
                retry_after,
            },
            None => Error::Refused {
                kind: Refusal::RateLimited,
                retry_after,
            },
        },
        503 => Error::Refused {
            kind: Refusal::ServiceUnavailable,
            retry_after,
        },
        _ => Error::Http { status },
    }
}

/// Machine-readable codes an error body carries: `reason`, a string `error`,
/// `code`, and `error.code`.
fn codes(body: &[u8]) -> Vec<String> {
    let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let nested = object.get("error").and_then(|error| error.get("code"));
    ["reason", "error", "code"]
        .iter()
        .filter_map(|key| object.get(*key))
        .chain(nested)
        .filter_map(Value::as_str)
        .filter(|code| is_code(code))
        .map(str::to_owned)
        .collect()
}

fn is_code(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(b))
}

fn contains(body: &[u8], needle: &str) -> bool {
    body.windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(error: Error) -> (String, i32) {
        (error.code().to_owned(), error.exit_code())
    }

    #[test]
    fn statuses_map_to_stable_codes_and_exit_codes() {
        let cases: [(u16, &str, &str, i32); 16] = [
            (
                403,
                r#"{"error":"capability_disabled"}"#,
                "capability_not_declared",
                2,
            ),
            (
                409,
                r#"{"error":"summon_already_answered"}"#,
                "summon_already_answered",
                2,
            ),
            (
                403,
                r#"{"error":"not_declared"}"#,
                "capability_not_declared",
                2,
            ),
            (
                404,
                r#"{"error":{"code":"not_declared"}}"#,
                "capability_not_declared",
                2,
            ),
            (401, "", "authentication_required", 3),
            (
                403,
                r#"{"reason":"client_update_required"}"#,
                "outside_content_restricted",
                1,
            ),
            (403, "", "permission_denied", 1),
            (
                409,
                r#"{"reason":"publish_settling"}"#,
                "publish_settling",
                6,
            ),
            (
                409,
                r#"{"conflict":true,"live":"v2"}"#,
                "version_conflict",
                4,
            ),
            (412, "", "version_conflict", 4),
            (
                422,
                r#"{"error":"this file belongs to the artifact's type and can't be changed here"}"#,
                "type_file_locked",
                2,
            ),
            (422, r#"{"error":"bad"}"#, "remote_error", 1),
            (429, r#"{"error":"daily_pushes"}"#, "plan_limit", 6),
            (429, r#"{"error":{"code":"slow_down"}}"#, "rate_limited", 6),
            (503, "not json", "service_unavailable", 6),
            (500, "", "remote_error", 1),
        ];
        for (status, body, code, exit) in cases {
            assert_eq!(
                kind(classify(status, None, body.as_bytes())),
                (code.to_owned(), exit),
                "HTTP {status} {body}"
            );
        }
    }

    #[test]
    fn retry_after_and_plan_limit_are_reported_without_the_body() {
        let error = classify(
            429,
            Some(30),
            br#"{"error":"daily_new","message":"secret-echo"}"#,
        );
        let json = error.as_json();
        assert_eq!(json["error"]["retry_after_seconds"], 30);
        assert_eq!(json["error"]["limit"], "daily_new");
        assert!(!json.to_string().contains("secret-echo"));
    }

    #[test]
    fn codes_ignore_free_text_and_oversized_values() {
        assert!(codes(br#"{"error":"Something Went Wrong"}"#).is_empty());
        assert!(codes(format!(r#"{{"reason":"{}"}}"#, "a".repeat(65)).as_bytes()).is_empty());
        assert_eq!(
            codes(br#"{"error":{"code":"not_declared"}}"#),
            ["not_declared"]
        );
    }
}
