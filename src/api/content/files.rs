//! Reading the file list and single files of one version.
use crate::api::content::snapshot::validate_entries;
use crate::api::{ApiClient, ArtifactMetadata, RemoteAsset};
use crate::error::{Error, Result};
use crate::files::MAX_STAGED_FILE_BYTES;
use serde::Serialize;

/// One file of a version, as the service lists it.
#[derive(Debug, Serialize)]
pub struct FileInfo {
    pub path: String,
    pub content_type: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    /// True when the artifact's type owns the file; it cannot be changed here.
    pub type_managed: bool,
}

impl ApiClient {
    /// The files `metadata`'s version serves from the artifact's type (path ->
    /// SHA-256 when known). When the details omit the file list, the version's
    /// own file list is consulted when it is available.
    pub async fn type_files(
        &self,
        metadata: &ArtifactMetadata,
    ) -> Result<std::collections::BTreeMap<String, Option<String>>> {
        let mut found = metadata.type_files();
        if metadata.files.is_none() {
            // A best effort: when the list is unavailable, the service still
            // refuses a write to a type file (HTTP 422), so do not block here.
            if let Ok((_, listed)) = self.list_files(&metadata.id, Some(&metadata.version)).await {
                found.extend(
                    listed
                        .into_iter()
                        .filter(|file| file.type_managed)
                        .map(|file| (file.path, file.sha256)),
                );
            }
        }
        Ok(found)
    }

    /// The complete file list of a version (the live one when `version` is `None`).
    pub async fn list_files(
        &self,
        id: &str,
        version: Option<&str>,
    ) -> Result<(ArtifactMetadata, Vec<FileInfo>)> {
        let metadata = self.detail(id, version).await?;
        let token = metadata.asset_token.as_ref().ok_or_else(|| {
            Error::Auth("Artifact source files require authenticated owner access".into())
        })?;
        let entries = self.manifest(&metadata, token).await?;
        validate_entries(&entries, metadata.file_count)?;
        let files = entries
            .into_iter()
            .map(|entry| FileInfo {
                type_managed: entry.src.is_some(),
                path: entry.path,
                content_type: entry.content_type,
                size: entry.size,
                sha256: entry.sha256,
            })
            .collect();
        Ok((metadata, files))
    }

    /// One file of a version and whether the artifact's type owns it. The returned
    /// metadata names the version the bytes belong to.
    pub async fn read_file(
        &self,
        id: &str,
        version: Option<&str>,
        path: &str,
    ) -> Result<(ArtifactMetadata, RemoteAsset, bool)> {
        crate::files::validate_path(path)?;
        let metadata = self.detail(id, version).await?;
        let token = metadata.asset_token.as_ref().ok_or_else(|| {
            Error::Auth("Artifact source files require authenticated owner access".into())
        })?;
        let entries = self.manifest(&metadata, token).await?;
        validate_entries(&entries, metadata.file_count)?;
        let entry = entries
            .iter()
            .find(|entry| entry.path == path)
            .ok_or_else(|| Error::Validation("The version has no file at that path.".into()))?;
        let bytes = self
            .download_entry(&metadata, token, entry, MAX_STAGED_FILE_BYTES)
            .await?;
        let type_managed = entry.src.is_some();
        let asset = RemoteAsset {
            path: entry.path.clone(),
            content_type: entry.content_type.clone(),
            bytes,
        };
        Ok((metadata, asset, type_managed))
    }
}
