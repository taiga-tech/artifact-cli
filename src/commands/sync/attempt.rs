//! Tie each push attempt to what it sent, so `push --resend-attempt` resends
//! only the same files and settings to the same artifact from the same base
//! version.
use crate::api::{Attempt, Deployment};
use crate::config::AttemptRecord;
use crate::error::{Error, Refusal, Result, Retry};

/// The record of the attempt being resent. Refused before any request when
/// this CLI kept none, or it names another artifact or base version.
pub(super) fn recorded(
    attempt: &Attempt,
    artifact: &str,
    base: Option<&str>,
) -> Result<AttemptRecord> {
    let record = AttemptRecord::load(&attempt.id())?.ok_or_else(|| {
        refuse(
            attempt,
            "has no record of this attempt with an unknown outcome",
        )
    })?;
    if record.artifact_id != artifact || Some(record.base_version.as_str()) != base {
        return Err(refuse(
            attempt,
            "recorded this attempt for another artifact or base version",
        ));
    }
    Ok(record)
}

/// Refuse a resend that would send other files, title, label or declaration
/// than the attempt did: a replay keeps what the first send published.
pub(super) fn same_request(
    attempt: &Attempt,
    record: &AttemptRecord,
    sending: &AttemptRecord,
) -> Result<()> {
    let differing: Vec<&str> = [
        ("files", record.sha256 == sending.sha256),
        ("title", record.title == sending.title),
        ("label", record.label == sending.label),
        ("declaration", record.declaration == sending.declaration),
    ]
    .into_iter()
    .filter_map(|(field, same)| (!same).then_some(field))
    .collect();
    if !differing.is_empty() {
        return Err(refuse(
            attempt,
            &format!(
                "recorded a different {} for this attempt",
                differing.join(", ")
            ),
        ));
    }
    Ok(())
}

/// Record a new attempt right before it is sent. A failed write is logged and
/// returns `false`: the push goes on, and only a resend becomes unavailable.
pub(super) fn record(sending: &AttemptRecord) -> bool {
    let saved = sending.save();
    if saved.is_err() {
        tracing::warn!(attempt_id = %sending.attempt_id, "attempt_record_not_saved");
    }
    saved.is_ok()
}

/// An attempt that was never recorded cannot be resent, so an unknown outcome
/// points to history instead of `--resend-attempt`.
pub(super) fn without_resend(error: Error, recorded: bool) -> Error {
    match error {
        Error::OutcomeUnknown {
            attempt_id,
            retry: Retry::PushResend,
        } if !recorded => Error::OutcomeUnknown {
            attempt_id,
            retry: Retry::None,
        },
        other => other,
    }
}

/// Forget the attempt once the deploy answered definitively. Keep it while a
/// resend is still the way to learn the outcome: an unknown outcome, a
/// temporary refusal, or any failed resend except a conflict. A resend that
/// fails says nothing about the earlier send; a conflict says it did not land,
/// since a landed attempt is answered as a replay.
pub(super) fn settle(attempt: &Attempt, outcome: &Result<Deployment>) {
    let open = match outcome {
        Ok(_) | Err(Error::Conflict) => false,
        Err(_) if attempt.is_resend() => true,
        Err(error) => matches!(
            error,
            Error::OutcomeUnknown { .. }
                | Error::Refused {
                    kind: Refusal::PublishSettling | Refusal::RateLimited | Refusal::PlanLimit(_),
                    ..
                }
        ),
    };
    if !open {
        AttemptRecord::remove(&attempt.id());
    }
}

fn refuse(attempt: &Attempt, reason: &str) -> Error {
    Error::Validation(format!(
        "This CLI {reason} ({}). Nothing was sent. Check artifact history, then push normally with a fresh base version.",
        attempt.id()
    ))
}
