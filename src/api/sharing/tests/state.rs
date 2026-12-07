use crate::api::*;
use serde_json::json;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";

#[tokio::test]
async fn owner_mode_clears_explicit_user_grants_and_verifies_result() {
    let server = MockServer::start().await;
    let changed = Arc::new(AtomicBool::new(false));
    let state = Arc::clone(&changed);
    Mock::given(path(format!("/api/frame/perm/{ID}"))).respond_with(move |request: &wiremock::Request| {
        if request.method.as_str() == "PATCH" {
            assert_eq!(request.headers.get("if-match").unwrap(), "perm-1");
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(body, json!({"read":{"mode":"owner","users":[]}}));
            state.store(true, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({"version":"perm-2"}))
        } else {
            let users = if state.load(Ordering::SeqCst) { json!([]) } else { json!([{"email":"private@example.com","assetToken":"secret"}]) };
            ResponseTemplate::new(200).set_body_json(json!({
                "version":"perm-1","read":{"mode":"owner","users":users},"assignableReadModes":["owner","org"]
            }))
        }
    }).expect(3).mount(&server).await;
    let result = ApiClient::mock(&server.uri())
        .set_sharing(ID, "owner")
        .await
        .unwrap();
    assert_eq!(result["user_count"], 0);
    assert!(!result.to_string().contains("private@example.com"));
    assert!(!result.to_string().contains("secret"));
    assert!(changed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn public_sharing_mode_is_rejected_before_network_access() {
    let server = MockServer::start().await;
    assert!(matches!(
        ApiClient::mock(&server.uri())
            .set_sharing(ID, "public")
            .await,
        Err(Error::Validation(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn frozen_sharing_is_not_patched() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version":"perm-1","read":{"mode":"owner","users":[]},"readModeFrozen":true
        })))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        ApiClient::mock(&server.uri()).set_sharing(ID, "org").await,
        Err(Error::Protocol(_))
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn permission_revision_conflict_is_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version":"perm-1","read":{"mode":"owner","users":[]},"assignableReadModes":["owner","org"]
        }))).expect(1).mount(&server).await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(412))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        ApiClient::mock(&server.uri()).set_sharing(ID, "org").await,
        Err(Error::Conflict)
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}
