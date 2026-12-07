//! Running the staging half of a staged deploy.
use crate::api::{ApiClient, StageFile};
use crate::error::{Error, Result};
use std::collections::BTreeSet;

/// The most one staged file may hold, in original bytes.
pub(super) const STAGE_FILE_MAX: usize = crate::files::MAX_STAGED_FILE_BYTES;

/// Make sure the service holds every file's content, and return the artifact's
/// ID. `slug` is `None` for a new artifact, for which the service reserves an
/// ID; `reserved` receives it as soon as it is known, so a caller can report
/// it if something later fails. Nothing is published here, and staging the
/// same content again is harmless, so a failure is simply rerun.
pub(super) async fn stage(
    client: &ApiClient,
    slug: Option<&str>,
    files: &[StageFile],
    reserved: &mut Option<String>,
) -> Result<String> {
    let mut seen = BTreeSet::new();
    let unique: Vec<&StageFile> = files
        .iter()
        .filter(|file| seen.insert(file.sha256.clone()))
        .collect();
    let shas: Vec<String> = unique.iter().map(|file| file.sha256.clone()).collect();
    let prepared = client.prepare(slug, &shas).await?;
    if slug.is_none() {
        *reserved = Some(prepared.slug.clone());
    }
    let missing: Vec<StageFile> = unique
        .into_iter()
        .filter(|file| prepared.missing.contains(&file.sha256))
        .cloned()
        .collect();
    client.upload(&prepared.slug, &missing).await?;
    Ok(prepared.slug)
}

/// Attach a reserved artifact ID to a failure of a create that used staging.
pub(super) fn with_reserved(error: Error, reserved: &Option<String>) -> Error {
    match reserved {
        Some(artifact_id) => Error::StagedCreate {
            cause: Box::new(error),
            artifact_id: artifact_id.clone(),
        },
        None => error,
    }
}
