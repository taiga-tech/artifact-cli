use crate::api::artifact_id;
use crate::config::{compare_hashes, Config, Project};
use crate::error::{Error, Result};
use crate::files::collect;
use serde_json::{json, Value};
use std::path::Path;

pub(super) fn init(id: &str, source: &Path, title: Option<String>) -> Result<Value> {
    let id = artifact_id(id)?;
    if std::fs::symlink_metadata(source)?.file_type().is_symlink() {
        return Err(Error::Validation(
            "Source must not be a symbolic link".into(),
        ));
    }
    let root = std::fs::canonicalize(std::env::current_dir()?)?;
    let canonical_source = std::fs::canonicalize(source)?;
    let relative = canonical_source
        .strip_prefix(&root)
        .map_err(|_| Error::Config("The source must be inside the current directory".into()))?;
    let source_string = if relative.as_os_str().is_empty() {
        ".".to_owned()
    } else {
        relative
            .to_str()
            .ok_or_else(|| Error::Config("Source path must be UTF-8".into()))?
            .replace('\\', "/")
    };
    let project = Project {
        root,
        config: Config {
            schema_version: 1,
            artifact: id.clone(),
            source: source_string,
            title,
        },
    };
    project.ensure_new()?;
    project.source()?;
    project.save_new()?;
    Ok(
        json!({"artifact_id":id,"configuration_saved":true,"source":project.config.source,
        "message":"Project initialized. Before the first push, use artifact info to inspect the live version and pass --base-version <version>."}),
    )
}

pub(super) fn status() -> Result<Value> {
    let project = Project::required(&std::env::current_dir()?)?;
    let bundle = collect(&project.source()?)?;
    match project.state()? {
        Some(state) => Ok(
            json!({"artifact_id":project.config.artifact,"base_version":state.base_version,
            "remote_checked":false,"files":bundle.manifest.len(),"bytes":bundle.raw_bytes,
            "changes":compare_hashes(&bundle.sha256,&state.sha256)}),
        ),
        None => Ok(
            json!({"artifact_id":project.config.artifact,"base_version":null,"remote_checked":false,
            "files":bundle.manifest.len(),"bytes":bundle.raw_bytes,"message":"No saved baseline. Pass --base-version for the first push, or pull into a new directory."}),
        ),
    }
}

pub(super) fn open(id: &str, print_only: bool) -> Result<Value> {
    let url = format!("https://claude.ai/code/artifact/{}", artifact_id(id)?);
    if !print_only {
        #[cfg(target_os = "macos")]
        let status = std::process::Command::new("/usr/bin/open")
            .arg(&url)
            .status();
        #[cfg(target_os = "windows")]
        let status = std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", &url])
            .status();
        #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
        let status = std::process::Command::new("xdg-open").arg(&url).status();
        if !status.is_ok_and(|status| status.success()) {
            return Ok(
                json!({"artifact_url":url,"browser_opened":false,"message":"Browser launch failed. Open the artifact_url manually."}),
            );
        }
    }
    Ok(json!({"artifact_url":url,"browser_opened":!print_only}))
}
