//! Frame protocol adapter. The production origins are fixed and redirects are disabled.

mod artifacts;
mod blobs;
mod comments;
mod contract;
mod control;
mod db;
mod deploy;
mod files_read;
mod limits;
mod models;
mod response;
pub(crate) use response::uncertain_write;
mod sharing;
mod sharing_change;
mod short_id;
mod snapshot;
mod staging;
#[cfg(test)]
mod tests_sharing;
#[cfg(test)]
mod tests_sharing_change;
mod types;

#[cfg(test)]
mod tests_artifacts;
#[cfg(test)]
mod tests_blobs;
#[cfg(test)]
mod tests_comments;
#[cfg(test)]
mod tests_contract;
#[cfg(test)]
mod tests_control;
#[cfg(test)]
mod tests_db;
#[cfg(test)]
mod tests_deploy;
#[cfg(test)]
mod tests_snapshot;
#[cfg(test)]
mod tests_types;

pub use artifacts::{ListOptions, Scope};
pub use blobs::{validate_asset_id, MAX_ASSET_BYTES};
pub use comments::validate_ref;
pub use contract::{validate_capability_name, validate_contract_version};
pub use db::{document_view, validate_collection, validate_doc_id, write_view};
pub use deploy::Attempt;
pub use files_read::FileInfo;
pub use models::{ArtifactMetadata, Deployment, RemoteAsset, Snapshot};
pub use sharing_change::{Access, MemberChange};
pub use staging::{
    validate_stage_files, Copied, CopyItem, Prepared, StageFile, UPLOAD_CHUNK, UPLOAD_REQUEST_MAX,
};

use crate::error::{Error, Result};
use limits::{encode_request, encode_request_within, read_limited};
use reqwest::{
    header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE},
    Client, Method, Response,
};
use serde_json::Value;
use std::time::Duration;
use url::Url;
use uuid::Uuid;

pub const MAX_BYTES: usize = 16 * 1024 * 1024;

pub struct ApiClient {
    control: Client,
    assets: Client,
    base: Url,
    #[cfg(test)]
    asset_base: Option<Url>,
}

impl ApiClient {
    pub fn new(mut token: HeaderValue) -> Result<Self> {
        token.set_sensitive(true);
        Self::build(
            token,
            Url::parse("https://api.anthropic.com").unwrap(),
            true,
        )
    }

