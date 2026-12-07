//! Reading the database: listings and path resolution (`data/users/me`).
use crate::api::{document_view, validate_collection, validate_doc_id, ApiClient};
use crate::cli::DbPaging;
use crate::commands::{target, Context};
use crate::error::{Error, Result};
use serde_json::{json, Value};
use std::collections::HashSet;

const MAX_PAGES: usize = 100;

#[allow(clippy::too_many_arguments)]
pub(in crate::commands) async fn list(
    context: &Context,
    input: &str,
    level: Option<&str>,
    collection: &str,
    wheres: Vec<Value>,
    order: Option<Value>,
    paging: DbPaging,
) -> Result<Value> {
    validate_collection(collection)?;
    let id = target(Some(input))?;
    let client = context.client()?;
    let collection = resolve_me(&client, &id, collection, level).await?;
    let verb = if wheres.is_empty() && order.is_none() {
        "list"
    } else {
        "query"
    };
    let mut docs = Vec::new();
    let mut skipped = 0;
    let mut cursor = paging.cursor;
    let mut seen = HashSet::new();
    for _ in 0..MAX_PAGES {
        let mut args = json!({"collection": collection});
        if let Some(limit) = paging.limit {
            args["limit"] = json!(limit);
        }
        if let Some(cursor) = &cursor {
            args["cursor"] = json!(cursor);
        }
        if !wheres.is_empty() {
            args["where"] = json!(wheres);
        }
        if let Some(order) = &order {
            args["orderBy"] = order.clone();
        }
        let raw = client.db(&id, verb, args, level, false).await?;
        for doc in raw
            .get("docs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match doc
                .get("id")
                .and_then(Value::as_str)
                .filter(|d| validate_doc_id(d).is_ok())
            {
                Some(doc_id) => {
                    let mut view = document_view(doc);
                    view["id"] = json!(doc_id);
                    docs.push(view);
                }
                None => skipped += 1,
            }
        }
        cursor = raw
            .get("nextCursor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty() && c.len() <= 4096)
            .map(str::to_owned);
        let Some(next) = &cursor else { break };
        if !paging.all {
            break;
        }
        if !seen.insert(next.clone()) {
            return Err(Error::Protocol("The database repeated a cursor".into()));
        }
    }
    Ok(
        json!({"artifact_id": id, "collection": collection, "docs": docs,
        "next_cursor": cursor, "skipped_entries": skipped}),
    )
}

/// `collection/doc`, with `data/users/me` resolved to the caller's ID.
pub(in crate::commands) async fn document_path(
    client: &ApiClient,
    id: &str,
    collection: &str,
    doc: &str,
    level: Option<&str>,
) -> Result<String> {
    Ok(format!(
        "{}/{doc}",
        resolve_me(client, id, collection, level).await?
    ))
}

/// Replace `me` in `data/users/me/...` with the caller's person ID.
pub(in crate::commands) async fn resolve_me(
    client: &ApiClient,
    id: &str,
    path: &str,
    level: Option<&str>,
) -> Result<String> {
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() >= 3 && segments[0] == "data" && segments[1] == "users" && segments[2] == "me"
    {
        let me = client.db_whoami(id, level).await?;
        let mut resolved: Vec<&str> = segments.clone();
        resolved[2] = &me;
        return Ok(resolved.join("/"));
    }
    Ok(path.to_owned())
}
