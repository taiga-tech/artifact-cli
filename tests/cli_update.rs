//! `artifact update` runs the updater beside the executable, and only that one.
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn run(exe: &Path, args: &[&str]) -> Output {
    Command::new(exe)
        .args(args)
        // Never write the developer's own log.
        .env("XDG_CONFIG_HOME", exe.parent().unwrap().join("config"))
        .env_remove("ARTIFACT_LOG")
        .output()
        .unwrap()
}

/// A copy of the built executable in its own directory.
fn installed() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempdir().unwrap();
    let exe = dir
        .path()
        .join(format!("artifact{}", std::env::consts::EXE_SUFFIX));
    fs::copy(env!("CARGO_BIN_EXE_artifact"), &exe).unwrap();
    (dir, exe)
}

fn json(output: &Output, status: i32) -> Value {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn without_an_updater_beside_it_update_names_the_package_managers() {
    let (_dir, exe) = installed();
    let value = json(&run(&exe, &["--json", "update", "--dry-run"]), 2);
    assert_eq!(value["error"]["code"], "invalid_input");
    let message = value["error"]["message"].as_str().unwrap();
    assert!(message.contains("brew upgrade artifact-cli"), "{message}");
    assert!(message.contains("npm update -g"), "{message}");
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn with_updater(exe: &Path, exit: i32) {
        let updater = exe.parent().unwrap().join("artifact-cli-update");
        fs::write(
            &updater,
            format!("#!/bin/sh\necho fixture-updater-ran \"$@\"\nexit {exit}\n"),
        )
        .unwrap();
        fs::set_permissions(&updater, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn update_hands_over_to_the_updater_and_keeps_its_exit_code() {
        let (_dir, exe) = installed();
        with_updater(&exe, 7);
        let output = run(&exe, &["update"]);
        assert_eq!(output.status.code(), Some(7), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "fixture-updater-ran\n"
        );
    }

    #[test]
    fn a_tag_is_passed_to_the_updater() {
        let (_dir, exe) = installed();
        with_updater(&exe, 0);
        let output = run(&exe, &["update", "--tag", "v0.1.0"]);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "fixture-updater-ran --tag v0.1.0\n"
        );
    }

    #[test]
    fn a_dry_run_names_the_updater_without_running_it_or_writing_a_log() {
        let (dir, exe) = installed();
        with_updater(&exe, 0);
        let value = json(&run(&exe, &["--json", "update", "--dry-run"]), 0);
        assert_eq!(value["ran"], false);
        let updater = Path::new(value["updater"].as_str().unwrap());
        assert_eq!(updater.file_name().unwrap(), "artifact-cli-update");
        assert!(!dir.path().join("config").exists());
    }

    #[test]
    fn json_output_is_refused_before_the_updater_runs() {
        let (_dir, exe) = installed();
        with_updater(&exe, 0);
        let output = run(&exe, &["--json", "update"]);
        let value = json(&output, 2);
        assert_eq!(value["error"]["code"], "invalid_input");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("fixture-updater-ran"));
    }
}
