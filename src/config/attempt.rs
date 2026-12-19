//! What a push sent under each attempt ID, kept while its outcome may be
//! unknown: `<config dir>/attempts/<attempt_id>.json`. `push --resend-attempt`
//! resends an attempt only when it would send exactly what this records.
use super::{atomic_write, bounded_read, config_dir};
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[cfg(test)]
thread_local! {
    /// Makes `save` fail on this thread, as an unwritable config directory would.
    pub(crate) static REFUSE_SAVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttemptRecord {
    pub attempt_id: String,
    pub artifact_id: String,
    pub base_version: String,
    /// The artifact's own files sent, after type files were left out.
    pub sha256: BTreeMap<String, String>,
    /// The title sent, resolved when `--title` was omitted.
    pub title: String,
    pub label: Option<String>,
    /// The declaration flags as given, or `None` when none was given.
    pub declaration: Option<serde_json::Value>,
}

impl AttemptRecord {
    /// The record of `attempt_id`, or `None` if this CLI kept none.
    pub fn load(attempt_id: &str) -> Result<Option<Self>> {
        let path = path(attempt_id)?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(_) => (),
        }
        let record: Self = serde_json::from_slice(&bounded_read(&path, 4 * 1024 * 1024)?)
            .map_err(|_| Error::Config("Invalid attempt record".into()))?;
        if record.attempt_id != attempt_id {
            return Err(Error::Config("Invalid attempt record".into()));
        }
        Ok(Some(record))
    }

    /// Write the record once, before the attempt is sent.
    pub fn save(&self) -> Result<()> {
        #[cfg(test)]
        if REFUSE_SAVE.get() {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        }
        let path = path(&self.attempt_id)?;
        let parent = path
            .parent()
            .ok_or_else(|| Error::Config("Attempt record path has no parent".into()))?;
        create_private_dir(parent)?;
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|_| Error::Config("Cannot encode attempt record".into()))?;
        atomic_write(&path, &bytes, false)
    }

    /// Forget `attempt_id` once its outcome is known. A record left behind
    /// only allows resending the same content, so failures are ignored.
    pub fn remove(attempt_id: &str) {
        if let Ok(path) = path(attempt_id) {
            let _ = fs::remove_file(path);
        }
    }
}

fn path(attempt_id: &str) -> Result<PathBuf> {
    let canonical = uuid::Uuid::parse_str(attempt_id)
        .map(|id| id.hyphenated().to_string())
        .ok()
        .filter(|id| id == attempt_id)
        .ok_or_else(|| Error::Validation("The attempt ID must be a lowercase UUID".into()))?;
    let directory = config_dir().map_err(|reason| Error::Config(reason.into()))?;
    Ok(directory.join("attempts").join(format!("{canonical}.json")))
}

fn create_private_dir(directory: &std::path::Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)?;
    let meta = fs::symlink_metadata(directory)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(Error::Config(
            "The attempt record directory must be a directory".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "33333333-3333-4333-8333-333333333333";

    #[test]
    fn a_record_is_written_once_and_removed() {
        let record = AttemptRecord {
            attempt_id: ID.into(),
            artifact_id: "11111111-1111-4111-8111-111111111111".into(),
            base_version: "v1".into(),
            sha256: BTreeMap::from([("index.html".into(), "0".repeat(64))]),
            title: "Example".into(),
            label: None,
            declaration: None,
        };
        record.save().unwrap();
        assert_eq!(AttemptRecord::load(ID).unwrap(), Some(record));
        AttemptRecord::remove(ID);
        assert_eq!(AttemptRecord::load(ID).unwrap(), None);
    }

    #[test]
    fn ids_that_are_not_canonical_uuids_never_reach_a_path() {
        for id in [
            "../x",
            "33333333-3333-4333-8333-33333333333G",
            "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA",
        ] {
            let result = AttemptRecord::load(id);
            assert!(
                matches!(result, Err(Error::Validation(_))),
                "{id}: {result:?}"
            );
        }
    }
}
