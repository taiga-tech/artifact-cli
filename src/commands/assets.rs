//! `assets list|upload|get|delete|copy`.
#[cfg(test)]
mod tests;
use crate::api::{validate_asset_id, MAX_ASSET_BYTES};
use crate::cli::AssetAction;
use crate::commands::{target, Context};
use crate::error::{Error, Result};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const MAX_SVG_BYTES: u64 = 2 * 1024 * 1024;

pub(super) async fn run(context: &Context, action: AssetAction) -> Result<Value> {
    match action {
        AssetAction::List { target: input } => {
            let id = target(Some(&input))?;
            context.client()?.list_assets(&id).await
        }
        AssetAction::Upload {
            target: input,
            files,
            content_type,
        } => upload(context, &input, &files, content_type.as_deref()).await,
        AssetAction::Get {
            target: input,
            asset,
            output,
        } => get(context, &input, &asset, &output).await,
        AssetAction::Delete {
            target: input,
            assets,
            yes: _,
        } => delete(context, &input, &assets).await,
        AssetAction::Copy {
            target: input,
            from,
            assets,
        } => {
            let id = target(Some(&input))?;
            context.client()?.copy_assets(&id, &from, &assets).await
        }
    }
}

/// The content type for an upload, from `--type` or the file extension.
pub(super) fn content_type(path: &Path, explicit: Option<&str>) -> Result<String> {
    if let Some(explicit) = explicit {
        let valid = explicit.len() <= 100
            && explicit
                .split_once('/')
                .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
            && explicit
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/.+-".contains(&b));
        if !valid {
            return Err(Error::Validation("Invalid --type content type".into()));
        }
        return Ok(explicit.to_ascii_lowercase());
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let known = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "csv" => "text/csv",
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "txt" => "text/plain",
        "css" => "text/css",
        "js" | "mjs" | "cjs" => "text/javascript",
        _ => {
            return Err(Error::Validation(format!(
                "{}: unknown file type for the asset store; pass --type",
                path.display()
            )))
        }
    };
    Ok(known.to_owned())
}

/// Check a file before anything is sent: a regular file (not a symlink) of an
/// accepted size.
pub(super) fn check_file(path: &Path, content_type: &str) -> Result<u64> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| Error::Validation(format!("{}: no such file", path.display())))?;
    if !metadata.file_type().is_file() {
        return Err(Error::Validation(format!(
            "{}: not a regular file (symlinks and directories are refused)",
            path.display()
        )));
    }
    let limit = size_limit(content_type);
    if metadata.len() == 0 || metadata.len() > limit {
        return Err(Error::Validation(format!(
            "{}: an asset must be 1 byte to {} MiB",
            path.display(),
            limit >> 20
        )));
    }
    Ok(metadata.len())
}

/// SVG has its own smaller limit, whatever parameters follow its media type.
fn size_limit(content_type: &str) -> u64 {
    let essence = content_type.split(';').next().unwrap_or("").trim();
    if essence.eq_ignore_ascii_case("image/svg+xml") {
        MAX_SVG_BYTES
    } else {
        MAX_ASSET_BYTES as u64
    }
}

async fn upload(
    context: &Context,
    input: &str,
    files: &[PathBuf],
    explicit: Option<&str>,
) -> Result<Value> {
    let id = target(Some(input))?;
    let mut checked = Vec::new();
    for path in files {
        let kind = content_type(path, explicit)?;
        let size = check_file(path, &kind)?;
        checked.push((path, kind, size));
    }
    // Read every file through one handle before anything is sent: a file that
    // cannot be read or changed since the check must not strand earlier uploads.
    let mut loaded = Vec::new();
    let mut total: u64 = 0;
    for (path, kind, size) in checked {
        let limit = size_limit(&kind);
        let bytes = crate::files::read_regular_file(path, limit as usize)?;
        if bytes.len() as u64 != size {
            return Err(Error::Validation(format!(
                "{}: changed after it was checked",
                path.display()
            )));
        }
        total += size;
        if total > crate::files::MAX_LOCAL_BYTES as u64 {
            return Err(Error::Validation(
                "The files to upload exceed 256 MiB in total.".into(),
            ));
        }
        loaded.push((path, kind, bytes));
    }
    let client = context.client()?;
    let mut uploaded = Vec::new();
    for (path, kind, bytes) in loaded {
        match client.upload_asset(&id, bytes, &kind).await {
            Ok(mut asset) => {
                asset["file"] = json!(path);
                uploaded.push(asset);
            }
            Err(error) if !uploaded.is_empty() => {
                return Err(error.partial(json!({
                    "artifact_id": id, "uploaded": uploaded, "failed_file": path,
                })))
            }
            Err(error) => return Err(error),
        }
    }
    Ok(json!({"artifact_id": id, "uploaded": uploaded}))
}

async fn get(context: &Context, input: &str, asset: &str, output: &Path) -> Result<Value> {
    validate_asset_id(asset)?;
    if fs::symlink_metadata(output).is_ok() {
        return Err(Error::Validation(
            "The output file already exists. Choose a new path.".into(),
        ));
    }
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !parent.is_dir() {
        return Err(Error::Validation(
            "The output parent must be an existing directory.".into(),
        ));
    }
    let id = target(Some(input))?;
    let client = context.client()?;
    let list = client.list_assets(&id).await?;
    let entry = list["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["asset_id"] == json!(asset))
        .ok_or_else(|| Error::Validation("No asset with that ID on this artifact".into()))?;
    let (Some(size), Some(sha256)) = (entry["size_bytes"].as_u64(), entry["sha256"].as_str())
    else {
        return Err(Error::Protocol(
            "The asset listing has no size or sha256 to check the download against".into(),
        ));
    };
    let bytes = client.fetch_asset(&id, asset, size, sha256).await?;
    // create_new refuses an existing path, including a symlink planted since the check.
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    if let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(output);
        return Err(error.into());
    }
    Ok(json!({
        "artifact_id": id, "asset_id": asset, "output": output,
        "size_bytes": size, "sha256": sha256, "verified": true,
    }))
}

async fn delete(context: &Context, input: &str, assets: &[String]) -> Result<Value> {
    for asset in assets {
        validate_asset_id(asset)?;
    }
    let id = target(Some(input))?;
    let client = context.client()?;
    let mut results = Vec::new();
    for asset in assets {
        match client.delete_asset(&id, asset).await {
            Ok(deleted) => results.push(json!({"asset_id": asset, "deleted": deleted})),
            Err(error) if !results.is_empty() => {
                return Err(error.partial(json!({
                    "artifact_id": id, "results": results, "failed_asset": asset,
                })))
            }
            Err(error) => return Err(error),
        }
    }
    Ok(json!({"artifact_id": id, "results": results}))
}
