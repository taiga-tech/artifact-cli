//! Parsing `db` command input offline: conditions, data and batches.
use crate::api::{validate_collection, validate_doc_id};
use crate::error::{Error, Result};
use base64::Engine;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::Read;

const MAX_DATA_BYTES: usize = 1024 * 1024;

/// A random idempotency token for `str_replace`: 16 bytes, base64url.
pub(in crate::commands) fn idem() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(uuid::Uuid::new_v4().as_bytes())
}

/// A `--idem` token given by the user: 16-64 URL-safe base64 characters.
pub(in crate::commands) fn parse_idem(token: &str) -> Result<String> {
    if !(16..=64).contains(&token.len())
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Error::Validation(
            "--idem is 16-64 characters: A-Z a-z 0-9 - _".into(),
        ));
    }
    Ok(token.to_owned())
}

/// Refuse two writes to one document, however its path was spelled.
pub(in crate::commands) fn reject_duplicate_paths(ops: &[Value]) -> Result<()> {
    let mut seen = HashSet::new();
    for (index, op) in ops.iter().enumerate() {
        let path = op["path"].as_str().unwrap_or_default();
        if !seen.insert(path) {
            return Err(Error::Validation(format!(
                "Write {}: {path} appears more than once (data/users/me is the caller's own ID)",
                index + 1
            )));
        }
    }
    Ok(())
}

/// `--where FIELD OP VALUE` triples. VALUE is JSON when it parses, else a string.
pub(in crate::commands) fn parse_where(raw: &[String]) -> Result<Vec<Value>> {
    if !raw.len().is_multiple_of(3) {
        return Err(Error::Validation("--where takes FIELD OP VALUE".into()));
    }
    raw.chunks(3)
        .map(|c| {
            let op = match c[1].as_str() {
                "==" | "eq" => "eq",
                "!=" | "ne" => "ne",
                "<" | "lt" => "lt",
                "<=" | "lte" => "lte",
                ">" | "gt" => "gt",
                ">=" | "gte" => "gte",
                "in" => "in",
                "not-in" => "not-in",
                "array-contains" => "array-contains",
                other => {
                    return Err(Error::Validation(format!(
                        "Unknown --where operator {other:?}; use == != < <= > >= in not-in array-contains"
                    )))
                }
            };
            if c[0].is_empty() || c[0].len() > 200 || c[0].chars().any(char::is_control) {
                return Err(Error::Validation("Invalid --where field".into()));
            }
            let value = serde_json::from_str(&c[2]).unwrap_or_else(|_| json!(c[2]));
            Ok(json!({"field": c[0], "op": op, "value": value}))
        })
        .collect()
}

/// `FIELD` or `FIELD:asc|desc`.
pub(in crate::commands) fn parse_order(raw: &str) -> Result<Value> {
    let (field, direction) = match raw.rsplit_once(':') {
        Some((field, dir @ ("asc" | "desc"))) => (field, dir),
        _ => (raw, "asc"),
    };
    if field.is_empty() || field.len() > 200 || field.chars().any(char::is_control) {
        return Err(Error::Validation("Invalid --order-by field".into()));
    }
    Ok(json!({"field": field, "direction": direction}))
}

/// JSON from the argument, `-` (stdin) or `@FILE` (a regular file, not a symlink).
pub(in crate::commands) fn parse_data_any(arg: &str, mut stdin: impl Read) -> Result<Value> {
    let text = if arg == "-" {
        let mut buffer = String::new();
        stdin
            .by_ref()
            .take(MAX_DATA_BYTES as u64 + 1)
            .read_to_string(&mut buffer)
            .map_err(|_| Error::Validation("Data must be UTF-8 JSON".into()))?;
        buffer
    } else if let Some(path) = arg.strip_prefix('@') {
        // One handle for the checks and the read; a link or special file is refused.
        let bytes = crate::files::read_regular_file(std::path::Path::new(path), MAX_DATA_BYTES)
            .map_err(|_| {
                Error::Validation(format!("{path}: not a readable regular file within 1 MiB"))
            })?;
        String::from_utf8(bytes)
            .map_err(|_| Error::Validation(format!("{path}: not readable UTF-8")))?
    } else {
        arg.to_owned()
    };
    if text.len() > MAX_DATA_BYTES {
        return Err(Error::Validation("Data exceeds 1 MiB".into()));
    }
    serde_json::from_str(&text).map_err(|_| Error::Validation("Data is not valid JSON".into()))
}

/// Document data: a JSON object.
pub(in crate::commands) fn parse_data(arg: &str, stdin: impl Read) -> Result<Value> {
    let value = parse_data_any(arg, stdin)?;
    if !value.is_object() {
        return Err(Error::Validation(
            "Document data must be a JSON object".into(),
        ));
    }
    Ok(value)
}

/// Translate `[{op, collection, doc_id, data?, if_version?}]` to the service's ops.
pub(in crate::commands) fn batch_ops(raw: &Value, unconditional: bool) -> Result<Vec<Value>> {
    let entries = raw
        .as_array()
        .filter(|e| (1..=50).contains(&e.len()))
        .ok_or_else(|| Error::Validation("A batch is a JSON array of 1–50 writes".into()))?;
    let mut paths = HashSet::new();
    let mut ops = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let n = index + 1;
        let field = |key: &str| entry.get(key).and_then(Value::as_str);
        let op = field("op")
            .ok_or_else(|| Error::Validation(format!("Write {n}: op is set, update or delete")))?;
        let (collection, doc) = (
            field("collection").unwrap_or_default(),
            field("doc_id").unwrap_or_default(),
        );
        validate_collection(collection)?;
        validate_doc_id(doc)?;
        let path = format!("{collection}/{doc}");
        if !paths.insert(path.clone()) {
            return Err(Error::Validation(format!(
                "Write {n}: {path} appears more than once"
            )));
        }
        let if_version = match entry.get("if_version") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_u64().ok_or_else(|| {
                Error::Validation(format!("Write {n}: if_version must be a number"))
            })?),
        };
        let mut out = Map::new();
        out.insert("op".into(), json!(op));
        out.insert("path".into(), json!(path));
        match op {
            "set" | "update" => {
                let data = entry.get("data").filter(|d| d.is_object()).ok_or_else(|| {
                    Error::Validation(format!("Write {n}: data must be a JSON object"))
                })?;
                out.insert("data".into(), data.clone());
                if op == "set" {
                    out.insert("replace".into(), json!(true));
                }
            }
            "delete" => {}
            _ => {
                return Err(Error::Validation(format!(
                    "Write {n}: op is set, update or delete"
                )))
            }
        }
        if op != "set" && if_version.is_none() && !unconditional {
            return Err(Error::Validation(format!(
                "Write {n}: {op} needs if_version (or pass --unconditional)"
            )));
        }
        if let Some(version) = if_version {
            out.insert("ifVersion".into(), json!(version));
        }
        ops.push(Value::Object(out));
    }
    if serde_json::to_vec(&ops)
        .map(|v| v.len())
        .unwrap_or(usize::MAX)
        > MAX_DATA_BYTES
    {
        return Err(Error::Validation("A batch must be at most 1 MiB".into()));
    }
    Ok(ops)
}
