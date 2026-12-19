//! Frame protocol adapter. The production origins are fixed and redirects are disabled.

mod artifact_type;
mod assets;
mod catalog;
mod comments;
mod content;
mod db;
mod limits;
mod models;
mod publish;
mod response;
mod sharing;
#[cfg(test)]
mod tests;

pub use artifact_type::contract::{validate_capability_name, validate_contract_version};
pub use assets::{validate_asset_id, MAX_ASSET_BYTES};
pub use catalog::gallery::{ListOptions, Scope};
pub use comments::validate_ref;
pub use content::files::FileInfo;
pub use db::{document_view, validate_collection, validate_doc_id, write_view};
pub use models::{ArtifactMetadata, Deployment, RemoteAsset, Snapshot};
pub use publish::deploy::Attempt;
pub use publish::staging::{
    validate_stage_files, Copied, CopyItem, Prepared, StageFile, UPLOAD_CHUNK, UPLOAD_REQUEST_MAX,
};
pub(crate) use response::uncertain_write;
pub use sharing::change::{Access, MemberChange};

use crate::error::{Error, Result};
use limits::{encode_request, read_limited};
use reqwest::{
    header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE},
    Client, Method, RequestBuilder, Response,
};
use serde_json::Value;
use std::time::{Duration, Instant};
use url::Url;

pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Silence allowed while waiting for an answer and between its body chunks.
const IDLE: Duration = Duration::from_secs(60);
/// The slowest upload a request body is given time for before its answer.
const MIN_UPLOAD_BYTES_PER_SEC: u64 = 32 * 1024;
/// The cap for one request, its body and its answer together.
const TOTAL: Duration = Duration::from_secs(15 * 60);

/// How long to wait for the answer's headers: the body has to be sent first.
fn answer_wait(idle: Duration, body_bytes: usize) -> Duration {
    idle + Duration::from_secs(body_bytes as u64 / MIN_UPLOAD_BYTES_PER_SEC)
}

/// Send `request` and wait at most `wait` for the answer's headers.
async fn exchange(
    request: RequestBuilder,
    wait: Duration,
    method: &str,
    path: &str,
) -> Result<Response> {
    let started = Instant::now();
    // Transport errors and timeouts carry URLs; only their kind is kept.
    let response = tokio::time::timeout(wait, request.send())
        .await
        .ok()
        .and_then(|sent| sent.ok());
    let status = response.as_ref().map(|r| r.status().as_u16());
    let ms = started.elapsed().as_millis() as u64;
    tracing::debug!(method, path, status, ms, "http");
    response.ok_or(Error::Network)
}

pub struct ApiClient {
    control: Client,
    assets: Client,
    base: Url,
    idle: Duration,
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
            let builder = Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                // `exchange` and `read_limited` bound silence; reqwest's own
                // read timeout would also cut a slow upload before its answer.
                .connect_timeout(Duration::from_secs(15))
                .timeout(TOTAL)
                .https_only(https_only)
                .user_agent(concat!("artifact-cli/", env!("CARGO_PKG_VERSION")));
            // Only the loopback test client (https_only is false) skips system
            // proxy detection, so a local proxy cannot intercept test traffic.
            if https_only {
                builder
            } else {
                builder.no_proxy()
            }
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
            idle: IDLE,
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
        // The path only: a query can carry tokens.
        let (verb, route) = (method.to_string(), url.path().to_owned());
        let wait = answer_wait(self.idle, body.as_ref().map_or(0, Vec::len));
        let mut request = self.control.request(method, url).headers(extra);
        if let Some(body) = body {
            request = request.body(body);
        }
        let response = exchange(request, wait, &verb, &route).await?;
        if !response.status().is_success() {
            return Err(response::error_for(response, self.idle).await);
        }
        read_limited(response, MAX_BYTES, self.idle).await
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
        // This client has no OAuth header. The URL holds a signed token, so
        // only the kind of request is logged.
        exchange(self.assets.get(url), self.idle, "GET", "(asset)").await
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
