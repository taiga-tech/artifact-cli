use crate::api::ApiClient;
use crate::auth::Credential;
use crate::commands::Context;
use crate::config::{Config, Project, State};
use crate::error::{Error, Result};
use crate::files::write_snapshot_with;
use crate::id::artifact_id;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(super) async fn doctor(context: &Context, online: bool) -> Result<Value> {
    let credential = Credential::load(context.config_dir.as_deref())?;
    let mut result = credential.summary();
    result["cli_version"] = json!(env!("CARGO_PKG_VERSION"));
    result["api_access_checked"] = json!(online);
    if online {
        ApiClient::new(credential.authorization_header()?)?
            .list(1)
            .await?;
        result["server_verified"] = json!(true);
        result["message"] =
            json!("The Artifact API accepted the existing Claude Code access token.");
    } else {
        result["message"] = json!("Local credentials are available. Server access has not been checked; use --online to check it.");
    }
    Ok(result)
}

pub(super) async fn pull(
    context: &Context,
    input: &str,
    destination: &Path,
    version: Option<&str>,
) -> Result<Value> {
    let id = artifact_id(input)?;
    if std::fs::symlink_metadata(destination).is_ok() {
        return Err(Error::Validation(
            "Pull destination already exists. Choose a new directory.".into(),
        ));
    }
    let client = context.client()?;
    let snapshot = client.snapshot(&id, version).await?;
    let mut type_files: std::collections::BTreeSet<_> =
        snapshot.metadata.type_files().into_keys().collect();
    if version.is_some() {
        // Historical details may omit the type marker. Paths the live version
        // serves from its type are type files in the pulled copy as well.
        let pulled: std::collections::BTreeSet<_> = snapshot
            .assets
            .iter()
            .map(|asset| asset.path.as_str())
            .collect();
        type_files.extend(
            client
                .detail(&id, None)
                .await?
                .type_files()
                .into_keys()
                .filter(|path| pulled.contains(path.as_str())),
        );
    }
    let hashes = snapshot
        .assets
        .iter()
        .map(|asset| {
            (
                asset.path.clone(),
                format!("{:x}", Sha256::digest(&asset.bytes)),
            )
        })
        .collect();
    let config = Config {
        schema_version: 1,
        artifact: id.clone(),
        source: ".".into(),
        title: snapshot.metadata.title.clone(),
    };
    let type_file_count = type_files.len();
    let state =
        State::new(&config, snapshot.metadata.version.clone(), hashes).with_type_files(type_files);
    write_snapshot_with(destination, &snapshot.assets, |stage| {
        let project = Project {
            root: stage.to_path_buf(),
            config,
        };
        project.save_new()?;
        project.save_state(&state)
    })?;
    Ok(
        json!({"artifact_id":id,"artifact_url":crate::id::artifact_url(&id),
        "version":snapshot.metadata.version,"files":snapshot.assets.len(),"bytes":snapshot.bytes,
        "type_files":type_file_count,
        "directory":std::fs::canonicalize(destination)?,"message":"Original files and synchronization metadata saved."}),
    )
}

pub(super) async fn delete(context: &Context, input: &str) -> Result<Value> {
    let id = artifact_id(input)?;
    context.client()?.delete(&id).await?;
    Ok(
        json!({"artifact_id":id,"deleted":true,"message":"Artifact deleted. Local project files were retained."}),
    )
}
