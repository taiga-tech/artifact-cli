use crate::error::{Error, Result};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};

use super::{artifact_id, validate_version, ApiClient, ArtifactMetadata, Deployment};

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
        for frame in frames
            .iter()
            .filter(|value| value.get("source_surface").and_then(Value::as_str) == Some("code"))
        {
            let id = frame
                .get("slug")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::Protocol("Artifact list entry has no ID".into()))?;
            let id = artifact_id(id)?;
            let mut safe = json!({"artifact_id":id,"artifact_url":format!("https://claude.ai/code/artifact/{id}")});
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
        Ok(json!({"gallery_url":"https://claude.ai/code/artifacts","artifacts":artifacts}))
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

    pub async fn deploy(&self, payload: &Value) -> Result<Deployment> {
        let expected_id = payload
            .get("slug")
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| Error::Validation("Deployment slug must be a UUID".into()))
                    .and_then(artifact_id)
            })
            .transpose()?;
        if let Some(version) = payload.get("baseVersion") {
            validate_version(
                version
                    .as_str()
                    .ok_or_else(|| Error::Validation("Invalid baseVersion".into()))?,
            )?;
        }
        let raw = self
            .request(
                Method::POST,
                "/api/frame/deploy/direct",
                Some(payload),
                HeaderMap::new(),
            )
            .await
            .map_err(|error| match error {
                Error::Network | Error::Protocol(_) => incomplete_deploy(),
                Error::Http { status } if status == 408 || status >= 500 => Error::Protocol(format!(
                    "Deployment returned HTTP {status}. Check artifact history before retrying; the upload may already have succeeded"
                )),
                other => other,
            })?;
        let id = raw
            .get("slug")
            .and_then(Value::as_str)
            .ok_or_else(incomplete_deploy)?;
        let id = artifact_id(id).map_err(|_| incomplete_deploy())?;
        let version = raw
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(incomplete_deploy)?;
        validate_version(version).map_err(|_| incomplete_deploy())?;
        if expected_id
            .as_deref()
            .is_some_and(|expected| expected != id)
        {
            return Err(incomplete_deploy());
        }
        Ok(Deployment {
            artifact_url: format!("https://claude.ai/code/artifact/{id}"),
            artifact_id: id,
            version: version.to_owned(),
            share_mode: raw.get("read").and_then(Value::as_str).map(str::to_owned),
            shared: raw.get("shared").and_then(Value::as_bool),
        })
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
                for key in ["title", "label", "created_at"] {
                    if let Some(value) = metadata.get(key).and_then(Value::as_str) {
                        item[key] = json!(value);
                    }
                }
            }
            versions.push(item);
        }
        Ok(
            json!({"artifact_id":id,"artifact_url":format!("https://claude.ai/code/artifact/{id}"),"live":live,"versions":versions}),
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
        .await?;
        Ok(())
    }
}

fn incomplete_deploy() -> Error {
    Error::Protocol("Deployment response was incomplete. Check artifact history before retrying; the upload may already have succeeded".into())
}
