use super::format::{date_of, line, Stamp};
use super::{debug, file, info, Logger};
use crate::api::{ApiClient, Attempt};
use serde_json::json;
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

const ID: &str = "11111111-1111-1111-1111-111111111111";

thread_local! {
    static CAPTURED: RefCell<Option<Rc<Logger>>> = const { RefCell::new(None) };
}

pub(super) fn captured() -> Option<Rc<Logger>> {
    CAPTURED.with(|slot| slot.borrow().clone())
}

/// Send this thread's records to `directory` until the test ends.
fn capture(directory: &Path, verbose: bool) {
    let logger = Logger::new(Ok(directory.to_path_buf()), "test", verbose);
    CAPTURED.with(|slot| *slot.borrow_mut() = Some(Rc::new(logger)));
}

fn contents(directory: &Path) -> String {
    let Ok(entries) = fs::read_dir(directory) else {
        return String::new();
    };
    entries
        .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect()
}

#[test]
fn timestamps_are_utc_civil_dates() {
    let stamp = Stamp::at(0, 0);
    assert_eq!(stamp.time, "1970-01-01T00:00:00.000Z");
    // 2024 is a leap year.
    assert_eq!(date_of(19_782), "2024-02-29");
    assert_eq!(date_of(19_783), "2024-03-01");
    let stamp = Stamp::at(19_782 * 86_400 + 3661, 7);
    assert_eq!(stamp.date, "2024-02-29");
    assert_eq!(stamp.time, "2024-02-29T01:01:01.007Z");
}

#[test]
fn values_cannot_break_out_of_their_field_or_line() {
    let written = line(
        "T",
        "info",
        "e",
        &[
            ("plain", "/api/frame/db"),
            ("spaced", "a b=c \"d\" \\"),
            ("hostile", "x\nevent=forged\u{1b}[31m\u{202e}"),
            ("empty", ""),
        ],
    );
    assert_eq!(
        written,
        "ts=T level=info event=e plain=/api/frame/db spaced=\"a b=c \\\"d\\\" \\\\\" \
         hostile=\"x\\nevent=forged\\u{1b}[31m\\u{202e}\" empty=\"\"\n"
    );
    let long = "x".repeat(5000);
    assert!(line("T", "info", "e", &[("long", &long)]).len() < 2100);
}

#[test]
fn only_old_dated_regular_files_are_removed() {
    let directory = tempfile::tempdir().unwrap();
    let keep = [
        "2026-09-09.log",
        "notes.log",
        "2020-01-01.txt",
        "2020-1-1.log",
    ];
    for name in keep.iter().chain(&["2026-09-08.log"]) {
        fs::write(directory.path().join(name), "x").unwrap();
    }
    fs::create_dir(directory.path().join("2020-01-02.log")).unwrap();
    file::sweep(directory.path(), "2026-09-09");
    assert!(!directory.path().join("2026-09-08.log").exists());
    for name in keep.iter().chain(&["2020-01-02.log"]) {
        assert!(directory.path().join(name).exists(), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn files_are_private_and_links_are_not_followed() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let base = tempfile::tempdir().unwrap();
    let logs = base.path().join("config/logs");
    file::append(&logs, "2026-01-01", "a\n").unwrap();
    file::append(&logs, "2026-01-01", "b\n").unwrap();
    let written = logs.join("2026-01-01.log");
    assert_eq!(fs::read_to_string(&written).unwrap(), "a\nb\n");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&logs), mode(&written)), (0o700, 0o600));

    let victim = base.path().join("victim");
    fs::write(&victim, "keep").unwrap();
    symlink(&victim, logs.join("2026-01-02.log")).unwrap();
    assert!(file::append(&logs, "2026-01-02", "c\n").is_err());
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");

    let elsewhere = base.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let linked = base.path().join("linked");
    symlink(&elsewhere, &linked).unwrap();
    assert!(file::append(&linked, "2026-01-01", "d\n").is_err());
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn nothing_is_written_before_init() {
    // No capture and no init: this is how library callers and tests run.
    info("write_start", &[]);
    debug("http", &[]);
    assert!(captured().is_none());
}

#[tokio::test]
async fn a_publish_records_its_attempt_before_the_request_and_no_secrets() {
    let server = MockServer::start().await;
    Mock::given(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(502).set_body_string("secret-response-body"))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    capture(directory.path(), true);
    let attempt = Attempt::new();
    let payload = json!({"slug": ID, "baseVersion": "v1", "content": "secret-request-body"});
    let result = ApiClient::mock(&server.uri())
        .deploy(&payload, &attempt)
        .await;
    assert!(result.is_err());
    let log = contents(directory.path());
    let recorded = log.find("event=attempt").unwrap();
    assert!(recorded < log.find("event=http").unwrap(), "{log}");
    assert!(log.contains(&format!("attempt_id={}", attempt.id())));
    assert!(log.contains(&format!("artifact={ID} base_version=v1")));
    assert!(log.contains("method=POST path=/api/frame/deploy/direct status=502"));
    for secret in ["dummy-credential", "secret-", "?"] {
        assert!(!log.contains(secret), "{secret}: {log}");
    }
}

#[tokio::test]
async fn requests_are_recorded_only_when_asked_for() {
    let server = MockServer::start().await;
    Mock::given(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    capture(directory.path(), false);
    let payload = json!({"slug": ID});
    let _ = ApiClient::mock(&server.uri())
        .deploy(&payload, &Attempt::new())
        .await;
    let log = contents(directory.path());
    assert!(log.contains("event=attempt") && !log.contains("event=http"));
}
