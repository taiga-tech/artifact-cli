use artifact_cli::config::{Project, CONFIG_NAME, STATE_NAME};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::{tempdir, TempDir};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";

fn fixture() -> (TempDir, PathBuf) {
    let base = tempdir().unwrap();
    let site = base.path().join("site");
    fs::create_dir(&site).unwrap();
    fs::create_dir(site.join(".git")).unwrap();
    for (name, text) in [
        ("index.html", "<p>original</p>"),
        ("style.css", "p{color:black}"),
        ("old.txt", "old"),
    ] {
        fs::write(site.join(name), text).unwrap();
    }
    (base, site)
}

fn config(site: &Path) {
    fs::write(
        site.join(CONFIG_NAME),
        format!("schema_version = 1\nartifact = \"{ID}\"\nsource = \".\"\n"),
    )
    .unwrap();
}

fn baseline(site: &Path) -> Vec<u8> {
    let hashes: BTreeMap<_, _> = ["index.html", "style.css", "old.txt"]
        .into_iter()
        .map(|name| {
            (
                name,
                format!("{:x}", Sha256::digest(fs::read(site.join(name)).unwrap())),
            )
        })
        .collect();
    let bytes = serde_json::to_vec(
        &json!({"schema_version":1,"artifact":ID,"source":".","base_version":"v1","sha256":hashes}),
    )
    .unwrap();
    fs::write(site.join(STATE_NAME), &bytes).unwrap();
    bytes
}

fn run(site: &Path, args: &[&str], status: i32) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_artifact"));
    command
        .current_dir(site)
        .args(["--json", "--claude-config-dir"])
        .arg(site.parent().unwrap().join("missing-credentials"))
        .args(args)
        // Never write the developer's own log.
        .env("ARTIFACT_CONFIG_DIR", site.parent().unwrap().join("config"))
        .env_remove("ARTIFACT_LOG");
    for name in [
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_SECURESTORAGE_CONFIG_DIR",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
    ] {
        command.env_remove(name);
    }
    for name in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        command.env(name, "http://127.0.0.1:9");
    }
    let output = command
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn status_and_diff_report_added_modified_deleted_without_changing_baseline() {
    let (_base, site) = fixture();
    config(&site);
    let saved = baseline(&site);
    fs::write(site.join("style.css"), "p{color:red}").unwrap();
    fs::write(site.join("new.js"), "console.log('new');").unwrap();
    fs::remove_file(site.join("old.txt")).unwrap();
    for command in ["status", "diff"] {
        let value = run(&site, &[command], 0);
        assert_eq!(value["base_version"], "v1");
        assert_eq!(value["remote_checked"], false);
        assert_eq!(
            value["changes"],
            json!({"changed":true,"added":["new.js"],"modified":["style.css"],"deleted":["old.txt"]})
        );
    }
    assert_eq!(fs::read(site.join(STATE_NAME)).unwrap(), saved);
}

#[test]
fn watch_once_with_unchanged_files_exits_without_credentials_or_remote_write() {
    let (_base, site) = fixture();
    config(&site);
    let saved = baseline(&site);
    let value = run(&site, &["watch", "--once"], 0);
    assert_eq!(value["artifact_id"], ID);
    assert_eq!(value["changed"], false);
    assert_eq!(value["remote_written"], false);
    assert_eq!(fs::read(site.join(STATE_NAME)).unwrap(), saved);
    assert!(!site.parent().unwrap().join("missing-credentials").exists());
}

#[test]
fn stale_state_source_or_artifact_is_rejected_before_push() {
    let (_base, site) = fixture();
    config(&site);
    let original: Value = serde_json::from_slice(&baseline(&site)).unwrap();
    for (field, changed) in [("artifact", OTHER), ("source", "other")] {
        let mut stale = original.clone();
        stale[field] = json!(changed);
        let bytes = serde_json::to_vec(&stale).unwrap();
        fs::write(site.join(STATE_NAME), &bytes).unwrap();
        for args in [vec!["status"], vec!["push", "--dry-run"]] {
            let value = run(&site, &args, 2);
            assert_eq!(value["error"]["code"], "configuration_error");
        }
        assert_eq!(fs::read(site.join(STATE_NAME)).unwrap(), bytes);
    }
}

