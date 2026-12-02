//! The staged route: prepare, upload, then a deploy that refers to `sha256`.
use super::{publish, Context};
use crate::{
    config::{Project, State},
    error::Error,
    files::collect,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use tempfile::TempDir;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const PAGE: &str = "<!doctype html><title>Big</title>";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// 17 MiB of text: more than one direct request can carry.
fn big() -> String {
    "x".repeat(17 * 1024 * 1024)
}

fn source() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("index.html"), PAGE).unwrap();
    fs::write(directory.path().join("big.txt"), big()).unwrap();
    directory
}

fn initialized() -> TempDir {
    let directory = source();
    let project = Project::for_source(directory.path(), ID.into(), Some("Big".into())).unwrap();
    project.save_new().unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes))
        .unwrap();
    directory
}

fn push_options(directory: &TempDir, dry_run: bool) -> publish::PushOptions {
    publish::PushOptions {
        artifact: Some(ID.into()),
        source: Some(directory.path().to_owned()),
        title: None,
        label: None,
        base_version: None,
        dry_run,
        resend_attempt: None,
        declaration: None,
    }
}

async fn mount_detail(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Big","favicon":"*"})),
        )
        .mount(server)
        .await;
}

async fn mount_prepare(server: &MockServer, missing: &[String]) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/prepare"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"missing":missing})),
        )
        .mount(server)
        .await;
}

async fn mount_upload_echo(server: &MockServer, hash: &str, size: usize) {
    Mock::given(method("POST"))
        .and(path("/api/frame/upload"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"files":[{"path":"big.txt","sha256":hash,"size":size}]})),
        )
        .mount(server)
        .await;
}

async fn mount_deploy(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .mount(server)
        .await;
}

/// The bodies of the POSTs sent, in order, by path.
async fn posts(server: &MockServer) -> Vec<(String, Value)> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .map(|request| {
            (
                request.url.path().to_owned(),
                serde_json::from_slice(&request.body).unwrap(),
            )
        })
        .collect()
}

#[tokio::test]
async fn push_stages_the_big_file_and_keeps_the_page_in_the_request() {
    let server = MockServer::start().await;
    let hash = sha(big().as_bytes());
    mount_detail(&server).await;
    mount_prepare(&server, std::slice::from_ref(&hash)).await;
    mount_upload_echo(&server, &hash, big().len()).await;
    mount_deploy(&server).await;
    let directory = initialized();
    let result = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap();
    assert_eq!(result["route"], "staged");
    assert_eq!(result["version"], "v2");
    let sent = posts(&server).await;
    let order: Vec<_> = sent.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        order,
        [
            "/api/frame/deploy/prepare",
            "/api/frame/upload",
            "/api/frame/deploy/direct"
        ]
    );
    assert_eq!(sent[0].1["slug"], ID);
    assert_eq!(sent[0].1["shas"], json!([hash]), "the page is not staged");
    assert_eq!(sent[1].1["files"].as_array().unwrap().len(), 1);
    assert_eq!(sent[1].1["files"][0]["path"], "big.txt");
    let manifest = &sent[2].1["manifest"];
    assert_eq!(
        manifest["big.txt"],
        json!({"sha256":hash,"contentType":"text/plain"})
    );
    assert_eq!(manifest["index.html"]["content"], PAGE);
    assert_eq!(sent[2].1["mode"], "replace");
    assert_eq!(sent[2].1["baseVersion"], "v1");
}

#[tokio::test]
async fn content_the_service_already_holds_is_not_uploaded_again() {
    let server = MockServer::start().await;
    mount_detail(&server).await;
    mount_prepare(&server, &[]).await;
    mount_deploy(&server).await;
    let directory = initialized();
    publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap();
    let paths: Vec<_> = posts(&server)
        .await
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert_eq!(
        paths,
        ["/api/frame/deploy/prepare", "/api/frame/deploy/direct"]
    );
}

#[tokio::test]
async fn a_dry_run_names_the_route_without_contacting_the_service() {
    let server = MockServer::start().await;
    let directory = initialized();
    let result = publish::push(&context(&server), push_options(&directory, true))
        .await
        .unwrap();
    assert_eq!(result["route"], "staged");
    assert_eq!(result["staged_files"], 1);
    assert_eq!(result["staged_bytes"], big().len());
    assert!(server.received_requests().await.unwrap().is_empty());
    let small = tempfile::tempdir().unwrap();
    fs::write(small.path().join("index.html"), PAGE).unwrap();
    let direct = publish::create(&context(&server), small.path(), None, None, true, None)
        .await
        .unwrap();
    assert_eq!(direct["route"], "direct");
    assert!(
        !small.path().join(".artifact.toml").exists(),
        "a dry run writes nothing"
    );
}

