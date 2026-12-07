use crate::error::{Error, Result};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};

use crate::api::{ApiClient, ArtifactMetadata};
use crate::id::{artifact_id, artifact_url, validate_version};

impl ApiClient {
    pub async fn list(&self, limit: u32) -> Result<Value> {
        if limit == 0 || limit > 1000 {
            return Err(Error::Validation(
                "List limit must be between 1 and 1000".into(),
            ));
        }
        let raw = self
            .request(
                Method::GET,
                &format!("/api/frame/frames?limit={limit}"),
                None,
                HeaderMap::new(),
            )
            .await?;
        let frames = raw
            .get("frames")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Protocol("API returned an invalid artifact list".into()))?;
        let mut artifacts = Vec::new();
        let mut skipped = 0;
        for frame in frames {
            // One malformed entry must not hide every other artifact.
            let Some(id) = frame
                .get("slug")
                .and_then(Value::as_str)
                .and_then(|slug| artifact_id(slug).ok())
            else {
                skipped += 1;
                continue;
            };
            let mut safe = json!({"artifact_id":id,"artifact_url":artifact_url(&id)});
            for key in ["title", "label", "owner_email", "source_surface"] {
                if let Some(value) = frame.get(key).and_then(Value::as_str) {
                    safe[key] = json!(value);
                }
            }
            if let Some(value) = frame.get("rel").and_then(Value::as_str) {
                safe["relation"] = json!(value);
            }
            if let Some(value) = frame
                .get("updatedAt")
                .filter(|v| v.is_string() || v.is_number())
            {
                safe["updated_at"] = value.clone();
            }
            for key in ["view_count", "unique_view_count"] {
                if let Some(value) = frame.get(key).and_then(Value::as_u64) {
                    safe[key] = json!(value);
                }
            }
            artifacts.push(safe);
        }
        Ok(
            json!({"gallery_url":"https://claude.ai/code/artifacts","artifacts":artifacts,"skipped_entries":skipped}),
        )
    }

    pub async fn detail(&self, id: &str, version: Option<&str>) -> Result<ArtifactMetadata> {
        let id = artifact_id(id)?;
        let mut path = format!("/api/frame/{id}");
        if let Some(version) = version {
            validate_version(version)?;
            path.push_str(&format!("?ver={version}"));
        }
        let raw = self
            .request(Method::GET, &path, None, HeaderMap::new())
            .await?;
        let metadata = ArtifactMetadata::from_value(id, raw)?;
        if version.is_some_and(|expected| expected != metadata.version) {
            return Err(Error::Protocol(
                "Server returned a different artifact version".into(),
            ));
        }
        Ok(metadata)
    }

    pub async fn versions(&self, id: &str) -> Result<Value> {
        let id = artifact_id(id)?;
        let raw = self
            .request(
                Method::GET,
                &format!("/api/frame/versions/{id}"),
                None,
                HeaderMap::new(),
            )
            .await?;
        let live = raw
            .get("live")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Protocol("Version history has no live version".into()))?;
        validate_version(live)?;
        let history = raw
            .get("history")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Protocol("Invalid version history".into()))?;
        let mut versions = Vec::new();
        for version in history {
            let version = version
                .as_str()
                .ok_or_else(|| Error::Protocol("Invalid version ID in history".into()))?;
            validate_version(version)?;
            let mut item = json!({"version":version,"current":version == live});
            if let Some(metadata) = raw.get("versions").and_then(|v| v.get(version)) {
                for key in ["title", "label", "note", "created_at"] {
                    if let Some(value) = metadata.get(key).and_then(Value::as_str) {
                        item[key] = json!(value);
                    }
                }
            }
            versions.push(item);
        }
        Ok(
            json!({"artifact_id":id,"artifact_url":artifact_url(&id),"live":live,"versions":versions}),
        )
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        let id = artifact_id(id)?;
        self.request(
            Method::DELETE,
            &format!("/api/frame/{id}"),
            None,
            HeaderMap::new(),
        )
        .await
        .map_err(crate::api::uncertain_write)?;
        Ok(())
    }
}
