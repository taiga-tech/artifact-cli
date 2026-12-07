//! Computing a sharing member change from the current settings.
//!
//! Sharing is read-modify-write: the caller reads `/perm`, computes the new
//! lists here, and sends them with `If-Match` so a change made in between is
//! refused rather than overwritten. People are named by account UUID.
use crate::error::{Error, Result};
use serde_json::{json, Map, Value};
use uuid::Uuid;

/// What an added person may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    View,
    Comment,
}

/// People to add or remove, by account UUID.
#[derive(Debug, Clone)]
pub struct MemberChange {
    pub add: Vec<String>,
    pub remove: Vec<String>,
    pub access: Access,
}

impl MemberChange {
    /// Normalize and validate the account IDs.
    pub fn new(add: &[String], remove: &[String], access: Access) -> Result<Self> {
        if add.is_empty() && remove.is_empty() {
            return Err(Error::Validation("Provide --add or --remove".into()));
        }
        let parse = |ids: &[String]| -> Result<Vec<String>> {
            let mut out: Vec<String> = Vec::new();
            for id in ids {
                let id = Uuid::parse_str(id.trim())
                    .map(|id| id.hyphenated().to_string())
                    .map_err(|_| Error::Validation("Account IDs must be UUIDs".into()))?;
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            Ok(out)
        };
        let add = parse(add)?;
        let remove = parse(remove)?;
        if add.iter().any(|id| remove.contains(id)) {
            return Err(Error::Validation(
                "An account cannot be both added and removed".into(),
            ));
        }
        Ok(Self {
            add,
            remove,
            access,
        })
    }
}

/// The PATCH body for `change`, or `None` when nothing would change.
pub(in crate::api) fn patch_body(current: &Value, change: &MemberChange) -> Result<Option<Value>> {
    let mode = current
        .pointer("/read/mode")
        .and_then(Value::as_str)
        .filter(|mode| !mode.is_empty())
        .unwrap_or("owner");
    if mode == "public" {
        return Err(Error::Validation(
            "The artifact is public; anyone with the link can open it. Narrow it with --mode first"
                .into(),
        ));
    }
    let users = if matches!(mode, "users" | "org") {
        ids(current.pointer("/read/users"))?
    } else {
        Vec::new()
    };
    let viewers = ids(current.get("viewers"))?;
    let commenters = ids(current.get("commenters"))?;
    let owner = current
        .get("owner_account")
        .and_then(Value::as_str)
        .map(str::to_ascii_lowercase);
    let add: Vec<&String> = change
        .add
        .iter()
        .filter(|id| owner.as_deref() != Some(id.as_str()))
        .collect();
    let removed = |id: &String| change.remove.contains(id);
    let enabled = |key: &str| current.get(key).and_then(Value::as_bool) == Some(true);

    let new_users = merge(&users, &add, removed);
    let (new_viewers, new_commenters) = match change.access {
        Access::View => {
            if !add.is_empty() && !enabled("viewersEnabled") {
                return Err(Error::Validation(
                    "View-only sharing is not available for this artifact".into(),
                ));
            }
            let commenters = commenters
                .iter()
                .filter(|id| !add.contains(id) && !removed(id))
                .cloned()
                .collect();
            (merge(&viewers, &add, removed), commenters)
        }
        Access::Comment => {
            let viewers = viewers
                .iter()
                .filter(|id| !add.contains(id) && !removed(id))
                .cloned()
                .collect();
            let commenters = if enabled("commentersEnabled") {
                merge(&commenters, &add, removed)
            } else {
                commenters
                    .iter()
                    .filter(|id| !removed(id))
                    .cloned()
                    .collect()
            };
            (viewers, commenters)
        }
    };
    let new_mode = if mode == "org" {
        "org"
    } else if new_users.is_empty() {
        "owner"
    } else {
        "users"
    };
    let mut body = Map::new();
    body.insert("read".into(), json!({"mode": new_mode, "users": new_users}));
    if new_viewers != viewers {
        body.insert("viewers".into(), json!(new_viewers));
    }
    if new_commenters != commenters {
        body.insert("commenters".into(), json!(new_commenters));
    }
    if new_users == users && new_mode == mode && body.len() == 1 {
        return Ok(None);
    }
    Ok(Some(Value::Object(body)))
}

/// True when the settings reflect `change`: every added person can open the
/// artifact and no removed person appears in any list.
pub(in crate::api) fn applied(current: &Value, change: &MemberChange) -> Result<bool> {
    let users = ids(current.pointer("/read/users"))?;
    let lists = [
        users.clone(),
        ids(current.get("viewers"))?,
        ids(current.get("commenters"))?,
    ];
    let owner = current.get("owner_account").and_then(Value::as_str);
    let added = change
        .add
        .iter()
        .all(|id| users.contains(id) || owner == Some(id.as_str()));
    let removed = change
        .remove
        .iter()
        .all(|id| lists.iter().all(|list| !list.contains(id)));
    Ok(added && removed)
}

/// An account list from the settings, lowercased. Absent or null is empty.
pub(in crate::api) fn ids(value: Option<&Value>) -> Result<Vec<String>> {
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_ascii_lowercase)
                    .ok_or_else(|| Error::Protocol("Invalid sharing account list".into()))
            })
            .collect(),
        _ => Err(Error::Protocol("Invalid sharing account list".into())),
    }
}

fn merge(base: &[String], add: &[&String], removed: impl Fn(&String) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in base.iter().chain(add.iter().copied()) {
        if !removed(id) && !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}
