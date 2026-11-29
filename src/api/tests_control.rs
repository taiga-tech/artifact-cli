use super::*;
use serde_json::json;
use wiremock::{
    matchers::{body_partial_json, header, method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn ids_reject_foreign_origins_and_versions_reject_paths() {
    assert_eq!(
        artifact_id(&format!("https://claude.ai/code/artifact/{ID}")).unwrap(),
        ID
    );
    assert!(artifact_id(&format!("https://claude.ai.evil.test/code/artifact/{ID}")).is_err());
    assert!(artifact_id(&format!("https://user@claude.ai/code/artifact/{ID}")).is_err());
    assert!(artifact_id(&format!("https://claude.ai/code/artifact/{ID}?token=value")).is_err());
    assert_eq!(
        artifact_id(&format!("https://claude.ai/artifact/{ID}")).unwrap(),
        ID
    );
    assert!(artifact_id(&format!("https://claude.ai/other/{ID}")).is_err());
    assert_eq!(
        artifact_id("https://claude.ai/artifact/5M7UeXXcx16TP3vzVFNDzd").unwrap(),
        "23336be2-ea67-47fa-abc1-ead8c645a326"
    );
    assert_eq!(
        artifact_id("5M7UeXXcx16TP3vzVFNDzd").unwrap(),
        "23336be2-ea67-47fa-abc1-ead8c645a326"
    );
    assert!(artifact_id("https://claude.ai/artifact/not-an-id").is_err());
    assert!(artifact_id("../../credentials").is_err());
    assert!(validate_version("../other").is_err());
    assert!(validate_version("v1?secret").is_err());
}

#[tokio::test]
async fn list_returns_every_surface_and_shared_artifacts() {
    const CHAT: &str = "22222222-2222-4222-8222-222222222222";
    const SHARED: &str = "33333333-3333-4333-8333-333333333333";
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/api/frame/frames")).and(query_param("limit", "3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"frames":[
            {"slug":CHAT,"source_surface":"chat","rel":"mine","title":"Chat"},
            {"slug":ID,"source_surface":"code","rel":"mine","title":"Code"},
            {"slug":SHARED,"rel":"shared","title":"Shared","thumbImgURL":"https://secret.test/?token=private"},
            {"slug":"../../escape","source_surface":"chat","title":"Bad"}
        ]}))).expect(1).mount(&server).await;
    let list = ApiClient::mock(&server.uri()).list(3).await.unwrap();
    let artifacts = list["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 3);
    assert_eq!(list["skipped_entries"], 1);
    assert_eq!(
        artifacts[0]["artifact_url"],
        format!("https://claude.ai/artifact/{CHAT}")
    );
    assert_eq!(
        artifacts[1]["artifact_url"],
        format!("https://claude.ai/artifact/{ID}")
    );
    assert_eq!(artifacts[2]["relation"], "shared");
    assert!(artifacts[2].get("source_surface").is_none());
    assert!(!list.to_string().contains("secret.test"));
}

#[tokio::test]
async fn detail_uses_control_headers_and_redacts_credentials() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path(format!("/api/frame/{ID}")))
        .and(header("authorization", "Bearer dummy-credential")).and(header("x-frame-cp", "go"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1", "live":"v1", "title":"Example", "assetToken":"asset-secret",
            "thumb_img_url":"https://secret.test/?token=private", "perm":{"role":"owner","mode":"owner"}
        }))).expect(1).mount(&server).await;
    let metadata = ApiClient::mock(&server.uri())
        .detail(ID, None)
        .await
        .unwrap();
    let public = metadata.to_public_json().to_string();
    assert!(public.contains("Example"));
    assert!(!public.contains("asset-secret"));
    assert!(!public.contains("secret.test"));
}

#[tokio::test]
async fn authentication_failures_do_not_retry_or_print_server_body() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(401).set_body_string("Bearer dummy-credential; asset-secret"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let result = ApiClient::mock(&server.uri()).detail(ID, None).await;
    let error = result.err().unwrap();
    assert!(matches!(error, Error::Auth(_)));
    assert!(!error.to_string().contains("dummy-credential"));
    assert!(!error.to_string().contains("asset-secret"));
}

#[tokio::test]
async fn control_redirects_are_not_followed() {
    let origin = MockServer::start().await;
    let destination = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/capture", destination.uri())),
        )
        .expect(1)
        .mount(&origin)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&destination)
        .await;
    assert!(matches!(
        ApiClient::mock(&origin.uri()).detail(ID, None).await,
        Err(Error::Http { status: 302 })
    ));
}

#[tokio::test]
async fn deploy_passes_concurrency_guard_and_does_not_retry_conflict() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(body_partial_json(json!({"slug":ID,"baseVersion":"v1"})))
        .respond_with(
            ResponseTemplate::new(409).set_body_json(json!({"conflict":true,"live":"v2"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let body = json!({"slug":ID,"baseVersion":"v1","title":"Example","content":"<html></html>"});
    assert!(matches!(
        ApiClient::mock(&server.uri()).deploy(&body).await,
        Err(Error::Conflict)
    ));
}

#[tokio::test]
async fn unparseable_deployment_response_warns_against_duplicate_creation() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_string("unexpected; dummy-credential"))
        .expect(1)
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .deploy(&json!({"title":"Example","content":"<html></html>"}))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("may already have succeeded"));
    assert!(!error.to_string().contains("dummy-credential"));
}

#[tokio::test]
async fn gateway_failure_warns_about_uncertain_write_and_does_not_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(504).set_body_string("secret-server-body"))
        .expect(1)
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .deploy(&json!({"title":"Example","content":"<html></html>"}))
        .await
        .err()
        .unwrap();
    assert!(error.to_string().contains("HTTP 504"));
    assert!(error.to_string().contains("may already have succeeded"));
    assert!(!error.to_string().contains("secret-server-body"));
}

#[tokio::test]
async fn create_privacy_is_conditionally_updated_and_verified() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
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
            let mode = if state.load(Ordering::SeqCst) { "owner" } else { "org" };
            ResponseTemplate::new(200).set_body_json(json!({
                "version":"perm-1","read":{"mode":mode,"users":[]},"assignableReadModes":["owner","org"]
            }))
        }
    }).expect(3).mount(&server).await;
    ApiClient::mock(&server.uri())
        .ensure_private(ID)
        .await
        .unwrap();
    assert!(changed.load(Ordering::SeqCst));
}

#[tokio::test]
async fn outside_content_refusal_is_explained_without_echoing_the_body() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "error":"server text with Bearer dummy-credential","reason":"client_update_required"
        })))
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .detail(ID, None)
        .await
        .err()
        .unwrap();
    assert!(matches!(error, Error::OutsideContent));
    assert_eq!(error.code(), "outside_content_restricted");
    assert!(!error.to_string().contains("dummy-credential"));
}

#[tokio::test]
async fn other_forbidden_responses_stay_permission_denied() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403).set_body_string("not json"))
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .detail(ID, None)
        .await
        .err()
        .unwrap();
    assert_eq!(error.code(), "permission_denied");
}
