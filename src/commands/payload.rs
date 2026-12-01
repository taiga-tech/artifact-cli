//! Building and previewing deploy request bodies.
use crate::api::{artifact_id, validate_version};
use crate::error::{Error, Result};
use crate::files::{Bundle, MAX_BYTES, MAX_FILES};
use serde_json::{json, Value};

pub(super) fn payload(
    bundle: &Bundle,
    title: &str,
    favicon: &str,
    id: Option<&str>,
    base: Option<&str>,
    label: Option<&str>,
) -> Result<Value> {
    validate_label(title, "title", 256)?;
    validate_label(favicon, "favicon", 64)?;
    if let Some(label) = label {
        validate_label(label, "label", 256)?;
    }
    if bundle.manifest.len() > MAX_FILES {
        return Err(Error::Validation(
            "One upload may contain at most 256 files".into(),
        ));
    }
    let mut body =
        json!({"title":title,"favicon":favicon,"manifest":bundle.manifest,"mode":"replace"});
    if let Some(id) = id {
        body["slug"] = json!(artifact_id(id)?);
    }
    if let Some(base) = base {
        validate_version(base)?;
        body["baseVersion"] = json!(base);
    }
    if let Some(label) = label {
        body["label"] = json!(label);
    }
    let size = serde_json::to_vec(&body)
        .map_err(|_| Error::Validation("Cannot encode upload".into()))?
        .len();
    if size > MAX_BYTES {
        return Err(Error::Validation(
            "The complete encoded upload exceeds 16 MiB".into(),
        ));
    }
    Ok(body)
}

pub(super) fn validate_label(text: &str, name: &str, max: usize) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(Error::Validation(format!(
            "The {name} must contain 1–{max} characters without control characters"
        )));
    }
    Ok(())
}

pub(super) fn preview(bundle: &Bundle, body: &Value, operation: &str) -> Result<Value> {
    Ok(
        json!({"dry_run":true,"operation":operation,"artifact_id":body.get("slug"),"base_version":body.get("baseVersion"),
        "files":bundle.manifest.len(),"raw_bytes":bundle.raw_bytes,
        "encoded_bytes":serde_json::to_vec(body).map_err(|_| Error::Validation("Cannot encode upload".into()))?.len(),
        "paths":bundle.manifest.keys().collect::<Vec<_>>(),"sha256":bundle.sha256,"remote_written":false}),
    )
}

pub(super) fn record_saved(result: &mut Value, saved: Result<()>) {
    result["local_state_saved"] = json!(saved.is_ok());
    if let Err(error) = saved {
        result["ok"] = json!(false);
        result["remote_written"] = json!(true);
        result["error"] = json!({"code":"local_metadata_write_failed","message":error.to_string()});
        result["local_state_error"] = json!(error.to_string());
        result["message"] = json!("The remote write succeeded but local metadata could not be saved. Keep artifact_id and version. Do not repeat create.");
    }
}
