use super::Config;
use crate::api::validate_version;
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub schema_version: u32,
    pub artifact: String,
    pub source: String,
    pub base_version: String,
    pub sha256: BTreeMap<String, String>,
    /// Paths owned by the artifact's type. Pushes leave them out of the upload.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub type_files: BTreeSet<String>,
}

impl State {
    pub fn new(config: &Config, base_version: String, sha256: BTreeMap<String, String>) -> Self {
        Self {
            schema_version: 1,
            artifact: config.artifact.clone(),
            source: config.source.clone(),
            base_version,
            sha256,
            type_files: BTreeSet::new(),
        }
    }

    pub fn with_type_files(mut self, type_files: BTreeSet<String>) -> Self {
        self.type_files = type_files;
        self
    }

    pub fn validate(&self, config: &Config) -> Result<()> {
        if self.schema_version != 1
            || self.artifact != config.artifact
            || self.source != config.source
        {
            return Err(Error::Config(
                "Synchronization state belongs to a different artifact or source".into(),
            ));
        }
        validate_version(&self.base_version)?;
        crate::files::validate_set(self.sha256.keys().map(String::as_str))?;
        if !self
            .type_files
            .is_subset(&self.sha256.keys().cloned().collect())
        {
            return Err(Error::Config(
                "Synchronization state lists a type file without a checksum".into(),
            ));
        }
        if self
            .sha256
            .values()
            .any(|v| v.len() != 64 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(Error::Config(
                "Invalid SHA-256 in synchronization state".into(),
            ));
        }
        Ok(())
    }
}

pub fn compare_hashes(
    local: &BTreeMap<String, String>,
    baseline: &BTreeMap<String, String>,
) -> Value {
    let added: Vec<_> = local
        .keys()
        .filter(|p| !baseline.contains_key(*p))
        .collect();
    let modified: Vec<_> = local
        .iter()
        .filter(|(p, hash)| baseline.get(*p).is_some_and(|old| old != *hash))
        .map(|(p, _)| p)
        .collect();
    let deleted: Vec<_> = baseline
        .keys()
        .filter(|p| !local.contains_key(*p))
        .collect();
    json!({"changed": !(added.is_empty() && modified.is_empty() && deleted.is_empty()), "added": added, "modified": modified, "deleted": deleted})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_add_change_and_delete() {
        let before = BTreeMap::from([("a".into(), "old".into()), ("gone".into(), "old".into())]);
        let after = BTreeMap::from([("a".into(), "new".into()), ("new".into(), "new".into())]);
        assert_eq!(
            compare_hashes(&after, &before),
            json!({"changed":true,"added":["new"],"modified":["a"],"deleted":["gone"]})
        );
    }
}
