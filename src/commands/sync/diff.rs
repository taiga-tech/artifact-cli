use crate::commands::{local, Context};
use crate::config::{compare_hashes, Project};
use crate::error::Result;
use crate::files::{bundle_from_files, collect};
use serde_json::{json, Value};

pub(in crate::commands) async fn diff(context: &Context, remote: bool) -> Result<Value> {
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
