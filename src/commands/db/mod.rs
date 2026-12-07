//! `db whoami|get|list|query|set|update|delete|edit|batch`.
pub(super) mod input;
pub(super) mod read;
#[cfg(test)]
mod tests;
use crate::api::{document_view, validate_collection, validate_doc_id, write_view};
use crate::cli::DbAction;
use crate::cli::RequiredCondition;
use crate::commands::db::input::{
    batch_ops, idem, parse_data, parse_data_any, parse_idem, parse_order, parse_where,
    reject_duplicate_paths,
};
use crate::commands::db::read::{document_path, list, resolve_me};
use crate::commands::{target, Context};
use crate::error::{Error, Result, Retry};
use serde_json::{json, Value};

/// `--if-version N` / `--unconditional` as (ifVersion, requireVersion).
fn condition(if_version: Option<u64>, unconditional: bool) -> (Option<u64>, bool) {
    (if_version, !unconditional)
}

/// Updates, deletes and edits touch an existing document, so they need a
/// version condition unless the caller explicitly opts out.
fn required(c: &RequiredCondition) -> Result<(Option<u64>, bool)> {
    if c.if_version.is_none() && !c.unconditional {
        return Err(Error::Validation(
            "This write needs --if-version (read it with db get) or --unconditional".into(),
        ));
    }
    Ok(condition(c.if_version, c.unconditional))
}

pub(super) async fn run(context: &Context, action: DbAction) -> Result<Value> {
    match action {
        DbAction::Whoami { scope } => {
            let id = target(Some(&scope.target))?;
            let person = context
                .client()?
                .db_whoami(&id, scope.as_level.as_deref())
                .await?;
            Ok(json!({"artifact_id": id, "id": person}))
        }
        DbAction::Get {
            scope,
            collection,
            doc,
        } => {
            validate_collection(&collection)?;
            validate_doc_id(&doc)?;
            let id = target(Some(&scope.target))?;
            let client = context.client()?;
            let level = scope.as_level.as_deref();
            let path = document_path(&client, &id, &collection, &doc, level).await?;
            let raw = client
                .db(&id, "get", json!({"path": path}), level, false)
                .await?;
            let mut result = document_view(&raw);
            result["exists"] = json!(raw.get("exists").and_then(Value::as_bool).unwrap_or(false));
            result["path"] = json!(path);
            Ok(result)
        }
        DbAction::List {
            scope,
            collection,
            paging,
        } => {
            list(
                context,
                &scope.target,
                scope.as_level.as_deref(),
                &collection,
                Vec::new(),
                None,
                paging,
            )
            .await
        }
        DbAction::Query {
            scope,
            collection,
            conditions,
            order_by,
            paging,
        } => {
            let wheres = parse_where(&conditions)?;
            let order = order_by.as_deref().map(parse_order).transpose()?;
            list(
                context,
                &scope.target,
                scope.as_level.as_deref(),
                &collection,
                wheres,
                order,
                paging,
            )
            .await
        }
        DbAction::Set {
            scope,
            collection,
            doc,
            data,
            condition: c,
        } => {
            let data = parse_data(&data, std::io::stdin().lock())?;
            let (if_version, require) = condition(c.if_version, c.unconditional);
            write(
                context,
                &scope.target,
                scope.as_level.as_deref(),
                "set",
                &collection,
                &doc,
                json!({"data": data, "replace": true}),
                if_version,
                require,
            )
            .await
        }
        DbAction::Update {
            scope,
            collection,
            doc,
            data,
            condition: c,
        } => {
            let data = parse_data(&data, std::io::stdin().lock())?;
            let (if_version, require) = required(&c)?;
            write(
                context,
                &scope.target,
                scope.as_level.as_deref(),
                "update",
                &collection,
                &doc,
                json!({"data": data}),
                if_version,
                require,
            )
            .await
        }
        DbAction::Delete {
            scope,
            collection,
            doc,
            condition: c,
        } => {
            let (if_version, require) = required(&c)?;
            write(
                context,
                &scope.target,
                scope.as_level.as_deref(),
                "delete",
                &collection,
                &doc,
                json!({}),
                if_version,
                require,
            )
            .await
        }
        DbAction::Edit {
            scope,
            collection,
            doc,
            field,
            old,
            new,
            replace_all,
            idem: token,
            condition: c,
        } => {
            if field.is_empty() || old.is_empty() {
                return Err(Error::Validation(
                    "--field and --old must not be empty".into(),
                ));
            }
            let (if_version, require) = required(&c)?;
            let token = match token {
                Some(token) => parse_idem(&token)?,
                None => idem(),
            };
            let mut args = json!({"field": field, "old_str": old, "new_str": new, "idem": token});
            if replace_all {
                args["replace_all"] = json!(true);
            }
            write(
                context,
                &scope.target,
                scope.as_level.as_deref(),
                "str_replace",
                &collection,
                &doc,
                args,
                if_version,
                require,
            )
            .await
            .map_err(|error| with_attempt(error, &token))
        }
        DbAction::Batch {
            scope,
            file,
            unconditional,
        } => {
            let raw = parse_data_any(&file, std::io::stdin().lock())?;
            let mut ops = batch_ops(&raw, unconditional)?;
            let id = target(Some(&scope.target))?;
            let client = context.client()?;
            let level = scope.as_level.as_deref();
            for op in &mut ops {
                let path = op["path"].as_str().unwrap_or_default().to_owned();
                op["path"] = json!(resolve_me(&client, &id, &path, level).await?);
            }
            // `me` and its real ID are one document, so compare resolved paths.
            reject_duplicate_paths(&ops)?;
            let raw = client
                .db(&id, "batch", json!({"ops": ops}), level, !unconditional)
                .await?;
            let results: Vec<Value> = raw
                .get("results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(write_view)
                .collect();
            Ok(json!({"artifact_id": id, "results": results}))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn write(
    context: &Context,
    input: &str,
    level: Option<&str>,
    verb: &str,
    collection: &str,
    doc: &str,
    mut args: Value,
    if_version: Option<u64>,
    require_version: bool,
) -> Result<Value> {
    validate_collection(collection)?;
    validate_doc_id(doc)?;
    let id = target(Some(input))?;
    let client = context.client()?;
    let path = document_path(&client, &id, collection, doc, level).await?;
    args["path"] = json!(path);
    if let Some(version) = if_version {
        args["ifVersion"] = json!(version);
    }
    let raw = client.db(&id, verb, args, level, require_version).await?;
    let mut result = write_view(&raw);
    result["artifact_id"] = json!(id);
    result["path"] = json!(path);
    Ok(result)
}

/// An edit whose result is unknown reports its token as the attempt ID.
fn with_attempt(error: Error, token: &str) -> Error {
    match error {
        Error::OutcomeUnknown { .. } => Error::OutcomeUnknown {
            attempt_id: Some(token.to_owned()),
            retry: Retry::DbEditIdem,
        },
        other => other,
    }
}
