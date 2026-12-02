use super::{
    bundle_from_files, mime, validate_path, Bundle, FileBytes, MAX_BYTES, MAX_LOCAL_BYTES,
    MAX_LOCAL_FILES,
};
use crate::error::{Error, Result};
use std::fs::{self, File, Metadata};
use std::io::Read;
use std::path::Path;

/// Collect already-built static assets. This function never runs build scripts.
pub fn collect(source: &Path) -> Result<Bundle> {
    let metadata = fs::symlink_metadata(source)?;
    reject_link(&metadata)?;
    if metadata.is_file() {
        let extension = source.extension().and_then(|s| s.to_str()).unwrap_or("");
        if !extension.eq_ignore_ascii_case("html") && !extension.eq_ignore_ascii_case("htm") {
            return Err(Error::Validation(
                "A single-file source must be an HTML file.".into(),
            ));
        }
        let bytes = read_limited(open_file(source)?, MAX_BYTES)?;
        return bundle_from_files(&[FileBytes {
            path: "index.html".into(),
            content_type: "text/html".into(),
            bytes,
        }]);
    }
    if !metadata.is_dir() {
        return Err(Error::Validation(
            "The source must be a regular HTML file or static directory.".into(),
        ));
    }
    let root = source.canonicalize()?;
    let anchor = open_directory(&root)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = anchor.file.metadata()?;
        if opened.dev() != metadata.dev() || opened.ino() != metadata.ino() {
            return Err(Error::Validation(
                "The source directory changed while opening it; retry.".into(),
            ));
        }
    }
    let mut collector = Collector {
        root: &root,
        anchor: &anchor,
        files: Vec::new(),
        bytes: 0,
        entries: 0,
    };
    collector.directory(&root)?;
    bundle_from_files(&collector.files)
}

struct Collector<'a> {
    root: &'a Path,
    anchor: &'a Anchor,
    files: Vec<FileBytes>,
    bytes: usize,
    entries: usize,
}

impl Collector<'_> {
    fn directory(&mut self, directory: &Path) -> Result<()> {
        // Bound traversal even when there are thousands of empty directories.
        if directory
            .strip_prefix(self.root)
            .map_or(0, |p| p.components().count())
            > 128
        {
            return Err(Error::Validation(
                "The static directory nesting is too deep.".into(),
            ));
        }
        let mut children = Vec::new();
        for entry in fs::read_dir(directory)? {
            if children.len() + self.entries >= 8192 {
                return Err(Error::Validation(
                    "The source contains too many directory entries.".into(),
                ));
            }
            children.push(entry?);
        }
        children.sort_by_key(|entry| entry.file_name());
        for entry in children {
            self.entries += 1;
            if self.entries > 8192 {
                return Err(Error::Validation(
                    "The source contains too many directory entries.".into(),
                ));
            }
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| Error::Validation("Asset filenames must be valid UTF-8.".into()))?;
            if name.starts_with('.')
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    "node_modules" | "target"
                )
            {
                continue;
            }
            let metadata = fs::symlink_metadata(entry.path())?;
            reject_link(&metadata)?;
            let relative = slash_path(entry.path().strip_prefix(self.root).map_err(|_| {
                Error::Validation("An asset escaped the source directory.".into())
            })?)?;
            validate_path(&relative)?;
            if metadata.is_dir() {
                self.directory(&entry.path())?;
            } else if metadata.is_file() {
                if self.files.len() == MAX_LOCAL_FILES {
                    return Err(Error::Validation(
                        "An artifact may contain at most 4080 files.".into(),
                    ));
                }
                let content_type = mime::for_path(&relative)?.to_owned();
                let file = open_beneath(self.anchor, self.root, &relative)?;
                let bytes = read_limited(file, MAX_LOCAL_BYTES - self.bytes)?;
                self.bytes += bytes.len();
                self.files.push(FileBytes {
                    path: relative,
                    content_type,
                    bytes,
                });
            } else {
                return Err(Error::Validation(
                    "The source contains a non-regular asset.".into(),
                ));
            }
        }
        Ok(())
    }
}

fn slash_path(path: &Path) -> Result<String> {
    path.components()
        .map(|component| {
            component
                .as_os_str()
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| Error::Validation("Asset filenames must be valid UTF-8.".into()))
        })
        .collect::<Result<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

pub(super) fn reject_link(metadata: &Metadata) -> Result<()> {
    let is_link = metadata.file_type().is_symlink();
    #[cfg(windows)]
    let is_link = {
        use std::os::windows::fs::MetadataExt;
        is_link || metadata.file_attributes() & 0x400 != 0
    };
    if is_link {
        return Err(Error::Validation(
            "Symbolic links and reparse points are not accepted as assets.".into(),
        ));
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn open_file(path: &Path) -> Result<File> {
    use rustix::fs::{open, Mode, OFlags};
    let fd = open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(std::io::Error::from)?;
    Ok(File::from(fd))
}

#[cfg(not(unix))]
pub(super) fn open_file(path: &Path) -> Result<File> {
    reject_link(&fs::symlink_metadata(path)?)?;
    let file = File::open(path)?;
    reject_link(&fs::symlink_metadata(path)?)?;
    Ok(file)
}

struct Anchor {
    #[cfg(unix)]
    file: File,
}

#[cfg(unix)]
fn open_directory(path: &Path) -> Result<Anchor> {
    use rustix::fs::{open, Mode, OFlags};
    Ok(Anchor {
        file: File::from(
            open(
                path,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )
            .map_err(std::io::Error::from)?,
        ),
    })
}

#[cfg(not(unix))]
fn open_directory(path: &Path) -> Result<Anchor> {
    reject_link(&fs::symlink_metadata(path)?)?;
    Ok(Anchor {})
}

#[cfg(unix)]
fn open_beneath(anchor: &Anchor, _root: &Path, relative: &str) -> Result<File> {
    use rustix::fs::{openat, Mode, OFlags};
    let mut current = anchor.file.try_clone()?;
    let parts = relative.split('/').collect::<Vec<_>>();
    for (index, part) in parts.iter().enumerate() {
        let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        if index + 1 != parts.len() {
            flags |= OFlags::DIRECTORY;
        }
        current = File::from(
            openat(&current, *part, flags, Mode::empty()).map_err(std::io::Error::from)?,
        );
    }
    Ok(current)
}

#[cfg(not(unix))]
fn open_beneath(_anchor: &Anchor, root: &Path, relative: &str) -> Result<File> {
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
        reject_link(&fs::symlink_metadata(&path)?)?;
    }
    open_file(&path)
}

pub(super) fn read_limited(file: File, limit: usize) -> Result<Vec<u8>> {
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(Error::Validation("Assets must be regular files.".into()));
    }
    if metadata.len() > limit as u64 {
        return Err(Error::Validation(format!(
            "Asset size exceeds {} MiB.",
            limit / (1024 * 1024)
        )));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(Error::Validation(format!(
            "Asset size exceeds {} MiB.",
            limit / (1024 * 1024)
        )));
    }
    Ok(bytes)
}
