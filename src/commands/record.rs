//! Operation log entries for remote writes and failures.
use crate::cli::RemoteWrite;
use crate::commands::target;
use crate::config::Project;
use crate::error::{Error, Result};
use crate::id::artifact_id;
use serde_json::Value;

pub(super) fn start(write: &RemoteWrite<'_>) {
    let artifact = match write {
        // Only the parsed ID is recorded, never the input (a URL can carry a query).
        RemoteWrite::Existing(input) => target(*input).ok(),
        // The same lookup as push itself; its errors are reported there.
        RemoteWrite::Source(source) => Project::find(source)
            .ok()
            .flatten()
            .and_then(|project| artifact_id(&project.config.artifact).ok()),
        RemoteWrite::New => None,
    };
    write_start(artifact.as_deref());
}

pub(super) fn write_start(artifact: Option<&str>) {
    tracing::info!(artifact_id = artifact, "write_start");
}

/// A partial failure is an error that still carries the IDs of the work it
/// completed, so they are recorded here as for a success.
pub(super) fn write_end(result: &Result<Value>) {
    let partial = match result {
        Err(error @ Error::Partial { .. }) => Some(error.as_json()),
        _ => None,
    };
    let value = result.as_ref().ok().or(partial.as_ref());
    let field = |key: &str| value.and_then(|v| v.get(key)).and_then(text);
    let nested = |key: &str| {
        let error = value.and_then(|v| v.get("error"));
        error.and_then(|e| e.get(key)).and_then(text)
    };
    let (artifact_id, version) = (field("artifact_id"), field("version"));
    let attempt_id = field("attempt_id").or_else(|| nested("attempt_id"));
    let code = result.as_ref().err().map(|error| error.code().to_owned());
    let (hint, limit) = (nested("hint"), nested("limit"));
    let retry_after_seconds = nested("retry_after_seconds");
    let ok = result.is_ok();
    macro_rules! end {
        ($level:ident) => {
            tracing::$level!(
                ok,
                artifact_id = artifact_id.as_deref(),
                version = version.as_deref(),
                attempt_id = attempt_id.as_deref(),
                code = code.as_deref(),
                hint = hint.as_deref(),
                retry_after_seconds = retry_after_seconds.as_deref(),
                limit = limit.as_deref(),
                "write_end"
            )
        };
    }
    if ok {
        end!(info);
    } else {
        end!(error);
    }
}

/// Only these fields of the `--json` error are recorded. A message can echo
/// rejected input, such as a URL with a token, and paths name local files.
pub fn failure(error: &Error) {
    let value = error.as_json();
    let field = |key: &str| value["error"].get(key).and_then(text);
    tracing::error!(
        exit = error.exit_code(),
        code = field("code").as_deref(),
        hint = field("hint").as_deref(),
        attempt_id = field("attempt_id").as_deref(),
        reserved_artifact_id = field("reserved_artifact_id").as_deref(),
        retry_after_seconds = field("retry_after_seconds").as_deref(),
        limit = field("limit").as_deref(),
        applied_versions = field("applied_versions").as_deref(),
        "error"
    );
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Array(items) => Some(items.iter().filter_map(text).collect::<Vec<_>>().join(",")),
        Value::Null | Value::Object(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log::tests::fixtures::{capture, contents};
    use serde_json::json;

    #[test]
    fn a_partial_failure_records_what_to_do_next_but_no_message() {
        let directory = tempfile::tempdir().unwrap();
        let _guard = capture(directory.path(), false);
        let cause = Error::OutcomeUnknown {
            attempt_id: Some("a-1".into()),
            retry: crate::error::Retry::CheckAssets,
        };
        let result = json!({"artifact_id": "art-1", "failed_file": "secret-path"});
        write_end(&Err(cause.partial(result)));
        let log = contents(directory.path());
        let expected = r#"ok=false artifact_id="art-1" attempt_id="a-1" code="outcome_unknown" hint="Do not rerun"#;
        assert!(log.contains(expected), "{log}");
        assert!(!log.contains("secret-path"), "{log}");
        assert!(!log.contains("may or may not"), "{log}");
    }
}
