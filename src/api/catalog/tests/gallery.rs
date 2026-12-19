use crate::api::*;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use wiremock::{
    matchers::{body_json, method, path, query_param},
    Mock, MockServer, Request, Respond, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";
const THIRD: &str = "33333333-3333-4333-8333-333333333333";

fn options(limit: u32, scope: Scope, pinned: bool) -> ListOptions {
    ListOptions {
        limit,
        scope,
        pinned,
        page_token: None,
    }
}

fn row(id: &str, starred: bool) -> Value {
    json!({"kind":"page","id":id,"rel":"mine","title":"T","starred":starred,
        "created_at":"2026-12-01T00:00:00Z","owner_account":"acct",
        "thumbImgURL":"https://secret.test/?token=private"})
}

async fn page(server: &MockServer, token: Option<&str>, rows: Value, next: Option<&str>) {
    let mut mock = Mock::given(method("GET")).and(path("/api/frame/artifacts"));
    if let Some(token) = token {
        mock = mock.and(query_param("page_token", token));
    }
    mock.respond_with(
        ResponseTemplate::new(200).set_body_json(json!({"artifacts":rows,"next_page_token":next})),
    )
    .with_priority(if token.is_some() { 1 } else { 5 })
    .expect(1)
    .mount(server)
    .await;
}

#[tokio::test]
async fn gallery_pages_until_the_limit_and_returns_the_next_token() {
    let server = MockServer::start().await;
    page(&server, None, json!([row(ID, false)]), Some("p2")).await;
    page(&server, Some("p2"), json!([row(OTHER, true)]), Some("p3")).await;
    let list = ApiClient::mock(&server.uri())
        .list_artifacts(&options(2, Scope::Mine, false))
        .await
        .unwrap();
    assert_eq!(list["source"], "artifacts");
    assert_eq!(list["artifacts"].as_array().unwrap().len(), 2);
    assert_eq!(list["artifacts"][1]["pinned"], true);
    assert_eq!(list["artifacts"][0]["updated_at"], "2026-12-01T00:00:00Z");
    assert_eq!(list["next_page_token"], "p3");
    assert!(!list.to_string().contains("secret.test"));
    let first = &server.received_requests().await.unwrap()[0];
    let query: Vec<(String, String)> = first.url.query_pairs().into_owned().collect();
    assert!(query.contains(&("rel".into(), "mine".into())));
    assert!(query.contains(&("limit".into(), "2".into())));
}

#[tokio::test]
async fn pinned_filter_skips_unpinned_deleted_and_malformed_rows() {
    let server = MockServer::start().await;
    let rows = json!([
        row(ID, false),
        row(OTHER, true),
        {"kind":"page","id":THIRD,"starred":true,"softDeleted":true},
        {"kind":"page","id":"../escape","starred":true},
        {"kind":"folder","id":THIRD,"starred":true}
    ]);
    page(&server, None, rows, None).await;
    let list = ApiClient::mock(&server.uri())
        .list_artifacts(&options(10, Scope::All, true))
        .await
        .unwrap();
    let artifacts = list["artifacts"].as_array().unwrap();
    assert_eq!(artifacts.len(), 1);
    assert_eq!(artifacts[0]["artifact_id"], OTHER);
    assert_eq!(list["skipped_entries"], 1);
    assert_eq!(list["next_page_token"], Value::Null);
}

#[tokio::test]
async fn a_repeated_page_token_stops_the_listing() {
    let server = MockServer::start().await;
    page(&server, None, json!([row(ID, false)]), Some("same")).await;
    Mock::given(method("GET"))
        .and(path("/api/frame/artifacts"))
        .and(query_param("page_token", "same"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"artifacts":[row(OTHER, false)],"next_page_token":"same"})),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .list_artifacts(&options(10, Scope::Mine, false))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)));
}

/// Pages whose rows are all filtered out, each with a fresh token.
struct EndlessFiltered(AtomicUsize);

impl Respond for EndlessFiltered {
    fn respond(&self, _: &Request) -> ResponseTemplate {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        let next = (n < 200).then(|| format!("p{n}"));
        ResponseTemplate::new(200).set_body_json(json!({
            "artifacts":[{"kind":"folder","id":ID}],"next_page_token":next
        }))
    }
}

