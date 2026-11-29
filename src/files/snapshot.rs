use super::{validate_set, FileBytes, MAX_LOCAL_BYTES};
use crate::error::{Error, Result};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn write_snapshot(destination: &Path, files: &[FileBytes]) -> Result<()> {
    write_snapshot_with(destination, files, |_| Ok(()))
}

/// Stage a complete snapshot and its caller-supplied metadata before publication.
/// Linux/macOS publish with a no-replace rename. Other systems reserve a new
/// directory exclusively; a process crash can leave a partial directory there.
pub fn write_snapshot_with(
    destination: &Path,
    files: &[FileBytes],
    prepare: impl FnOnce(&Path) -> Result<()>,
) -> Result<()> {
    validate_set(files.iter().map(|file| file.path.as_str()))?;
    let total = files
        .iter()
        .try_fold(0usize, |sum, file| sum.checked_add(file.bytes.len()))
        .ok_or_else(|| Error::Validation("Snapshot size exceeds 256 MiB.".into()))?;
    if total > MAX_LOCAL_BYTES {
        return Err(Error::Validation("Snapshot size exceeds 256 MiB.".into()));
    }
    let destination = resolve_destination(destination)?;
    ensure_absent(&destination)?;
    let parent = destination
        .parent()
        .ok_or_else(|| Error::Validation("Invalid snapshot destination.".into()))?;
    let stage = tempfile::Builder::new()
        .prefix(".artifact-pull-")
        .tempdir_in(parent)?;
    for file in files {
        let path = stage.path().join(&file.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
        output.write_all(&file.bytes)?;
        output.sync_all()?;
    }
    prepare(stage.path())?;
    publish(stage.path(), &destination)?;
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    let _ = stage.keep();
    // The fallback copy leaves a temporary tree, which TempDir removes on drop.
    Ok(())
}

fn resolve_destination(destination: &Path) -> Result<PathBuf> {
    let name = destination.file_name().ok_or_else(|| {
        Error::Validation("The snapshot destination must name a new directory.".into())
    })?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = parent.canonicalize()?;
    if !parent.is_dir() {
        return Err(Error::Validation(
            "The snapshot parent must be an existing directory.".into(),
        ));
    }
    Ok(parent.join(name))
}

fn ensure_absent(destination: &Path) -> Result<()> {
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(Error::Validation(
            "The snapshot destination already exists; choose a new directory.".into(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn publish(stage: &Path, destination: &Path) -> Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, stage, CWD, destination, RenameFlags::NOREPLACE)
        .map_err(std::io::Error::from)?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn publish(stage: &Path, destination: &Path) -> Result<()> {
    fs::create_dir(destination)?;
    let mut created_files = Vec::new();
    let mut created_dirs = vec![destination.to_path_buf()];
    let result = copy_new(stage, destination, &mut created_files, &mut created_dirs);
    if result.is_err() {
        for file in created_files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for directory in created_dirs.iter().rev() {
            let _ = fs::remove_dir(directory);
        }
    }
    result
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn copy_new(
    source: &Path,
    destination: &Path,
    files: &mut Vec<PathBuf>,
    directories: &mut Vec<PathBuf>,
) -> Result<()> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = destination.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir(&target)?;
            directories.push(target.clone());
            copy_new(&entry.path(), &target, files, directories)?;
        } else if kind.is_file() {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)?;
            files.push(target);
            std::io::copy(&mut fs::File::open(entry.path())?, &mut output)?;
            output.sync_all()?;
        } else {
            return Err(Error::Validation(
                "A staged snapshot contains a non-regular file.".into(),
            ));
        }
    }
    Ok(())
}
