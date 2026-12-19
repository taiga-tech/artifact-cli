//! Request bodies for partial updates (`mode: patch`).
//!
//! A patch sends only the files that change. An entry with content adds or
//! replaces a file, an entry with a `sha256` refers to content staged
//! beforehand, and `null` deletes; every other file stays as it is.
use crate::api::{Copied, StageFile};
use crate::commands::stage::STAGE_FILE_MAX;
use crate::error::{Error, Result};
use crate::files::{decoded_len, encode_files, validate_path, FileBytes, MAX_BYTES, MAX_FILES};
use crate::id::{artifact_id, validate_version};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

use crate::commands::label::validate_label;

/// One path of a patch and its manifest value: content, a `sha256` reference, or `null`.
pub(in crate::commands) type Entry = (String, Value);

/// Room for the fields around the manifest (mode, slug, baseVersion, label).
const ENVELOPE: usize = 256 * 1024;

/// The entries of a change and the content to stage before sending them.
pub(in crate::commands) struct Change {
    pub entries: Vec<Entry>,
    pub staged: Vec<StageFile>,
}

impl Change {
    /// Add the route and, when content is staged, its counts to a result.
    pub fn describe(&self, result: &mut Value) {
        if self.staged.is_empty() {
            result["route"] = json!("direct");
        } else {
            result["route"] = json!("staged");
            result["staged_files"] = json!(self.staged.len());
            result["staged_bytes"] = json!(self.staged.iter().map(|f| f.size).sum::<u64>());
        }
    }
}

fn entry_size(entry: &Entry) -> Result<usize> {
    Ok(serde_json::to_vec(entry)
        .map_err(|_| Error::Validation("Cannot encode upload".into()))?
        .len()
        + 2)
}

/// Check the paths and encode the files. The route follows from the encoded
/// size alone: inline while it fits one request, otherwise every file except
/// `index.html` is staged and referenced by `sha256`. `other` holds the paths
/// of files copied in, which only take part in the path checks here.
pub(in crate::commands) fn change(
    puts: &[FileBytes],
    deletes: &[String],
    other: &[String],
) -> Result<Change> {
    if puts.is_empty() && deletes.is_empty() && other.is_empty() {
        return Err(Error::Validation(
            "Name at least one file to put, delete or copy.".into(),
        ));
    }
    let mut taken: BTreeSet<String> = puts.iter().map(|file| file.path.to_lowercase()).collect();
    for path in deletes.iter().chain(other) {
        validate_path(path)?;
        if !taken.insert(path.to_lowercase()) {
            return Err(Error::Validation(
                "A path may appear only once among the files to put, copy and delete.".into(),
            ));
        }
    }
    if let Some(path) = deletes.iter().find(|path| *path == "index.html") {
        // The service answers HTTP 422 (checked 2026-12-02), so stop before sending.
        return Err(Error::Validation(format!(
            "{path} cannot be deleted; replace it with --put instead."
        )));
    }
    let bundle = encode_files(puts)?;
    let mut inline: Vec<Entry> = bundle
        .manifest
        .iter()
        .map(|(path, file)| (path.clone(), json!(file)))
        .collect();
    inline.extend(deletes.iter().map(|path| (path.clone(), Value::Null)));
    inline.sort_by(|a, b| a.0.cmp(&b.0));
    let total = inline.iter().map(entry_size).sum::<Result<usize>>()?;
    if total + ENVELOPE <= MAX_BYTES {
        return Ok(Change {
            entries: inline,
            staged: Vec::new(),
        });
    }
    let mut staged = Vec::new();
    let mut entries = Vec::new();
    for (path, value) in inline {
        let Some(file) = bundle.manifest.get(&path).filter(|_| path != "index.html") else {
            entries.push((path, value));
            continue;
        };
        let size = decoded_len(file);
        if size > STAGE_FILE_MAX {
            return Err(Error::Validation(format!(
                "{path} is larger than 18 MiB, the most one staged file may hold."
            )));
        }
        let sha =
            bundle.sha256.get(&path).cloned().ok_or_else(|| {
                Error::Validation("Cannot stage a file without its SHA-256".into())
            })?;
        entries.push((
            path.clone(),
            json!({"sha256": sha, "contentType": file.content_type}),
        ));
        staged.push(StageFile {
            path,
            content: file.content.clone(),
            content_type: file.content_type.clone(),
            sha256: sha,
            size: size as u64,
        });
    }
    crate::api::validate_stage_files(&staged)?;
    let remaining = entries.iter().map(entry_size).sum::<Result<usize>>()?;
    if remaining + ENVELOPE > MAX_BYTES {
        return Err(Error::Validation(
            "index.html is too large to send with the request (about 15.75 MiB); the page itself cannot be staged.".into(),
        ));
    }
    Ok(Change { entries, staged })
}

/// Entries that refer to files copied from another artifact.
pub(in crate::commands) fn copied_entries(copied: &[Copied]) -> Vec<Entry> {
    copied
        .iter()
        .map(|file| {
            (
                file.path.clone(),
                json!({"sha256": file.sha256, "contentType": file.content_type}),
            )
        })
        .collect()
}

/// Group entries into writes of at most `MAX_FILES`. Content is staged beforehand
/// when it is large, so only the number of entries limits a write; more than one
/// write needs `split`.
pub(in crate::commands) fn chunks(mut all: Vec<Entry>, split: bool) -> Result<Vec<Vec<Entry>>> {
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let mut groups: Vec<Vec<Entry>> = Vec::new();
    for entry in all {
        match groups.last_mut() {
            Some(group) if group.len() < MAX_FILES => group.push(entry),
            _ => groups.push(vec![entry]),
        }
    }
    if groups.len() > 1 && !split {
        return Err(Error::Validation(format!(
            "The change names more than {MAX_FILES} files. Add --split to send it as {} separate writes; the earlier ones stay live if a later one fails.",
            groups.len()
        )));
    }
    Ok(groups)
}

/// The artifact's title and favicon, sent unchanged so a patch never renames it.
pub(in crate::commands) struct Identity {
    pub title: String,
    pub favicon: String,
}

pub(in crate::commands) fn body(
    id: &str,
    base: &str,
    identity: &Identity,
    group: &[Entry],
    label: Option<&str>,
) -> Result<Value> {
    validate_version(base)?;
    let manifest: Map<String, Value> = group.iter().cloned().collect();
    let mut body = json!({
        "mode": "patch",
        "title": identity.title,
        "favicon": identity.favicon,
        "slug": artifact_id(id)?,
        "baseVersion": base,
        "manifest": manifest,
    });
    if let Some(label) = label {
        validate_label(label, "label", 256)?;
        body["label"] = json!(label);
    }
    let size = serde_json::to_vec(&body)
        .map_err(|_| Error::Validation("Cannot encode upload".into()))?
        .len();
    if size > MAX_BYTES {
        return Err(Error::Validation(
            "The encoded request exceeds 16 MiB.".into(),
        ));
    }
    Ok(body)
}

/// Reject changes to files the artifact's type owns; the service refuses them.
pub(in crate::commands) fn reject_type_files<'a>(
    paths: impl IntoIterator<Item = &'a str>,
    type_files: &std::collections::BTreeMap<String, Option<String>>,
) -> Result<()> {
    let locked: Vec<_> = paths
        .into_iter()
        .filter(|path| type_files.contains_key(*path))
        .collect();
    if locked.is_empty() {
        return Ok(());
    }
    Err(Error::Validation(format!(
        "These files belong to the artifact's type and cannot be changed: {}.",
        locked.join(", ")
    )))
}
