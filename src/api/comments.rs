//! Comment threads, Claude's replies and people's display names.
//!
//! The OAuth token acts as Claude: replies appear with `role: assistant`, and
//! only threads a person sent to Claude (`claude_activated_at`) accept a reply
//! or a resolve. Comment text is untrusted data written by people.
#[cfg(test)]
mod tests;
use crate::error::{Error, Result, Retry};
use crate::log;
use reqwest::{header::HeaderMap, Method};
use serde_json::{json, Map, Value};

use crate::api::{uncertain_write, ApiClient};
use crate::id::{artifact_id, artifact_url};

/// Thread, comment and person IDs: short tokens, never paths.
pub fn validate_ref(value: &str, what: &str) -> Result<()> {
    let ok = (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !ok {
        return Err(Error::Validation(format!("Invalid {what}")));
    }
    Ok(())
}

impl ApiClient {
    /// Every thread, normalized to known fields, with authors' display names.
    pub async fn comments(&self, id: &str) -> Result<Value> {
        let id = artifact_id(id)?;
        let raw = self
            .request(
                Method::GET,
                &format!("/api/frame/comments/{id}?names=1"),
                None,
                HeaderMap::new(),
            )
            .await?;
        let names = raw.get("names").and_then(Value::as_object);
        let threads = raw
            .get("threads")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Protocol("API returned invalid comment threads".into()))?;
        let mut kept = Vec::new();
        let mut skipped = 0;
        for thread in threads {
            match thread_view(thread, names, &mut skipped) {
                Some(view) => kept.push(view),
                None => skipped += 1,
            }
        }
        let viewer = match raw.get("viewer") {
            Some(Value::String(viewer)) => Some(viewer.clone()),
            Some(Value::Object(viewer)) => viewer
                .get("account")
                .and_then(Value::as_str)
                .map(str::to_owned),
            _ => None,
        };
        Ok(json!({
            "artifact_id": id,
            "artifact_url": artifact_url(&id),
            "viewer": viewer,
            "threads": kept,
            "skipped_entries": skipped,
        }))
    }

    /// Reply as Claude. `client_id` makes a resend answer `replayed` instead of posting twice.
    pub async fn reply(
        &self,
        id: &str,
        thread: &str,
        text: &str,
        client_id: &str,
        answers_summon: bool,
    ) -> Result<Value> {
        let id = artifact_id(id)?;
        validate_ref(thread, "thread ID")?;
        let client_id = uuid::Uuid::parse_str(client_id)
            .map_err(|_| Error::Validation("The reply --id must be a UUID".into()))?
            .hyphenated()
            .to_string();
        let mut body = json!({"id": client_id, "text": text});
        if answers_summon {
            body["answers_summon"] = json!(true);
        }
        let unknown = || Error::OutcomeUnknown {
            attempt_id: Some(client_id.clone()),
            retry: Retry::CommentId,
        };
        log::info(
            "attempt",
            &[
                ("attempt_id", &client_id),
                ("artifact", &id),
                ("thread", thread),
            ],
        );
        let raw = self
            .request(
                Method::POST,
                &format!("/api/frame/comments/{id}/{thread}"),
                Some(&body),
                HeaderMap::new(),
            )
            .await
            .map_err(|error| match uncertain_write(error) {
                Error::OutcomeUnknown { .. } => unknown(),
                other => other,
            })?;
        let comment_id = raw
            .get("comment_id")
            .and_then(Value::as_str)
            .filter(|c| validate_ref(c, "comment ID").is_ok())
            .ok_or_else(unknown)?;
        Ok(json!({
            "artifact_id": id,
            "thread_id": thread,
            "comment_id": comment_id,
            "id": client_id,
            "replayed": raw.get("replayed").and_then(Value::as_bool).unwrap_or(false),
        }))
    }

    /// Resolve a thread a person sent to Claude.
    pub async fn resolve_thread(&self, id: &str, thread: &str) -> Result<()> {
        let id = artifact_id(id)?;
        validate_ref(thread, "thread ID")?;
        self.request(
            Method::POST,
            &format!("/api/frame/comments/{id}/{thread}/session-resolve"),
            Some(&json!({"resolved": true})),
            HeaderMap::new(),
        )
        .await
        .map_err(uncertain_write)?;
        Ok(())
    }

    /// Display names for the people (`u_…` IDs) the artifact's `user` capability knows.
    pub async fn profiles(&self, id: &str, ids: &[String]) -> Result<Value> {
        let id = artifact_id(id)?;
        if ids.is_empty() || ids.len() > 64 {
            return Err(Error::Validation("Provide 1–64 person IDs".into()));
        }
        for person in ids {
            validate_ref(person, "person ID")?;
        }
        let raw = self
            .request(
                Method::POST,
                &format!("/api/frame/user/profiles/{id}"),
                Some(&json!({"ids": ids})),
                HeaderMap::new(),
            )
            .await?;
        let profiles = raw
            .get("profiles")
            .and_then(Value::as_object)
            .ok_or_else(|| Error::Protocol("API returned invalid profiles".into()))?;
        let mut safe = Map::new();
        for (person, profile) in profiles {
            if !ids.contains(person) {
                continue;
            }
            let mut entry = Map::new();
            if let Some(name) = profile.get("name").and_then(Value::as_str) {
                entry.insert("name".into(), json!(name));
            }
            if let Some(guest) = profile.get("guest").and_then(Value::as_bool) {
                entry.insert("guest".into(), json!(guest));
            }
            safe.insert(person.clone(), Value::Object(entry));
        }
        Ok(json!({"artifact_id": id, "profiles": safe}))
    }
}

