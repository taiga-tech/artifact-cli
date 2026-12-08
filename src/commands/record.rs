//! Operation log entries for remote writes and failures.
use crate::cli::RemoteWrite;
use crate::commands::target;
use crate::error::{Error, Result};
use crate::log;
use serde_json::Value;

pub(super) fn start(write: &RemoteWrite<'_>) {
    let artifact = match write {
        // Only the parsed ID is recorded, never the input (a URL can carry a query).
        RemoteWrite::Existing(input) => target(*input).ok(),
        RemoteWrite::New => None,
    };
    write_start(artifact.as_deref());
}

pub(super) fn write_start(artifact: Option<&str>) {
    let fields: Vec<_> = artifact.map(|id| ("artifact", id)).into_iter().collect();
    log::info("write_start", &fields);
}

/// A result with `ok: false` exits 1 without being an error, so record it here.
pub(super) fn write_end(result: &Result<Value>) {
    let mut fields = Vec::new();
    let ok = match result {
        Ok(value) => {
            let ok = value.get("ok").and_then(Value::as_bool).unwrap_or(true);
            for key in ["artifact_id", "version", "attempt_id"] {
                if let Some(text) = value.get(key).and_then(text) {
                    fields.push((key, text));
                }
            }
            if let Some(code) = value.pointer("/error/code").and_then(text) {
                fields.push(("code", code));
            }
            ok
        }
        Err(error) => {
            fields.push(("code", error.code().to_owned()));
            false
        }
    };
    fields.insert(0, ("ok", ok.to_string()));
    let fields: Vec<_> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
    if ok {
        log::info("write_end", &fields);
    } else {
        log::error("write_end", &fields);
    }
}

/// The same fields `--json` reports for the failure.
pub fn failure(error: &Error) {
    let value = error.as_json();
    let mut fields = vec![("exit".to_owned(), error.exit_code().to_string())];
    if let Some(entries) = value["error"].as_object() {
        fields.extend(
            entries
                .iter()
                .filter_map(|(key, value)| Some((key.clone(), text(value)?))),
        );
    }
    let fields: Vec<_> = fields
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    log::error("error", &fields);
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
