use crate::error::{Error, Result};
use reqwest::{
    header::{HeaderMap, HeaderValue, IF_MATCH},
    Method,
};
use serde_json::{json, Value};

use super::{artifact_id, ApiClient};

impl ApiClient {
    pub async fn sharing(&self, id: &str) -> Result<Value> {
        let id = artifact_id(id)?;
        let current = self
            .request(
                Method::GET,
                &format!("/api/frame/perm/{id}"),
                None,
                HeaderMap::new(),
            )
            .await?;
        public_sharing(&id, &current)
    }

    pub async fn set_sharing(&self, id: &str, mode: &str) -> Result<Value> {
        if !matches!(mode, "owner" | "org") {
            return Err(Error::Validation(
                "Sharing mode must be owner or org".into(),
            ));
        }
        let id = artifact_id(id)?;
        let path = format!("/api/frame/perm/{id}");
        let current = self
            .request(Method::GET, &path, None, HeaderMap::new())
            .await?;
        let before = public_sharing(&id, &current)?;
        let users = read_users(&current)?;
        if before["share_mode"].as_str() == Some(mode) && (mode != "owner" || users.is_empty()) {
            return Ok(before);
        }
        if current.get("readModeFrozen").and_then(Value::as_bool) == Some(true) {
            return Err(Error::Protocol(
                "Organization settings prevent changing artifact sharing".into(),
            ));
        }
        if let Some(modes) = current.get("assignableReadModes") {
            let modes = modes
                .as_array()
                .ok_or_else(|| Error::Protocol("Invalid sharing settings".into()))?;
            if !modes.iter().any(|value| value.as_str() == Some(mode)) {
                return Err(Error::Protocol(
                    "This account cannot use the requested sharing mode".into(),
                ));
            }
        }
        let revision = current
            .get("version")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| Error::Protocol("Sharing settings have no version".into()))?;
        let mut headers = HeaderMap::new();
        headers.insert(
            IF_MATCH,
            HeaderValue::from_str(revision)
                .map_err(|_| Error::Protocol("Invalid sharing revision".into()))?,
        );
        let target_users = if mode == "owner" { Vec::new() } else { users };
        self.request(
            Method::PATCH,
            &path,
            Some(&json!({"read":{"mode":mode,"users":target_users}})),
            headers,
        )
        .await?;
        let updated = self
            .request(Method::GET, &path, None, HeaderMap::new())
            .await?;
        let after = public_sharing(&id, &updated)?;
        if after["share_mode"].as_str() != Some(mode)
            || (mode == "owner" && !read_users(&updated)?.is_empty())
        {
            return Err(Error::Protocol("Requested sharing could not be confirmed; check the artifact Share menu before retrying".into()));
        }
        Ok(after)
    }

    pub async fn ensure_private(&self, id: &str) -> Result<()> {
        self.set_sharing(id, "owner").await?;
        Ok(())
    }
}

fn read_users(value: &Value) -> Result<Vec<Value>> {
    match value.pointer("/read/users") {
        Some(Value::Array(users)) => Ok(users.clone()),
        None | Some(Value::Null) => Ok(Vec::new()),
        _ => Err(Error::Protocol("Invalid sharing user list".into())),
    }
}

fn public_sharing(id: &str, value: &Value) -> Result<Value> {
    let mode = match value.pointer("/read/mode").and_then(Value::as_str) {
        Some("" | "owner") => "owner",
        Some("org") => "org",
        Some("users") => "users",
        Some("public") => "public",
        _ => {
            return Err(Error::Protocol(
                "Unrecognized sharing response; check the artifact Share menu".into(),
            ))
        }
    };
    let assignable = value
        .get("assignableReadModes")
        .and_then(Value::as_array)
        .map(|modes| {
            modes
                .iter()
                .filter_map(Value::as_str)
                .filter(|mode| matches!(*mode, "owner" | "org"))
                .collect::<Vec<_>>()
        });
    Ok(json!({
        "artifact_id":id,
        "artifact_url":format!("https://claude.ai/code/artifact/{id}"),
        "share_mode":mode,
        "user_count":read_users(value)?.len(),
        "read_mode_frozen":value.get("readModeFrozen").and_then(Value::as_bool).unwrap_or(false),
        "assignable_modes":assignable,
        "revision":value.get("version").and_then(Value::as_str),
    }))
}
