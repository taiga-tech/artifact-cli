mod artifact_type;
mod assets;
mod comments;
mod db;
mod doctor;
mod file;
mod label;
mod local;
mod manage;
mod record;
mod stage;
mod sync;
mod update;

use crate::api::ApiClient;
use crate::auth::Credential;
use crate::cli::{Cli, Command};
use crate::config::Project;
use crate::error::Result;
use crate::id::artifact_id;
use serde_json::Value;
use std::path::PathBuf;

pub use record::failure as record_failure;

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
    let write = cli.command.remote_write();
    if let Some(write) = &write {
        record::start(write);
    }
    let write = write.is_some();
    let result = dispatch(cli).await;
    if write {
        record::write_end(&result);
    }
    result
}

async fn dispatch(cli: Cli) -> Result<Value> {
    let context = Context {
        config_dir: cli.claude_config_dir,
        #[cfg(test)]
        test_base: None,
    };
    match cli.command {
        Command::Doctor { online } => doctor::doctor(&context, online).await,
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
        Command::Types { query, action } => artifact_type::run(&context, query, action).await,
        Command::Contract {
            version,
            prompt,
            defs,
        } => artifact_type::contract(&context, &version, prompt, defs).await,
        Command::Create {
            artifact_type: Some(type_input),
            output: Some(output),
            title,
            dry_run,
            ..
        } => artifact_type::create::create(&context, &type_input, title, &output, dry_run).await,
        Command::Create {
            source,
            title,
            label,
            dry_run,
            declaration,
            ..
        } => {
            let declaration = sync::declare::Declaration::parse(&declaration)?;
            sync::publish::create(&context, &source, title, label, dry_run, declaration).await
        }
        Command::Pull {
            target,
            output,
            version,
        } => sync::pull::pull(&context, &target, &output, version.as_deref()).await,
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
            let declaration = sync::declare::Declaration::parse(&declaration)?;
            sync::publish::push(
                &context,
                sync::publish::PushOptions {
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
        Command::File { action } => file::run(&context, action).await,
        Command::Status => local::status(),
        Command::Diff { remote } => sync::diff(&context, remote).await,
        Command::History { target: input } => {
            let id = target(input.as_deref())?;
            context.client()?.versions(&id).await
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
        Command::Db { action } => db::run(&context, action).await,
        Command::Assets { action } => assets::run(&context, action).await,
        Command::Comments { action } => comments::run(&context, action).await,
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
        } => manage::delete(&context, &input).await,
        Command::Watch {
            interval_ms,
            debounce_ms,
            once,
        } => sync::watch::watch(&context, interval_ms, debounce_ms, once, cli.json).await,
        Command::Update {
            tag,
            prerelease,
            dry_run,
        } => update::update(tag.as_deref(), prerelease, dry_run, cli.json),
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