#[tokio::test]
async fn a_listing_of_filtered_pages_stops_at_the_page_cap() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/frame/artifacts"))
        .respond_with(EndlessFiltered(AtomicUsize::new(0)))
        .mount(&server)
        .await;
    let list = ApiClient::mock(&server.uri())
        .list_artifacts(&options(10, Scope::Mine, false))
        .await
        .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 50);
    assert_eq!(list["artifacts"], json!([]));
    assert_eq!(list["truncated"], true);
    assert_eq!(list["next_page_token"], "p50");
}

#[tokio::test]
async fn an_unserved_gallery_falls_back_to_the_unpaged_listing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/frame/artifacts"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/frame/frames"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"frames":[
            {"slug":ID,"rel":"mine","title":"Mine"},
            {"slug":OTHER,"rel":"shared","title":"Shared"}
        ]})))
        .mount(&server)
        .await;
    let client = ApiClient::mock(&server.uri());
    let list = client
        .list_artifacts(&options(10, Scope::Shared, false))
        .await
        .unwrap();
    assert_eq!(list["source"], "frames");
    assert_eq!(list["artifacts"].as_array().unwrap().len(), 1);
    assert_eq!(list["artifacts"][0]["artifact_id"], OTHER);
    let pinned = client
        .list_artifacts(&options(10, Scope::All, true))
        .await
        .unwrap_err();
    assert!(matches!(pinned, Error::Validation(_)));
}

#[tokio::test]
async fn the_default_listing_keeps_the_unpaged_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/frame/frames"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"frames":[
            {"slug":ID,"rel":"mine","title":"Chat","source_surface":"chat","view_count":3}
        ]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/frame/artifacts"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let list = ApiClient::mock(&server.uri())
        .list_artifacts(&options(1000, Scope::All, false))
        .await
        .unwrap();
    assert_eq!(list["source"], "frames");
    assert_eq!(list["artifacts"][0]["source_surface"], "chat");
    assert_eq!(list["artifacts"][0]["view_count"], 3);
}

#[tokio::test]
async fn access_keeps_only_known_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/read/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "public":false,"contract":"1.2.0","capabilities":{"db":{"rules":["secret-rule"]},"user":{}},
            "assetToken":"asset-secret"
        })))
        .mount(&server)
        .await;
    let access = ApiClient::mock(&server.uri()).access(ID).await.unwrap();
    assert_eq!(
        access,
        json!({"public":false,"contract":"1.2.0","capabilities":["db","user"]})
    );
}

#[tokio::test]
async fn rename_and_pin_send_the_documented_requests() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/retitle/{ID}")))
        .and(body_json(json!({"title":"New"})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"title":"New","version":"v2"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    for verb in ["POST", "DELETE"] {
        Mock::given(method(verb))
            .and(path(format!("/api/frame/favorite/{ID}")))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = ApiClient::mock(&server.uri());
    let renamed = client.retitle(ID, "New").await.unwrap();
    assert_eq!(renamed["version"], "v2");
    assert_eq!(renamed["local_files_updated"], false);
    assert_eq!(client.set_pinned(ID, true).await.unwrap()["pinned"], true);
    assert_eq!(client.set_pinned(ID, false).await.unwrap()["pinned"], false);
}

#[tokio::test]
async fn failed_writes_report_an_unknown_outcome() {
    let server = MockServer::start().await;
    for (verb, route) in [
        ("POST", format!("/api/frame/retitle/{ID}")),
        ("POST", format!("/api/frame/favorite/{ID}")),
        ("DELETE", format!("/api/frame/{ID}")),
    ] {
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
    }
    let client = ApiClient::mock(&server.uri());
    for error in [
        client.retitle(ID, "New").await.unwrap_err(),
        client.set_pinned(ID, true).await.unwrap_err(),
        client.delete(ID).await.unwrap_err(),
    ] {
        assert_eq!((error.code(), error.exit_code()), ("outcome_unknown", 5));
        assert!(!error.as_json()["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("--resend-attempt"));
    }
    // A read is not a write: 503 stays a refusal.
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/read/{ID}")))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    assert_eq!(
        client.access(ID).await.unwrap_err().code(),
        "service_unavailable"
    );
}
