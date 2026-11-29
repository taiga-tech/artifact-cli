use super::{LOGIN_HINT, MAX_CREDENTIAL_BYTES};
use crate::error::{Error, Result};
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read};
use std::path::Path;
use zeroize::Zeroizing;

pub(super) fn read_credentials(directory: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let path = directory.join(".credentials.json");
    let before = fs::symlink_metadata(&path).map_err(read_error)?;
    check_metadata(&before)?;
    let file = open_readonly(&path)?;
    let opened = file.metadata().map_err(read_error)?;
    check_metadata(&opened)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.dev() != opened.dev() || before.ino() != opened.ino() {
            return Err(Error::Auth(
                "The Claude Code credential file changed while opening it; retry the command."
                    .into(),
            ));
        }
    }
    let mut raw = Zeroizing::new(Vec::with_capacity((MAX_CREDENTIAL_BYTES + 1) as usize));
    file.take(MAX_CREDENTIAL_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(read_error)?;
    if raw.len() as u64 > MAX_CREDENTIAL_BYTES {
        return Err(Error::Auth(
            "The Claude Code credential file exceeds 1 MiB.".into(),
        ));
    }
    Ok(raw)
}

#[cfg(unix)]
fn open_readonly(path: &Path) -> Result<File> {
    use rustix::fs::{Mode, OFlags};
    // NOFOLLOW closes the symlink race. NONBLOCK prevents a substituted FIFO
    // from blocking before the opened descriptor's regular-file check.
    let descriptor = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|error| read_error(error.into()))?;
    Ok(File::from(descriptor))
}

#[cfg(windows)]
fn open_readonly(path: &Path) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_FLAG_OPEN_REPARSE_POINT opens the link itself for the metadata check.
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(0x0020_0000)
        .open(path)
        .map_err(read_error)
}

#[cfg(not(any(unix, windows)))]
fn open_readonly(path: &Path) -> Result<File> {
    File::open(path).map_err(read_error)
}

fn check_metadata(metadata: &Metadata) -> Result<()> {
    if !metadata.file_type().is_file() {
        return Err(Error::Auth(
            "The Claude Code credential path must be a regular file, not a symlink or directory."
                .into(),
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(Error::Auth(
                "The Claude Code credential file must not be a reparse point.".into(),
            ));
        }
    }
    if metadata.len() > MAX_CREDENTIAL_BYTES {
        return Err(Error::Auth(
            "The Claude Code credential file exceeds 1 MiB.".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(Error::Auth("The Claude Code credential file is accessible to another user. Set its permissions to 600 before retrying.".into()));
        }
    }
    Ok(())
}

fn read_error(error: std::io::Error) -> Error {
    let message = match error.kind() {
        ErrorKind::NotFound => "The selected Claude Code credential file does not exist.",
        ErrorKind::PermissionDenied => "The selected Claude Code credential file is not readable.",
        _ => "The selected Claude Code credential file could not be read.",
    };
    Error::Auth(format!("{message} {LOGIN_HINT}"))
}
