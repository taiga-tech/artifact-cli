//! Daily log files: append without following links, and delete old ones.
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

pub(super) fn append(directory: &Path, date: &str, line: &str) -> io::Result<()> {
    prepare(directory)?;
    // One write of the whole line keeps concurrent runs from interleaving.
    open(&directory.join(format!("{date}.log")))?.write_all(line.as_bytes())
}

fn refused(what: &'static str) -> io::Error {
    io::Error::other(what)
}

fn prepare(directory: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)?;
    if !fs::symlink_metadata(directory)?.is_dir() {
        return Err(refused("the log directory must not be a link"));
    }
    Ok(())
}

#[cfg(unix)]
fn open(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags};
    let file = File::from(rustix::fs::open(
        path,
        OFlags::WRONLY | OFlags::APPEND | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::RUSR | Mode::WUSR,
    )?);
    if !file.metadata()?.is_file() {
        return Err(refused("the log must be a regular file"));
    }
    Ok(file)
}

#[cfg(windows)]
fn open(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let file = fs::OpenOptions::new()
        .append(true)
        .create(true)
        .custom_flags(0x0020_0000)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
        return Err(refused("the log must be a regular file"));
    }
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn open(path: &Path) -> io::Result<File> {
    if fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_file()) {
        return Err(refused("the log must be a regular file"));
    }
    fs::OpenOptions::new().append(true).create(true).open(path)
}

/// Delete `YYYY-MM-DD.log` files dated before `cutoff`. Anything else stays.
pub(super) fn sweep(directory: &Path, cutoff: &str) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let old = name.to_str().and_then(dated).is_some_and(|d| d < cutoff);
        let path = entry.path();
        if old && fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_file()) {
            // A file that cannot be removed is tried again on a later run.
            let _ = fs::remove_file(path);
        }
    }
}

fn dated(name: &str) -> Option<&str> {
    let date = name.strip_suffix(".log")?;
    let shape = date.len() == 10
        && date.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    shape.then_some(date)
}
