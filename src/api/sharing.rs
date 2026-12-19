pub(super) mod change;
#[cfg(test)]
mod tests;
use crate::error::{Error, Result};
use reqwest::{
    header::{HeaderMap, HeaderValue, IF_MATCH},
    Method,
};
use serde_json::{json, Value};

use crate::api::sharing::change::{applied, patch_body};
use crate::api::{uncertain_write, ApiClient, MemberChange};
use crate::id::artifact_id;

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
        let mut headers = HeaderMap::new();
        headers.insert(IF_MATCH, revision(&current)?);
        let target_users = if mode == "owner" { Vec::new() } else { users };
        self.request(
            Method::PATCH,
            &path,
            Some(&json!({"read":{"mode":mode,"users":target_users}})),
            headers,
        )
        .await
        .map_err(uncertain_write)?;
        // The change may have applied, so a failed check is an unknown outcome.
        let updated = self.verify(&path).await?;
        let after = public_sharing(&id, &updated).map_err(uncertain_write)?;
        let users = read_users(&updated).map_err(uncertain_write)?;
        if after["share_mode"].as_str() != Some(mode) || (mode == "owner" && !users.is_empty()) {
            return Err(Error::Protocol("Requested sharing could not be confirmed; check the artifact Share menu before retrying".into()));
        }
        Ok(after)
    }

    /// Add or remove people by account UUID, with the read revision as `If-Match`.
    pub async fn set_members(&self, id: &str, change: &MemberChange) -> Result<Value> {
        let id = artifact_id(id)?;
        let path = format!("/api/frame/perm/{id}");
        let current = self
            .request(Method::GET, &path, None, HeaderMap::new())
            .await?;
        let Some(body) = patch_body(&current, change)? else {
            let mut unchanged = public_sharing(&id, &current)?;
            unchanged["changed"] = json!(false);
            return Ok(unchanged);
        };
        // A frozen sharing mode also blocks member changes, which can switch the mode.
        if current.get("readModeFrozen").and_then(Value::as_bool) == Some(true) {
            return Err(Error::Protocol(
                "Organization settings prevent changing artifact sharing".into(),
            ));
        }
        let mut headers = HeaderMap::new();
        headers.insert(IF_MATCH, revision(&current)?);
        self.request(Method::PATCH, &path, Some(&body), headers)
            .await
            .map_err(uncertain_write)?;
        let updated = self.verify(&path).await?;
        let mut after = public_sharing(&id, &updated).map_err(uncertain_write)?;
        if !applied(&updated, change).map_err(uncertain_write)? {
            return Err(Error::Protocol("The sharing change could not be confirmed; check the artifact Share menu before retrying".into()));
        }
        after["changed"] = json!(true);
        Ok(after)
    }

    /// Read the settings back after a PATCH was sent. The change may already be
    /// applied, so any failure here leaves the outcome unknown.
    async fn verify(&self, path: &str) -> Result<Value> {
        self.request(Method::GET, path, None, HeaderMap::new())
            .await
            .map_err(|_| Error::OutcomeUnknown {
                attempt_id: None,
                retry: crate::error::Retry::None,
            })
    }

    pub async fn ensure_private(&self, id: &str) -> Result<()> {
        self.set_sharing(id, "owner").await?;
        Ok(())
    }
}

fn revision(current: &Value) -> Result<HeaderValue> {
    let revision = current
        .get("version")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::Protocol("Sharing settings have no version".into()))?;
    HeaderValue::from_str(revision).map_err(|_| Error::Protocol("Invalid sharing revision".into()))
}

/// Account IDs for display. Only string entries are shown; changes use the
/// strict parser in `sharing_change` and refuse unexpected shapes.
fn listed(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_ascii_lowercase)
                .collect()
        })
        .unwrap_or_default()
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
        "artifact_url":crate::id::artifact_url(id),
        "share_mode":mode,
        "user_count":read_users(value)?.len(),
        "read_mode_frozen":value.get("readModeFrozen").and_then(Value::as_bool).unwrap_or(false),
        "assignable_modes":assignable,
        "revision":value.get("version").and_then(Value::as_str),
        "owner_account":value.get("owner_account").and_then(Value::as_str),
        "users":listed(value.pointer("/read/users")),
        "viewers":listed(value.get("viewers")),
        "commenters":listed(value.get("commenters")),
        "editors":listed(value.get("editors")),
        "org_read_level":value.get("orgReadLevel").and_then(Value::as_str),
        "write_mode":value.pointer("/write/mode").and_then(Value::as_str),
        "viewers_enabled":value.get("viewersEnabled").and_then(Value::as_bool).unwrap_or(false),
        "commenters_enabled":value.get("commentersEnabled").and_then(Value::as_bool).unwrap_or(false),
    }))
}
