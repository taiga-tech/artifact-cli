use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};
use tempfile::{tempdir, TempDir};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const ACCESS: &str = "fixture-access-do-not-print";
const REFRESH: &str = "fixture-refresh-do-not-print";

fn fixture() -> (TempDir, PathBuf, PathBuf) {
    let base = tempdir().unwrap();
    let site = base.path().join("site");
    fs::create_dir(&site).unwrap();
    fs::create_dir(site.join(".git")).unwrap();
    fs::write(site.join("index.html"), "<!doctype html><p>fixture</p>").unwrap();
    fs::write(site.join("style.css"), "p { color: navy; }").unwrap();
    let credentials = base.path().join("fixture-claude");
    (base, site, credentials)
}

fn run(site: &Path, credentials: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_artifact"));
    command
        .current_dir(site)
        .args(["--json", "--claude-config-dir"])
        .arg(credentials)
        .args(args)
        // Never write the developer's own log.
        .env("XDG_CONFIG_HOME", site.parent().unwrap().join("config"))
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
    command
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .output()
        .unwrap()
}

fn result(output: &Output, status: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(status),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("one JSON object on stdout")
}

fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, path: &Path, output: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if path.is_dir() {
                output.insert(relative, Vec::new());
                visit(root, &path, output);
            } else {
                output.insert(relative, fs::read(path).unwrap());
            }
        }
    }
    let mut output = BTreeMap::new();
    visit(root, root, &mut output);
    output
}

fn write_credentials(directory: &Path, expires_at: u64) -> Vec<u8> {
    fs::create_dir(directory).unwrap();
    let path = directory.join(".credentials.json");
    let bytes = serde_json::to_vec(&json!({"claudeAiOauth": {"accessToken": ACCESS, "refreshToken": REFRESH, "expiresAt": expires_at}})).unwrap();
    fs::write(&path, &bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    bytes
}

fn assert_no_credentials(output: &Output) {
    for bytes in [&output.stdout, &output.stderr] {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(ACCESS));
        assert!(!text.contains(REFRESH));
    }
}

#[test]
fn create_and_push_dry_runs_need_no_credentials_and_write_nothing() {
    let (_base, site, credentials) = fixture();
    let before = tree(&site);
    let created = result(
        &run(
            &site,
            &credentials,
            &["create", ".", "--title", "Fixture", "--dry-run"],
        ),
        0,
    );
    assert_eq!(created["operation"], "create");
    assert_eq!(created["files"], 2);
    assert_eq!(created["remote_written"], false);
    assert_eq!(created["paths"], json!(["index.html", "style.css"]));
    assert_eq!(tree(&site), before);
    let pushed = result(
        &run(
            &site,
            &credentials,
            &[
                "push",
                "--artifact",
                ID,
                "--source",
                ".",
                "--base-version",
                "v1",
                "--dry-run",
            ],
        ),
        0,
    );
    assert_eq!(pushed["operation"], "push");
    assert_eq!(pushed["base_version"], "v1");
    assert_eq!(pushed["requires_base_version"], false);
    assert_eq!(pushed["remote_written"], false);
    assert_eq!(tree(&site), before);
    assert!(!credentials.exists());
}

#[test]
fn initialization_and_url_printing_are_offline_but_info_requires_credentials() {
    let (_base, site, credentials) = fixture();
    let initialized = result(&run(&site, &credentials, &["init", ID]), 0);
    assert_eq!(initialized["artifact_id"], ID);
    assert_eq!(initialized["configuration_saved"], true);
    let opened = result(&run(&site, &credentials, &["open", "--print"]), 0);
    assert_eq!(
        opened["artifact_url"],
        format!("https://claude.ai/artifact/{ID}")
    );
    assert_eq!(opened["browser_opened"], false);
    let info = result(&run(&site, &credentials, &["info"]), 3);
    assert_eq!(info["error"]["code"], "authentication_required");
    let status = result(&run(&site, &credentials, &["status"]), 0);
    assert!(status["base_version"].is_null());
    assert_eq!(status["remote_checked"], false);
    assert!(!site.join(".artifact-state.json").exists());
}

