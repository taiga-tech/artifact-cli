use crate::{
    error::{Error, Result},
    files,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::api::{
    models::FileEntry, read_limited, ApiClient, ArtifactMetadata, RemoteAsset, Snapshot, MAX_BYTES,
};
use crate::files::{MAX_LOCAL_BYTES, MAX_LOCAL_FILES};

impl ApiClient {
    pub async fn snapshot(&self, id: &str, version: Option<&str>) -> Result<Snapshot> {
        let mut metadata = self.detail(id, version).await?;
        let token = metadata.asset_token.as_ref().ok_or_else(|| {
            Error::Auth("Artifact source files require authenticated owner access".into())
        })?;
        let entries = self.manifest(&metadata, token).await?;
        validate_entries(&entries, metadata.file_count)?;
        // The details may omit the file list; keep the one the manifest gave, so
        // the type markers in it are not lost to the caller.
        if metadata.files.is_none() {
            metadata.files = Some(entries.clone());
        }
        let mut assets = Vec::with_capacity(entries.len());
        let mut total: usize = 0;
        for entry in entries {
            if entry
                .size
                .is_some_and(|size| size > MAX_LOCAL_BYTES.saturating_sub(total) as u64)
            {
                return Err(Error::Protocol("Artifact files exceed 256 MiB".into()));
            }
            let bytes = self
                .download_entry(
                    &metadata,
                    token,
                    &entry,
                    MAX_LOCAL_BYTES.saturating_sub(total),
                )
                .await?;
            total += bytes.len();
            assets.push(RemoteAsset {
                path: entry.path,
                content_type: entry.content_type,
                bytes,
            });
        }
        Ok(Snapshot {
            metadata,
            assets,
            bytes: total,
        })
    }

    /// Download one file of a version and check it against its manifest entry.
    pub(in crate::api) async fn download_entry(
        &self,
        metadata: &ArtifactMetadata,
        token: &str,
        entry: &FileEntry,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let response = self
            .asset_response(
                &metadata.id,
                &metadata.version,
                &format!("_src/{}", entry.path),
                token,
            )
            .await?;
        if !response.status().is_success() {
            return Err(Error::Http {
                status: response.status().as_u16(),
            });
        }
        let bytes = read_limited(response, limit, self.idle).await?;
        if entry.size.is_some_and(|size| size != bytes.len() as u64) {
            return Err(Error::Protocol(
                "Downloaded file size does not match its manifest".into(),
            ));
        }
        if let Some(expected) = &entry.sha256 {
            let actual = format!("{:x}", Sha256::digest(&bytes));
            if !expected.eq_ignore_ascii_case(&actual) {
                return Err(Error::Protocol(
                    "Downloaded file checksum does not match its manifest".into(),
                ));
            }
        }
        Ok(bytes)
    }

    pub(in crate::api) async fn manifest(
        &self,
        metadata: &ArtifactMetadata,
        token: &str,
    ) -> Result<Vec<FileEntry>> {
        if let Some(files) = &metadata.files {
            return Ok(files.clone());
        }
        let response = self
            .asset_response(&metadata.id, &metadata.version, "_files.json", token)
            .await?;
        if response.status().as_u16() == 404 && matches!(metadata.file_count, None | Some(1)) {
            return Ok(vec![FileEntry {
                path: "index.html".into(),
                content_type: "text/html".into(),
                size: None,
                sha256: None,
                src: None,
            }]);
        }
        if !response.status().is_success() {
            return Err(Error::Protocol(
                "Complete version manifest is unavailable; no files were written".into(),
            ));
        }
        let raw: Value =
            serde_json::from_slice(&read_limited(response, MAX_BYTES, self.idle).await?)
                .map_err(|_| Error::Protocol("Invalid version file manifest".into()))?;
        if raw.get("ver").and_then(Value::as_str) != Some(metadata.version.as_str())
            || raw.get("narrowed").and_then(Value::as_bool) == Some(true)
        {
            return Err(Error::Protocol(
                "Version manifest is incomplete or belongs to another version".into(),
            ));
        }
        let files = raw
            .get("files")
            .and_then(Value::as_object)
            .ok_or_else(|| Error::Protocol("Version manifest contains no file list".into()))?;
        if files.len() > MAX_LOCAL_FILES {
            return Err(Error::Protocol("Artifact exceeds 4080 files".into()));
        }
        files
            .iter()
            .map(|(path, entry)| {
                let mut object = entry
                    .as_object()
                    .cloned()
                    .ok_or_else(|| Error::Protocol("Invalid file entry".into()))?;
                object.insert("path".into(), Value::String(path.clone()));
                serde_json::from_value(Value::Object(object))
                    .map_err(|_| Error::Protocol("Invalid file entry".into()))
            })
            .collect()
    }
}

pub(in crate::api) fn validate_entries(entries: &[FileEntry], count: Option<usize>) -> Result<()> {
    if entries.is_empty()
        || entries.len() > MAX_LOCAL_FILES
        || count.is_some_and(|count| count != entries.len())
    {
        return Err(Error::Protocol(
            "Artifact manifest must contain all files (1–4080)".into(),
        ));
    }
    files::validate_set(entries.iter().map(|entry| entry.path.as_str()))?;
    for entry in entries {
        if !valid_mime(&entry.content_type) {
            return Err(Error::Protocol("Invalid file content type".into()));
        }
        if let Some(hash) = &entry.sha256 {
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Error::Protocol("Invalid file checksum".into()));
            }
        }
    }
    Ok(())
}

pub(in crate::api) fn valid_mime(value: &str) -> bool {
    if value.len() > 256 || value.chars().any(char::is_control) {
        return false;
    }
    let base = value.split(';').next().unwrap_or("").trim();
    let Some((kind, subtype)) = base.split_once('/') else {
        return false;
    };
    let valid = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-' | b'_'))
    };
    valid(kind) && valid(subtype)
}
