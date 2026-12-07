mod assets_cmd;
mod comments_cmd;
mod create_type;
mod db_cmd;
mod db_input;
mod db_read;
mod declare;
mod file_cmd;
mod file_copy;
mod file_patch;
mod label;
mod local;
mod manage;
mod patch_payload;
mod payload;
mod publish;
mod read;
mod stage;
mod sync;
#[cfg(test)]
mod tests_assets_cmd;
#[cfg(test)]
mod tests_comments_cmd;
#[cfg(test)]
mod tests_create_type;
#[cfg(test)]
mod tests_db_cmd;
#[cfg(test)]
mod tests_db_idem;
#[cfg(test)]
mod tests_declare;
#[cfg(test)]
mod tests_file_cmd;
#[cfg(test)]
mod tests_file_copy;
#[cfg(test)]
mod tests_file_replace;
#[cfg(test)]
mod tests_file_split;
#[cfg(test)]
mod tests_remote;
#[cfg(test)]
mod tests_remote_failure;
#[cfg(test)]
mod tests_resend;
#[cfg(test)]
mod tests_staged;
#[cfg(test)]
mod tests_staged_create;
#[cfg(test)]
mod tests_typed;
#[cfg(test)]
mod tests_typed_pull;
mod typed;
mod types_cmd;
mod watch;

use crate::api::ApiClient;
use crate::auth::Credential;
use crate::cli::{Cli, Command};
use crate::config::Project;
use crate::error::Result;
use crate::id::artifact_id;
use serde_json::Value;
use std::path::PathBuf;

pub(super) struct Context {
    config_dir: Option<PathBuf>,
    #[cfg(test)]
    test_base: Option<String>,
}

impl Context {
    fn client(&self) -> Result<ApiClient> {
        #[cfg(test)]
        if let Some(base) = &self.test_base {
            return Ok(ApiClient::mock(base));
        }
        let credential = Credential::load(self.config_dir.as_deref())?;
        ApiClient::new(credential.authorization_header()?)
    }
}

pub async fn run(cli: Cli) -> Result<Value> {
    let context = Context {
        config_dir: cli.claude_config_dir,
        #[cfg(test)]
        test_base: None,
    };
    match cli.command {
        Command::Doctor { online } => read::doctor(&context, online).await,
        Command::List {
            limit,
            scope,
            pinned,
            page_token,
        } => manage::list(&context, limit, &scope, pinned, page_token).await,
        Command::Info { target: input } => manage::info(&context, input.as_deref()).await,
        Command::Init {
            target,
            source,
            title,
        } => local::init(&target, &source, title),
        Command::Types { query, action } => types_cmd::run(&context, query, action).await,
        Command::Contract {
            version,
            prompt,
            defs,
        } => types_cmd::contract(&context, &version, prompt, defs).await,
        Command::Create {
            artifact_type: Some(type_input),
            output: Some(output),
            title,
            dry_run,
            ..
        } => create_type::create(&context, &type_input, title, &output, dry_run).await,
        Command::Create {
            source,
            title,
            label,
            dry_run,
            declaration,
            ..
        } => {
            let declaration = declare::Declaration::parse(&declaration)?;
            publish::create(&context, &source, title, label, dry_run, declaration).await
        }
        Command::Pull {
            target,
            output,
            version,
        } => read::pull(&context, &target, &output, version.as_deref()).await,
        Command::Push {
            artifact,
            source,
            title,
            label,
            base_version,
            dry_run,
            resend_attempt,
            declaration,
        } => {
            let declaration = declare::Declaration::parse(&declaration)?;
            publish::push(
                &context,
                publish::PushOptions {
                    artifact,
                    source,
                    title,
                    label,
                    base_version,
                    dry_run,
                    resend_attempt,
                    declaration,
                },
            )
            .await
        }
        Command::File { action } => file_cmd::run(&context, action).await,
        Command::Status => local::status(),
        Command::Diff { remote } => sync::diff(&context, remote).await,
        Command::History { target: input } => {
            context.client()?.versions(&target(input.as_deref())?).await
        }
        Command::Share {
            target: input,
            mode,
            add,
            remove,
            access,
            yes: _,
        } => {
            let options = manage::ShareOptions {
                mode,
                add,
                remove,
                access,
            };
            manage::share(&context, input.as_deref(), options).await
        }
        Command::Db { action } => db_cmd::run(&context, action).await,
        Command::Assets { action } => assets_cmd::run(&context, action).await,
        Command::Comments { action } => comments_cmd::run(&context, action).await,
        Command::Profiles { target: input, ids } => {
            let id = target(Some(&input))?;
            context.client()?.profiles(&id, &ids).await
        }
        Command::Rename { target, title } => manage::rename(&context, &target, &title).await,
        Command::Pin { target } => manage::pin(&context, &target, true).await,
        Command::Unpin { target } => manage::pin(&context, &target, false).await,
        Command::Rollback {
            target: input,
            to_version,
            base_version,
            label,
            dry_run,
        } => {
            sync::rollback(
                &context,
                input.as_deref(),
                &to_version,
                base_version.as_deref(),
                label,
                dry_run,
            )
            .await
        }
        Command::Open {
            target: input,
            print,
        } => local::open(&target(input.as_deref())?, print || cli.json),
        Command::Delete {
            target: input,
            yes: _,
        } => read::delete(&context, &input).await,
        Command::Watch {
            interval_ms,
            debounce_ms,
            once,
        } => watch::watch(&context, interval_ms, debounce_ms, once, cli.json).await,
    }
}

pub(super) fn target(input: Option<&str>) -> Result<String> {
    if let Some(input) = input {
        artifact_id(input)
    } else {
        artifact_id(
            &Project::required(&std::env::current_dir()?)?
                .config
                .artifact,
        )
    }
}
