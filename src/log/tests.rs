pub(crate) mod fixtures;

use super::run_span;
use crate::api::{ApiClient, Attempt};
use fixtures::{capture, contents, files};
use serde_json::json;
use std::fs;
use tracing::Instrument;
use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

const ID: &str = "11111111-1111-1111-1111-111111111111";

#[test]
fn files_are_named_by_date_and_old_ones_are_pruned() {
    let directory = tempfile::tempdir().unwrap();
    // Dated names: pruning reads the date where creation times are unsupported.
    for month in 1..=4 {
        for day in 1..=24 {
            let name = format!("2020-{month:02}-{day:02}.log");
            fs::write(directory.path().join(name), "x").unwrap();
        }
    }
    fs::write(directory.path().join("notes.txt"), "x").unwrap();
    let count = || {
        let names = files(directory.path());
        names.iter().filter(|n| n.ends_with(".log")).count()
    };
    drop(capture(directory.path(), false));
    assert_eq!(count(), super::KEEP_FILES + 1);
    // A later run on the same day prunes back, and never below the promise.
    for _ in 0..2 {
        drop(capture(directory.path(), false));
        assert_eq!(count(), super::KEEP_FILES);
    }
    let names = files(directory.path());
    assert!(names.iter().any(|n| n == "notes.txt"));
    let today = names
        .iter()
        .find(|n| n.ends_with(".log") && !n.starts_with("2020-"))
        .unwrap();
    let date = today.strip_suffix(".log").unwrap();
    assert_eq!(date.len(), "YYYY-MM-DD".len(), "{today}");
    assert!(date.bytes().all(|b| b.is_ascii_digit() || b == b'-'));
}

#[test]
fn outside_values_stay_on_one_line_and_other_crates_are_left_out() {
    let directory = tempfile::tempdir().unwrap();
    let _guard = capture(directory.path(), true);
    tracing::info!(target: "reqwest::connect", url = "https://example.test/", "dependency");
    tracing::info!(r#type = "x\nforged\u{1b}[31m", "write_start");
    let log = contents(directory.path());
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains(r#" type="x\nforged\u{1b}[31m""#), "{log}");
}

#[tokio::test]
async fn a_publish_records_its_attempt_before_the_request_and_no_secrets() {
    let server = MockServer::start().await;
    Mock::given(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(502).set_body_string("secret-response-body"))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    let _guard = capture(directory.path(), true);
    let attempt = Attempt::new();
    let payload = json!({"slug": ID, "baseVersion": "v1", "content": "secret-request-body"});
    let result = ApiClient::mock(&server.uri())
        .deploy(&payload, &attempt)
        .instrument(run_span("push"))
        .await;
    assert!(result.is_err());
    let log = contents(directory.path());
    let recorded = log.find(": attempt ").unwrap();
    assert!(recorded < log.find(": http ").unwrap(), "{log}");
    assert!(log.contains(r#"cmd="push""#), "{log}");
    assert!(log.contains(&format!("attempt_id=\"{}\"", attempt.id())));
    assert!(log.contains(&format!(r#"artifact_id="{ID}" base_version="v1""#)));
    assert!(log.contains(r#"method="POST" path="/api/frame/deploy/direct" status=502"#));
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
    let _guard = capture(directory.path(), false);
    let payload = json!({"slug": ID, "baseVersion": "v1"});
    let _ = ApiClient::mock(&server.uri())
        .deploy(&payload, &Attempt::new())
        .await;
    let log = contents(directory.path());
    assert!(log.contains(": attempt ") && !log.contains(": http "));
}

#[test]
fn a_thread_without_a_subscriber_cannot_silence_a_callsite() {
    fn event() {
        tracing::info!("shared_callsite");
    }
    let directory = tempfile::tempdir().unwrap();
    let _guard = capture(directory.path(), false);
    // Another test reaching the callsite first, on its own thread.
    std::thread::spawn(event).join().unwrap();
    event();
    assert!(contents(directory.path()).contains("shared_callsite"));
}
