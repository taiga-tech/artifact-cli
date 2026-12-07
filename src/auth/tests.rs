use super::{Credential, MAX_CREDENTIAL_BYTES};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

const NOW: u64 = 1_700_000_000_000;
const TEST_TOKEN: &str = "test-only-access-token-DO-NOT-USE";
const REFRESH_SECRET: &str = "refresh-secret-that-must-never-escape";

fn document(expiry: Option<u64>) -> Vec<u8> {
    let mut oauth = json!({"accessToken": TEST_TOKEN, "refreshToken": REFRESH_SECRET});
    if let Some(expiry) = expiry {
        oauth["expiresAt"] = json!(expiry);
    }
    serde_json::to_vec(&json!({"claudeAiOauth": oauth})).unwrap()
}

fn write_fixture(contents: &[u8]) -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join(".credentials.json");
    fs::write(&path, contents).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    directory
}

#[test]
fn credential_debug_and_summary_do_not_disclose_secrets() {
    let credential = Credential::parse(&document(Some(NOW + 3_600_000)), "test", NOW).unwrap();
    let debug = format!("{credential:?}");
    let summary = credential.summary().to_string();
    assert!(debug.contains("[REDACTED]"));
    for output in [&debug, &summary] {
        assert!(!output.contains(TEST_TOKEN));
        assert!(!output.contains(REFRESH_SECRET));
    }
    assert_eq!(credential.summary()["server_verified"], false);
    assert_eq!(credential.summary()["refresh_supported"], false);
}

#[test]
fn authorization_header_is_sensitive_and_has_bearer_scheme() {
    let credential = Credential::parse(&document(None), "test", NOW).unwrap();
    let header = credential.authorization_header().unwrap();
    assert!(header.is_sensitive());
    assert_eq!(header.to_str().unwrap(), format!("Bearer {TEST_TOKEN}"));
    assert!(!format!("{header:?}").contains(TEST_TOKEN));
}

#[test]
fn absent_expiry_is_reported_as_unknown() {
    let credential = Credential::parse(&document(None), "test", NOW).unwrap();
    assert_eq!(credential.summary()["expiry_known"], false);
    assert!(credential.summary()["expires_at_ms"].is_null());
}

#[test]
fn expired_and_nearly_expired_credentials_are_rejected() {
    for expiry in [NOW - 1, NOW, NOW + 1, NOW + 59_999, NOW + 60_000] {
        let error = Credential::parse(&document(Some(expiry)), "test", NOW).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("claude auth login"));
        assert!(!message.contains(TEST_TOKEN));
    }
    assert!(Credential::parse(&document(Some(NOW + 60_001)), "test", NOW).is_ok());
}

#[test]
fn fractional_millisecond_expiry_is_supported() {
    let data = json!({"claudeAiOauth": {"accessToken": TEST_TOKEN, "expiresAt": (NOW + 120_000) as f64 + 0.5}});
    let credential = Credential::parse(&serde_json::to_vec(&data).unwrap(), "test", NOW).unwrap();
    assert_eq!(credential.summary()["expires_at_ms"], NOW + 120_000);
}

#[test]
fn malformed_documents_and_invalid_expiries_never_echo_input() {
    let documents = [
        format!("not-json-{TEST_TOKEN}-{REFRESH_SECRET}"),
        json!({"apiKey": TEST_TOKEN}).to_string(),
        json!({"claudeAiOauth": {"accessToken": TEST_TOKEN, "expiresAt": "bad"}}).to_string(),
        json!({"claudeAiOauth": {"accessToken": TEST_TOKEN, "expiresAt": -1}}).to_string(),
        json!({"claudeAiOauth": {"accessToken": TEST_TOKEN, "expiresAt": 0}}).to_string(),
        json!({"claudeAiOauth": {"refreshToken": REFRESH_SECRET}}).to_string(),
    ];
    for data in documents {
        let error = Credential::parse(data.as_bytes(), "test", NOW)
            .unwrap_err()
            .to_string();
        assert!(!error.contains(TEST_TOKEN));
        assert!(!error.contains(REFRESH_SECRET));
    }
}

