use super::typed::exclude_type_files;
use super::Context;
use crate::api::{artifact_id, validate_version, Attempt};
use crate::config::{Project, State};
use crate::error::{Error, Result};
use crate::files::{collect, Bundle, MAX_BYTES, MAX_FILES};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) struct PushOptions {
    pub artifact: Option<String>,
    pub source: Option<PathBuf>,
    pub title: Option<String>,
    pub label: Option<String>,
    pub base_version: Option<String>,
    pub dry_run: bool,
    /// Resend this attempt (whose outcome was unknown) instead of starting a new one.
    pub resend_attempt: Option<String>,
}

pub(super) async fn create(
    context: &Context,
    source: &Path,
    title: Option<String>,
    label: Option<String>,
    dry_run: bool,
) -> Result<Value> {
    let bundle = collect(source)?;
    let title = title.unwrap_or_else(|| {
        source
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty() && *s != ".")
            .unwrap_or("Artifact")
            .to_owned()
    });
    let mut project = Project::for_source(
        source,
        "00000000-0000-0000-0000-000000000000".into(),
        Some(title.clone()),
    )?;
    if !dry_run {
        project.ensure_new()?;
    }
    let body = payload(&bundle, &title, "*", None, None, label.as_deref())?;
    if dry_run {
        return preview(&bundle, &body, "create");
    }
    let client = context.client()?;
    let deployed = client.deploy(&body, &Attempt::new()).await?;
    project.config.artifact = deployed.artifact_id.clone();
    let state = State::new(&project.config, deployed.version.clone(), bundle.sha256);
    // Preserve the new ID even if the follow-up permission operation fails.
    let saved = project.save_new().and_then(|()| project.save_state(&state));
    let mut result = serde_json::to_value(&deployed)
        .map_err(|_| Error::Protocol("Cannot encode deployment result".into()))?;
    record_saved(&mut result, saved);
    result["remote_created"] = json!(true);
    result["files"] = json!(bundle.manifest.len());
    match client.ensure_private(&deployed.artifact_id).await {
        Ok(()) => {
            result["share_mode"] = json!("owner");
            result["shared"] = json!(false);
            result["sharing_verified"] = json!(true);
        }
        Err(error) => {
            result["ok"] = json!(false);
            result["sharing_verified"] = json!(false);
            result["error"] = error.as_json()["error"].clone();
            result["message"] = json!("The artifact was created, but owner-only access could not be confirmed. Review its Share menu. Do not retry create; use this artifact_id.");
        }
    }
    Ok(result)
}

pub(super) async fn push(context: &Context, options: PushOptions) -> Result<Value> {
    push_checked(context, options, None).await
}

