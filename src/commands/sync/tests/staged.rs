//! The staged route: prepare, upload, then a deploy that refers to `sha256`.
use crate::commands::sync::publish;
use crate::commands::sync::tests::fixtures::staged::*;
use crate::error::Error;
use serde_json::json;
use std::fs;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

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

#[tokio::test]
async fn a_resent_push_stages_again_before_resending_the_same_attempt() {
    let server = MockServer::start().await;
    let hash = sha(big().as_bytes());
    mount_detail(&server).await;
    mount_prepare(&server, std::slice::from_ref(&hash)).await;
    mount_upload_echo(&server, &hash, big().len()).await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(wiremock::matchers::query_param("resend", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v1"})))
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(504))
        .mount(&server)
        .await;
    let directory = initialized();
    let context = context(&server);
    let attempt = match publish::push(&context, push_options(&directory, false)).await {
        Err(Error::OutcomeUnknown {
            attempt_id: Some(id),
            ..
        }) => id,
        other => panic!("expected outcome_unknown, got {other:?}"),
    };
    let first = posts(&server).await.len();
    let mut options = push_options(&directory, false);
    options.resend_attempt = Some(attempt.clone());
    let result = publish::push(&context, options).await.unwrap();
    assert_eq!(result["attempt_id"], attempt.as_str());
    let sent = posts(&server).await.split_off(first);
    let order: Vec<_> = sent.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        order,
        [
            "/api/frame/deploy/prepare",
            "/api/frame/upload",
            "/api/frame/deploy/direct"
        ]
    );
    assert_eq!(sent[0].1["shas"], json!([hash]));
}

#[tokio::test]
async fn content_that_cannot_fit_an_upload_request_is_refused_before_any_request() {
    // 14 MiB of quotes is within 18 MiB raw but encodes to 28 MiB of JSON.
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("index.html"), PAGE).unwrap();
    fs::write(
        directory.path().join("q.txt"),
        "\"".repeat(14 * 1024 * 1024),
    )
    .unwrap();
    let server = MockServer::start().await;
    let error = publish::create(&context(&server), directory.path(), None, None, true, None)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Validation(_)), "{error:?}");
    assert!(server.received_requests().await.unwrap().is_empty());
}
