use crate::commands::{local, payload, target, typed, Context};
use crate::config::{compare_hashes, Project};
use crate::error::{Error, Result};
use crate::files::{bundle_from_files, collect};
use crate::id::validate_version;
use serde_json::{json, Value};

pub(super) async fn diff(context: &Context, remote: bool) -> Result<Value> {
    if !remote {
        return local::status();
    }
    let project = Project::required(&std::env::current_dir()?)?;
    let local = collect(&project.source()?)?;
    let snapshot = context
        .client()?
        .snapshot(&project.config.artifact, None)
        .await?;
    let remote = bundle_from_files(&snapshot.assets)?;
    Ok(
        json!({"artifact_id":project.config.artifact,"version":snapshot.metadata.version,"remote_checked":true,
        "comparison":"local_against_remote","changes":compare_hashes(&local.sha256,&remote.sha256)}),
    )
}

pub(super) async fn rollback(
    context: &Context,
    input: Option<&str>,
    version: &str,
    expected_base: Option<&str>,
    label: Option<String>,
    dry_run: bool,
) -> Result<Value> {
    let id = target(input)?;
    validate_version(version)?;
    if let Some(base) = expected_base {
        validate_version(base)?;
    }
    let client = context.client()?;
    let history = client.versions(&id).await?;
    let live = history
        .get("live")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Protocol("Version history has no live version".into()))?;
    if expected_base.is_some_and(|base| base != live) {
        return Err(Error::Conflict);
    }
    if !history
        .get("versions")
        .and_then(Value::as_array)
        .is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.get("version").and_then(Value::as_str) == Some(version))
        })
    {
        return Err(Error::Validation(
            "Requested version is not in the retained history".into(),
        ));
    }
    let snapshot = client.snapshot(&id, Some(version)).await?;
    let restored = bundle_from_files(&snapshot.assets)?;
    // The write lands on the live artifact, so its type files are the ones the
    // service refuses. Historical details may omit the per-file `src` marker.
    let live_details = client.detail(&id, None).await?;
    let type_files = client
        .type_files(&live_details)
        .await?
        .into_keys()
        .chain(snapshot.metadata.type_files().into_keys())
        .map(|path| (path, None))
        .collect();
    let (bundle, excluded) = typed::exclude_type_files(&restored, &type_files)?;
    let plan = payload::plan(
        &bundle,
        snapshot.metadata.title.as_deref().unwrap_or("Artifact"),
        snapshot.metadata.favicon.as_deref().unwrap_or("*"),
        Some(&id),
        Some(live),
        label.as_deref(),
    )?;
    if dry_run {
        let mut result = payload::preview(&bundle, &plan.body, "rollback")?;
        plan.describe(&mut result);
        result["type_files_excluded"] = json!(excluded);
        result["restored_from"] = json!(version);
        result["remote_read"] = json!(true);
        return Ok(result);
    }
    if !plan.staged.is_empty() {
        crate::commands::stage::stage(&client, Some(&id), &plan.staged, &mut None).await?;
    }
    // A rollback cannot be resent with `push --resend-attempt`, which would send
    // the local project files instead of the historical ones.
    let deployed = client
        .deploy(&plan.body, &crate::api::Attempt::new())
        .await
        .map_err(|error| match error {
            Error::OutcomeUnknown { attempt_id, .. } => Error::OutcomeUnknown {
                attempt_id,
                retry: crate::error::Retry::None,
            },
            other => other,
        })?;
    let mut result = serde_json::to_value(&deployed)
        .map_err(|_| Error::Protocol("Cannot encode deployment result".into()))?;
    result["restored_from"] = json!(version);
    result["type_files_excluded"] = json!(excluded);
    result["base_version"] = json!(live);
    result["local_files_updated"] = json!(false);
    result["restored"] = json!("files_only");
    result["message"] = json!("The historical files were deployed as a new version. Only files are restored: the database, sharing settings and uploaded assets keep their current state. Pull into a new directory to obtain the restored baseline before further edits.");
    Ok(result)
}
