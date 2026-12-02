//! `file list|get|replace|patch`: reading and editing single files of an artifact.
//!
//! Every edit is a partial update (`mode: patch`) whose `baseVersion` is the
//! version the content was read from. It is never filled in from the current
//! version, so a concurrent change stops the edit with a conflict. The local
//! `.artifact-state.json` of any pulled copy is not touched; a later `push`
//! from that copy stops at the conflict and asks for a fresh pull.
use super::patch_payload::{body, chunks, entries, reject_type_files, Entry, Identity};
use super::Context;
use crate::api::{artifact_id, validate_version, Attempt};
use crate::cli::FileAction;
use crate::error::{Error, Result};
use crate::files::{read_local_file, FileBytes, MAX_BYTES};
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
        } => {
            patch(
                context,
                &target,
                &base_version,
                &put,
                &delete,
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
    output.write_all(bytes)?;
    output.sync_all()?;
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
    if grown > MAX_BYTES {
        return Err(Error::Validation(
            "The edited file would exceed 16 MiB.".into(),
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
    let group = entries(std::slice::from_ref(&put), &[])?;
    let identity = identity(&metadata)?;
    let request = body(&id, &metadata.version, &identity, &group, label.as_deref())?;
    let mut result = json!({
        "artifact_id": id, "base_version": metadata.version, "path": path,
        "replacements": if all { matches } else { 1 },
        "sha256_before": format!("{:x}", Sha256::digest(&file.bytes)),
        "sha256_after": format!("{:x}", Sha256::digest(&put.bytes)),
    });
    if dry_run {
        result["dry_run"] = json!(true);
        result["remote_written"] = json!(false);
        return Ok(result);
    }
    let deployed = client.deploy(&request, &Attempt::for_files()).await?;
    result["version"] = json!(deployed.version);
    result["attempt_id"] = json!(deployed.attempt_id);
    result["replayed"] = json!(deployed.replayed);
    result["remote_written"] = json!(true);
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
async fn patch(
    context: &Context,
    target: &str,
    base_version: &str,
    put: &[String],
    delete: &[String],
    split: bool,
    dry_run: bool,
    label: Option<String>,
) -> Result<Value> {
    validate_version(base_version)?;
    let id = artifact_id(target)?;
    let files = put
        .iter()
        .map(|spec| {
            let (remote, local) = spec
                .split_once('=')
                .ok_or_else(|| Error::Validation("--put takes REMOTE_PATH=LOCAL_FILE.".into()))?;
            read_local_file(Path::new(local), remote)
        })
        .collect::<Result<Vec<_>>>()?;
    let all = entries(&files, delete)?;
    let paths: Vec<String> = all.iter().map(|(path, _)| path.clone()).collect();
    let groups = chunks(all, split)?;
    let client = context.client()?;
    let (metadata, listed) = client.list_files(&id, Some(base_version)).await?;
    // The file list also marks type files when the details omit them.
    let mut type_files = metadata.type_files();
    type_files.extend(
        listed
            .iter()
            .filter(|file| file.type_managed)
            .map(|file| (file.path.clone(), file.sha256.clone())),
    );
    let identity = identity(&metadata)?;
    reject_type_files(paths.iter().map(String::as_str), &type_files)?;
    // Build every request now, so a bad label or size stops the change before any part is sent.
    // Later parts use the version the earlier part returns, so size them with the longest allowed ID.
    let longest = "v".repeat(128);
    for (index, group) in groups.iter().enumerate() {
        let label = (index + 1 == groups.len())
            .then_some(label.as_deref())
            .flatten();
        body(&id, &longest, &identity, group, label)?;
    }
    let mut result = json!({
        "artifact_id": id, "base_version": base_version, "put": files.len(),
        "deleted": delete.len(), "parts": groups.len(), "paths": paths,
    });
    if dry_run {
        let current = client.detail(&id, None).await?;
        let live = current.live.unwrap_or(current.version);
        result["live_version"] = json!(live);
        result["would_conflict"] = json!(live != base_version);
        result["dry_run"] = json!(true);
        result["remote_written"] = json!(false);
        return Ok(result);
    }
    let applied = send(
        &client,
        &id,
        base_version,
        &identity,
        groups,
        label.as_deref(),
    )
    .await?;
    result["version"] = json!(applied.last());
    result["applied_versions"] = json!(applied);
    result["remote_written"] = json!(true);
    Ok(result)
}

/// Send the groups in order. Each write's base is the version the previous one
/// returned. A failure stops the run: later groups are never sent, because the
/// next base would not be known after an unknown outcome.
async fn send(
    client: &crate::api::ApiClient,
    id: &str,
    base: &str,
    identity: &Identity,
    groups: Vec<Vec<Entry>>,
    label: Option<&str>,
) -> Result<Vec<String>> {
    let total = groups.len();
    let mut applied: Vec<String> = Vec::new();
    let mut base = base.to_owned();
    for (index, group) in groups.iter().enumerate() {
        let label = (index + 1 == total).then_some(label).flatten();
        let outcome = match body(id, &base, identity, group, label) {
            Ok(request) => client.deploy(&request, &Attempt::for_files()).await,
            Err(error) => Err(error),
        };
        match outcome {
            Ok(deployed) => {
                base = deployed.version.clone();
                applied.push(deployed.version);
            }
            Err(error) if applied.is_empty() => return Err(error),
            Err(error) => {
                return Err(Error::SplitStopped {
                    cause: Box::new(error),
                    applied_versions: applied,
                    pending_paths: groups[index..]
                        .iter()
                        .flatten()
                        .map(|(path, _)| path.clone())
                        .collect(),
                })
            }
        }
    }
    Ok(applied)
}

fn identity(metadata: &crate::api::ArtifactMetadata) -> Result<Identity> {
    let missing = || Error::Protocol("The artifact details lack its title or favicon".into());
    Ok(Identity {
        title: metadata.title.clone().ok_or_else(missing)?,
        favicon: metadata.favicon.clone().ok_or_else(missing)?,
    })
}
