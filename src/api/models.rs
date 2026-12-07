use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use zeroize::Zeroizing;

use crate::id::validate_version;

// No Debug or Serialize implementation: raw metadata contains asset credentials.
pub struct ArtifactMetadata {
    pub id: String,
    pub version: String,
    pub live: Option<String>,
    pub title: Option<String>,
    pub favicon: Option<String>,
    pub role: Option<String>,
    pub share_mode: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub(super) asset_token: Option<Zeroizing<String>>,
    pub(super) files: Option<Vec<FileEntry>>,
    pub(super) file_count: Option<usize>,
}

impl ArtifactMetadata {
    pub fn to_public_json(&self) -> Value {
        json!({
            "artifact_id": self.id,
            "artifact_url": crate::id::artifact_url(&self.id),
            "version": self.version,
            "live": self.live,
            "title": self.title,
            "favicon": self.favicon,
            "role": self.role,
            "share_mode": self.share_mode,
            "created_at": self.created_at,
            "updated_at": self.updated_at,
        })
    }

    /// Files owned by the artifact's type (path -> SHA-256 when known).
    /// The service rejects writes to these paths; uploads must leave them out.
    pub fn type_files(&self) -> BTreeMap<String, Option<String>> {
        self.files
            .iter()
            .flatten()
            .filter(|entry| entry.src.is_some())
            .map(|entry| (entry.path.clone(), entry.sha256.clone()))
            .collect()
    }

    /// True when the artifact's own files are exactly `expected` (path -> SHA-256).
    /// Paths in `type_files` are skipped as well as entries marked with `src`,
    /// because historical details may omit the marker. Missing hashes never match.
    pub fn own_files_match(
        &self,
        expected: &BTreeMap<String, String>,
        type_files: &BTreeMap<String, Option<String>>,
    ) -> bool {
        let Some(files) = &self.files else {
            return false;
        };
        let own: BTreeMap<_, _> = files
            .iter()
            .filter(|entry| entry.src.is_none() && !type_files.contains_key(&entry.path))
            .map(|entry| (&entry.path, entry.sha256.as_deref()))
            .collect();
        own.len() == expected.len()
            && expected.iter().all(|(path, sha)| {
                own.get(path)
                    .copied()
                    .flatten()
                    .is_some_and(|remote| remote.eq_ignore_ascii_case(sha))
            })
    }

    pub(super) fn from_value(id: String, mut value: Value) -> Result<Self> {
        let object = value
            .as_object_mut()
            .ok_or_else(|| Error::Protocol("Invalid artifact metadata".into()))?;
        let version = take_string(object, "ver")
            .ok_or_else(|| Error::Protocol("Artifact metadata has no version".into()))?;
        validate_version(&version)?;
        let live = take_string(object, "live");
        if let Some(live) = &live {
            validate_version(live)?;
        }
        let asset_token = take_string(object, "assetToken")
            .filter(|token| !token.is_empty())
            .map(Zeroizing::new);
        let files = object
            .remove("files")
            .filter(|v| !v.is_null())
            .map(|files| {
                serde_json::from_value(files)
                    .map_err(|_| Error::Protocol("Invalid artifact file manifest".into()))
            })
            .transpose()?;
        let file_count = match object.remove("fileCount") {
            Some(Value::Number(value)) => Some(
                value
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or_else(|| Error::Protocol("Invalid file count".into()))?,
            ),
            Some(Value::Null) | None => None,
            _ => return Err(Error::Protocol("Invalid file count".into())),
        };
        let perm = object.remove("perm").unwrap_or(Value::Null);
        Ok(Self {
            id,
            version,
            live,
            title: take_string(object, "title"),
            favicon: take_string(object, "favicon"),
            role: perm.get("role").and_then(Value::as_str).map(str::to_owned),
            share_mode: perm.get("mode").and_then(Value::as_str).map(str::to_owned),
            created_at: take_string(object, "created_at"),
            updated_at: take_string(object, "updated_at"),
            asset_token,
            files,
            file_count,
        })
    }
}

fn take_string(object: &mut serde_json::Map<String, Value>, key: &str) -> Option<String> {
    match object.remove(key) {
        Some(Value::String(value)) => Some(value),
        _ => None,
    }
}

#[derive(Deserialize, Clone)]
pub(super) struct FileEntry {
    pub path: String,
    #[serde(rename = "contentType")]
    pub content_type: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
    /// Present when the file is served from the artifact's type, not its own files.
    #[serde(default)]
    pub src: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct Deployment {
    pub artifact_id: String,
    pub artifact_url: String,
    pub version: String,
    pub share_mode: Option<String>,
    pub shared: Option<bool>,
    /// The deploy attempt; resending it with `push --resend-attempt` is safe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<String>,
    /// True when the service answered a resend with an already applied attempt.
    pub replayed: bool,
}

pub use crate::files::FileBytes as RemoteAsset;

pub struct Snapshot {
    pub metadata: ArtifactMetadata,
    pub assets: Vec<RemoteAsset>,
    pub bytes: usize,
}
