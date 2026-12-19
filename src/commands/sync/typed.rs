//! Typed artifacts mix files served from their type with their own files.
use crate::error::{Error, Result};
use crate::files::{decoded_len, Bundle};
use std::collections::{BTreeMap, BTreeSet};

/// Split off files owned by the artifact's type. The service refuses writes to
/// them, and a replace upload keeps them, so only the artifact's own files are
/// sent. A local copy that differs from the type's file, or whose expected hash
/// is unknown, is an error rather than a silent drop of the user's edit.
pub(in crate::commands) fn exclude_type_files(
    bundle: &Bundle,
    type_files: &BTreeMap<String, Option<String>>,
) -> Result<(Bundle, usize)> {
    let (mut changed, mut unverified) = (Vec::new(), Vec::new());
    for (path, expected) in type_files {
        match (bundle.sha256.get(path), expected) {
            (Some(local), Some(expected)) if !local.eq_ignore_ascii_case(expected) => {
                changed.push(path.as_str())
            }
            (Some(_), None) => unverified.push(path.as_str()),
            _ => {}
        }
    }
    if !changed.is_empty() {
        return Err(Error::Validation(format!(
            "These files belong to the artifact's type and cannot be changed: {}. Restore them from a fresh pull and edit only the artifact's own files.",
            changed.join(", ")
        )));
    }
    if !unverified.is_empty() {
        return Err(Error::Validation(format!(
            "These files belong to the artifact's type and cannot be verified against it: {}. Pull the artifact into a new directory, or remove the local copies.",
            unverified.join(", ")
        )));
    }
    let excluded: BTreeSet<_> = bundle
        .manifest
        .keys()
        .filter(|path| type_files.contains_key(*path))
        .cloned()
        .collect();
    let mut upload = Bundle {
        manifest: bundle.manifest.clone(),
        raw_bytes: bundle.raw_bytes,
        sha256: bundle.sha256.clone(),
    };
    for path in &excluded {
        if let Some(file) = upload.manifest.remove(path) {
            upload.raw_bytes = upload.raw_bytes.saturating_sub(decoded_len(&file));
        }
        upload.sha256.remove(path);
    }
    if upload.manifest.is_empty() {
        return Err(Error::Validation(
            "Only files of the artifact's type remain, and the service rejects an upload without the artifact's own files. Keep at least one own file (for example under project/).".into(),
        ));
    }
    Ok((upload, excluded.len()))
}
