use crate::commands::{sync::publish, Context};
use crate::{
    config::{Project, State},
    error::Error,
    files::collect,
};
use serde_json::json;
use std::fs;
use tempfile::TempDir;
use wiremock::{
    matchers::{body_partial_json, method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

fn initialized_source() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("index.html"),
        "<!doctype html><p>Original</p>",
    )
    .unwrap();
    let project = Project::for_source(
        directory.path(),
        ID.into(),
        Some("Stale local title".into()),
    )
    .unwrap();
    project.save_new().unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes))
        .unwrap();
    directory
}

fn push_options(directory: &TempDir) -> publish::PushOptions {
    publish::PushOptions {
        artifact: Some(ID.into()),
        source: Some(directory.path().to_owned()),
        title: None,
        label: None,
        base_version: None,
        dry_run: false,
        resend_attempt: None,
        declaration: None,
    }
}

#[tokio::test]
async fn failed_local_state_save_retains_successful_remote_creation_without_retry() {
    let server = MockServer::start().await;
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("index.html"),
        "<!doctype html><p>Created</p>",
    )
    .unwrap();
    let block_state = directory.path().join(".artifact-state.json");
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(move |_request: &wiremock::Request| {
            // The preflight succeeded; a new obstacle appears after remote commit.
            fs::create_dir(&block_state).unwrap();
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v1","read":"owner","shared":false}))
        })
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"version":"p1","read":{"mode":"owner","users":[]}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let error = publish::create(
        &context(&server),
        directory.path(),
        Some("Example".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap_err();
    let result = error.as_json();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(result["ok"], false);
    assert_eq!(result["artifact_id"], ID);
    assert_eq!(result["version"], "v1");
    assert_eq!(result["remote_created"], true);
    assert_eq!(result["remote_written"], true);
    assert_eq!(result["local_state_saved"], false);
    assert_eq!(result["error"]["code"], "local_metadata_write_failed");
    assert_eq!(
        Project::required(directory.path()).unwrap().config.artifact,
        ID
    );
    assert_eq!(
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|request| request.method.as_str() == "POST")
            .count(),
        1
    );
}

#[tokio::test]
async fn push_preserves_live_title_when_no_title_flag_is_supplied() {
    let server = MockServer::start().await;
    let directory = initialized_source();
    fs::write(
        directory.path().join("index.html"),
        "<!doctype html><p>Changed</p>",
    )
    .unwrap();
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Current remote title"})),
        )
        // The details omit the file list, so push reads them once more for type files.
        .expect(1..=2)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(body_partial_json(
            json!({"slug":ID,"baseVersion":"v1","title":"Current remote title"}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v2","read":"owner","shared":false})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let result = publish::push(&context(&server), push_options(&directory))
        .await
        .unwrap();
    assert_eq!(result["version"], "v2");
    assert_eq!(result["local_state_saved"], true);
}

#[tokio::test]
async fn files_changed_after_watch_debounce_are_rejected_before_network_access() {
    let server = MockServer::start().await;
    let directory = initialized_source();
    let expected = collect(directory.path()).unwrap().sha256;
    fs::write(
        directory.path().join("index.html"),
        "<!doctype html><p>Changed after debounce</p>",
    )
    .unwrap();
    let result =
        publish::push_checked(&context(&server), push_options(&directory), Some(&expected)).await;
    assert!(matches!(result, Err(Error::Validation(_))));
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(
        Project::required(directory.path())
            .unwrap()
            .state()
            .unwrap()
            .unwrap()
            .base_version,
        "v1"
    );
}
