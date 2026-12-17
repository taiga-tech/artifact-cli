//! `create --type`: creation, privacy check and pull into a new directory.
use crate::commands::{artifact_type::create, Context};
use crate::config::Project;
use serde_json::json;
use std::fs;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const TYPE: &str = "22222222-2222-4222-8222-222222222222";
const PAGE: &str = "<!doctype html><title>Type page</title>";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

#[tokio::test]
async fn creates_by_type_name_then_pulls_with_type_files_recorded() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/frame/types"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"types":[{"slug":TYPE,"title":"Slides"}]})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/types/{TYPE}/create")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v1","read":"owner"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"read":{"mode":"owner","users":[]},"version":"p1"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1","live":"v1","title":"Deck","assetToken":"asset-token",
            "files":[{"path":"index.html","contentType":"text/html","size":PAGE.len(),
                "src":{"slug":TYPE,"ver":"t1"}}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/_f/v1/_src/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string(PAGE))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("deck");
    let result = create::create(
        &context(&server),
        "slides",
        Some("Deck".into()),
        &output,
        false,
    )
    .await
    .unwrap();
    assert_eq!(result["artifact_id"], ID);
    assert_eq!(result["type_id"], TYPE);
    assert_eq!(result["sharing_verified"], true);
    assert_eq!(result["type_files"], 1);
    assert_eq!(result["local_state_saved"], true);
    let state = Project::required(&output)
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.base_version, "v1");
    assert!(state.type_files.contains("index.html"));
}

#[tokio::test]
async fn existing_output_is_refused_before_any_request() {
    let server = MockServer::start().await;
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join("deck")).unwrap();
    let result = create::create(
        &context(&server),
        TYPE,
        None,
        &directory.path().join("deck"),
        false,
    )
    .await;
    assert!(result.is_err());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn dry_run_is_offline_and_writes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("deck");
    let offline = Context {
        config_dir: None,
        test_base: None,
    };
    let result = create::create(&offline, "Slides", None, &output, true)
        .await
        .unwrap();
    assert_eq!(result["dry_run"], true);
    assert_eq!(result["type_resolved"], false);
    assert_eq!(result["title"], "deck");
    assert!(!output.exists());
}

#[tokio::test]
async fn a_rate_limit_after_a_type_create_exits_without_inviting_a_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/types/{TYPE}/create")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v1","read":"owner"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    let error = create::create(
        &context(&server),
        TYPE,
        Some("Deck".into()),
        &directory.path().join("deck"),
        false,
    )
    .await
    .unwrap_err();
    let result = error.as_json();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(result["error"]["code"], "rate_limited");
    assert_eq!(result["artifact_id"], ID);
    let hint = result["error"]["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("Do not rerun create"), "{result}");
}
