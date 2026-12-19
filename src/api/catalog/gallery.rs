//! Artifact housekeeping: the paged gallery listing, access state, rename and pins.
use crate::error::{Error, Result, Retry};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};
use std::collections::HashSet;

use crate::api::{uncertain_write, ApiClient};
use crate::id::{artifact_id, artifact_url, validate_version};

const PAGE_SIZE: u32 = 200;
/// Filtered or malformed rows can fill page after page; stop and hand back the token.
const MAX_PAGES: usize = 50;

/// Which artifacts a listing covers, by relation to the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Mine,
    Shared,
    All,
}

impl Scope {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "mine" => Ok(Self::Mine),
            "shared" => Ok(Self::Shared),
            "all" => Ok(Self::All),
            _ => Err(Error::Validation(
                "Scope must be mine, shared or all".into(),
            )),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Mine => "mine",
            Self::Shared => "shared",
            Self::All => "all",
        }
    }
}

pub struct ListOptions {
    pub limit: u32,
    pub scope: Scope,
    pub pinned: bool,
    pub page_token: Option<String>,
}

impl ApiClient {
    /// List artifacts. Without a scope, pin filter or page token this is the
    /// unpaged listing, which carries `source_surface`, labels and view counts.
    /// Otherwise it reads the paged gallery, falling back to the unpaged listing
    /// when the gallery is not served to this token.
    pub async fn list_artifacts(&self, options: &ListOptions) -> Result<Value> {
        if options.limit == 0 || options.limit > 1000 {
            return Err(Error::Validation(
                "List limit must be between 1 and 1000".into(),
            ));
        }
        if let Some(token) = &options.page_token {
            validate_token(token)?;
        }
        if options.scope == Scope::All && !options.pinned && options.page_token.is_none() {
            return self.list_unpaged(options).await;
        }
        let limit = options.limit as usize;
        let mut rows = Vec::new();
        let mut skipped = 0;
        let mut token = options.page_token.clone();
        let mut seen = HashSet::new();
        let mut truncated = false;
        loop {
            // Filtering hides rows, so fetch whole pages; otherwise only what is still needed.
            let size = if options.pinned {
                PAGE_SIZE
            } else {
                PAGE_SIZE.min((limit - rows.len()) as u32)
            };
            let page = match self
                .gallery_page(options.scope, size, token.as_deref())
                .await
            {
                Ok(page) => page,
                Err(Error::Http {
                    status: 400 | 403 | 404,
                }) if options.page_token.is_none() && seen.is_empty() => {
                    return self.list_unpaged(options).await;
                }
                Err(error) => return Err(error),
            };
            let entries = page
                .get("artifacts")
                .and_then(Value::as_array)
                .ok_or_else(|| Error::Protocol("API returned an invalid artifact list".into()))?;
            for entry in entries {
                match gallery_row(entry, options.pinned) {
                    Some(Some(row)) => rows.push(row),
                    Some(None) => {}
                    None => skipped += 1,
                }
            }
            token = page
                .get("next_page_token")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty() && validate_token(t).is_ok())
                .map(str::to_owned);
            if rows.len() > limit {
                // The rest of this page cannot be reached through a token.
                rows.truncate(limit);
                truncated = true;
                token = None;
                break;
            }
            let Some(next) = &token else { break };
            if rows.len() == limit {
                break;
            }
            if !seen.insert(next.clone()) {
                return Err(Error::Protocol("The listing repeated a page token".into()));
            }
            if seen.len() == MAX_PAGES {
                truncated = true;
                break;
            }
        }
        Ok(json!({
            "gallery_url":"https://claude.ai/code/artifacts",
            "source":"artifacts",
            "artifacts":rows,
            "skipped_entries":skipped,
            "next_page_token":token,
            "truncated":truncated,
        }))
    }

    async fn gallery_page(&self, scope: Scope, size: u32, token: Option<&str>) -> Result<Value> {
        let mut path = format!(
            "/api/frame/artifacts?rel={}&kind=page,document&sort=last_viewed&limit={size}",
            scope.as_str()
        );
        if let Some(token) = token {
            let encoded: String = url::form_urlencoded::byte_serialize(token.as_bytes()).collect();
            path.push_str(&format!("&page_token={encoded}"));
        }
        self.request(Method::GET, &path, None, HeaderMap::new())
            .await
    }

    async fn list_unpaged(&self, options: &ListOptions) -> Result<Value> {
        if options.pinned {
            return Err(Error::Validation(
                "--pinned needs the paged listing, which this account is not served".into(),
            ));
        }
        let mut list = self.list(options.limit).await?;
        if options.scope != Scope::All {
            let wanted = options.scope.as_str();
            if let Some(rows) = list["artifacts"].as_array_mut() {
                rows.retain(|row| row["relation"].as_str().unwrap_or("mine") == wanted);
            }
        }
        list["source"] = json!("frames");
        list["next_page_token"] = Value::Null;
        list["truncated"] = json!(false);
        Ok(list)
    }

    /// Ownership and the stored runtime declaration. Only known fields are kept.
    pub async fn access(&self, id: &str) -> Result<Value> {
        let id = artifact_id(id)?;
        let raw = self
            .request(
                Method::GET,
                &format!("/api/frame/read/{id}"),
                None,
                HeaderMap::new(),
            )
            .await?;
        let capabilities: Option<Vec<String>> = match raw.get("capabilities") {
            Some(Value::Object(map)) => Some(map.keys().cloned().collect()),
            Some(Value::Array(items)) => Some(
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            ),
            _ => None,
        };
        Ok(json!({
            "public":raw.get("public").and_then(Value::as_bool),
            "contract":raw.get("contract").and_then(Value::as_str),
            "capabilities":capabilities,
        }))
    }

    /// Rename. The service records the new title as a new version.
    pub async fn retitle(&self, id: &str, title: &str) -> Result<Value> {
        let id = artifact_id(id)?;
        let raw = self
            .request(
                Method::POST,
                &format!("/api/frame/retitle/{id}"),
                Some(&json!({"title": title})),
                HeaderMap::new(),
            )
            .await
            .map_err(uncertain_write)?;
        let version = raw
            .get("version")
            .and_then(Value::as_str)
            .filter(|v| validate_version(v).is_ok());
        // Without the new version, the answer does not show the rename was recorded.
        let Some(version) = version else {
            return Err(Error::OutcomeUnknown {
                attempt_id: None,
                retry: Retry::None,
            });
        };
        Ok(json!({
            "artifact_id":id,
            "artifact_url":artifact_url(&id),
            "title":raw.get("title").and_then(Value::as_str).unwrap_or(title),
            "version":version,
            "local_files_updated":false,
            "message":"The title is recorded as a new version. A project pulled earlier will get a version conflict on its next push; pull into a new directory first.",
        }))
    }

    /// Pin to or unpin from the account's sidebar.
    pub async fn set_pinned(&self, id: &str, pinned: bool) -> Result<Value> {
        let id = artifact_id(id)?;
        let method = if pinned { Method::POST } else { Method::DELETE };
        self.request(
            method,
            &format!("/api/frame/favorite/{id}"),
            None,
            HeaderMap::new(),
        )
        .await
        .map_err(uncertain_write)?;
        Ok(json!({"artifact_id":id,"artifact_url":artifact_url(&id),"pinned":pinned}))
    }
}

