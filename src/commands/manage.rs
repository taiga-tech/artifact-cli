//! Listing, access state, sharing members, rename, pins and deletion.
use crate::api::{Access, ListOptions, MemberChange, Scope};
use crate::commands::label::validate_label;
use crate::commands::{target, Context};
use crate::error::Result;
use crate::id::artifact_id;
use serde_json::{json, Value};

pub(super) async fn list(
    context: &Context,
    limit: u32,
    scope: &str,
    pinned: bool,
    page_token: Option<String>,
) -> Result<Value> {
    let options = ListOptions {
        limit,
        scope: Scope::parse(scope)?,
        pinned,
        page_token,
    };
    context.client()?.list_artifacts(&options).await
}

/// Metadata plus access state. A failed access read does not fail `info`.
pub(super) async fn info(context: &Context, input: Option<&str>) -> Result<Value> {
    let id = target(input)?;
    let client = context.client()?;
    let mut result = client.detail(&id, None).await?.to_public_json();
    match client.access(&id).await {
        Ok(access) => result["access"] = access,
        Err(error) => {
            result["access"] = Value::Null;
            result["access_error"] = json!({"code": error.code()});
        }
    }
    Ok(result)
}

pub(super) struct ShareOptions {
    pub mode: Option<String>,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub access: String,
}

pub(super) async fn share(
    context: &Context,
    input: Option<&str>,
    options: ShareOptions,
) -> Result<Value> {
    let id = target(input)?;
    if let Some(mode) = options.mode {
        let mode = if mode == "private" { "owner" } else { "org" };
        return context.client()?.set_sharing(&id, mode).await;
    }
    if options.add.is_empty() && options.remove.is_empty() {
        return context.client()?.sharing(&id).await;
    }
    let access = if options.access == "view" {
        Access::View
    } else {
        Access::Comment
    };
    // Validate the account IDs before reading credentials.
    let change = MemberChange::new(&options.add, &options.remove, access)?;
    context.client()?.set_members(&id, &change).await
}

pub(super) async fn rename(context: &Context, input: &str, title: &str) -> Result<Value> {
    let id = target(Some(input))?;
    validate_label(title, "title", 256)?;
    context.client()?.retitle(&id, title).await
}

pub(super) async fn pin(context: &Context, input: &str, pinned: bool) -> Result<Value> {
    let id = target(Some(input))?;
    context.client()?.set_pinned(&id, pinned).await
}

pub(super) async fn delete(context: &Context, input: &str) -> Result<Value> {
    let id = artifact_id(input)?;
    context.client()?.delete(&id).await?;
    Ok(
        json!({"artifact_id":id,"deleted":true,"message":"Artifact deleted. Local project files were retained."}),
    )
}