pub(super) async fn push_checked(
    context: &Context,
    options: PushOptions,
    expected_hashes: Option<&std::collections::BTreeMap<String, String>>,
) -> Result<Value> {
    let attempt = match options.resend_attempt.as_deref() {
        Some(_) if options.dry_run => {
            return Err(Error::Validation(
                "--resend-attempt cannot be combined with --dry-run".into(),
            ))
        }
        Some(id) => Attempt::resend(id)?,
        None => Attempt::new(),
    };
    let start = options.source.clone().unwrap_or(std::env::current_dir()?);
    let project = Project::find(&start)?;
    let id = match options.artifact.as_deref() {
        Some(input) => artifact_id(input)?,
        None => project
            .as_ref()
            .map(|p| p.config.artifact.clone())
            .ok_or_else(|| {
                Error::Config(
                    "Provide --artifact and --source, or run in an initialized project".into(),
                )
            })?,
    };
    if project.as_ref().is_some_and(|p| p.config.artifact != id) {
        return Err(Error::Config("The explicit artifact does not match this project's target. Use a separate project directory.".into()));
    }
    let source = match options.source {
        Some(path) => path,
        None => project
            .as_ref()
            .ok_or_else(|| Error::Config("Provide --source".into()))?
            .source()?,
    };
    if let Some(project) = &project {
        if std::fs::canonicalize(&source)? != std::fs::canonicalize(project.source()?)? {
            return Err(Error::Config("The source differs from .artifact.toml. Update the project source and remove its stale .artifact-state.json before pushing with an explicit base version.".into()));
        }
    }
    let saved_state = project.as_ref().map(Project::state).transpose()?.flatten();
    let base = options
        .base_version
        .or_else(|| saved_state.as_ref().map(|s| s.base_version.clone()));
    if let Some(base) = &base {
        validate_version(base)?;
    }
    let bundle = collect(&source)?;
    if expected_hashes.is_some_and(|expected| expected != &bundle.sha256) {
        return Err(Error::Validation("Files changed after the watch debounce interval. No upload was performed; restart watch when the source is stable.".into()));
    }
    let explicit_title = options.title;
    let configured_title = project.as_ref().and_then(|p| p.config.title.clone());
    if options.dry_run {
        let recorded: BTreeMap<_, _> = saved_state
            .iter()
            .flat_map(|state| {
                state
                    .type_files
                    .iter()
                    .map(|path| (path.clone(), state.sha256.get(path).cloned()))
            })
            .collect();
        let (upload, excluded) = exclude_type_files(&bundle, &recorded)?;
        let body = payload(
            &upload,
            explicit_title
                .as_deref()
                .or(configured_title.as_deref())
                .unwrap_or("Artifact"),
            "*",
            Some(&id),
            base.as_deref(),
            options.label.as_deref(),
        )?;
        let mut result = preview(&upload, &body, "push")?;
        result["type_files_excluded"] = json!(excluded);
        result["requires_base_version"] = json!(base.is_none());
        result["remote_checked"] = json!(false);
        return Ok(result);
    }
    let base = base.ok_or_else(|| Error::Config("No saved base version. Inspect artifact info, then provide --base-version <version> for the first push.".into()))?;
    let client = context.client()?;
    let current = client.detail(&id, None).await?;
    // A resent attempt may already be live, so the server's baseVersion check decides.
    if !attempt.is_resend() && current.live.as_deref().unwrap_or(&current.version) != base {
        return Err(Error::Conflict);
    }
    // Judge local type files against what was pulled when known: a type file
    // the user did not touch is excluded even if the type has moved on since.
    let type_files: BTreeMap<_, _> = current
        .type_files()
        .into_iter()
        .map(|(path, live)| {
            let pulled = saved_state
                .as_ref()
                .and_then(|s| s.sha256.get(&path).cloned());
            (path, pulled.or(live))
        })
        .collect();
    let (upload, excluded) = exclude_type_files(&bundle, &type_files)?;
    let title = explicit_title
        .or(current.title)
        .or(configured_title)
        .unwrap_or_else(|| "Artifact".into());
    let body = payload(
        &upload,
        &title,
        current.favicon.as_deref().unwrap_or("*"),
        Some(&id),
        Some(&base),
        options.label.as_deref(),
    )?;
    let deployed = client.deploy(&body, &attempt).await?;
    // A replay answers with the version the first send created. Adopt it as the
    // local baseline only if it holds exactly the files this push sent.
    let replay_matches = !deployed.replayed
        || client
            .detail(&id, Some(&deployed.version))
            .await
            .is_ok_and(|replayed| replayed.own_files_match(&upload.sha256, &type_files));
    let mut result = serde_json::to_value(&deployed)
        .map_err(|_| Error::Protocol("Cannot encode deployment result".into()))?;
    result["files"] = json!(upload.manifest.len());
    result["type_files_excluded"] = json!(excluded);
    result["base_version"] = json!(base);
    if !replay_matches {
        result["ok"] = json!(false);
        result["local_state_saved"] = json!(false);
        result["error"] = json!({"code":"replay_differs","message":"The resent attempt had already been applied, but its files could not be confirmed to match the local source."});
        result["message"] = json!("The earlier attempt was applied, but it could not be confirmed to match the local files, so the local baseline was kept. Pull into a new directory before further edits.");
    } else if let Some(project) = &project {
        // Record only type files present locally; the state keeps a checksum for each.
        let type_files = type_files
            .into_keys()
            .filter(|path| bundle.sha256.contains_key(path))
            .collect();
        let state = State::new(&project.config, deployed.version, bundle.sha256)
            .with_type_files(type_files);
        record_saved(&mut result, project.save_state(&state));
    } else {
        result["local_state_saved"] = json!(false);
        result["message"] = json!("Artifact updated. No project configuration was present; use the returned version as --base-version next time.");
    }
    Ok(result)
}

pub(super) fn payload(
    bundle: &Bundle,
    title: &str,
    favicon: &str,
    id: Option<&str>,
    base: Option<&str>,
    label: Option<&str>,
) -> Result<Value> {
    validate_label(title, "title", 256)?;
    validate_label(favicon, "favicon", 64)?;
    if let Some(label) = label {
        validate_label(label, "label", 256)?;
    }
    if bundle.manifest.len() > MAX_FILES {
        return Err(Error::Validation(
            "One upload may contain at most 256 files".into(),
        ));
    }
    let mut body =
        json!({"title":title,"favicon":favicon,"manifest":bundle.manifest,"mode":"replace"});
    if let Some(id) = id {
        body["slug"] = json!(artifact_id(id)?);
    }
    if let Some(base) = base {
        validate_version(base)?;
        body["baseVersion"] = json!(base);
    }
    if let Some(label) = label {
        body["label"] = json!(label);
    }
    let size = serde_json::to_vec(&body)
        .map_err(|_| Error::Validation("Cannot encode upload".into()))?
        .len();
    if size > MAX_BYTES {
        return Err(Error::Validation(
            "The complete encoded upload exceeds 16 MiB".into(),
        ));
    }
    Ok(body)
}

pub(super) fn validate_label(text: &str, name: &str, max: usize) -> Result<()> {
    if text.trim().is_empty() || text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(Error::Validation(format!(
            "The {name} must contain 1–{max} characters without control characters"
        )));
    }
    Ok(())
}

pub(super) fn preview(bundle: &Bundle, body: &Value, operation: &str) -> Result<Value> {
    Ok(
        json!({"dry_run":true,"operation":operation,"artifact_id":body.get("slug"),"base_version":body.get("baseVersion"),
        "files":bundle.manifest.len(),"raw_bytes":bundle.raw_bytes,
        "encoded_bytes":serde_json::to_vec(body).map_err(|_| Error::Validation("Cannot encode upload".into()))?.len(),
        "paths":bundle.manifest.keys().collect::<Vec<_>>(),"sha256":bundle.sha256,"remote_written":false}),
    )
}

fn record_saved(result: &mut Value, saved: Result<()>) {
    result["local_state_saved"] = json!(saved.is_ok());
    if let Err(error) = saved {
        result["ok"] = json!(false);
        result["remote_written"] = json!(true);
        result["error"] = json!({"code":"local_metadata_write_failed","message":error.to_string()});
        result["local_state_error"] = json!(error.to_string());
        result["message"] = json!("The remote write succeeded but local metadata could not be saved. Keep artifact_id and version. Do not repeat create.");
    }
}
