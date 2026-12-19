mod attempt;
mod dirs;
mod state;
pub use attempt::AttemptRecord;
#[cfg(test)]
pub(crate) use attempt::REFUSE_SAVE;
pub use dirs::{config_dir, home_dir};
pub use state::{compare_hashes, State};

use crate::error::{Error, Result};
use crate::id::artifact_id;
use serde::{Deserialize, Serialize};
use std::fs;
#[cfg(not(windows))]
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

pub const CONFIG_NAME: &str = ".artifact.toml";
pub const STATE_NAME: &str = ".artifact-state.json";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub schema_version: u32,
    pub artifact: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

pub struct Project {
    pub root: PathBuf,
    pub config: Config,
}

impl Project {
    pub fn find(start: &Path) -> Result<Option<Self>> {
        let start = fs::canonicalize(start)?;
        let mut current = if start.is_file() {
            start
                .parent()
                .ok_or_else(|| Error::Config("Source has no parent".into()))?
                .to_path_buf()
        } else {
            start
        };
        loop {
            let file = current.join(CONFIG_NAME);
            if file.try_exists()? || fs::symlink_metadata(&file).is_ok() {
                let raw = bounded_read(&file, 64 * 1024)?;
                let text = std::str::from_utf8(&raw)
                    .map_err(|_| Error::Config("Project configuration must be UTF-8".into()))?;
                let config: Config = toml::from_str(text)
                    .map_err(|_| Error::Config("Invalid .artifact.toml".into()))?;
                if config.schema_version != 1 {
                    return Err(Error::Config("Unsupported project schema version".into()));
                }
                let project = Self {
                    root: current,
                    config,
                };
                artifact_id(&project.config.artifact)?;
                project.source()?;
                return Ok(Some(project));
            }
            if current.join(".git").exists() || !current.pop() {
                return Ok(None);
            }
        }
    }

    pub fn required(start: &Path) -> Result<Self> {
        Self::find(start)?.ok_or_else(|| Error::Config("No .artifact.toml found. Run artifact init <id> --source <directory>, or pull an artifact first.".into()))
    }

    pub fn for_source(source: &Path, artifact: String, title: Option<String>) -> Result<Self> {
        let meta = fs::symlink_metadata(source)?;
        if meta.file_type().is_symlink() {
            return Err(Error::Validation(
                "Source must not be a symbolic link".into(),
            ));
        }
        let canonical = fs::canonicalize(source)?;
        let (root, source) = if meta.is_dir() {
            (canonical, ".".to_owned())
        } else if meta.is_file() {
            let parent = canonical
                .parent()
                .ok_or_else(|| Error::Config("Source has no parent".into()))?
                .to_path_buf();
            let name = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| Error::Config("Source filename must be UTF-8".into()))?
                .to_owned();
            (parent, name)
        } else {
            return Err(Error::Validation(
                "Source must be a file or directory".into(),
            ));
        };
        Ok(Self {
            root,
            config: Config {
                schema_version: 1,
                artifact,
                source,
                title,
            },
        })
    }

    pub fn source(&self) -> Result<PathBuf> {
        let relative = Path::new(&self.config.source);
        if relative.as_os_str().is_empty()
            || relative.is_absolute()
            || relative.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(Error::Config(
                "Project source must be a relative path within its directory".into(),
            ));
        }
        let path = self.root.join(relative);
        let resolved = fs::canonicalize(&path)?;
        if !resolved.starts_with(&self.root) {
            return Err(Error::Config("Project source escapes its directory".into()));
        }
        Ok(path)
    }

    pub fn ensure_new(&self) -> Result<()> {
        for name in [CONFIG_NAME, STATE_NAME] {
            match fs::symlink_metadata(self.root.join(name)) {
                Ok(_) => {
                    return Err(Error::Config(format!(
                    "{name} already exists. Use artifact push to update the associated artifact."
                )))
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
            }
        }
        // Check that metadata can be created before performing a remote write.
        let probe = tempfile::NamedTempFile::new_in(&self.root)?;
        probe.close()?;
        Ok(())
    }

    pub fn save_new(&self) -> Result<()> {
        let text = toml::to_string_pretty(&self.config)
            .map_err(|_| Error::Config("Cannot encode project configuration".into()))?;
        atomic_write(&self.root.join(CONFIG_NAME), text.as_bytes(), false)
    }

    pub fn state(&self) -> Result<Option<State>> {
        let path = self.root.join(STATE_NAME);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(_) => (),
        }
        let state: State = serde_json::from_slice(&bounded_read(&path, 2 * 1024 * 1024)?)
            .map_err(|_| Error::Config("Invalid .artifact-state.json".into()))?;
        state.validate(&self.config)?;
        Ok(Some(state))
    }

    pub fn save_state(&self, state: &State) -> Result<()> {
        state.validate(&self.config)?;
        let bytes = serde_json::to_vec_pretty(state)
            .map_err(|_| Error::Config("Cannot encode synchronization state".into()))?;
        atomic_write(&self.root.join(STATE_NAME), &bytes, true)
    }
}

fn bounded_read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > max as u64 {
        return Err(Error::Config(
            "Metadata must be a regular file within the size limit".into(),
        ));
    }
    let mut data = Vec::new();
    #[cfg(unix)]
    let file = File::from(
        rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::NONBLOCK,
            rustix::fs::Mode::empty(),
        )
        .map_err(std::io::Error::from)?,
    );
    #[cfg(windows)]
    let file = {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x0020_0000)
            .open(path)?;
        if file.metadata()?.file_attributes() & 0x400 != 0 {
            return Err(Error::Config("Metadata must not be a reparse point".into()));
        }
        file
    };
    #[cfg(not(any(unix, windows)))]
    let file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(Error::Config("Metadata must be a regular file".into()));
    }
    file.take(max as u64 + 1).read_to_end(&mut data)?;
    if data.len() > max {
        return Err(Error::Config("Metadata exceeds the size limit".into()));
    }
    Ok(data)
}

fn atomic_write(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !replace || !meta.is_file() || meta.file_type().is_symlink() {
            return Err(Error::Config(
                "Refusing to overwrite project metadata".into(),
            ));
        }
    }
    let parent = path
        .parent()
        .ok_or_else(|| Error::Config("Metadata path has no parent".into()))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    if replace {
        file.persist(path).map_err(|e| Error::Io(e.error))?;
    } else {
        file.persist_noclobber(path)
            .map_err(|e| Error::Io(e.error))?;
    }
    Ok(())
}
