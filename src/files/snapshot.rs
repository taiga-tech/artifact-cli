use super::{validate_set, FileBytes, MAX_LOCAL_BYTES};
use crate::error::{Error, Result};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn write_snapshot(destination: &Path, files: &[FileBytes]) -> Result<()> {
    write_snapshot_with(destination, files, |_| Ok(()))
}

/// Stage a complete snapshot and its caller-supplied metadata before publication.
/// Linux/macOS publish with a no-replace rename. Other systems, and filesystems
/// that refuse that rename, reserve a new directory exclusively and copy into
/// it; a process crash can leave a partial directory there.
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
    // A copy leaves the temporary tree, which TempDir removes on drop.
    if let Published::Moved = publish(stage.path(), &destination)? {
        let _ = stage.keep();
    }
    Ok(())
}

/// How the staged tree reached the destination.
enum Published {
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "android", target_vendor = "apple")),
        allow(dead_code)
    )]
    Moved,
    Copied,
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
fn publish(stage: &Path, destination: &Path) -> Result<Published> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    match renameat_with(CWD, stage, CWD, destination, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(Published::Moved),
        Err(error) if no_replace_unsupported(error) => {
            copy_publish(stage, destination).map(|()| Published::Copied)
        }
        Err(error) => Err(std::io::Error::from(error).into()),
    }
}

/// Errors with which a filesystem (NFS, some FUSE mounts) or kernel refuses
/// the no-replace flag itself, rather than the rename.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn no_replace_unsupported(error: rustix::io::Errno) -> bool {
    use rustix::io::Errno;
    // `contains`, not `matches!`: on Linux NOTSUP and OPNOTSUPP are one value.
    [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&error)
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn publish(stage: &Path, destination: &Path) -> Result<Published> {
    copy_publish(stage, destination).map(|()| Published::Copied)
}

/// Reserve the destination exclusively and copy the staged tree into it,
/// removing what was copied if a step fails.
fn copy_publish(stage: &Path, destination: &Path) -> Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_path_publishes_a_tree_without_replacing() {
        let parent = tempfile::tempdir().unwrap();
        let stage = parent.path().join("stage");
        fs::create_dir_all(stage.join("assets")).unwrap();
        fs::write(stage.join("index.html"), "page").unwrap();
        fs::write(stage.join("assets/app.js"), "code").unwrap();
        let destination = parent.path().join("pulled");
        copy_publish(&stage, &destination).unwrap();
        assert_eq!(
            fs::read_to_string(destination.join("index.html")).unwrap(),
            "page"
        );
        assert_eq!(
            fs::read_to_string(destination.join("assets/app.js")).unwrap(),
            "code"
        );
        // The destination is reserved exclusively: an existing one is kept.
        assert!(copy_publish(&stage, &destination).is_err());
        assert_eq!(
            fs::read_to_string(destination.join("index.html")).unwrap(),
            "page"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    #[test]
    fn only_an_unsupported_no_replace_rename_falls_back_to_copying() {
        use rustix::io::Errno;
        for errno in [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP] {
            assert!(no_replace_unsupported(errno), "{errno:?}");
        }
        for errno in [Errno::EXIST, Errno::ACCESS, Errno::XDEV, Errno::NOSPC] {
            assert!(!no_replace_unsupported(errno), "{errno:?}");
        }
    }
}
