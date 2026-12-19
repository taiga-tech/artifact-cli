use crate::commands::{local, Context};
use crate::config::{compare_hashes, Project};
use crate::error::Result;
use crate::files::{collect, hashes};
use serde_json::{json, Value};
use std::path::Path;

pub(in crate::commands) async fn diff(context: &Context, remote: bool) -> Result<Value> {
    if !remote {
        return local::status();
    }
    diff_remote(context, &std::env::current_dir()?).await
}

/// Compare the project found from `start` with the live remote files.
pub(super) async fn diff_remote(context: &Context, start: &Path) -> Result<Value> {
    let project = Project::required(start)?;
    let local = collect(&project.source()?)?;
    let snapshot = context
        .client()?
        .snapshot(&project.config.artifact, None)
        .await?;
    // The snapshot's paths are already validated. Hash its bytes as pull does,
    // without the upload encoding rules that pulled files need not meet.
    let remote = hashes(&snapshot.assets);
    Ok(
        json!({"artifact_id":project.config.artifact,"version":snapshot.metadata.version,"remote_checked":true,
        "comparison":"local_against_remote","changes":compare_hashes(&local.sha256,&remote)}),
    )
}
