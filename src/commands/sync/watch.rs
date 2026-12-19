use crate::commands::{record, sync::publish, Context};
use crate::config::Project;
use crate::error::{Error, Result};
use crate::files::collect;
use serde_json::{json, Value};
use std::time::Duration;

pub(in crate::commands) async fn watch(
    context: &Context,
    interval_ms: u64,
    debounce_ms: u64,
    once: bool,
    json_output: bool,
) -> Result<Value> {
    let root = std::env::current_dir()?;
    let initial = Project::required(&root)?;
    if initial.state()?.is_none() {
        return Err(Error::Config(
            "Watch requires a saved baseline. Pull, create or push this project first.".into(),
        ));
    }
    let id = initial.config.artifact.clone();
    let source = initial.config.source.clone();
    let stop = tokio::signal::ctrl_c();
    tokio::pin!(stop);
    loop {
        let project = Project::required(&root)?;
        if project.config.artifact != id || project.config.source != source {
            return Err(Error::Config(
                "Project target or source changed while watching. Watch stopped.".into(),
            ));
        }
        let state = project.state()?.ok_or_else(|| {
            Error::Config("The saved baseline disappeared. Watch stopped.".into())
        })?;
        let mut candidate = collect(&project.source()?)?;
        if candidate.sha256 == state.sha256 {
            if once {
                return Ok(json!({"artifact_id":id,"changed":false,"remote_written":false}));
            }
            tokio::select! {
                result = &mut stop => { result.map_err(Error::Io)?; return Ok(json!({"artifact_id":id,"watch_stopped":true})); }
                () = tokio::time::sleep(Duration::from_millis(interval_ms)) => continue,
            }
        }
        loop {
            tokio::select! {
                result = &mut stop => { result.map_err(Error::Io)?; return Ok(json!({"artifact_id":id,"watch_stopped":true})); }
                () = tokio::time::sleep(Duration::from_millis(debounce_ms)) => (),
            }
            let next = collect(&project.source()?)?;
            if next.sha256 == candidate.sha256 {
                break;
            }
            candidate = next;
        }
        let latest = Project::required(&root)?;
        if latest.config.artifact != id || latest.config.source != source {
            return Err(Error::Config(
                "Project target or source changed during debounce. Watch stopped.".into(),
            ));
        }
        let latest_state = latest.state()?.ok_or_else(|| {
            Error::Config("The saved baseline disappeared. Watch stopped.".into())
        })?;
        if candidate.sha256 == latest_state.sha256 {
            if once {
                return Ok(json!({"artifact_id":id,"changed":false,"remote_written":false}));
            }
            continue;
        }
        // Reload credentials on every push. Credential refresh remains Claude Code's job.
        record::write_start(Some(&id));
        let outcome = publish::push_checked(
            context,
            publish::PushOptions {
                artifact: Some(id.clone()),
                source: Some(latest.source()?),
                title: None,
                label: None,
                base_version: None,
                dry_run: false,
                resend_attempt: None,
                declaration: None,
            },
            Some(&candidate.sha256),
        )
        .await;
        record::write_end(&outcome);
        let mut result = outcome.map_err(|error| match error {
            Error::Partial {
                cause,
                mut result,
                created,
            } => {
                result["watch_stopped"] = json!(true);
                Error::Partial {
                    cause,
                    result,
                    created,
                }
            }
            other => other,
        })?;
        if once {
            return Ok(result);
        }
        result["event"] = json!("published");
        crate::output::success(result, json_output)?;
    }
}
