//! An artifact's uploaded asset store: files a page uploads or references by
//! id, kept apart from the published files that `push` replaces.
#[cfg(test)]
mod tests;
use crate::error::{Error, Result, Retry};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

use crate::api::{read_limited, uncertain_write, ApiClient};
use crate::id::artifact_id;

/// The largest asset the store accepts (SVG is smaller, checked by the caller).
pub const MAX_ASSET_BYTES: usize = 20 * 1024 * 1024;
const PAGE_SIZE: u32 = 100;
const MAX_PAGES: usize = 50;

/// An asset id: 32 lowercase hexadecimal characters.
pub fn validate_asset_id(id: &str) -> Result<()> {
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::Validation(
            "Asset IDs are 32 lowercase hexadecimal characters".into(),
        ));
    }
    Ok(())
}

/// A 2xx answer that does not show what the write did.
fn unknown_asset() -> Error {
    Error::OutcomeUnknown {
        attempt_id: None,
        retry: Retry::CheckAssets,
    }
}

/// Media types are case-insensitive and may carry parameters (`; charset=…`).
fn is_svg(content_type: &str) -> bool {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("image/svg+xml")
}

fn asset_write(error: Error) -> Error {
    match uncertain_write(error) {
        Error::OutcomeUnknown { .. } => Error::OutcomeUnknown {
            attempt_id: None,
            retry: Retry::CheckAssets,
        },
        other => other,
    }
}

impl ApiClient {
    /// Every asset and the store's usage, following `next` cursors.
    pub async fn list_assets(&self, id: &str) -> Result<Value> {
        let id = artifact_id(id)?;
        let mut assets = Vec::new();
        let mut skipped = 0;
        let mut after: Option<String> = None;
        let mut seen = HashSet::new();
        for _ in 0..MAX_PAGES {
            let mut body = json!({"limit": PAGE_SIZE});
            if let Some(cursor) = &after {
                body["after"] = json!(cursor);
            }
            let page = self
                .request(
                    Method::POST,
                    &format!("/api/frame/blob/{id}/agent-list"),
                    Some(&body),
                    HeaderMap::new(),
                )
                .await?;
            for entry in page
                .get("assets")
                .and_then(Value::as_array)
                .ok_or_else(|| Error::Protocol("API returned an invalid asset list".into()))?
            {
                match asset_view(entry) {
                    Some(asset) => assets.push(asset),
                    None => skipped += 1,
                }
            }
            let usage = usage_view(page.get("usage"));
            after = page
                .get("next")
                .and_then(Value::as_str)
                .filter(|next| !next.is_empty() && next.len() <= 4096)
                .map(str::to_owned);
            let Some(cursor) = &after else {
                return Ok(
                    json!({"artifact_id": id, "assets": assets, "usage": usage, "skipped_entries": skipped}),
                );
            };
            if !seen.insert(cursor.clone()) {
                return Err(Error::Protocol("The asset list repeated a cursor".into()));
            }
        }
        Err(Error::Protocol("The asset list did not end".into()))
    }

    /// Upload one file. The answer's sha256 must match the bytes sent.
    pub async fn upload_asset(
        &self,
        id: &str,
        bytes: Vec<u8>,
        content_type: &str,
    ) -> Result<Value> {
        let id = artifact_id(id)?;
        if bytes.is_empty() || bytes.len() > MAX_ASSET_BYTES {
            return Err(Error::Validation(
                "An asset must be 1 byte to 20 MiB".into(),
            ));
        }
        let sent = format!("{:x}", Sha256::digest(&bytes));
        let raw = self
            .request_raw(
                &format!("/api/frame/blob/{id}/agent-upload"),
                bytes,
                content_type,
            )
            .await
            .map_err(asset_write)?;
        let mut asset = asset_view(&raw).ok_or_else(unknown_asset)?;
        let matches = asset["sha256"]
            .as_str()
            .is_some_and(|sha| sha.eq_ignore_ascii_case(&sent));
        // The service sanitizes SVG, so its stored bytes legitimately differ.
        let sanitized = is_svg(content_type) && !matches && asset["sha256"].is_string();
        if !matches && !sanitized {
            // The service accepted the upload, so an asset is stored, but not
            // provably the bytes sent: `assets list` shows what it holds.
            return Err(unknown_asset());
        }
        asset["sanitized"] = json!(sanitized);
        Ok(asset)
    }