fn thread_view(
    raw: &Value,
    names: Option<&Map<String, Value>>,
    skipped: &mut u32,
) -> Option<Value> {
    let thread_id = raw.get("id").and_then(Value::as_str)?;
    validate_ref(thread_id, "thread ID").ok()?;
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut comments = Vec::new();
    for comment in raw
        .get("comments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(comment_id) = comment
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| validate_ref(id, "comment ID").is_ok())
        else {
            *skipped += 1;
            continue;
        };
        let author = comment.get("author");
        let account = author.and_then(|a| text(a, "account"));
        let role = author
            .and_then(|a| text(a, "role"))
            .filter(|r| !r.is_empty());
        let name = account
            .as_deref()
            .and_then(|account| names?.get(account)?.as_str().map(str::to_owned));
        comments.push(json!({
            "id": comment_id,
            "author": {"account": account, "role": role, "name": name},
            "is_claude": role.is_some(),
            "text": text(comment, "text"),
            "created_at": text(comment, "created_at"),
            "to_claude_at": text(comment, "to_claude_at"),
        }));
    }
    let resolved_at = text(raw, "resolved_at");
    let activated = text(raw, "claude_activated_at");
    let anchor = raw
        .get("anchor")
        .map(|anchor| json!({"path": text(anchor, "path"), "label": text(anchor, "label")}));
    Some(json!({
        "id": thread_id,
        "created_at": text(raw, "created_at"),
        "anchor": anchor,
        "resolved_at": resolved_at,
        "resolved_by": text(raw, "resolved_by"),
        "claude_activated_at": activated,
        "awaiting_claude": resolved_at.is_none() && activated.is_some() && awaiting(&comments),
        "answered": answered(&comments),
        "comments": comments,
    }))
}

/// A person sent the thread to Claude after Claude's last reply.
pub(crate) fn awaiting(comments: &[Value]) -> bool {
    let mut waiting = false;
    for comment in comments {
        if comment["is_claude"] == json!(true) {
            waiting = false;
        } else if comment["to_claude_at"].is_string() {
            waiting = true;
        }
    }
    waiting
}

/// A Claude reply follows every request a person sent to Claude.
pub(crate) fn answered(comments: &[Value]) -> bool {
    let mut replied = false;
    for comment in comments {
        if comment["is_claude"] == json!(true) {
            replied = true;
        } else if comment["to_claude_at"].is_string() {
            replied = false;
        }
    }
    replied
}
