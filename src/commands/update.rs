//! `update` hands over to `artifact-cli-update`, the updater that the shell and
//! PowerShell installers put beside `artifact`. This command sends no request.

use crate::error::{Error, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const UPDATER: &str = "artifact-cli-update";

const NO_UPDATER: &str = "artifact-cli-update is not beside this artifact executable. The shell and PowerShell installers of releases after 0.1.0 install it. Otherwise update with the tool that installed artifact: brew upgrade artifact-cli, npm update -g @taiga-tech/artifact-cli, or mise upgrade github:taiga-tech/artifact-cli.";

pub(super) fn update(
    tag: Option<&str>,
    prerelease: bool,
    dry_run: bool,
    json_output: bool,
) -> Result<Value> {
    let args = updater_args(tag, prerelease)?;
    let exe = std::env::current_exe().and_then(|path| path.canonicalize())?;
    let updater = updater_beside(&exe).ok_or_else(|| Error::Validation(NO_UPDATER.into()))?;
    if dry_run {
        return Ok(json!({
            "updater": updater,
            "args": args,
            "ran": false,
            "message": "No updater was run. Run artifact update without --dry-run to update.",
        }));
    }
    if json_output {
        return Err(Error::Validation(
            "artifact update hands the terminal to artifact-cli-update and prints no JSON. Run it without --json, or use --dry-run --json.".into(),
        ));
    }
    tracing::info!("updater started");
    hand_over(&updater, &args)
}

/// The updater's own options: a release tag, or prereleases for "latest".
fn updater_args(tag: Option<&str>, prerelease: bool) -> Result<Vec<String>> {
    match tag {
        Some(tag) if !is_release_tag(tag) => Err(Error::Validation(
            "--tag must be a release tag such as v0.1.0 or v0.1.1-rc.1".into(),
        )),
        Some(tag) => Ok(vec!["--tag".into(), tag.into()]),
        None if prerelease => Ok(vec!["--prerelease".into()]),
        None => Ok(Vec::new()),
    }
}

/// `v` and a semantic version; the prerelease part allows ASCII letters, digits, `.` and `-`.
fn is_release_tag(tag: &str) -> bool {
    let Some(version) = tag.strip_prefix('v') else {
        return false;
    };
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && pre.is_none_or(|pre| {
            !pre.is_empty()
                && pre
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        })
}

/// The updater in the same directory as `exe`; never one found on PATH.
fn updater_beside(exe: &Path) -> Option<PathBuf> {
    let updater = exe
        .parent()?
        .join(format!("{UPDATER}{}", std::env::consts::EXE_SUFFIX));
    updater
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
        .then_some(updater)
}

/// Replace this process with the updater, so its output and exit code are the command's.
#[cfg(unix)]
fn hand_over(updater: &Path, args: &[String]) -> Result<Value> {
    use std::os::unix::process::CommandExt;
    Err(Command::new(updater).args(args).exec().into())
}

/// Windows cannot replace a running executable, so `artifact` starts the
/// updater and exits before the updater installs the new `artifact.exe`.
#[cfg(windows)]
fn hand_over(updater: &Path, args: &[String]) -> Result<Value> {
    Command::new(updater).args(args).spawn()?;
    Ok(json!({
        "updater": updater,
        "args": args,
        "ran": true,
        "message": "artifact-cli-update is running in this console. Wait for it to finish, then run artifact --version.",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updater_name() -> String {
        format!("{UPDATER}{}", std::env::consts::EXE_SUFFIX)
    }

    #[test]
    fn only_release_tags_are_passed_to_the_updater() {
        for tag in ["v0.1.0", "v0.1.1-rc.1", "v10.20.30-beta-2"] {
            assert_eq!(
                updater_args(Some(tag), false).unwrap(),
                ["--tag", tag],
                "{tag}"
            );
        }
        for tag in [
            "0.1.0",
            "v0.1",
            "v0.1.0.1",
            "v0.1.0-",
            "v0.1.x",
            "v0.1.0 --x",
            "--tag",
        ] {
            assert!(updater_args(Some(tag), false).is_err(), "{tag}");
        }
        assert_eq!(updater_args(None, true).unwrap(), ["--prerelease"]);
        assert!(updater_args(None, false).unwrap().is_empty());
    }

    #[test]
    fn the_updater_beside_the_executable_is_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(updater_name()), "").unwrap();
        let found = updater_beside(&dir.path().join("artifact")).unwrap();
        assert_eq!(found, dir.path().join(updater_name()));
    }

    #[test]
    fn a_missing_updater_or_a_directory_in_its_place_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        assert!(updater_beside(&dir.path().join("artifact")).is_none());
        std::fs::create_dir(dir.path().join(updater_name())).unwrap();
        assert!(updater_beside(&dir.path().join("artifact")).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_in_place_of_the_updater_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("elsewhere"), "").unwrap();
        std::os::unix::fs::symlink(
            dir.path().join("elsewhere"),
            dir.path().join(updater_name()),
        )
        .unwrap();
        assert!(updater_beside(&dir.path().join("artifact")).is_none());
    }
}
