use crate::api::ApiClient;
use crate::auth::Credential;
use crate::commands::Context;
use crate::error::Result;
use serde_json::{json, Value};

pub(super) async fn doctor(context: &Context, online: bool) -> Result<Value> {
    let credential = Credential::load(context.config_dir.as_deref())?;
    let mut result = credential.summary();
    result["cli_version"] = json!(env!("CARGO_PKG_VERSION"));
    result["api_access_checked"] = json!(online);
    if online {
        ApiClient::new(credential.authorization_header()?)?
            .list(1)
            .await?;
        result["server_verified"] = json!(true);
        result["message"] =
            json!("The Artifact API accepted the existing Claude Code access token.");
    } else {
        result["message"] = json!("Local credentials are available. Server access has not been checked; use --online to check it.");
    }
    Ok(result)
}