#[test]
fn token_whitespace_header_injection_and_oversize_are_rejected() {
    for token in [
        "".to_owned(),
        " ".to_owned(),
        "abc\r\nX-Injected: yes".to_owned(),
        "abc\tdef".to_owned(),
        "日本語".to_owned(),
        "a".repeat(16_385),
    ] {
        let data = json!({"claudeAiOauth": {"accessToken": token}});
        assert!(Credential::parse(&serde_json::to_vec(&data).unwrap(), "test", NOW).is_err());
    }
}

#[test]
fn file_loading_does_not_modify_or_create_credentials() {
    let contents = document(None);
    let directory = write_fixture(&contents);
    let credential = Credential::load_from_dir(directory.path()).unwrap();
    assert_eq!(credential.summary()["source"], "credentials_file");
    assert_eq!(
        fs::read(directory.path().join(".credentials.json")).unwrap(),
        contents
    );
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn missing_file_does_not_fall_back_to_another_login() {
    let directory = tempfile::tempdir().unwrap();
    let error = Credential::load_from_dir(directory.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("does not exist"));
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn directory_in_place_of_credential_file_is_rejected() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join(".credentials.json")).unwrap();
    assert!(Credential::load_from_dir(directory.path()).is_err());
}

#[test]
fn oversized_credential_file_is_rejected_before_json_parsing() {
    let directory = write_fixture(&vec![b' '; (MAX_CREDENTIAL_BYTES + 1) as usize]);
    let error = Credential::load_from_dir(directory.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("1 MiB"));
}

#[cfg(unix)]
#[test]
fn group_or_world_accessible_file_is_rejected() {
    use std::os::unix::fs::PermissionsExt;
    let directory = write_fixture(&document(None));
    let path = directory.path().join(".credentials.json");
    for permissions in [0o640, 0o604, 0o660, 0o606] {
        fs::set_permissions(&path, fs::Permissions::from_mode(permissions)).unwrap();
        let error = Credential::load_from_dir(directory.path())
            .unwrap_err()
            .to_string();
        assert!(error.contains("600"));
    }
}

#[cfg(unix)]
#[test]
fn symlink_credential_file_is_rejected() {
    use std::os::unix::fs::symlink;
    let source = write_fixture(&document(None));
    let directory = tempfile::tempdir().unwrap();
    symlink(
        source.path().join(".credentials.json"),
        directory.path().join(".credentials.json"),
    )
    .unwrap();
    let error = Credential::load_from_dir(directory.path())
        .unwrap_err()
        .to_string();
    assert!(error.contains("symlink"));
}

#[cfg(target_os = "macos")]
mod keychain_reader {
    use super::super::keychain::read_with;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// A dummy reader program: a shell script that ignores its arguments.
    fn reader(dir: &tempfile::TempDir, body: &str) -> PathBuf {
        let path = dir.path().join("reader.sh");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    #[test]
    fn only_item_not_found_allows_the_file_fallback() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_with(&reader(&dir, "exit 44")).unwrap().is_none());
        for code in [1, 36, 128] {
            let error = read_with(&reader(&dir, &format!("exit {code}"))).unwrap_err();
            assert_eq!(error.code(), "authentication_required");
        }
    }

    #[test]
    fn a_stored_credential_is_returned_without_being_echoed_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let raw = read_with(&reader(&dir, "printf '%s' dummy-keychain-payload"))
            .unwrap()
            .unwrap();
        assert_eq!(&raw[..], b"dummy-keychain-payload");
        let failing = reader(&dir, "printf '%s' dummy-keychain-payload; exit 1");
        assert!(!read_with(&failing)
            .unwrap_err()
            .to_string()
            .contains("dummy-keychain-payload"));
    }

    #[test]
    fn an_oversized_credential_and_a_missing_reader_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let big = reader(&dir, "head -c 1100000 /dev/zero | tr '\\0' a; exit 0");
        assert!(read_with(&big).unwrap_err().to_string().contains("1 MiB"));
        assert!(read_with(&dir.path().join("absent")).is_err());
    }
}