    pub async fn delete_asset(&self, id: &str, asset: &str) -> Result<bool> {
        let id = artifact_id(id)?;
        validate_asset_id(asset)?;
        let raw = self
            .request(
                Method::POST,
                &format!("/api/frame/blob/{id}/{asset}/agent-delete"),
                Some(&json!({})),
                HeaderMap::new(),
            )
            .await
            .map_err(asset_write)?;
        // Anything but an explicit `true` cannot show the asset is gone.
        match raw.get("deleted").and_then(Value::as_bool) {
            Some(true) => Ok(true),
            _ => Err(unknown_asset()),
        }
    }

    /// Copy 1–10 assets from another artifact. Each copy gets a new id.
    pub async fn copy_assets(&self, id: &str, from: &str, assets: &[String]) -> Result<Value> {
        let id = artifact_id(id)?;
        let from = artifact_id(from)?;
        if from == id {
            return Err(Error::Validation(
                "--from names the destination itself".into(),
            ));
        }
        if assets.is_empty() || assets.len() > 10 {
            return Err(Error::Validation("Copy 1–10 assets at a time".into()));
        }
        for asset in assets {
            validate_asset_id(asset)?;
        }
        let raw = self
            .request(
                Method::POST,
                &format!("/api/frame/blob/{id}/agent-copy"),
                Some(&json!({"from": from, "ids": assets})),
                HeaderMap::new(),
            )
            .await
            .map_err(asset_write)?;
        let entries = raw
            .get("assets")
            .and_then(Value::as_array)
            .filter(|entries| entries.len() == assets.len())
            .ok_or_else(unknown_asset)?;
        let copied: Vec<Value> = entries
            .iter()
            .filter_map(|entry| {
                let mut asset = asset_view(entry)?;
                if let Some(source) = entry
                    .get("from_id")
                    .and_then(Value::as_str)
                    .filter(|s| validate_asset_id(s).is_ok())
                {
                    asset["from_id"] = json!(source);
                }
                Some(asset)
            })
            .collect();
        // An entry without a valid new asset id would hide a copy that landed.
        if copied.len() != assets.len() {
            return Err(unknown_asset());
        }
        Ok(json!({"artifact_id": id, "from": from, "copied": copied}))
    }

    /// An asset's bytes from the content host, checked against its listing.
    /// The asset token is used; the OAuth token is never sent there.
    pub async fn fetch_asset(
        &self,
        id: &str,
        asset: &str,
        size: u64,
        sha256: &str,
    ) -> Result<Vec<u8>> {
        validate_asset_id(asset)?;
        if size > MAX_ASSET_BYTES as u64 {
            return Err(Error::Protocol("The asset exceeds 20 MiB".into()));
        }
        let metadata = self.detail(id, None).await?;
        let token = metadata.asset_token.as_ref().ok_or_else(|| {
            Error::Auth("Reading assets requires access to the artifact's files".into())
        })?;
        let response = self
            .asset_response(
                &metadata.id,
                &metadata.version,
                &format!("_blob/{asset}"),
                token,
            )
            .await?;
        if !response.status().is_success() {
            return Err(Error::Http {
                status: response.status().as_u16(),
            });
        }
        let bytes = read_limited(response, MAX_ASSET_BYTES, self.idle).await?;
        if bytes.len() as u64 != size {
            return Err(Error::Protocol(
                "Downloaded asset size does not match its listing".into(),
            ));
        }
        if !format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(sha256) {
            return Err(Error::Protocol(
                "Downloaded asset checksum does not match its listing".into(),
            ));
        }
        Ok(bytes)
    }
}

/// Known fields of an asset; `None` when its id is not a valid asset id.
fn asset_view(entry: &Value) -> Option<Value> {
    let id = entry.get("opaque_id").and_then(Value::as_str)?;
    validate_asset_id(id).ok()?;
    let mut asset = Map::new();
    asset.insert("asset_id".into(), json!(id));
    if let Some(url) = entry
        .get("url")
        .and_then(Value::as_str)
        .filter(|url| *url == format!("/_blob/{id}"))
    {
        asset.insert("url".into(), json!(url));
    }
    for key in ["content_type", "sha256", "created_at"] {
        if let Some(value) = entry.get(key).and_then(Value::as_str) {
            asset.insert(key.into(), json!(value));
        }
    }
    if let Some(size) = entry.get("size_bytes").and_then(Value::as_u64) {
        asset.insert("size_bytes".into(), json!(size));
    }
    Some(Value::Object(asset))
}

fn usage_view(usage: Option<&Value>) -> Value {
    let Some(usage) = usage.and_then(Value::as_object) else {
        return Value::Null;
    };
    let mut safe = Map::new();
    for key in ["files", "max_files", "bytes", "max_bytes"] {
        if let Some(value) = usage.get(key).and_then(Value::as_u64) {
            safe.insert(key.into(), json!(value));
        }
    }
    Value::Object(safe)
}