    fn build(token: HeaderValue, base: Url, https_only: bool) -> Result<Self> {
        let mut headers = HeaderMap::new();
        let mut token = token;
        token.set_sensitive(true);
        headers.insert(AUTHORIZATION, token);
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert("X-Frame-CP", HeaderValue::from_static("go"));
        let builder = || {
            Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(60))
                .connect_timeout(Duration::from_secs(15))
                .https_only(https_only)
                .user_agent(concat!("artifact-cli/", env!("CARGO_PKG_VERSION")))
        };
        let control = builder()
            .default_headers(headers)
            .build()
            .map_err(|_| Error::Network)?;
        let assets = builder().build().map_err(|_| Error::Network)?;
        Ok(Self {
            control,
            assets,
            base,
            #[cfg(test)]
            asset_base: None,
        })
    }

    async fn request_bytes(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        extra: HeaderMap,
    ) -> Result<Vec<u8>> {
        let body = body.map(encode_request).transpose()?;
        self.send(method, path, body, extra).await
    }

    /// POST raw bytes (an uploaded file) under `content_type`; the answer is JSON.
    async fn request_raw(&self, path: &str, bytes: Vec<u8>, content_type: &str) -> Result<Value> {
        let mut extra = HeaderMap::new();
        extra.insert(
            CONTENT_TYPE,
            HeaderValue::from_str(content_type)
                .map_err(|_| Error::Validation("Invalid content type".into()))?,
        );
        let answer = self.send(Method::POST, path, Some(bytes), extra).await?;
        serde_json::from_slice(&answer)
            .map_err(|_| Error::Protocol("API returned invalid JSON".into()))
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
        extra: HeaderMap,
    ) -> Result<Vec<u8>> {
        let url = self
            .base
            .join(path)
            .map_err(|_| Error::Protocol("Invalid API path".into()))?;
        let mut request = self.control.request(method, url).headers(extra);
        if let Some(body) = body {
            request = request.body(body);
        }
        let response = request.send().await.map_err(|_| Error::Network)?;
        if !response.status().is_success() {
            return Err(response::error_for(response).await);
        }
        read_limited(response, MAX_BYTES).await
    }

    /// A GET whose answer is text (a guide or TypeScript definitions). A JSON
    /// string answer is accepted as well.
    async fn request_text(&self, path: &str) -> Result<String> {
        let bytes = self
            .request_bytes(Method::GET, path, None, HeaderMap::new())
            .await?;
        if let Ok(Value::String(text)) = serde_json::from_slice::<Value>(&bytes) {
            return Ok(text);
        }
        String::from_utf8(bytes).map_err(|_| Error::Protocol("API returned invalid text".into()))
    }

    /// A JSON POST whose body may be up to `limit` bytes instead of the usual 16 MiB.
    async fn post_within(&self, path: &str, body: &Value, limit: usize) -> Result<Value> {
        let bytes = encode_request_within(body, limit)?;
        let answer = self
            .send(Method::POST, path, Some(bytes), HeaderMap::new())
            .await?;
        serde_json::from_slice(&answer)
            .map_err(|_| Error::Protocol("API returned invalid JSON".into()))
    }

    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        extra: HeaderMap,
    ) -> Result<Value> {
        let bytes = self.request_bytes(method, path, body, extra).await?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes)
            .map_err(|_| Error::Protocol("API returned invalid JSON".into()))
    }

    fn asset_url(&self, id: &str, version: &str, path: &str, asset_token: &str) -> Result<Url> {
        let mut url = Url::parse(&format!("https://{id}.frame.claudeusercontent.com"))
            .map_err(|_| Error::Protocol("Invalid artifact host".into()))?;
        #[cfg(test)]
        if let Some(base) = &self.asset_base {
            url = base.clone();
        }
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| Error::Protocol("Invalid asset path".into()))?;
            segments.clear().push("_f").push(version);
            for part in path.split('/') {
                segments.push(part);
            }
        }
        url.query_pairs_mut().append_pair("__frame_t", asset_token);
        Ok(url)
    }

    async fn asset_response(
        &self,
        id: &str,
        version: &str,
        path: &str,
        token: &str,
    ) -> Result<Response> {
        let url = self.asset_url(id, version, path, token)?;
        // This client has no OAuth header. Do not expose URL-bearing transport errors.
        self.assets
            .get(url)
            .send()
            .await
            .map_err(|_| Error::Network)
    }

    #[cfg(test)]
    pub(crate) fn mock(base: &str) -> Self {
        let base = Url::parse(base).unwrap();
        assert!(base
            .host_str()
            .is_some_and(|host| host == "127.0.0.1" || host == "[::1]"));
        let mut client = Self::build(
            HeaderValue::from_static("Bearer dummy-credential"),
            base.clone(),
            false,
        )
        .unwrap();
        client.asset_base = Some(base);
        client
    }
}

/// Viewer URL for an artifact from any surface (Code, chat, Cowork, Design).
pub fn artifact_url(id: &str) -> String {
    format!("https://claude.ai/artifact/{id}")
}

pub fn artifact_id(input: &str) -> Result<String> {
    let value = if let Ok(url) = Url::parse(input) {
        if url.scheme() != "https"
            || url.host_str() != Some("claude.ai")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::Validation(
                "Expected an artifact ID or https://claude.ai/[code/]artifact/<ID>".into(),
            ));
        }
        let path = url.path().trim_end_matches('/');
        path.strip_prefix("/code/artifact/")
            .or_else(|| path.strip_prefix("/artifact/"))
            .ok_or_else(|| Error::Validation("Invalid Claude artifact URL".into()))?
            .to_owned()
    } else {
        input.to_owned()
    };
    // Browser links use the short (Base58) form of the same UUID.
    let value = short_id::decode(&value).unwrap_or(value);
    if value.len() != 36
        || ![8, 13, 18, 23]
            .iter()
            .all(|&i| value.as_bytes().get(i) == Some(&b'-'))
    {
        return Err(Error::Validation(
            "Artifact ID must be a UUID or the short ID from an artifact URL".into(),
        ));
    }
    Uuid::parse_str(&value)
        .map(|id| id.hyphenated().to_string())
        .map_err(|_| {
            Error::Validation(
                "Artifact ID must be a UUID or the short ID from an artifact URL".into(),
            )
        })
}

pub fn validate_version(version: &str) -> Result<()> {
    if version.is_empty()
        || version.len() > 128
        || !version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
    {
        return Err(Error::Validation("Invalid artifact version ID".into()));
    }
    Ok(())
}