#[tokio::test]
async fn a_store_that_answers_with_other_content_stops_before_the_deploy() {
    let server = MockServer::start().await;
    let hash = sha(big().as_bytes());
    mount_detail(&server).await;
    mount_prepare(&server, std::slice::from_ref(&hash)).await;
    mount_upload_echo(&server, &"0".repeat(64), big().len()).await;
    mount_deploy(&server).await;
    let directory = initialized();
    let error = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error:?}");
    assert!(posts(&server)
        .await
        .iter()
        .all(|(path, _)| path != "/api/frame/deploy/direct"));
}

#[tokio::test]
async fn a_prepare_that_asks_for_unknown_content_is_refused() {
    let server = MockServer::start().await;
    mount_detail(&server).await;
    mount_prepare(&server, &["a".repeat(64)]).await;
    mount_deploy(&server).await;
    let directory = initialized();
    let error = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error:?}");
    assert!(posts(&server)
        .await
        .iter()
        .all(|(path, _)| path != "/api/frame/deploy/direct"));
}

fn create_mocks_perm(server: &MockServer) -> impl std::future::Future<Output = ()> + '_ {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"read":{"mode":"owner","users":[]},"version":"p1"})),
        )
        .mount(server)
}

#[tokio::test]
async fn create_reserves_an_id_then_deploys_to_it_without_a_base_version() {
    let server = MockServer::start().await;
    let hash = sha(big().as_bytes());
    mount_prepare(&server, std::slice::from_ref(&hash)).await;
    mount_upload_echo(&server, &hash, big().len()).await;
    mount_deploy(&server).await;
    create_mocks_perm(&server).await;
    let directory = source();
    let result = publish::create(&context(&server), directory.path(), None, None, false, None)
        .await
        .unwrap();
    assert_eq!(result["route"], "staged");
    assert_eq!(result["artifact_id"], ID);
    let sent = posts(&server).await;
    assert!(
        sent[0].1.get("slug").is_none(),
        "the first prepare asks for an ID"
    );
    assert_eq!(sent[2].1["slug"], ID);
    assert!(sent[2].1.get("baseVersion").is_none());
    assert_eq!(sent[2].1["manifest"]["big.txt"]["sha256"], hash);
    assert!(Project::required(directory.path()).is_ok());
}

#[tokio::test]
async fn a_failed_upload_reports_the_reserved_id_and_never_deploys() {
    let server = MockServer::start().await;
    mount_prepare(&server, &[sha(big().as_bytes())]).await;
    Mock::given(method("POST"))
        .and(path("/api/frame/upload"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    mount_deploy(&server).await;
    let directory = source();
    let error = publish::create(&context(&server), directory.path(), None, None, false, None)
        .await
        .unwrap_err();
    let json = error.as_json();
    assert_eq!(json["error"]["reserved_artifact_id"], ID);
    assert!(error.to_string().contains("info"), "{error}");
    assert!(posts(&server)
        .await
        .iter()
        .all(|(path, _)| path != "/api/frame/deploy/direct"));
    assert!(
        Project::required(directory.path()).is_err(),
        "nothing is saved locally before the artifact exists"
    );
}

#[tokio::test]
async fn a_resent_push_stages_again_before_resending_the_same_attempt() {
    let server = MockServer::start().await;
    let hash = sha(big().as_bytes());
    let attempt = "22222222-2222-4222-8222-222222222222";
    mount_detail(&server).await;
    mount_prepare(&server, &[]).await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(wiremock::matchers::query_param("attempt_id", attempt))
        .and(wiremock::matchers::query_param("resend", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v1"})))
        .expect(1)
        .mount(&server)
        .await;
    let directory = initialized();
    let mut options = push_options(&directory, false);
    options.resend_attempt = Some(attempt.into());
    let _ = publish::push(&context(&server), options).await;
    let sent = posts(&server).await;
    assert_eq!(sent[0].0, "/api/frame/deploy/prepare");
    assert_eq!(sent[0].1["shas"], json!([hash]));
    assert_eq!(sent.last().unwrap().0, "/api/frame/deploy/direct");
}
