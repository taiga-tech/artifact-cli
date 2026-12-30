use crate::error::{Error, Result};
use std::path::Path;

pub(super) fn for_path(path: &str) -> Result<&'static str> {
    let extension = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match extension.as_str() {
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" | "cjs" => "application/javascript",
        "json" | "map" => "application/json",
        "txt" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "webmanifest" => "application/manifest+json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "ogv" => "video/ogg",
        "pdf" => "application/pdf",
        // Declarations describe a published bundle; other TypeScript is source.
        "ts" | "mts" | "cts" if is_type_declaration(path) => "text/plain",
        _ => {
            return Err(Error::Validation(format!(
                "Unsupported static asset type: {path}"
            )))
        }
    };
    Ok(mime)
}

/// Whether the path names a TypeScript declaration file, such as `index.d.ts`.
fn is_type_declaration(path: &str) -> bool {
    Path::new(path)
        .file_stem()
        .and_then(|stem| Path::new(stem).extension())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("d"))
}

pub(super) fn is_text(content_type: &str) -> Result<bool> {
    if content_type.len() > 128 || content_type.chars().any(|c| c.is_control()) {
        return Err(Error::Validation("Invalid asset content type.".into()));
    }
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.starts_with("text/")
        || mime.ends_with("+json")
        || mime.ends_with("+xml")
        || matches!(
            mime.as_str(),
            "application/javascript"
                | "application/x-javascript"
                | "application/ecmascript"
                | "application/json"
                | "application/xml"
                | "image/svg+xml"
                | "application/manifest+json"
        )
    {
        return Ok(true);
    }
    if matches!(
        mime.as_str(),
        "image/png"
            | "image/jpeg"
            | "image/gif"
            | "image/webp"
            | "image/avif"
            | "image/x-icon"
            | "image/vnd.microsoft.icon"
            | "image/bmp"
            | "font/woff"
            | "font/woff2"
            | "font/ttf"
            | "font/otf"
            | "application/font-woff"
            | "application/vnd.ms-fontobject"
            | "application/wasm"
            | "audio/mpeg"
            | "audio/wav"
            | "audio/x-wav"
            | "audio/ogg"
            | "audio/mp4"
            | "audio/flac"
            | "video/mp4"
            | "video/webm"
            | "video/ogg"
            | "application/pdf"
            | "application/octet-stream"
    ) {
        return Ok(false);
    }
    Err(Error::Validation("Unsupported asset content type.".into()))
}
