use crate::commands::{sync::publish, sync::pull, Context};
use crate::{
    config::{Project, State},
    error::Error,
    files::collect,
};
use serde_json::json;
use std::fs;
use tempfile::TempDir;
use wiremock::{
    matchers::{body_partial_json, method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const BEFORE: &str = "<!doctype html><title>Before</title>";
const AFTER: &str = "<!doctype html><title>After</title>";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

fn source() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("index.html"), BEFORE).unwrap();
    directory
}

fn initialized_source() -> TempDir {
    let directory = source();
    let project = Project::for_source(directory.path(), ID.into(), Some("Example".into())).unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project.save_new().unwrap();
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

async fn deployment(server: &MockServer, version: &str) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "slug":ID,"version":version,"read":"owner","shared":false
        })))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn create_saves_remote_id_and_synchronization_baseline() {
    let server = MockServer::start().await;
    let directory = source();
    deployment(&server, "v1").await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "read":{"mode":"owner","users":[]},"version":"p1"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let result = publish::create(
        &context(&server),
        directory.path(),
        Some("Example".into()),
        None,
        false,
        None,
    )
    .await
    .unwrap();
    assert_eq!(result["artifact_id"], ID);
    assert_eq!(result["remote_created"], true);
    assert_eq!(result["local_state_saved"], true);
    assert_eq!(result["sharing_verified"], true);
    assert_eq!(result["shared"], false);
    let project = Project::required(directory.path()).unwrap();
    assert_eq!(project.config.artifact, ID);
    let state = project.state().unwrap().unwrap();
    assert_eq!(state.base_version, "v1");
    assert_eq!(state.sha256, collect(directory.path()).unwrap().sha256);
}

#[tokio::test]
async fn privacy_failure_preserves_created_id_and_does_not_repeat_post() {
    let server = MockServer::start().await;
    let directory = source();
    deployment(&server, "v1").await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(403))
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
    assert_eq!(result["remote_created"], true);
    assert_eq!(result["local_state_saved"], true);
    assert_eq!(result["sharing_verified"], false);
    let project = Project::required(directory.path()).unwrap();
    assert_eq!(project.config.artifact, ID);
    assert_eq!(project.state().unwrap().unwrap().base_version, "v1");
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
async fn push_detects_stale_baseline_before_any_remote_write() {
    let server = MockServer::start().await;
    let directory = initialized_source();
    fs::write(directory.path().join("index.html"), AFTER).unwrap();
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v2","live":"v2","title":"Example"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let result = publish::push(&context(&server), push_options(&directory)).await;
    assert!(matches!(result, Err(Error::Conflict)));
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

#[tokio::test]
async fn push_sends_complete_replacement_and_saves_returned_version_and_hashes() {
    let server = MockServer::start().await;
    let directory = initialized_source();
    fs::write(directory.path().join("index.html"), AFTER).unwrap();
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Example","favicon":"*"})),
        )
        // The details omit the file list, so push reads them once more for type files.
        .expect(1..=2)
        .mount(&server)
        .await;
    Mock::given(method("POST")).and(path("/api/frame/deploy/direct"))
        .and(body_partial_json(json!({"slug":ID,"baseVersion":"v1","mode":"replace","manifest":{"index.html":{"content":AFTER,"contentType":"text/html"}}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2","read":"org","shared":true})))
        .expect(1).mount(&server).await;
    let result = publish::push(&context(&server), push_options(&directory))
        .await
        .unwrap();
    assert_eq!(result["version"], "v2");
    assert_eq!(result["local_state_saved"], true);
    assert_eq!(result["share_mode"], "org");
    let state = Project::required(directory.path())
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.base_version, "v2");
    assert_eq!(state.sha256, collect(directory.path()).unwrap().sha256);
    let permission_requests = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.url.path().contains("/perm/"))
        .count();
    assert_eq!(
        permission_requests, 0,
        "push must preserve existing sharing without permissions requests"
    );
}

#[tokio::test]
async fn pull_commits_original_files_configuration_and_baseline_together() {
    let server = MockServer::start().await;
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("downloaded");
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1","live":"v1","title":"Example","assetToken":"secret-asset-token",
            "files":[{"path":"index.html","contentType":"text/html","size":BEFORE.len()}]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/_f/v1/_src/index.html"))
        .and(query_param("__frame_t", "secret-asset-token"))
        .respond_with(ResponseTemplate::new(200).set_body_string(BEFORE))
        .expect(1)
        .mount(&server)
        .await;
    let result = pull::pull(&context(&server), ID, &destination, None)
        .await
        .unwrap();
    assert_eq!(result["version"], "v1");
    assert_eq!(
        fs::read_to_string(destination.join("index.html")).unwrap(),
        BEFORE
    );
    let project = Project::required(&destination).unwrap();
    assert_eq!(project.config.artifact, ID);
    let state = project.state().unwrap().unwrap();
    assert_eq!(state.base_version, "v1");
    assert_eq!(state.sha256, collect(&destination).unwrap().sha256);
    assert!(
        !fs::read_to_string(destination.join(".artifact-state.json"))
            .unwrap()
            .contains("secret-asset-token")
    );
    assert!(!result.to_string().contains("secret-asset-token"));
}

/// After create succeeded, a failure that would normally mean "retry" (a rate
/// limit here) must not exit with a retry code: rerunning create duplicates it.
#[tokio::test]
async fn a_rate_limit_after_create_exits_without_inviting_a_retry() {
    let server = MockServer::start().await;
    let directory = source();
    deployment(&server, "v1").await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(429))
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
    assert_eq!(result["error"]["code"], "rate_limited");
    assert_eq!(result["artifact_id"], ID);
    let hint = result["error"]["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("Do not rerun create"), "{result}");
    assert!(!error.to_string().contains("retry."), "{error}");
}
