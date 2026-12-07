//! `comments list|reply|resolve`.
#[cfg(test)]
mod tests;
use crate::api::validate_ref;
use crate::cli::CommentAction;
use crate::commands::{target, Context};
use crate::error::{Error, Result};
use serde_json::{json, Value};
use std::io::Read;

const REPLY_MAX_BYTES: usize = 4096;

pub(super) async fn run(context: &Context, action: CommentAction) -> Result<Value> {
    match action {
        CommentAction::List {
            target: input,
            all,
            awaiting,
            thread,
        } => {
            if let Some(thread) = &thread {
                validate_ref(thread, "thread ID")?;
            }
            let id = target(Some(&input))?;
            let mut result = context.client()?.comments(&id).await?;
            filter(&mut result, all, awaiting, thread.as_deref())?;
            Ok(result)
        }
        CommentAction::Reply {
            target: input,
            thread,
            text,
            id: client_id,
        } => {
            let text = reply_text(&text, std::io::stdin().lock())?;
            reply(context, &input, &thread, &text, client_id).await
        }
        CommentAction::Resolve {
            target: input,
            threads,
        } => resolve(context, &input, &threads).await,
    }
}

/// Keep open threads by default, every thread with `all`, or one thread.
pub(super) fn filter(
    result: &mut Value,
    all: bool,
    awaiting: bool,
    thread: Option<&str>,
) -> Result<()> {
    let threads = result["threads"].as_array().into_iter().flatten();
    let kept: Vec<Value> = threads
        .filter(|t| match thread {
            Some(id) => t["id"] == json!(id),
            None if awaiting => t["awaiting_claude"] == json!(true),
            None => all || t["resolved_at"].is_null(),
        })
        .cloned()
        .collect();
    if thread.is_some() && kept.is_empty() {
        return Err(thread_not_found());
    }
    result["threads"] = json!(kept);
    Ok(())
}

/// The reply text, read from `stdin` when the argument is `-`.
pub(super) fn reply_text(arg: &str, mut stdin: impl Read) -> Result<String> {
    let text = if arg == "-" {
        let mut buffer = String::new();
        stdin
            .by_ref()
            .take(REPLY_MAX_BYTES as u64 * 4)
            .read_to_string(&mut buffer)
            .map_err(|_| Error::Validation("The reply must be UTF-8 text".into()))?;
        buffer
    } else {
        arg.to_owned()
    };
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err(Error::Validation("The reply is empty".into()));
    }
    if text.len() > REPLY_MAX_BYTES {
        return Err(Error::Validation(format!(
            "The reply is {} bytes; a comment holds at most {REPLY_MAX_BYTES} bytes of UTF-8",
            text.len()
        )));
    }
    Ok(text)
}

async fn reply(
    context: &Context,
    input: &str,
    thread_id: &str,
    text: &str,
    client_id: Option<String>,
) -> Result<Value> {
    validate_ref(thread_id, "thread ID")?;
    if let Some(client_id) = &client_id {
        uuid::Uuid::parse_str(client_id)
            .map_err(|_| Error::Validation("The reply --id must be a UUID".into()))?;
    }
    let id = target(Some(input))?;
    let client = context.client()?;
    let threads = client.comments(&id).await?;
    let thread = threads["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["id"] == json!(thread_id))
        .ok_or_else(thread_not_found)?;
    if thread["claude_activated_at"].is_null() {
        return Err(Error::Validation("Claude can reply only on a thread a person sent to Claude. Ask them to use Send to Claude on the artifact's page.".into()));
    }
    // The service refuses another reply once every request is answered
    // (409 summon_already_answered). An explicit --id retries an earlier post,
    // which the service deduplicates, so it is still sent.
    if client_id.is_none() && thread["answered"] == json!(true) {
        return Err(Error::AlreadyAnswered);
    }
    let answers_summon = thread["awaiting_claude"] == json!(true);
    let retried = client_id.is_some();
    let client_id = client_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut result = match client
        .reply(&id, thread_id, text, &client_id, answers_summon)
        .await
    {
        // A retried reply that had landed makes the thread answered, so the
        // service may refuse the retry instead of answering `replayed`.
        Err(Error::AlreadyAnswered) if retried => {
            let mut error = Error::AlreadyAnswered.as_json();
            error["error"]["hint"] = json!("This retry may have been refused because the earlier attempt was posted. Run comments list --thread <thread> to see whether a Claude reply is there before acting again.");
            error["thread_id"] = json!(thread_id);
            error["id"] = json!(client_id);
            return Ok(error);
        }
        other => other?,
    };
    result["answers_summon"] = json!(answers_summon);
    result["note"] = json!("The reply is shown as Claude (role: assistant), not as you.");
    Ok(result)
}

async fn resolve(context: &Context, input: &str, threads: &[String]) -> Result<Value> {
    for thread in threads {
        validate_ref(thread, "thread ID")?;
    }
    let id = target(Some(input))?;
    let client = context.client()?;
    let mut resolved = Vec::new();
    for thread in threads {
        if let Err(error) = client.resolve_thread(&id, thread).await {
            if resolved.is_empty() {
                return Err(error);
            }
            // Report the threads already resolved instead of hiding them behind the error.
            return Ok(json!({
                "ok": false,
                "artifact_id": id,
                "resolved": resolved,
                "failed_thread": thread,
                "error": error.as_json()["error"],
            }));
        }
        resolved.push(thread.clone());
    }
    Ok(json!({"artifact_id": id, "resolved": resolved}))
}

fn thread_not_found() -> Error {
    Error::Validation("No comment thread with that ID on this artifact. Run comments list --all to see thread IDs.".into())
}
