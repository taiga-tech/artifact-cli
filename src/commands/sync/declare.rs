//! Runtime capabilities declared on publish.
//!
//! A deploy without `capabilities` keeps the stored declaration and `{}`
//! clears it, so nothing is sent unless the user passes a flag.
use crate::api::{validate_capability_name, validate_contract_version, ApiClient};
use crate::cli::DeclarationArgs;
use crate::error::{Error, Result};
use serde_json::{json, Map, Value};

const MAX_CONFIG_BYTES: usize = 64 * 1024;

pub(in crate::commands) struct Declaration {
    /// `Some(empty)` clears the declaration; `None` sends only a contract.
    capabilities: Option<Map<String, Value>>,
    contract: Option<String>,
}

impl Declaration {
    /// Validate the flags offline. `None` when no flag was given.
    pub(in crate::commands) fn parse(args: &DeclarationArgs) -> Result<Option<Self>> {
        if args.capabilities.is_empty() && !args.clear_capabilities && args.contract.is_none() {
            return Ok(None);
        }
        if let Some(version) = &args.contract {
            validate_contract_version(version)?;
        }
        let capabilities = if args.clear_capabilities {
            Some(Map::new())
        } else if args.capabilities.is_empty() {
            None
        } else {
            let mut map = Map::new();
            for spec in &args.capabilities {
                let (name, config) = match spec.split_once('=') {
                    Some((name, raw)) => {
                        let config: Value = serde_json::from_str(raw).map_err(|_| {
                            Error::Validation(format!("--capability {name}: invalid JSON"))
                        })?;
                        if !config.is_object() {
                            return Err(Error::Validation(format!(
                                "--capability {name}: the configuration must be a JSON object"
                            )));
                        }
                        (name.trim(), config)
                    }
                    None => (spec.trim(), json!({})),
                };
                validate_capability_name(name)?;
                if map.insert(name.to_owned(), config).is_some() {
                    return Err(Error::Validation(format!(
                        "--capability {name} is given more than once"
                    )));
                }
            }
            let size = serde_json::to_vec(&map)
                .map(|v| v.len())
                .unwrap_or(usize::MAX);
            if size > MAX_CONFIG_BYTES {
                return Err(Error::Validation(
                    "Capability configurations exceed 64 KiB".into(),
                ));
            }
            Some(map)
        };
        Ok(Some(Self {
            capabilities,
            contract: args.contract.clone(),
        }))
    }

    /// The flags as given, for comparing a resend with the attempt it resends.
    pub(in crate::commands) fn requested(&self) -> Value {
        json!({"capabilities": self.capabilities, "contract": self.contract})
    }

    /// What a dry run would declare; the contract is not checked offline.
    pub(in crate::commands) fn preview(&self) -> Value {
        json!({
            "capabilities": self.capabilities.as_ref().map(|map| map.keys().collect::<Vec<_>>()),
            "contract": self.contract,
            "contract_checked": false,
        })
    }

    /// Resolve the contract and check the names against it, then add the
    /// declaration to `body`. Returns a summary for the result.
    pub(in crate::commands) async fn apply(
        &self,
        client: &ApiClient,
        artifact: Option<&str>,
        body: &mut Value,
    ) -> Result<Value> {
        let mut version = self.contract.clone();
        if version.is_none() {
            if let Some(id) = artifact {
                // An artifact keeps its stored contract unless asked to change it.
                version = client
                    .access(id)
                    .await?
                    .get("contract")
                    .and_then(Value::as_str)
                    .filter(|v| *v != "0.0.0" && validate_contract_version(v).is_ok())
                    .map(str::to_owned);
            }
        }
        let roster = client
            .contract(version.as_deref().unwrap_or("latest"))
            .await?;
        let resolved = roster["version"].as_str().unwrap_or_default().to_owned();
        let known: Vec<&str> = roster["capabilities"]
            .as_array()
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if let Some(map) = &self.capabilities {
            let unknown: Vec<&String> = map
                .keys()
                .filter(|n| !known.contains(&n.as_str()))
                .collect();
            if !unknown.is_empty() {
                return Err(Error::Validation(format!(
                    "Contract {resolved} has no capability {}. It supports: {}",
                    unknown
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    known.join(", ")
                )));
            }
            body["capabilities"] = Value::Object(map.clone());
        }
        body["contract"] = json!(resolved);
        Ok(json!({
            "contract": resolved,
            "capabilities": self.capabilities.as_ref().map(|map| map.keys().collect::<Vec<_>>()),
        }))
    }
}
