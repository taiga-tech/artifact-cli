//! `file list|get|replace|patch`: reading and editing single files of an artifact.
//!
//! Every edit is a partial update (`mode: patch`) whose `baseVersion` is the
//! version the content was read from. It is never filled in from the current
//! version, so a concurrent change stops the edit with a conflict. The local
//! `.artifact-state.json` of any pulled copy is not touched; a later `push`
//! from that copy stops at the conflict and asks for a fresh pull.
pub(super) mod copy;
pub(super) mod patch;
pub(super) mod payload;
#[cfg(test)]
mod tests;
use crate::api::Attempt;
use crate::cli::FileAction;
use crate::commands::file::copy::CopyRequest;
use crate::commands::file::payload::{body, change, reject_type_files, Identity};
use crate::commands::stage::stage;
use crate::commands::Context;
use crate::error::{Error, Result};
use crate::files::{FileBytes, MAX_STAGED_FILE_BYTES};
use crate::id::artifact_id;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

pub(super) async fn run(context: &Context, action: FileAction) -> Result<Value> {
    match action {
        FileAction::List { target, version } => list(context, &target, version.as_deref()).await,
        FileAction::Get {
            target,
            path,
            version,
            output,
        } => get(context, &target, &path, version.as_deref(), output).await,
        FileAction::Replace {
            target,
            path,
            old,
            new,
            all,
            dry_run,
            label,
        } => replace(context, &target, &path, &old, &new, all, dry_run, label).await,
        FileAction::Patch {
            target,
            base_version,
            put,
            delete,
            split,
            dry_run,
            label,
            copy_from,
            source_version,
            copy,
        } => {
            let copies = CopyRequest::new(copy_from, source_version, copy)?;
            patch::patch(
                context,
                &target,
                &base_version,
                &put,
                &delete,
                copies,
                split,
                dry_run,
                label,
            )
            .await
        }
    }
}

async fn list(context: &Context, target: &str, version: Option<&str>) -> Result<Value> {
    let id = artifact_id(target)?;
    let (metadata, files) = context.client()?.list_files(&id, version).await?;
    Ok(
        json!({"artifact_id": id, "version": metadata.version, "count": files.len(), "files": files}),
    )
}

async fn get(
    context: &Context,
    target: &str,
    path: &str,
    version: Option<&str>,
    output: Option<PathBuf>,
) -> Result<Value> {
    let id = artifact_id(target)?;
    // Refuse before any request when the destination is already taken.
    if let Some(output) = &output {
        if std::fs::symlink_metadata(output).is_ok() {
            return Err(Error::Validation(
                "The output file already exists. Choose a new path.".into(),
            ));
        }
    }
    let (metadata, file, _) = context.client()?.read_file(&id, version, path).await?;
    let mut result = json!({
        "artifact_id": id, "version": metadata.version, "path": file.path,
        "content_type": file.content_type, "size": file.bytes.len(),
        "sha256": format!("{:x}", Sha256::digest(&file.bytes)),
    });
    match output {
        Some(output) => {
            write_new(&output, &file.bytes)?;
            result["output"] = json!(output.display().to_string());
        }
        None => match std::str::from_utf8(&file.bytes) {
            Ok(text) => result["content"] = json!(text),
            Err(_) => result["content_base64"] = json!(STANDARD.encode(&file.bytes)),
        },
    }
    Ok(result)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    // create_new fails on an existing file or link, so nothing is overwritten or followed.
    let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
    // Remove a partial file, so a rerun is not refused because the path exists.
    if let Err(error) = output.write_all(bytes).and_then(|()| output.sync_all()) {
        drop(output);
        let _ = std::fs::remove_file(path);
        return Err(error.into());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn replace(
    context: &Context,
    target: &str,
    path: &str,
    old: &str,
    new: &str,
    all: bool,
    dry_run: bool,
    label: Option<String>,
) -> Result<Value> {
    if old.is_empty() || old == new {
        return Err(Error::Validation(
            "--old must be non-empty and different from --new.".into(),
        ));
    }
    let id = artifact_id(target)?;
    let client = context.client()?;
    let (metadata, file, type_managed) = client.read_file(&id, None, path).await?;
    let mut type_files = metadata.type_files();
    if type_managed {
        type_files.insert(path.to_owned(), None);
    }
    reject_type_files([path], &type_files)?;
    let text = String::from_utf8(file.bytes.clone())
        .map_err(|_| Error::Validation("The file is not valid UTF-8 text.".into()))?;
    let matches = text.matches(old).count();
    if matches == 0 {
        return Err(Error::Validation(
            "--old does not occur in the file.".into(),
        ));
    }
    if matches > 1 && !all {
        return Err(Error::Validation(format!(
            "--old occurs {matches} times. Make it longer so it is unique, or add --all."
        )));
    }
    let count = if all { matches } else { 1 };
    // Check the size before building the result, so a huge --new cannot exhaust memory.
    let grown = text.len() + count * new.len().saturating_sub(old.len());
    if grown > MAX_STAGED_FILE_BYTES {
        return Err(Error::Validation(
            "The edited file would exceed 18 MiB.".into(),
        ));
    }
    let edited = if all {
        text.replace(old, new)
    } else {
        text.replacen(old, new, 1)
    };
    let put = FileBytes {
        path: path.to_owned(),
        content_type: file.content_type.clone(),
        bytes: edited.into_bytes(),
    };
    let change = change(std::slice::from_ref(&put), &[], &[])?;
    let identity = identity(&metadata)?;
    let request = body(
        &id,
        &metadata.version,
        &identity,
        &change.entries,
        label.as_deref(),
    )?;
    let mut result = json!({
        "artifact_id": id, "base_version": metadata.version, "path": path,
        "replacements": if all { matches } else { 1 },
        "sha256_before": format!("{:x}", Sha256::digest(&file.bytes)),
        "sha256_after": format!("{:x}", Sha256::digest(&put.bytes)),
    });
    result["route"] = json!(change.route());
    if dry_run {
        result["dry_run"] = json!(true);
        result["remote_written"] = json!(false);
        return Ok(result);
    }
    if !change.staged.is_empty() {
        stage(&client, Some(&id), &change.staged, &mut None).await?;
    }
    let deployed = client.deploy(&request, &Attempt::for_files()).await?;
    result["version"] = json!(deployed.version);
    result["attempt_id"] = json!(deployed.attempt_id);
    result["replayed"] = json!(deployed.replayed);
    result["remote_written"] = json!(true);
    Ok(result)
}

pub(super) fn identity(metadata: &crate::api::ArtifactMetadata) -> Result<Identity> {
    let missing = || Error::Protocol("The artifact details lack its title or favicon".into());
    Ok(Identity {
        title: metadata.title.clone().ok_or_else(missing)?,
        favicon: metadata.favicon.clone().ok_or_else(missing)?,
    })
}
