//! Reading one local file for a partial update.
use super::collect::{open_file, read_limited, reject_link};
use super::{mime, validate_path, FileBytes, MAX_STAGED_FILE_BYTES};
use crate::error::Result;
use std::fs;
use std::path::Path;

/// Read a regular, non-link file to upload at `remote_path`. The content type
/// follows the remote path's extension, as it does for a directory upload.
pub fn read_local_file(local: &Path, remote_path: &str) -> Result<FileBytes> {
    validate_path(remote_path)?;
    let content_type = mime::for_path(remote_path)?.to_owned();
    reject_link(&fs::symlink_metadata(local)?)?;
    let bytes = read_limited(open_file(local)?, MAX_STAGED_FILE_BYTES)?;
    Ok(FileBytes {
        path: remote_path.to_owned(),
        content_type,
        bytes,
    })
}

/// Read a regular, non-link file through one opened handle, so the size and
/// type checked are those of the bytes read, even if the path changes meanwhile.
pub fn read_regular_file(path: &Path, limit: usize) -> Result<Vec<u8>> {
    read_limited(open_file(path)?, limit)
}
