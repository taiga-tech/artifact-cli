//! Artifact types: the catalog and creating a new artifact from a type.
pub(super) mod contract;
#[cfg(test)]
mod tests;
use crate::error::{Error, Refusal, Result};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};

use crate::api::{ApiClient, Deployment};
use crate::id::{artifact_id, artifact_url, validate_version};

impl ApiClient {
    /// List the artifact types this account can create from.
    pub async fn types(&self, query: Option<&str>) -> Result<Value> {
        let mut path = "/api/frame/types".to_owned();
        if let Some(query) = query.filter(|q| !q.is_empty()) {
            if query.chars().count() > 200 || query.chars().any(char::is_control) {
                return Err(Error::Validation(
                    "Type query must be 1–200 characters without control characters".into(),
                ));
            }
            let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
            path.push_str(&format!("?q={encoded}"));
        }
        let raw = self
            .request(Method::GET, &path, None, HeaderMap::new())
            .await?;
        let entries = raw
            .get("types")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Protocol("API returned an invalid type list".into()))?;
        let mut types = Vec::new();
        let mut skipped = 0;
        for entry in entries {
            // Catalog entries are untrusted; drop any without a valid ID.
            let Some(id) = entry
                .get("slug")
                .and_then(Value::as_str)
                .and_then(|slug| artifact_id(slug).ok())
            else {
                skipped += 1;
                continue;
            };
            let mut safe = json!({"type_id": id});
            for key in ["title", "description"] {
                if let Some(value) = entry.get(key).and_then(Value::as_str) {
                    safe[key] = json!(value);
                }
            }
            types.push(safe);
        }
        Ok(json!({"types": types, "skipped_entries": skipped}))
    }

    /// Create an artifact from a type. The idempotency key makes a resend
    /// return the artifact created by the first request instead of a new one.
    pub async fn create_from_type(
        &self,
        type_id: &str,
        title: &str,
        idempotency_key: &str,
    ) -> Result<Deployment> {
        let type_id = artifact_id(type_id)?;
        let key = uuid::Uuid::parse_str(idempotency_key)
            .map_err(|_| Error::Validation("Idempotency key must be a UUID".into()))?;
        tracing::info!(
            attempt_id = key.to_string(),
            r#type = type_id.as_str(),
            "attempt"
        );
        let raw = self
            .request(
                Method::POST,
                &format!("/api/frame/types/{type_id}/create?idempotency_key={key}"),
                Some(&json!({"target_type_version": null, "title": title})),
                HeaderMap::new(),
            )
            .await
            .map_err(|error| match error {
                Error::Network | Error::Protocol(_) => incomplete_create(),
                Error::Http { status } if status == 408 || status >= 500 => incomplete_create(),
                Error::Refused {
                    kind: Refusal::ServiceUnavailable,
                    ..
                } => incomplete_create(),
                other => other,
            })?;
        let id = raw
            .get("slug")
            .and_then(Value::as_str)
            .and_then(|slug| artifact_id(slug).ok())
            .ok_or_else(incomplete_create)?;
        let version = raw
            .get("version")
            .and_then(Value::as_str)
            .filter(|version| validate_version(version).is_ok())
            .ok_or_else(incomplete_create)?;
        Ok(Deployment {
            artifact_url: artifact_url(&id),
            artifact_id: id,
            version: version.to_owned(),
            share_mode: raw.get("read").and_then(Value::as_str).map(str::to_owned),
            shared: raw.get("shared").and_then(Value::as_bool),
            attempt_id: None,
            replayed: raw
                .get("replayed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

impl ApiClient {
    /// A type's details: its release and the files it ships (no URLs or tokens).
    pub async fn type_info(&self, type_id: &str) -> Result<Value> {
        let id = artifact_id(type_id)?;
        let raw = self
            .request(
                Method::GET,
                &format!("/api/frame/types/{id}"),
                None,
                HeaderMap::new(),
            )
            .await?;
        let files: Vec<Value> = raw
            .get("files")
            .and_then(Value::as_array)
            .map(|files| {
                files
                    .iter()
                    .filter_map(|file| {
                        let path = file.get("path").and_then(Value::as_str)?;
                        crate::files::validate_path(path).ok()?;
                        Some(json!({
                            "path": path,
                            "size": file.get("size").and_then(Value::as_u64),
                            "content_type": file.get("content_type").or_else(|| file.get("contentType")).and_then(Value::as_str),
                        }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut info = json!({
            "type_id": id,
            "release": raw.pointer("/release/version").and_then(Value::as_str),
            "files": files,
        });
        for key in ["title", "description"] {
            if let Some(value) = raw.get(key).and_then(Value::as_str) {
                info[key] = json!(value);
            }
        }
        if let Some(url) = raw
            .get("url")
            .and_then(Value::as_str)
            .filter(|url| url.starts_with("https://claude.ai/"))
        {
            info["url"] = json!(url);
        }
        Ok(info)
    }

    /// A text file the type ships, such as its SKILL.md.
    pub async fn type_file(&self, type_id: &str, path: &str) -> Result<Value> {
        let id = artifact_id(type_id)?;
        crate::files::validate_path(path)?;
        let raw = self
            .request(
                Method::GET,
                &format!("/api/frame/types/{id}/files/{}", encode_path(path)),
                None,
                HeaderMap::new(),
            )
            .await?;
        let text = raw
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Protocol("The type file has no text".into()))?;
        Ok(json!({
            "type_id": id,
            "path": path,
            "text": text,
            "truncated": raw.get("truncated").and_then(Value::as_bool).unwrap_or(false),
            "chars": raw.get("chars").and_then(Value::as_u64),
            "size_bytes": raw.get("size_bytes").and_then(Value::as_u64),
        }))
    }

    /// Artifacts made from a type. `scope` is mine, shared or all.
    pub async fn type_instances(&self, type_id: &str, limit: u32, scope: &str) -> Result<Value> {
        let id = artifact_id(type_id)?;
        if !(1..=200).contains(&limit) {
            return Err(Error::Validation("Limit must be between 1 and 200".into()));
        }
        let mut path = format!("/api/frame/types/{id}/instances?limit={limit}");
        match scope {
            "all" => {}
            "mine" | "shared" => path.push_str(&format!("&rel={scope}")),
            _ => {
                return Err(Error::Validation(
                    "Scope must be mine, shared or all".into(),
                ))
            }
        }
        let raw = self
            .request(Method::GET, &path, None, HeaderMap::new())
            .await?;
        let entries = raw
            .get("instances")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Protocol("API returned an invalid instance list".into()))?;
        let mut instances = Vec::new();
        let mut skipped = 0;
        for entry in entries {
            let Some(artifact) = entry
                .get("slug")
                .or_else(|| entry.get("id"))
                .and_then(Value::as_str)
                .and_then(|slug| artifact_id(slug).ok())
            else {
                skipped += 1;
                continue;
            };
            let mut row = json!({"artifact_id": artifact, "artifact_url": artifact_url(&artifact)});
            for (from, to) in [
                ("title", "title"),
                ("rel", "relation"),
                ("created_at", "created_at"),
                ("published_at", "published_at"),
            ] {
                if let Some(value) = entry.get(from).and_then(Value::as_str) {
                    row[to] = json!(value);
                }
            }
            instances.push(row);
        }
        Ok(json!({"type_id": id, "instances": instances, "skipped_entries": skipped}))
    }
}

/// Percent-encode each segment of an already validated relative path.
fn encode_path(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The artifact may already exist; `list` shows whether it does.
fn incomplete_create() -> Error {
    Error::OutcomeUnknown {
        attempt_id: None,
        retry: crate::error::Retry::None,
    }
}
