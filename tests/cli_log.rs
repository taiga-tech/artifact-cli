//! The operation log as the binary writes it, without any network access.
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

const ID: &str = "11111111-1111-1111-1111-111111111111";

fn fixture() -> TempDir {
    let base = tempfile::tempdir().unwrap();
    fs::create_dir(base.path().join("site")).unwrap();
    fs::write(base.path().join("site/index.html"), "<!doctype html>").unwrap();
    base
}

/// `delete` fails on the missing dummy credentials before any request is made.
fn run(base: &Path, level: Option<&str>, args: &[&str]) -> Output {
    run_in(base, &base.join("site"), level, args)
}

fn run_in(base: &Path, current: &Path, level: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_artifact"));
    command
        .current_dir(current)
        .args(["--json", "--claude-config-dir"])
        .arg(base.join("missing-credentials"))
        .args(args)
        .env("XDG_CONFIG_HOME", base.join("config"))
        .env_remove("CLAUDE_SECURESTORAGE_CONFIG_DIR")
        .env_remove("ARTIFACT_LOG");
    if let Some(level) = level {
        command.env("ARTIFACT_LOG", level);
    }
    command.output().unwrap()
}

fn log(base: &Path) -> String {
    fs::read_dir(base.join("config/artifact-cli/logs"))
        .unwrap()
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect()
}

#[test]
fn a_failed_write_is_recorded_from_start_to_error() {
    let base = fixture();
    let url = format!("https://claude.ai/artifact/{ID}");
    let output = run(base.path(), None, &["delete", &url, "--yes"]);
    assert_eq!(output.status.code(), Some(3));
    let log = log(base.path());
    let events: Vec<_> = log
        .lines()
        .map(|line| {
            ["write_start", "write_end", "error"]
                .into_iter()
                .find(|event| line.contains(&format!("record: {event} ")))
        })
        .collect();
    assert_eq!(
        events,
        [Some("write_start"), Some("write_end"), Some("error")],
        "{log}"
    );
    assert!(log.contains(r#"cmd="delete""#), "{log}");
    assert!(log.contains(&format!("artifact_id=\"{ID}\"")), "{log}");
    assert!(log.contains(r#"code="authentication_required""#), "{log}");
    assert!(log.contains("exit=3"), "{log}");
}

#[test]
fn a_rejected_target_does_not_reach_the_log() {
    let base = fixture();
    let url = format!("https://claude.ai/artifact/{ID}?secret=query-value");
    let output = run(base.path(), None, &["delete", &url, "--yes"]);
    assert_eq!(output.status.code(), Some(2));
    let log = log(base.path());
    assert!(log.contains("record: error "), "{log}");
    assert!(!log.contains("query-value"), "{log}");
}

#[test]
fn a_push_from_a_source_directory_names_its_project_artifact() {
    let base = fixture();
    let config = format!("schema_version = 1\nartifact = \"{ID}\"\nsource = \".\"\n");
    fs::write(base.path().join("site/.artifact.toml"), config).unwrap();
    // Run from outside the project, so only --source can lead to it.
    let source = base.path().join("site");
    let output = run_in(
        base.path(),
        base.path(),
        None,
        &["push", "--source", source.to_str().unwrap()],
    );
    assert_ne!(output.status.code(), Some(0));
    let log = log(base.path());
    let start = log.lines().find(|l| l.contains("write_start")).unwrap();
    assert!(start.contains(&format!("artifact_id=\"{ID}\"")), "{log}");
}

#[test]
fn error_messages_that_echo_input_are_not_recorded() {
    let base = fixture();
    let input = "https://example.test/?token=secret-value";
    let output = run(base.path(), None, &["contract", "--defs", input]);
    assert_eq!(output.status.code(), Some(2));
    // The user still sees the message; only the log leaves it out.
    assert!(String::from_utf8_lossy(&output.stdout).contains("secret-value"));
    let log = log(base.path());
    assert!(log.contains("record: error "), "{log}");
    assert!(!log.contains("secret-value"), "{log}");
}

#[test]
fn dry_runs_and_off_create_nothing() {
    let base = fixture();
    let dry = run(base.path(), None, &["create", "--dry-run"]);
    assert_eq!(dry.status.code(), Some(0));
    // A failing dry run must not leave a log either.
    let failing = run(base.path(), None, &["create", "missing", "--dry-run"]);
    assert_ne!(failing.status.code(), Some(0));
    for level in ["off", "OFF"] {
        let off = run(base.path(), Some(level), &["delete", ID, "--yes"]);
        assert_eq!(off.status.code(), Some(3));
    }
    assert!(!base.path().join("config").exists());
}

#[test]
fn an_unopenable_log_warns_once_and_keeps_the_result() {
    let base = fixture();
    fs::write(base.path().join("config"), "not a directory").unwrap();
    let output = run(base.path(), None, &["delete", ID, "--yes"]);
    assert_eq!(output.status.code(), Some(3));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        stderr.matches("cannot write the log").count(),
        1,
        "{stderr}"
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1);
    assert!(stdout.contains("authentication_required"));
}
