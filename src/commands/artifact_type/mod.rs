//! `types` subcommands and `contract`.
pub(super) mod create;
#[cfg(test)]
mod tests;
use crate::api::{validate_capability_name, ApiClient};
use crate::cli::TypeAction;
use crate::commands::Context;
use crate::error::{Error, Result};
use crate::id::artifact_id;
use serde_json::{json, Map, Value};

pub(super) async fn run(
    context: &Context,
    query: Option<String>,
    action: Option<TypeAction>,
) -> Result<Value> {
    let client = context.client()?;
    match action {
        None => client.types(query.as_deref()).await,
        Some(TypeAction::Show { r#type }) => {
            let id = type_id(&client, &r#type).await?;
            client.type_info(&id).await
        }
        Some(TypeAction::Read { r#type, path }) => {
            crate::files::validate_path(&path)?;
            let id = type_id(&client, &r#type).await?;
            client.type_file(&id, &path).await
        }
        Some(TypeAction::Instances {
            r#type,
            scope,
            limit,
        }) => {
            let id = type_id(&client, &r#type).await?;
            client.type_instances(&id, limit, &scope).await
        }
    }
}

/// A type_id, or a type name resolved against the catalog.
async fn type_id(client: &ApiClient, input: &str) -> Result<String> {
    match artifact_id(input) {
        Ok(id) => Ok(id),
        Err(_) => create::resolve(client, input).await,
    }
}

pub(super) async fn contract(
    context: &Context,
    version: &str,
    prompt: bool,
    defs: Option<Vec<String>>,
) -> Result<Value> {
    crate::api::validate_contract_version(version)?;
    for name in defs.iter().flatten() {
        validate_capability_name(name)?;
    }
    let client = context.client()?;
    let mut result = client.contract(version).await?;
    // Later requests use the resolved version, never `latest`, so the parts agree.
    let resolved = result["version"].as_str().unwrap_or_default().to_owned();
    if prompt {
        result["prompt"] = json!(client.contract_prompt(&resolved).await?);
    }
    if let Some(requested) = defs {
        let known: Vec<String> = result["capabilities"]
            .as_array()
            .map(|names| {
                names
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let names = if requested.is_empty() {
            let mut all = Vec::new();
            if result["claude"] == json!(true) {
                all.push("claude".to_owned());
            }
            all.extend(known.iter().cloned());
            all
        } else {
            let unknown: Vec<&String> = requested
                .iter()
                .filter(|n| n.as_str() != "claude" && !known.contains(n))
                .collect();
            if !unknown.is_empty() {
                return Err(Error::Validation(format!(
                    "Contract {resolved} has no capability {}. It supports: {}",
                    unknown
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    known.join(", ")
                )));
            }
            requested
        };
        let mut definitions = Map::new();
        for name in names {
            if !definitions.contains_key(&name) {
                let text = client.contract_definitions(&resolved, &name).await?;
                definitions.insert(name, json!(text));
            }
        }
        result["definitions"] = Value::Object(definitions);
    }
    Ok(result)
}