#[test]
fn offline_doctor_inspects_a_fixture_without_saving_or_exposing_tokens() {
    let (_base, site, credentials) = fixture();
    let expiry = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 3_600_000;
    let before = write_credentials(&credentials, expiry);
    let output = run(&site, &credentials, &["doctor"]);
    assert_no_credentials(&output);
    let value = result(&output, 0);
    assert_eq!(value["credential_available"], true);
    assert_eq!(value["server_verified"], false);
    assert_eq!(value["api_access_checked"], false);
    assert_eq!(value["refresh_supported"], false);
    assert_eq!(value["source"], "credentials_file");
    assert_eq!(
        fs::read(credentials.join(".credentials.json")).unwrap(),
        before
    );
    assert_eq!(fs::read_dir(&credentials).unwrap().count(), 1);
}

#[test]
fn missing_or_expired_credentials_fail_without_token_refresh() {
    let (_base, site, credentials) = fixture();
    let missing = run(&site, &credentials, &["doctor"]);
    assert_no_credentials(&missing);
    assert_eq!(
        result(&missing, 3)["error"]["code"],
        "authentication_required"
    );
    assert!(!credentials.exists());
    let before = write_credentials(&credentials, 1);
    let expired = run(&site, &credentials, &["doctor"]);
    assert_no_credentials(&expired);
    assert_eq!(
        result(&expired, 3)["error"]["code"],
        "authentication_required"
    );
    assert_eq!(
        fs::read(credentials.join(".credentials.json")).unwrap(),
        before
    );
}

#[test]
fn delete_and_sharing_require_explicit_yes_before_credential_loading() {
    let (_base, site, credentials) = fixture();
    for args in [vec!["delete", ID], vec!["share", ID, "--mode", "org"]] {
        assert_eq!(
            result(&run(&site, &credentials, &args), 2)["error"]["code"],
            "invalid_arguments"
        );
    }
    for args in [
        vec!["delete", ID, "--yes"],
        vec!["share", ID, "--mode", "org", "--yes"],
    ] {
        assert_eq!(
            result(&run(&site, &credentials, &args), 3)["error"]["code"],
            "authentication_required"
        );
    }
}

#[test]
fn first_real_push_requires_a_baseline_before_credential_loading() {
    let (_base, site, credentials) = fixture();
    result(&run(&site, &credentials, &["init", ID]), 0);
    assert_eq!(
        result(&run(&site, &credentials, &["push"]), 2)["error"]["code"],
        "configuration_error"
    );
    let dry = result(&run(&site, &credentials, &["push", "--dry-run"]), 0);
    assert_eq!(dry["requires_base_version"], true);
    assert_eq!(dry["remote_written"], false);
}

#[test]
fn invalid_targets_and_argument_errors_are_machine_readable() {
    let (_base, site, credentials) = fixture();
    assert_eq!(
        result(
            &run(
                &site,
                &credentials,
                &[
                    "open",
                    "https://example.invalid/code/artifact/other",
                    "--print"
                ]
            ),
            2
        )["error"]["code"],
        "invalid_input"
    );
    // The target is checked before credentials are loaded, so no login is needed.
    assert_eq!(
        result(&run(&site, &credentials, &["history", "not-an-id"]), 2)["error"]["code"],
        "invalid_input"
    );
    assert_eq!(
        result(&run(&site, &credentials, &["list", "--limit", "0"]), 2)["error"]["code"],
        "invalid_arguments"
    );
}

#[test]
fn assets_list_rejects_an_invalid_target_before_loading_credentials() {
    let (_base, site, credentials) = fixture();
    assert_eq!(
        result(
            &run(&site, &credentials, &["assets", "list", "not-an-id"]),
            2
        )["error"]["code"],
        "invalid_input"
    );
}
