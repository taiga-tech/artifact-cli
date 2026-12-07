//! The runtime contract: the capabilities a page may declare, the page-author
//! guide and TypeScript definitions. These describe what runs inside an
//! artifact, not the management API.
use crate::error::{Error, Result};
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Value};

use crate::api::ApiClient;

/// `latest` or a release version such as `0.2.47`.
pub fn validate_contract_version(version: &str) -> Result<()> {
    let parts: Vec<_> = version.split('.').collect();
    let ok = version == "latest"
        || (parts.len() == 3
            && parts.iter().zip([4, 5, 6]).all(|(part, max)| {
                (1..=max).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit())
            }));
    if !ok {
        return Err(Error::Validation(
            "Contract version must be latest or a version such as 0.2.47".into(),
        ));
    }
    Ok(())
}

/// A capability name, or `claude` for the `claude.use` definitions.
pub fn validate_capability_name(name: &str) -> Result<()> {
    let bytes = name.as_bytes();
    let ok = (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-');
    if !ok {
        return Err(Error::Validation(format!(
            "{name:?} is not a capability name"
        )));
    }
    Ok(())
}

impl ApiClient {
    /// The contract's version and capability roster.
    pub async fn contract(&self, version: &str) -> Result<Value> {
        validate_contract_version(version)?;
        let raw = self
            .request(
                Method::GET,
                &format!("/api/frame/contract/{version}"),
                None,
                HeaderMap::new(),
            )
            .await?;
        let resolved = raw
            .get("version")
            .and_then(Value::as_str)
            .filter(|v| *v != "latest" && validate_contract_version(v).is_ok())
            .ok_or_else(|| Error::Protocol("The contract has no usable version".into()))?;
        let names = |key: &str| -> Vec<String> {
            raw.get(key)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .filter(|name| validate_capability_name(name).is_ok())
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(json!({
            "version": resolved,
            "capabilities": names("capabilities"),
            "core": names("core"),
            "claude": raw.get("claude").is_some_and(|v| !v.is_null() && v != &json!(false)),
        }))
    }

    /// The page-author guide for a resolved contract version.
    pub async fn contract_prompt(&self, version: &str) -> Result<String> {
        validate_contract_version(version)?;
        self.request_text(&format!("/api/frame/contract/{version}/prompt"))
            .await
    }

    /// TypeScript definitions for one capability, or `claude` for `claude.use`.
    pub async fn contract_definitions(&self, version: &str, name: &str) -> Result<String> {
        validate_contract_version(version)?;
        validate_capability_name(name)?;
        let text = self
            .request_text(&format!("/api/frame/contract/{version}/{name}.d.ts"))
            .await?;
        if text.trim().is_empty() {
            return Err(Error::Protocol(format!(
                "The contract returned no definitions for {name}"
            )));
        }
        Ok(text)
    }
}
