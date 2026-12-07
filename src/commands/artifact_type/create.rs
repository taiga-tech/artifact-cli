//! `create --type`: create an artifact from an artifact type, then pull it.
use crate::api::ApiClient;
use crate::commands::label::validate_label;
use crate::commands::{sync::pull, Context};
use crate::error::{Error, Result};
use crate::id::artifact_id;
use serde_json::{json, Value};
use std::path::Path;

pub(in crate::commands) async fn create(
    context: &Context,
    type_input: &str,
    title: Option<String>,
    output: &Path,
    dry_run: bool,
) -> Result<Value> {
    let title = title.unwrap_or_else(|| {
        output
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && *s != ".")
            .unwrap_or("Artifact")
            .to_owned()
    });
    validate_label(&title, "title", 256)?;
    // Refuse an unusable destination before anything is created remotely.
    if std::fs::symlink_metadata(output).is_ok() {
        return Err(Error::Validation(
            "Output directory already exists. Choose a new directory.".into(),
        ));
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        return Err(Error::Validation(
            "The output parent must be an existing directory.".into(),
        ));
    }
    let type_id = artifact_id(type_input).ok();
    if dry_run {
        return Ok(
            json!({"dry_run":true,"operation":"create_from_type","type_id":type_id,
            "type_resolved":type_id.is_some(),"title":title,"output":output,"remote_written":false,
            "message":"No request was sent. A type name is resolved against the type list when creating."}),
        );
    }
    let client = context.client()?;
    let type_id = match type_id {
        Some(id) => id,
        None => resolve(&client, type_input).await?,
    };
    let key = uuid::Uuid::new_v4().to_string();
    let deployed = client.create_from_type(&type_id, &title, &key).await?;
    let mut result = serde_json::to_value(&deployed)
        .map_err(|_| Error::Protocol("Cannot encode creation result".into()))?;
    result["type_id"] = json!(type_id);
    result["remote_created"] = json!(true);
    if let Err(error) = client.ensure_private(&deployed.artifact_id).await {
        result["ok"] = json!(false);
        result["sharing_verified"] = json!(false);
        result["error"] = error.as_json()["error"].clone();
        result["message"] = json!("The artifact was created, but owner-only access could not be confirmed. Review its Share menu. Do not retry create; use this artifact_id.");
        return Ok(result);
    }
    result["share_mode"] = json!("owner");
    result["shared"] = json!(false);
    result["sharing_verified"] = json!(true);
    match pull::pull(context, &deployed.artifact_id, output, None).await {
        Ok(pulled) => {
            for key in ["directory", "files", "type_files"] {
                result[key] = pulled[key].clone();
            }
            result["local_state_saved"] = json!(true);
            result["message"] = json!("Artifact created from its type and pulled. Add the artifact's own files (see SKILL.md), then push.");
        }
        Err(error) => {
            result["ok"] = json!(false);
            result["local_state_saved"] = json!(false);
            result["error"] = error.as_json()["error"].clone();
            result["message"] = json!("The artifact was created but could not be pulled. Do not retry create; run artifact pull with this artifact_id.");
        }
    }
    Ok(result)
}

/// Match a type name against the catalog. Exact (case-insensitive) and unique only.
pub(in crate::commands) async fn resolve(client: &ApiClient, name: &str) -> Result<String> {
    let catalog = client.types(None).await?;
    let entries = catalog["types"].as_array().cloned().unwrap_or_default();
    let matches: Vec<_> = entries
        .iter()
        .filter(|t| {
            t["title"]
                .as_str()
                .is_some_and(|title| title.eq_ignore_ascii_case(name.trim()))
        })
        .collect();
    match matches.as_slice() {
        [only] => Ok(only["type_id"].as_str().unwrap_or_default().to_owned()),
        [] => {
            let names: Vec<_> = entries.iter().filter_map(|t| t["title"].as_str()).collect();
            Err(Error::Validation(format!(
                "Unknown artifact type. Available types: {}",
                names.join(", ")
            )))
        }
        _ => Err(Error::Validation(
            "Several artifact types share that name. Pass the type_id from artifact types.".into(),
        )),
    }
}
