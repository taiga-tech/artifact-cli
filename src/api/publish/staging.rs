//! Staging file content ahead of a deploy: `prepare` says which contents the
//! service lacks, `upload` stores them (or copies them from another artifact),
//! and the deploy then refers to each by its `sha256`.
//!
//! Staging publishes nothing and is idempotent: staging the same content again
//! is harmless, so a failure here is simply rerun. Every answer is checked
//! against what was sent before a deploy may rely on it.
use crate::api::content::snapshot::valid_mime;
use crate::api::limits::encode_request_within;
use crate::api::ApiClient;
use crate::error::{Error, Result};
use crate::id::artifact_id;
use crate::log;
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Target encoded size of one upload request. The service accepted 27 MiB and
/// refused 32 MiB (2026-12-02); the CLI stays well below.
pub const UPLOAD_CHUNK: usize = 15 * 1024 * 1024;
/// The most one upload request may carry, for a single large file. The service
/// accepted a 27 MiB body and refused 32 MiB (2026-12-02).
pub const UPLOAD_REQUEST_MAX: usize = 26 * 1024 * 1024;

/// File content ready to stage: `content` is the wire form (text as is,
/// binary as Base64) and `sha256` is over the original bytes.
#[derive(Debug, Clone)]
pub struct StageFile {
    pub path: String,
    pub content: String,
    pub content_type: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug)]
pub struct Prepared {
    pub slug: String,
    pub missing: BTreeSet<String>,
}