#[test]
fn init_and_new_metadata_writes_preserve_existing_configuration() {
    let (_base, site) = fixture();
    run(&site, &["init", ID], 0);
    let saved = fs::read(site.join(CONFIG_NAME)).unwrap();
    assert_eq!(
        run(&site, &["init", OTHER], 2)["error"]["code"],
        "configuration_error"
    );
    let project = Project::required(&site).unwrap();
    assert!(project.save_new().is_err());
    assert_eq!(fs::read(site.join(CONFIG_NAME)).unwrap(), saved);
}

#[test]
fn init_preserves_an_orphaned_state_file() {
    let (_base, site) = fixture();
    let saved = baseline(&site);
    assert_eq!(
        run(&site, &["init", ID], 2)["error"]["code"],
        "configuration_error"
    );
    assert!(!site.join(CONFIG_NAME).exists());
    assert_eq!(fs::read(site.join(STATE_NAME)).unwrap(), saved);
}

#[test]
fn project_search_stops_at_a_git_boundary() {
    let (_base, site) = fixture();
    config(&site);
    let inner = site.join("nested");
    fs::create_dir(&inner).unwrap();
    assert_eq!(Project::required(&inner).unwrap().config.artifact, ID);
    fs::write(inner.join(".git"), "gitdir: elsewhere").unwrap();
    assert!(Project::find(&inner).unwrap().is_none());
}

#[test]
fn project_metadata_rejects_unknown_fields_and_escaping_sources() {
    let (_base, site) = fixture();
    config(&site);
    let original = fs::read_to_string(site.join(CONFIG_NAME)).unwrap();
    fs::write(
        site.join(CONFIG_NAME),
        format!("{original}access_token = 'fixture-never-accepted'\n"),
    )
    .unwrap();
    assert!(Project::find(&site).is_err());
    fs::write(
        site.join(CONFIG_NAME),
        original.replace("source = \".\"", "source = \"..\""),
    )
    .unwrap();
    assert!(Project::find(&site).is_err());
}

#[cfg(unix)]
#[test]
fn init_rejects_a_symbolic_link_source_without_creating_metadata() {
    use std::os::unix::fs::symlink;
    let (_base, site) = fixture();
    let source = site.join("public");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("index.html"), "<p>site</p>").unwrap();
    symlink(&source, site.join("alias")).unwrap();
    assert_eq!(
        run(&site, &["init", ID, "--source", "alias"], 2)["error"]["code"],
        "invalid_input"
    );
    assert!(!site.join(CONFIG_NAME).exists());
}

#[cfg(unix)]
#[test]
fn symlinked_configuration_and_state_are_not_read_or_overwritten() {
    use std::os::unix::fs::symlink;
    let (base, site) = fixture();
    config(&site);
    let saved_config = fs::read(site.join(CONFIG_NAME)).unwrap();
    let external_config = base.path().join("external.toml");
    fs::rename(site.join(CONFIG_NAME), &external_config).unwrap();
    symlink(&external_config, site.join(CONFIG_NAME)).unwrap();
    assert!(Project::find(&site).is_err());
    assert_eq!(fs::read(&external_config).unwrap(), saved_config);
    fs::remove_file(site.join(CONFIG_NAME)).unwrap();
    fs::rename(external_config, site.join(CONFIG_NAME)).unwrap();
    let saved_state = baseline(&site);
    let external_state = base.path().join("external.json");
    fs::rename(site.join(STATE_NAME), &external_state).unwrap();
    symlink(&external_state, site.join(STATE_NAME)).unwrap();
    let project = Project::required(&site).unwrap();
    assert!(project.state().is_err());
    let state = serde_json::from_slice(&saved_state).unwrap();
    assert!(project.save_state(&state).is_err());
    assert_eq!(fs::read(external_state).unwrap(), saved_state);
}
