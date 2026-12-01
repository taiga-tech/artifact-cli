//! Artifact types: the catalog and creating a new artifact from a type.
use crate::error::{Error, Refusal, Result};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};

use super::{artifact_id, artifact_url, validate_version, ApiClient, Deployment};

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

/// The artifact may already exist; `list` shows whether it does.
fn incomplete_create() -> Error {
    Error::OutcomeUnknown {
        attempt_id: None,
        resendable: false,
    }
}
