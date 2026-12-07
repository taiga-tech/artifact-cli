//! `file patch`: several files changed in one version-based chain of writes.
//!
//! Large content is staged first (see `stage`), copies are made from a fixed
//! source version, and the writes then refer to both by `sha256`. The base of
//! each write is the version the previous one returned.
use crate::api::{ApiClient, Attempt};
use crate::commands::file::copy::{plan as plan_copies, CopyRequest};
use crate::commands::file::identity;
use crate::commands::file::payload::{
    body, change, chunks, copied_entries, reject_type_files, Entry, Identity,
};
use crate::commands::stage::stage;
use crate::commands::Context;
use crate::error::{Error, Result};
use crate::files::read_local_file;
use crate::id::{artifact_id, validate_version};
use serde_json::{json, Value};
use std::path::Path;

#[allow(clippy::too_many_arguments)]
pub(in crate::commands) async fn patch(
    context: &Context,
    target: &str,
    base_version: &str,
    put: &[String],
    delete: &[String],
    copies: Option<CopyRequest>,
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
    let destinations = copies
        .as_ref()
        .map(CopyRequest::destinations)
        .unwrap_or_default();
    let change = change(&files, delete, &destinations)?;
    let mut paths: Vec<String> = change
        .entries
        .iter()
        .map(|(path, _)| path.clone())
        .collect();
    paths.extend(destinations);
    paths.sort();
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
    let copy_plan = match &copies {
        Some(request) => Some(plan_copies(&client, request).await?),
        None => None,
    };
    // Build every request now, so a bad label or size stops the change before
    // anything is staged or sent. Copied files stand in with placeholder hashes;
    // later writes use the version the earlier one returns, so size them with
    // the longest allowed version ID.
    let mut planned = change.entries.clone();
    if let Some(plan) = &copy_plan {
        planned.extend(plan.items().iter().zip(plan.content_types()).map(
            |(item, content_type)| {
                (
                    item.path.clone(),
                    json!({"sha256": "0".repeat(64), "contentType": content_type}),
                )
            },
        ));
    }
    let groups = chunks(planned, split)?;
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
        "route": change.route(),
    });
    if !change.staged.is_empty() {
        result["staged_files"] = json!(change.staged.len());
        result["staged_bytes"] = json!(change.staged.iter().map(|f| f.size).sum::<u64>());
    }
    if let Some(plan) = &copy_plan {
        result["copy"] = plan.describe();
        result["copied_files"] = json!(plan.items().len());
    }
    if dry_run {
        let current = client.detail(&id, None).await?;
        let live = current.live.unwrap_or(current.version);
        result["live_version"] = json!(live);
        result["would_conflict"] = json!(live != base_version);
        result["dry_run"] = json!(true);
        result["remote_written"] = json!(false);
        return Ok(result);
    }
    // Staging and copying publish nothing, so a failure here is simply rerun.
    if !change.staged.is_empty() {
        stage(&client, Some(&id), &change.staged, &mut None).await?;
    }
    let mut entries = change.entries;
    if let Some(plan) = &copy_plan {
        let copied = client.copy(&id, plan.items()).await?;
        plan.verify(&copied)?;
        entries.extend(copied_entries(&copied));
    }
    let groups = chunks(entries, split)?;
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
    client: &ApiClient,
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