/// `None`: malformed (counted); `Some(None)`: filtered out; `Some(Some(row))`: kept.
fn gallery_row(entry: &Value, pinned_only: bool) -> Option<Option<Value>> {
    let id = entry
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| artifact_id(id).ok())?;
    let kind = entry.get("kind").and_then(Value::as_str);
    let deleted = ["softDeleted", "soft_deleted"]
        .iter()
        .any(|key| entry.get(*key).and_then(Value::as_bool) == Some(true));
    let starred = entry.get("starred").and_then(Value::as_bool) == Some(true);
    if !matches!(kind, Some("page" | "document")) || deleted || (pinned_only && !starred) {
        return Some(None);
    }
    let mut row = json!({"artifact_id":id,"artifact_url":artifact_url(&id),"pinned":starred});
    for (from, to) in [
        ("title", "title"),
        ("type_title", "type_title"),
        ("rel", "relation"),
        ("created_at", "created_at"),
        ("audience", "audience"),
        ("owner_account", "owner_account"),
        // Fields of the unpaged listing, kept when the gallery also sends them.
        ("label", "label"),
        ("owner_email", "owner_email"),
        ("source_surface", "source_surface"),
    ] {
        if let Some(value) = entry.get(from).and_then(Value::as_str) {
            row[to] = json!(value);
        }
    }
    for key in ["view_count", "unique_view_count"] {
        if let Some(value) = entry.get(key).and_then(Value::as_u64) {
            row[key] = json!(value);
        }
    }
    if let Some(updated) = ["updated_at", "created_at"]
        .iter()
        .find_map(|key| entry.get(*key).and_then(Value::as_str))
    {
        row["updated_at"] = json!(updated);
    }
    Some(Some(row))
}

fn validate_token(token: &str) -> Result<()> {
    if token.is_empty() || token.len() > 4096 || token.chars().any(char::is_control) {
        return Err(Error::Validation("Invalid page token".into()));
    }
    Ok(())
}
