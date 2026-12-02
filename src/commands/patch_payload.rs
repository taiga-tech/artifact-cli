//! Request bodies for partial updates (`mode: patch`).
//!
//! A patch sends only the files that change. A file with content is added or
//! replaced and one with `null` is deleted; every other file stays as it is.
use crate::api::{artifact_id, validate_version};
use crate::error::{Error, Result};
use crate::files::{encode_files, validate_path, FileBytes, UploadFile, MAX_BYTES, MAX_FILES};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

use super::payload::validate_label;

/// One path of a patch: new content, or `None` to delete the file.
pub(super) type Entry = (String, Option<UploadFile>);

/// Room for the fields around the manifest (mode, slug, baseVersion, label).
const ENVELOPE: usize = 1024;

pub(super) fn entries(puts: &[FileBytes], deletes: &[String]) -> Result<Vec<Entry>> {
    if puts.is_empty() && deletes.is_empty() {
        return Err(Error::Validation(
            "Name at least one file to put or delete.".into(),
        ));
    }
    let mut taken: BTreeSet<String> = puts.iter().map(|file| file.path.to_lowercase()).collect();
    for path in deletes {
        validate_path(path)?;
        if path == "index.html" {
            // The service answers HTTP 422 (checked 2026-12-02), so stop before sending.
            return Err(Error::Validation(
                "index.html cannot be deleted; replace it with --put instead.".into(),
            ));
        }
        if !taken.insert(path.to_lowercase()) {
            return Err(Error::Validation(
                "A path may appear only once among the files to put and delete.".into(),
            ));
        }
    }
    let mut all: Vec<Entry> = encode_files(puts)?
        .manifest
        .into_iter()
        .map(|(path, file)| (path, Some(file)))
        .collect();
    all.extend(deletes.iter().map(|path| (path.clone(), None)));
    all.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(all)
}

/// Group entries into writes that each fit one request. Without `split` the
/// whole change must fit one; with it, groups are filled in path order.
pub(super) fn chunks(all: Vec<Entry>, split: bool) -> Result<Vec<Vec<Entry>>> {
    let mut groups: Vec<Vec<Entry>> = Vec::new();
    let mut size = ENVELOPE;
    for entry in all {
        let entry_size = serde_json::to_vec(&entry)
            .map_err(|_| Error::Validation("Cannot encode upload".into()))?
            .len()
            + 2;
        if entry_size + ENVELOPE > MAX_BYTES {
            return Err(Error::Validation(format!(
                "{} is too large for one request (the limit is 16 MiB encoded).",
                entry.0
            )));
        }
        let fits = groups
            .last()
            .is_some_and(|group| group.len() < MAX_FILES && size + entry_size <= MAX_BYTES);
        if fits {
            size += entry_size;
            if let Some(group) = groups.last_mut() {
                group.push(entry);
            }
        } else {
            size = ENVELOPE + entry_size;
            groups.push(vec![entry]);
        }
    }
    if groups.len() > 1 && !split {
        return Err(Error::Validation(format!(
            "The change does not fit one request (at most {MAX_FILES} files and 16 MiB encoded). Add --split to send it as {} separate writes; the earlier ones stay live if a later one fails.",
            groups.len()
        )));
    }
    Ok(groups)
}

/// The artifact's title and favicon, sent unchanged so a patch never renames it.
pub(super) struct Identity {
    pub title: String,
    pub favicon: String,
}

pub(super) fn body(
    id: &str,
    base: &str,
    identity: &Identity,
    group: &[Entry],
    label: Option<&str>,
) -> Result<Value> {
    validate_version(base)?;
    let mut manifest = Map::new();
    for (path, file) in group {
        let value = match file {
            Some(file) => serde_json::to_value(file)
                .map_err(|_| Error::Validation("Cannot encode upload".into()))?,
            None => Value::Null,
        };
        manifest.insert(path.clone(), value);
    }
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
pub(super) fn reject_type_files<'a>(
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
