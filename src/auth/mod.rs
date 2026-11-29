//! Read-only reuse of Claude Code credentials. This module never signs in,
//! refreshes tokens, writes credential files, or contacts an OAuth endpoint.

mod file;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(test)]
mod tests;

use crate::error::{Error, Result};
use reqwest::header::HeaderValue;
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

pub(super) const MAX_CREDENTIAL_BYTES: u64 = 1024 * 1024;
const EXPIRY_MARGIN_MS: u64 = 60_000;
const MAX_TOKEN_BYTES: usize = 16_384;
const LOGIN_HINT: &str = "Run `claude auth login` for the selected Claude Code configuration.";

/// Only the access token is retained. Refresh tokens are never deserialized.
pub struct Credential {
    access_token: Zeroizing<String>,
    expires_at_ms: Option<u64>,
    source: &'static str,
}

impl fmt::Debug for Credential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Credential")
            .field("access_token", &"[REDACTED]")
            .field("expires_at_ms", &self.expires_at_ms)
            .field("source", &self.source)
            .finish()
    }
}

#[derive(Deserialize)]
struct CredentialDocument {
    #[serde(rename = "claudeAiOauth")]
    oauth: Option<OAuthAccess>,
}

#[derive(Deserialize)]
struct OAuthAccess {
    #[serde(rename = "accessToken", deserialize_with = "deserialize_secret")]
    access_token: Zeroizing<String>,
    #[serde(rename = "expiresAt")]
    expires_at: Option<f64>,
}

fn deserialize_secret<'de, D>(deserializer: D) -> std::result::Result<Zeroizing<String>, D::Error>
where
    D: Deserializer<'de>,
{
    String::deserialize(deserializer).map(Zeroizing::new)
}

impl Credential {
    /// An explicit directory takes precedence over CLAUDE_CONFIG_DIR.
    /// Custom directories are isolated: they never fall back to the default login.
    pub fn load(config_dir: Option<&Path>) -> Result<Self> {
        if std::env::var_os("CLAUDE_SECURESTORAGE_CONFIG_DIR").is_some() {
            return Err(Error::Auth(
                "CLAUDE_SECURESTORAGE_CONFIG_DIR is unsupported. Unset it and select the same Claude Code configuration explicitly."
                    .into(),
            ));
        }
        let env_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
        if let Some(directory) = config_dir.or(env_dir.as_deref()) {
            if directory.as_os_str().is_empty() {
                return Err(Error::Auth(
                    "The Claude Code configuration directory is empty.".into(),
                ));
            }
            return Self::load_from_dir(directory);
        }

        #[cfg(target_os = "macos")]
        if let Some(raw) = keychain::read_default()? {
            return Self::parse(&raw, "macos_keychain", now_ms()?);
        }

        #[cfg(windows)]
        let home_variable = "USERPROFILE";
        #[cfg(not(windows))]
        let home_variable = "HOME";
        let directory = std::env::var_os(home_variable)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| {
                Error::Auth(
                    "Cannot determine the home directory. Provide --claude-config-dir explicitly."
                        .into(),
                )
            })?
            .join(".claude");
        Self::load_from_dir(&directory)
    }

    /// Deterministic file-only loading, including for tests with temporary fixtures.
    pub fn load_from_dir(directory: &Path) -> Result<Self> {
        let raw = file::read_credentials(directory)?;
        Self::parse(&raw, "credentials_file", now_ms()?)
    }

    pub fn authorization_header(&self) -> Result<HeaderValue> {
        self.validate_expiry(now_ms()?)?;
        let bearer = Zeroizing::new(format!("Bearer {}", self.access_token.as_str()));
        let mut header = HeaderValue::from_bytes(bearer.as_bytes())
            .map_err(|_| Error::Auth("Claude Code returned an invalid access token.".into()))?;
        header.set_sensitive(true);
        Ok(header)
    }

    /// An offline inspection is not proof that the server accepts the credential.
    pub fn summary(&self) -> Value {
        json!({
            "source": self.source,
            "credential_available": true,
            "expires_at_ms": self.expires_at_ms,
            "expiry_known": self.expires_at_ms.is_some(),
            "server_verified": false,
            "refresh_supported": false
        })
    }

    fn parse(raw: &[u8], source: &'static str, now: u64) -> Result<Self> {
        if raw.len() as u64 > MAX_CREDENTIAL_BYTES {
            return Err(Error::Auth(
                "The Claude Code credential store exceeds 1 MiB.".into(),
            ));
        }
        let document: CredentialDocument = serde_json::from_slice(raw).map_err(|_| {
            Error::Auth(format!(
                "The Claude Code credential store is not valid credential JSON. {LOGIN_HINT}"
            ))
        })?;
        let oauth = document.oauth.ok_or_else(|| {
            Error::Auth(format!(
                "The Claude Code store has no claude.ai OAuth login. {LOGIN_HINT}"
            ))
        })?;
        if oauth.access_token.is_empty()
            || oauth.access_token.len() > MAX_TOKEN_BYTES
            || !oauth.access_token.bytes().all(is_bearer_byte)
        {
            return Err(Error::Auth(format!(
                "The Claude Code access token is missing or invalid. {LOGIN_HINT}"
            )));
        }
        let expires_at_ms = oauth
            .expires_at
            .map(|value| {
                if !value.is_finite() || value <= 0.0 || value >= u64::MAX as f64 {
                    return Err(Error::Auth(format!(
                        "The Claude Code token expiry is invalid. {LOGIN_HINT}"
                    )));
                }
                Ok(value as u64)
            })
            .transpose()?;
        let credential = Self {
            access_token: oauth.access_token,
            expires_at_ms,
            source,
        };
        credential.validate_expiry(now)?;
        Ok(credential)
    }

    fn validate_expiry(&self, now: u64) -> Result<()> {
        if self
            .expires_at_ms
            .is_some_and(|expiry| expiry <= now.saturating_add(EXPIRY_MARGIN_MS))
        {
            return Err(Error::Auth(format!("The Claude Code access token has expired or expires within 60 seconds. {LOGIN_HINT}")));
        }
        Ok(())
    }
}

fn is_bearer_byte(value: u8) -> bool {
    value.is_ascii_alphanumeric() || matches!(value, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'=')
}

fn now_ms() -> Result<u64> {
    let milliseconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Auth("The system clock is before the Unix epoch.".into()))?
        .as_millis();
    u64::try_from(milliseconds)
        .map_err(|_| Error::Auth("The system clock is outside the supported range.".into()))
}