/// A file to copy from another artifact's version into this one.
#[derive(Debug, Clone)]
pub struct CopyItem {
    pub path: String,
    pub from_slug: String,
    pub from_path: String,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct Copied {
    pub path: String,
    pub sha256: String,
    pub size: u64,
    pub content_type: String,
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn malformed(what: &str) -> Error {
    Error::Protocol(format!(
        "The {what} answer was not what was expected, so nothing was published."
    ))
}

impl ApiClient {
    /// A JSON POST whose body may be up to `limit` bytes instead of the usual 16 MiB.
    async fn post_within(&self, path: &str, body: &Value, limit: usize) -> Result<Value> {
        let bytes = encode_request_within(body, limit)?;
        let answer = self
            .send(Method::POST, path, Some(bytes), HeaderMap::new())
            .await?;
        serde_json::from_slice(&answer)
            .map_err(|_| Error::Protocol("API returned invalid JSON".into()))
    }

    /// Ask which of `shas` the service still lacks. Without a slug the service
    /// reserves one for a new artifact; it exists only once a deploy uses it.
    pub async fn prepare(&self, slug: Option<&str>, shas: &[String]) -> Result<Prepared> {
        let mut body = json!({});
        if let Some(slug) = slug {
            body["slug"] = json!(artifact_id(slug)?);
        }
        if !shas.is_empty() {
            body["shas"] = json!(shas);
        }
        let raw = self
            .request(
                Method::POST,
                "/api/frame/deploy/prepare",
                Some(&body),
                HeaderMap::new(),
            )
            .await?;
        let answered = raw
            .get("slug")
            .and_then(Value::as_str)
            .and_then(|id| artifact_id(id).ok())
            .ok_or_else(|| malformed("prepare"))?;
        if slug.is_some_and(|asked| artifact_id(asked).ok().as_deref() != Some(&answered)) {
            return Err(Error::Protocol(
                "The service answered the preparation for a different artifact, so nothing was published.".into(),
            ));
        }
        if slug.is_none() {
            log::info("reserved", &[("artifact", &answered)]);
        }
        let asked: BTreeSet<&str> = shas.iter().map(String::as_str).collect();
        // For a new artifact the ID is already reserved, so report it with the failure.
        let unusable = |error: Error| match slug {
            None => Error::StagedCreate {
                cause: Box::new(error),
                artifact_id: answered.clone(),
            },
            Some(_) => error,
        };
        let missing = raw
            .get("missing")
            .and_then(Value::as_array)
            .ok_or_else(|| unusable(malformed("prepare")))?
            .iter()
            .map(|sha| {
                sha.as_str()
                    .filter(|sha| is_sha256(sha) && asked.contains(sha))
                    .map(str::to_owned)
                    .ok_or_else(|| unusable(malformed("prepare")))
            })
            .collect::<Result<_>>()?;
        Ok(Prepared {
            slug: answered,
            missing,
        })
    }

    /// Store file content. Requests are grouped to about `UPLOAD_CHUNK`; each
    /// answer must repeat every path, hash and size that was sent.
    pub async fn upload(&self, slug: &str, files: &[StageFile]) -> Result<()> {
        let slug = artifact_id(slug)?;
        for group in group_by_size(files)? {
            let entries: Vec<Value> = group.iter().map(entry).collect();
            let body = json!({"slug": slug, "files": entries});
            let raw = self
                .post_within("/api/frame/upload", &body, UPLOAD_REQUEST_MAX)
                .await?;
            let stored = raw
                .get("files")
                .and_then(Value::as_array)
                .filter(|stored| stored.len() == group.len())
                .ok_or_else(|| malformed("upload"))?;
            for (file, stored) in group.iter().zip(stored) {
                let same = stored.get("path").and_then(Value::as_str) == Some(&file.path)
                    && stored.get("sha256").and_then(Value::as_str) == Some(&file.sha256)
                    && stored.get("size").and_then(Value::as_u64) == Some(file.size);
                if !same {
                    return Err(Error::Protocol(format!(
                        "The service stored different content for {} than was sent, so nothing was published.",
                        file.path
                    )));
                }
            }
        }
        Ok(())
    }

    /// Copy files from other artifacts into `slug`'s staging. The sources are
    /// versions that were fixed beforehand; each answer is checked.
    pub async fn copy(&self, slug: &str, items: &[CopyItem]) -> Result<Vec<Copied>> {
        let slug = artifact_id(slug)?;
        let files: Vec<Value> = items
            .iter()
            .map(|item| {
                json!({"path": item.path, "from": {
                    "slug": item.from_slug, "path": item.from_path, "ver": item.version}})
            })
            .collect();
        let raw = self
            .request(
                Method::POST,
                "/api/frame/upload",
                Some(&json!({"slug": slug, "files": files})),
                HeaderMap::new(),
            )
            .await?;
        let answered = raw
            .get("files")
            .and_then(Value::as_array)
            .filter(|answered| answered.len() == items.len())
            .ok_or_else(|| malformed("copy"))?;
        items
            .iter()
            .zip(answered)
            .map(|(item, answer)| {
                let text = |key| answer.get(key).and_then(Value::as_str);
                let content_type = text("contentType").filter(|kind| valid_mime(kind));
                match (
                    text("path"),
                    text("sha256"),
                    answer.get("size").and_then(Value::as_u64),
                    content_type,
                ) {
                    (Some(path), Some(sha256), Some(size), Some(kind))
                        if path == item.path && is_sha256(sha256) =>
                    {
                        Ok(Copied {
                            path: path.to_owned(),
                            sha256: sha256.to_owned(),
                            size,
                            content_type: kind.to_owned(),
                        })
                    }
                    _ => Err(malformed("copy")),
                }
            })
            .collect()
    }
}

/// Check, before anything is sent, that every file fits an upload request.
pub fn validate_stage_files(files: &[StageFile]) -> Result<()> {
    group_by_size(files).map(|_| ())
}

fn entry(file: &StageFile) -> Value {
    json!({"path": file.path, "content": file.content, "contentType": file.content_type})
}

/// Split files into requests of about `UPLOAD_CHUNK`; one file may fill a
/// whole request up to `UPLOAD_REQUEST_MAX`.
fn group_by_size(files: &[StageFile]) -> Result<Vec<&[StageFile]>> {
    const ENVELOPE: usize = 1024;
    let mut groups = Vec::new();
    let (mut start, mut size) = (0, ENVELOPE);
    for (index, file) in files.iter().enumerate() {
        let encoded = serde_json::to_vec(&entry(file))
            .map_err(|_| Error::Validation("Cannot encode upload".into()))?
            .len()
            + 1;
        if encoded + ENVELOPE > UPLOAD_REQUEST_MAX {
            return Err(Error::Validation(format!(
                "{} is too large to upload (the limit is {} MiB encoded).",
                file.path,
                UPLOAD_REQUEST_MAX / (1024 * 1024)
            )));
        }
        if index > start && size + encoded > UPLOAD_CHUNK {
            groups.push(&files[start..index]);
            (start, size) = (index, ENVELOPE);
        }
        size += encoded;
    }
    if start < files.len() {
        groups.push(&files[start..]);
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, bytes: usize) -> StageFile {
        StageFile {
            path: path.into(),
            content: "a".repeat(bytes),
            content_type: "text/plain".into(),
            sha256: "0".repeat(64),
            size: bytes as u64,
        }
    }

    #[test]
    fn requests_are_grouped_by_encoded_size_and_a_big_file_travels_alone() {
        let mb = 1024 * 1024;
        let files = [
            file("a", 8 * mb),
            file("b", 8 * mb),
            file("c", 14 * mb),
            file("d", mb / 2),
        ];
        let groups = group_by_size(&files).unwrap();
        let sizes: Vec<_> = groups.iter().map(|group| group.len()).collect();
        assert_eq!(sizes, [1, 1, 2], "a+b exceed 15 MiB, b+c too; d joins c");
        assert!(group_by_size(&[file("huge", 27 * mb)]).is_err());
        let single = [file("one", 20 * mb)];
        let large = group_by_size(&single).unwrap();
        assert_eq!(
            large.len(),
            1,
            "a 20 MiB file is sent alone, above the usual 15 MiB"
        );
    }
}
