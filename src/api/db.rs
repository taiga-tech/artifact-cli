//! The artifact database: shared and per-person JSON documents the page reads
//! with `claude.use("db")`. Every call is `POST /api/frame/db/agent`.
//! Document data is whatever people stored: it is passed through as data.
use crate::error::{Error, Result, Retry};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Map, Value};

use super::{artifact_id, uncertain_write, ApiClient};

const MAX_SEGMENTS: usize = 15;

fn valid_segment(segment: &str) -> bool {
    (1..=200).contains(&segment.len())
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.~:@+".contains(&b))
}

/// A collection: 1–15 `/`-separated segments, an odd count.
pub fn validate_collection(path: &str) -> Result<()> {
    let segments: Vec<_> = path.split('/').collect();
    if segments.len() > MAX_SEGMENTS || !segments.iter().all(|s| valid_segment(s)) {
        return Err(Error::Validation(
            "A collection is 1–15 '/'-separated segments of letters, digits and _ - . ~ : @ +"
                .into(),
        ));
    }
    if segments.len().is_multiple_of(2) {
        return Err(Error::Validation("That path names a document, not a collection: split off the last segment as the document ID".into()));
    }
    Ok(())
}

pub fn validate_doc_id(id: &str) -> Result<()> {
    if !valid_segment(id) {
        return Err(Error::Validation(
            "A document ID is one segment of letters, digits and _ - . ~ : @ +".into(),
        ));
    }
    Ok(())
}

impl ApiClient {
    /// One database call. Reads pass errors through; writes report an unknown
    /// outcome when the transport or server failed.
    pub async fn db(
        &self,
        id: &str,
        verb: &str,
        args: Value,
        as_level: Option<&str>,
        require_version: bool,
    ) -> Result<Value> {
        let id = artifact_id(id)?;
        let mut body = json!({"slug": id, "verb": verb, "args": args});
        if let Some(level) = as_level {
            if !matches!(level, "view" | "interact" | "admin") {
                return Err(Error::Validation(
                    "--as-level is view, interact or admin".into(),
                ));
            }
            body["asLevel"] = json!(level);
        }
        if require_version {
            body["requireVersion"] = json!(true);
        }
        let write = !matches!(verb, "whoami" | "get" | "list" | "query");
        self.request(
            Method::POST,
            "/api/frame/db/agent",
            Some(&body),
            HeaderMap::new(),
        )
        .await
        .map_err(|error| match error {
            Error::Conflict => Error::DocumentConflict,
            other if write => match uncertain_write(other) {
                Error::OutcomeUnknown { .. } => Error::OutcomeUnknown {
                    attempt_id: None,
                    retry: Retry::CheckDocument,
                },
                other => other,
            },
            other => other,
        })
    }

    /// The caller's person ID, as in `data/users/<id>`.
    pub async fn db_whoami(&self, id: &str, as_level: Option<&str>) -> Result<String> {
        let raw = self.db(id, "whoami", json!({}), as_level, false).await?;
        raw.get("id")
            .and_then(Value::as_str)
            .filter(|person| valid_segment(person))
            .map(str::to_owned)
            .ok_or_else(|| Error::Protocol("The database returned no usable person ID".into()))
    }
}

/// A document from a `get`, `list` or `query` answer, with known keys.
pub fn document_view(raw: &Value) -> Value {
    json!({
        "data": raw.get("data").cloned().unwrap_or(Value::Null),
        "version": raw.get("version").and_then(Value::as_u64),
        "updated_at": raw.get("updatedAt").or_else(|| raw.get("updated_at")).cloned().filter(|v| v.is_string() || v.is_number()),
    })
}

/// The version and numeric usage figures a write answers with.
pub fn write_view(raw: &Value) -> Value {
    let usage: Map<String, Value> = raw
        .get("usage")
        .and_then(Value::as_object)
        .map(|usage| {
            usage
                .iter()
                .filter(|(_, v)| v.is_number())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    json!({"version": raw.get("version").and_then(Value::as_u64), "usage": usage})
}
