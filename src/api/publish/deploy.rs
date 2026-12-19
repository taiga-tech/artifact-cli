//! Publishing through `/api/frame/deploy/direct`.
//!
//! Every send carries an `attempt_id`. The CLI never resends on its own: when
//! the outcome is unknown it reports the attempt, and only an explicit resend
//! (`resend=1`, same attempt) asks the service to answer an applied attempt
//! with `replayed: true` instead of applying it twice.
use crate::error::{Error, Refusal, Result, Retry};
use reqwest::{header::HeaderMap, Method};
use serde_json::Value;
use uuid::Uuid;

use crate::api::{ApiClient, Deployment};
use crate::id::{artifact_id, artifact_url, validate_version};

/// What a deploy with a `slug` does to that artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// Replace the files of a published version: `baseVersion` is required.
    Update,
    /// Update single files: `baseVersion` is required. Not resendable.
    Files,
    /// The first version of a staged create, whose ID the service reserved.
    /// No version exists yet, so there is no `baseVersion`.
    Reserved,
}

/// One logical publish. Resending reuses the same ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    id: Uuid,
    resend: bool,
    target: Target,
}

impl Attempt {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            resend: false,
            target: Target::Update,
        }
    }

    /// The first deploy of a staged create, whose ID the service reserved.
    pub fn for_reserved() -> Self {
        Self {
            target: Target::Reserved,
            ..Self::new()
        }
    }

    /// A partial update of single files. It cannot be rebuilt by `push --resend-attempt`.
    pub fn for_files() -> Self {
        Self {
            target: Target::Files,
            ..Self::new()
        }
    }

    /// Resend a previous attempt whose outcome is unknown.
    pub fn resend(id: &str) -> Result<Self> {
        let id = Uuid::parse_str(id)
            .map_err(|_| Error::Validation("The attempt ID must be a UUID".into()))?;
        Ok(Self {
            id,
            resend: true,
            target: Target::Update,
        })
    }

    pub fn id(&self) -> String {
        self.id.hyphenated().to_string()
    }

    pub fn is_resend(&self) -> bool {
        self.resend
    }

    /// What to tell the caller when an update's outcome is unknown.
    fn retry(&self) -> Retry {
        match self.target {
            Target::Update => Retry::PushResend,
            Target::Files => Retry::CheckFiles,
            Target::Reserved => Retry::CheckInfo,
        }
    }

    fn query(&self) -> String {
        let mut query = format!("attempt_id={}", self.id());
        if self.resend {
            query.push_str("&resend=1");
        }
        query
    }
}

impl Default for Attempt {
    fn default() -> Self {
        Self::new()
    }
}

impl ApiClient {
    pub async fn deploy(&self, payload: &Value, attempt: &Attempt) -> Result<Deployment> {
        let expected_id = payload
            .get("slug")
            .map(|v| {
                v.as_str()
                    .ok_or_else(|| Error::Validation("Deployment slug must be a UUID".into()))
                    .and_then(artifact_id)
            })
            .transpose()?;
        if attempt.is_resend() && expected_id.is_none() {
            return Err(Error::Validation(
                "Only an update of an existing artifact can be resent".into(),
            ));
        }
        match payload.get("baseVersion") {
            Some(version) => validate_version(
                version
                    .as_str()
                    .ok_or_else(|| Error::Validation("Invalid baseVersion".into()))?,
            )?,
            // Without a base version the service would overwrite whatever is live.
            None if expected_id.is_some() && attempt.target != Target::Reserved => {
                return Err(Error::Validation(
                    "An update of an existing artifact requires baseVersion".into(),
                ))
            }
            None => {}
        }
        let unknown = || Error::OutcomeUnknown {
            attempt_id: Some(attempt.id()),
            retry: if expected_id.is_some() {
                attempt.retry()
            } else {
                Retry::None
            },
        };
        // Recorded before sending, so an interrupted run still leaves the ID.
        // Bound here: inside the macro, `Value` names tracing's trait.
        let base_version = payload.get("baseVersion").and_then(Value::as_str);
        tracing::info!(
            attempt_id = attempt.id(),
            artifact_id = expected_id.as_deref(),
            base_version,
            resend = attempt.is_resend().then_some(true),
            "attempt"
        );
        let raw = self
            .request(
                Method::POST,
                &format!("/api/frame/deploy/direct?{}", attempt.query()),
                Some(payload),
                HeaderMap::new(),
            )
            .await
            .map_err(|error| match error {
                // The request may have been applied before the connection or server failed.
                Error::Network | Error::Protocol(_) => unknown(),
                Error::Http { status } if status == 408 || status >= 500 => unknown(),
                Error::Refused {
                    kind: Refusal::ServiceUnavailable,
                    ..
                } => unknown(),
                other => other,
            })?;
        let id = raw
            .get("slug")
            .and_then(Value::as_str)
            .and_then(|id| artifact_id(id).ok())
            .ok_or_else(unknown)?;
        let version = raw
            .get("version")
            .and_then(Value::as_str)
            .filter(|version| validate_version(version).is_ok())
            .ok_or_else(unknown)?;
        if expected_id
            .as_deref()
            .is_some_and(|expected| expected != id)
        {
            return Err(unknown());
        }
        Ok(Deployment {
            artifact_url: artifact_url(&id),
            artifact_id: id,
            version: version.to_owned(),
            share_mode: raw.get("read").and_then(Value::as_str).map(str::to_owned),
            shared: raw.get("shared").and_then(Value::as_bool),
            attempt_id: Some(attempt.id()),
            replayed: raw
                .get("replayed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}
