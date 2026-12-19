//! Validated static assets and no-overwrite snapshot storage.

mod collect;
mod local;
mod mime;
mod paths;
mod snapshot;

pub use collect::collect;
pub use local::{read_local_file, read_regular_file};
pub use paths::{skipped_by_collect, validate_path, validate_set};
pub use snapshot::{write_snapshot, write_snapshot_with};

use crate::error::{Error, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Upload limits: one request carries at most this many files and bytes.
pub const MAX_FILES: usize = 256;
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Local copy limits, matching the service's per-artifact caps. A typed
/// artifact's local copy includes type files that are never uploaded, so
/// pulls and collection are bounded here and uploads by the limits above.
/// The most one staged file may hold, in original bytes (the service accepted
/// 21 MiB). At 18 MiB a binary file is 24 MiB once Base64-encoded, which one
/// upload request carries with room to spare.
pub const MAX_STAGED_FILE_BYTES: usize = 18 * 1024 * 1024;
pub const MAX_LOCAL_FILES: usize = 4080;
pub const MAX_LOCAL_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub struct UploadFile {
    pub content: String,
    #[serde(rename = "contentType")]
    pub content_type: String,
}

#[derive(Debug)]
pub struct Bundle {
    pub manifest: BTreeMap<String, UploadFile>,
    pub raw_bytes: usize,
    pub sha256: BTreeMap<String, String>,
}

#[derive(Clone, Debug)]
pub struct FileBytes {
    pub path: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// The content type a remote path's extension gives, or an error for an
/// unsupported extension.
pub fn content_type_for(path: &str) -> Result<&'static str> {
    mime::for_path(path)
}

/// Original byte length of an encoded upload entry.
pub fn decoded_len(file: &UploadFile) -> usize {
    if mime::is_text(&file.content_type).unwrap_or(true) {
        file.content.len()
    } else {
        let padding = file
            .content
            .bytes()
            .rev()
            .take_while(|b| *b == b'=')
            .count();
        file.content.len() / 4 * 3 - padding
    }
}

/// The sha256 of each file's original bytes, by path. Unlike an encoded
/// bundle it accepts any bytes, as pulled remote files may be.
pub fn hashes(files: &[FileBytes]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|file| {
            (
                file.path.clone(),
                format!("{:x}", Sha256::digest(&file.bytes)),
            )
        })
        .collect()
}

/// Validate and encode original bytes using the Frame manifest format.
pub fn bundle_from_files(files: &[FileBytes]) -> Result<Bundle> {
    validate_set(files.iter().map(|file| file.path.as_str()))?;
    encode_files(files)
}

/// Encode some files of an artifact for a partial update. Unlike a complete
/// set it needs no `index.html`, but every path is still validated and the
/// paths may not repeat, even in another letter case.
pub fn encode_files(files: &[FileBytes]) -> Result<Bundle> {
    let mut seen = std::collections::BTreeSet::new();
    for file in files {
        validate_path(&file.path)?;
        if !seen.insert(file.path.to_lowercase()) {
            return Err(Error::Validation(
                "Asset paths contain duplicates or case-insensitive collisions.".into(),
            ));
        }
    }
    let mut bundle = Bundle {
        manifest: BTreeMap::new(),
        raw_bytes: 0,
        sha256: BTreeMap::new(),
    };
    for file in files {
        bundle.raw_bytes = bundle
            .raw_bytes
            .checked_add(file.bytes.len())
            .ok_or_else(|| Error::Validation("Asset size exceeds 256 MiB.".into()))?;
        if bundle.raw_bytes > MAX_LOCAL_BYTES {
            return Err(Error::Validation("Asset size exceeds 256 MiB.".into()));
        }
        let text = mime::is_text(&file.content_type)?;
        let content = if text {
            std::str::from_utf8(&file.bytes)
                .map_err(|_| Error::Validation(format!("Asset is not valid UTF-8: {}", file.path)))?
                .to_owned()
        } else {
            STANDARD.encode(&file.bytes)
        };
        bundle.sha256.insert(
            file.path.clone(),
            format!("{:x}", Sha256::digest(&file.bytes)),
        );
        bundle.manifest.insert(
            file.path.clone(),
            UploadFile {
                content,
                content_type: file.content_type.clone(),
            },
        );
    }
    Ok(bundle)
}
