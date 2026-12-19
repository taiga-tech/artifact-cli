//! Copying files from another artifact into one.
//!
//! The source version is fixed first, so the plan, the dry run and the copy all
//! name the same files. Copied content skips the checks a local file passes, so
//! pages and XML documents are not copied, and every answer is compared with
//! what the source's file list said before a deploy may refer to it.
use crate::api::{ApiClient, Copied, CopyItem, FileInfo};
use crate::error::{Error, Result};
use crate::files::{content_type_for, validate_path};
use crate::id::artifact_id;
use serde_json::{json, Value};

/// What the user asked to copy, before anything is read.
pub(in crate::commands) struct CopyRequest {
    source: String,
    version: Option<String>,
    /// `(source path, destination path)`.
    paths: Vec<(String, String)>,
}

impl CopyRequest {
    /// Parse `--copy-from`, `--source-version` and `--copy`. No copy is asked
    /// for when `--copy-from` and `--copy` are both absent.
    pub fn new(
        source: Option<String>,
        version: Option<String>,
        specs: Vec<String>,
    ) -> Result<Option<Self>> {
        let Some(source) = source else {
            if !specs.is_empty() || version.is_some() {
                return Err(Error::Validation(
                    "--copy and --source-version need --copy-from.".into(),
                ));
            }
            return Ok(None);
        };
        if specs.is_empty() {
            return Err(Error::Validation(
                "--copy-from needs at least one --copy SOURCE_PATH[=DEST_PATH].".into(),
            ));
        }
        let mut paths = Vec::new();
        for spec in specs {
            let (from, to) = spec.split_once('=').unwrap_or((&spec, &spec));
            validate_path(from)?;
            validate_path(to)?;
            if to == "index.html" {
                return Err(Error::Validation(
                    "index.html cannot be a copy destination; put it from a local file instead."
                        .into(),
                ));
            }
            paths.push((from.to_owned(), to.to_owned()));
        }
        Ok(Some(Self {
            source,
            version,
            paths,
        }))
    }

    /// The destination paths, for the checks every changed path goes through.
    pub fn destinations(&self) -> Vec<String> {
        self.paths.iter().map(|(_, to)| to.clone()).collect()
    }
}

/// A copy whose source version is fixed and whose files were found.
pub(in crate::commands) struct CopyPlan {
    pub source: String,
    pub version: String,
    items: Vec<CopyItem>,
    expected: Vec<FileInfo>,
}

impl CopyPlan {
    /// The content type each copied file will have, for sizing the request.
    pub fn content_types(&self) -> Vec<&str> {
        self.expected
            .iter()
            .map(|file| file.content_type.as_str())
            .collect()
    }

    pub fn items(&self) -> &[CopyItem] {
        &self.items
    }

    pub fn describe(&self) -> Value {
        json!({
            "source_artifact": self.source,
            "source_version": self.version,
            "files": self.items.iter().map(|item| json!({
                "from": item.from_path, "to": item.path})).collect::<Vec<_>>(),
        })
    }

    /// The service's answer must match the source's own file list.
    pub fn verify(&self, copied: &[Copied]) -> Result<()> {
        for ((item, expected), answer) in self.items.iter().zip(&self.expected).zip(copied) {
            // plan() only accepts files whose list entry has a hash and a size.
            let same = answer.path == item.path
                && expected
                    .sha256
                    .as_deref()
                    .is_some_and(|sha| sha.eq_ignore_ascii_case(&answer.sha256))
                && expected.size == Some(answer.size)
                && expected.content_type == answer.content_type;
            if !same {
                return Err(Error::Protocol(format!(
                    "The copy of {} does not match the source file, so nothing was published.",
                    item.from_path
                )));
            }
        }
        Ok(())
    }
}

fn essence(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

fn refused_type(content_type: &str) -> bool {
    let essence = essence(content_type);
    essence.contains("html") || essence.ends_with("xml")
}

/// Why the destination path cannot hold the source file, if it cannot. The
/// copy keeps the source's content type, so the destination's extension must
/// name the same type: the type the service gave, or the one the source's own
/// extension gives (the service may spell a type differently).
fn destination_refusal(from: &str, to: &str, content_type: &str) -> Option<&'static str> {
    let source = content_type_for(from).ok();
    let Ok(target) = content_type_for(to) else {
        // An extension outside the table only says nothing new when the source
        // has the same one, or an unknown one too: the source's type is kept.
        let unchanged = source.is_none() || extension(from) == extension(to);
        return (!unchanged).then_some("the destination's extension is not a supported file type");
    };
    if refused_type(target) {
        return Some(PAGES);
    }
    let same = target == essence(content_type) || source == Some(target);
    (!same).then_some("the destination's extension names a different file type than the source")
}

fn extension(path: &str) -> Option<String> {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
}

const PAGES: &str = "pages and XML documents are not copied because copied content skips local checks; read it and put it from a local file instead";

/// Fix the source version and check every file named. Reads only.
pub(in crate::commands) async fn plan(
    client: &ApiClient,
    request: &CopyRequest,
) -> Result<CopyPlan> {
    let source = artifact_id(&request.source)?;
    let (metadata, listed) = client
        .list_files(&source, request.version.as_deref())
        .await?;
    let mut items = Vec::new();
    let mut expected = Vec::new();
    for (from, to) in &request.paths {
        let file = listed
            .iter()
            .find(|file| &file.path == from)
            .ok_or_else(|| {
                Error::Validation(format!("The source version has no file named {from}."))
            })?;
        let refusal = if file.sha256.is_none() || file.size.is_none() {
            Some("the source's file list gives no hash or size to check the copy against")
        } else if from == "index.html" {
            Some("the service does not copy an artifact's entry document")
        } else if file.type_managed {
            Some("it belongs to the source artifact's type")
        } else if refused_type(&file.content_type) {
            Some(PAGES)
        } else {
            destination_refusal(from, to, &file.content_type)
        };
        if let Some(why) = refusal {
            return Err(Error::Validation(format!(
                "{from} cannot be copied: {why}."
            )));
        }
        items.push(CopyItem {
            path: to.clone(),
            from_slug: source.clone(),
            from_path: from.clone(),
            version: metadata.version.clone(),
        });
        expected.push(FileInfo {
            path: file.path.clone(),
            content_type: file.content_type.clone(),
            size: file.size,
            sha256: file.sha256.clone(),
            type_managed: false,
        });
    }
    Ok(CopyPlan {
        source,
        version: metadata.version,
        items,
        expected,
    })
}
