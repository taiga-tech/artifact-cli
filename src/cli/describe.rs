//! What a parsed command is, for the operation log.
use super::{AssetAction, Command, CommentAction, DbAction, FileAction};
use std::path::Path;

/// A command that changes something on the service.
#[derive(Debug, PartialEq, Eq)]
pub enum RemoteWrite<'a> {
    /// No existing artifact is known before the command runs.
    New,
    /// Changes this artifact; `None` means the current project's.
    Existing(Option<&'a str>),
    /// Changes the artifact of the project that holds this source.
    Source(&'a Path),
}

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Doctor { .. } => "doctor",
            Self::List { .. } => "list",
            Self::Info { .. } => "info",
            Self::Init { .. } => "init",
            Self::Types { .. } => "types",
            Self::Contract { .. } => "contract",
            Self::Create { .. } => "create",
            Self::Pull { .. } => "pull",
            Self::Push { .. } => "push",
            Self::Status => "status",
            Self::File { .. } => "file",
            Self::Diff { .. } => "diff",
            Self::History { .. } => "history",
            Self::Share { .. } => "share",
            Self::Comments { .. } => "comments",
            Self::Profiles { .. } => "profiles",
            Self::Db { .. } => "db",
            Self::Assets { .. } => "assets",
            Self::Rename { .. } => "rename",
            Self::Pin { .. } => "pin",
            Self::Unpin { .. } => "unpin",
            Self::Rollback { .. } => "rollback",
            Self::Open { .. } => "open",
            Self::Delete { .. } => "delete",
            Self::Watch { .. } => "watch",
            Self::Update { .. } => "update",
        }
    }

    pub fn is_dry_run(&self) -> bool {
        match self {
            Self::Create { dry_run, .. }
            | Self::Push { dry_run, .. }
            | Self::Rollback { dry_run, .. }
            | Self::Update { dry_run, .. } => *dry_run,
            Self::File { action } => matches!(
                action,
                FileAction::Replace { dry_run: true, .. } | FileAction::Patch { dry_run: true, .. }
            ),
            _ => false,
        }
    }

    /// `watch` is not listed: it records each publish itself.
    pub fn remote_write(&self) -> Option<RemoteWrite<'_>> {
        use RemoteWrite::{Existing, New, Source};
        if self.is_dry_run() {
            return None;
        }
        let write = match self {
            Self::Create { .. } => New,
            // With only --source, the project is found from there, not from here.
            Self::Push {
                artifact: None,
                source: Some(source),
                ..
            } => Source(source),
            Self::Push { artifact, .. } => Existing(artifact.as_deref()),
            Self::Rollback { target, .. } => Existing(target.as_deref()),
            Self::Share {
                target,
                mode,
                add,
                remove,
                ..
            } if mode.is_some() || !add.is_empty() || !remove.is_empty() => {
                Existing(target.as_deref())
            }
            Self::Rename { target, .. }
            | Self::Pin { target }
            | Self::Unpin { target }
            | Self::Delete { target, .. } => Existing(Some(target)),
            Self::File {
                action: FileAction::Replace { target, .. } | FileAction::Patch { target, .. },
            } => Existing(Some(target)),
            Self::Assets {
                action:
                    AssetAction::Upload { target, .. }
                    | AssetAction::Delete { target, .. }
                    | AssetAction::Copy { target, .. },
            } => Existing(Some(target)),
            Self::Comments {
                action: CommentAction::Reply { target, .. } | CommentAction::Resolve { target, .. },
            } => Existing(Some(target)),
            Self::Db {
                action:
                    DbAction::Set { scope, .. }
                    | DbAction::Update { scope, .. }
                    | DbAction::Delete { scope, .. }
                    | DbAction::Edit { scope, .. }
                    | DbAction::Batch { scope, .. },
            } => Existing(Some(&scope.target)),
            _ => return None,
        };
        Some(write)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Cli;
    use clap::Parser;

    fn parse(line: &str) -> Command {
        Cli::try_parse_from(line.split_whitespace())
            .unwrap()
            .command
    }

    #[test]
    fn reads_and_dry_runs_are_not_remote_writes() {
        for line in [
            "artifact list",
            "artifact share abc",
            "artifact db get abc c d",
            "artifact pull abc --output out",
            "artifact push --dry-run",
            "artifact create --dry-run",
            "artifact file replace abc f --old a --new b --dry-run",
        ] {
            assert_eq!(parse(line).remote_write(), None, "{line}");
        }
    }

    #[test]
    fn writes_name_their_artifact_when_it_is_given() {
        assert_eq!(
            parse("artifact delete abc --yes").remote_write(),
            Some(RemoteWrite::Existing(Some("abc")))
        );
        assert_eq!(
            parse("artifact push").remote_write(),
            Some(RemoteWrite::Existing(None))
        );
        assert_eq!(
            parse("artifact create").remote_write(),
            Some(RemoteWrite::New)
        );
        assert_eq!(
            parse("artifact share abc --mode org --yes").remote_write(),
            Some(RemoteWrite::Existing(Some("abc")))
        );
    }
}
