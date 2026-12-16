//! Building and previewing deploy request bodies.
use crate::api::StageFile;
use crate::commands::label::validate_label;
use crate::commands::stage::STAGE_FILE_MAX;
use crate::config::State;
use crate::error::{Error, Result};
use crate::files::{decoded_len, skipped_by_collect, Bundle, MAX_BYTES, MAX_FILES};
use crate::id::{artifact_id, validate_version};
use serde_json::{json, Map, Value};
use std::path::Path;

/// Room kept in a direct request for what is added after the route is chosen
/// (a capability declaration, a reserved ID).
const HEADROOM: usize = 256 * 1024;

/// How a deploy reaches the service: the files inside the request, or
/// staged first and referenced by `sha256`.
pub(in crate::commands) struct Plan {
    pub body: Value,
    pub staged: Vec<StageFile>,
}

impl Plan {
    pub fn route(&self) -> &'static str {
        if self.staged.is_empty() {
            "direct"
        } else {
            "staged"
        }
    }

    /// Add the route and its counts to a dry-run or result.
    pub fn describe(&self, result: &mut Value) {
        result["route"] = json!(self.route());
        if !self.staged.is_empty() {
            result["staged_files"] = json!(self.staged.len());
            result["staged_bytes"] = json!(self.staged.iter().map(|f| f.size).sum::<u64>());
        }
    }
}

/// Choose the route from the encoded size alone, so a dry run can name it
/// without contacting the service. The body goes direct while it fits
/// `MAX_BYTES`; beyond that every file but `index.html` is staged. The page
/// itself always stays in the request.
pub(in crate::commands) fn plan(
    bundle: &Bundle,
    title: &str,
    favicon: &str,
    id: Option<&str>,
    base: Option<&str>,
    label: Option<&str>,
) -> Result<Plan> {
    let (mut body, size) = unchecked(bundle, title, favicon, id, base, label)?;
    if size + HEADROOM <= MAX_BYTES {
        return Ok(Plan {
            body,
            staged: Vec::new(),
        });
    }
    let mut manifest = Map::new();
    let mut staged = Vec::new();
    for (path, file) in &bundle.manifest {
        if path == "index.html" {
            manifest.insert(path.clone(), json!(file));
            continue;
        }
        let size = decoded_len(file);
        if size > STAGE_FILE_MAX {
            return Err(Error::Validation(format!(
                "{path} is larger than 18 MiB, the most one staged file may hold."
            )));
        }
        let sha =
            bundle.sha256.get(path).cloned().ok_or_else(|| {
                Error::Validation("Cannot stage a file without its SHA-256".into())
            })?;
        manifest.insert(
            path.clone(),
            json!({"sha256": sha, "contentType": file.content_type}),
        );
        staged.push(StageFile {
            path: path.clone(),
            content: file.content.clone(),
            content_type: file.content_type.clone(),
            sha256: sha,
            size: size as u64,
        });
    }
    crate::api::validate_stage_files(&staged)?;
    body["manifest"] = Value::Object(manifest);
    let encoded = serde_json::to_vec(&body)
        .map_err(|_| Error::Validation("Cannot encode upload".into()))?
        .len();
    if encoded + HEADROOM > MAX_BYTES {
        return Err(Error::Validation(
            "index.html is too large to send with the request (about 15.75 MiB); the page itself cannot be staged.".into(),
        ));
    }
    Ok(Plan { body, staged })
}

/// The direct request and its encoded size, before any size limit is applied.
fn unchecked(
    bundle: &Bundle,
    title: &str,
    favicon: &str,
    id: Option<&str>,
    base: Option<&str>,
    label: Option<&str>,
) -> Result<(Value, usize)> {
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
    Ok((body, size))
}

pub(in crate::commands) fn preview(
    bundle: &Bundle,
    body: &Value,
    operation: &str,
) -> Result<Value> {
    Ok(
        json!({"dry_run":true,"operation":operation,"artifact_id":body.get("slug"),"base_version":body.get("baseVersion"),
        "files":bundle.manifest.len(),"raw_bytes":bundle.raw_bytes,
        "encoded_bytes":serde_json::to_vec(body).map_err(|_| Error::Validation("Cannot encode upload".into()))?.len(),
        "paths":bundle.manifest.keys().collect::<Vec<_>>(),"sha256":bundle.sha256,"remote_written":false}),
    )
}

/// Record in `result` whether the local state was saved after a remote write.
pub(in crate::commands) fn record_saved(result: &mut Value, saved: Result<()>) -> Result<()> {
    result["local_state_saved"] = json!(saved.is_ok());
    saved.map_err(|error| {
        result["remote_written"] = json!(true);
        result["local_state_error"] = json!(error.to_string());
        result["message"] = json!("The remote write succeeded but local metadata could not be saved. Keep artifact_id and version. Do not repeat create.");
        Error::LocalStateNotSaved(Box::new(error))
    })
}

/// A pulled file under a directory that collection skips would be deleted by
/// the replacing deploy. Refuse while the file is still present locally. Files
/// the type owns are kept by a replace upload, so `type_owned` exempts them.
pub(in crate::commands) fn reject_skipped(
    source: &Path,
    saved: Option<&State>,
    bundle: &Bundle,
    type_owned: impl Fn(&str) -> bool,
) -> Result<()> {
    let mut skipped = Vec::new();
    for path in saved.iter().flat_map(|state| state.sha256.keys()) {
        if bundle.sha256.contains_key(path) || !skipped_by_collect(path) || type_owned(path) {
            continue;
        }
        if present(&source.join(path))? {
            skipped.push(path.as_str());
        }
    }
    if skipped.is_empty() {
        return Ok(());
    }
    Err(Error::Validation(format!("Source collection skips node_modules and target directories, so pushing would delete these files from the artifact: {}. No upload was performed; move them to another directory first.", skipped.join(", "))))
}

/// Only a confirmed absence counts as deleted; any other error stops the push.
fn present(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}
