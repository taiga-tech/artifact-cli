use crate::api::*;
use serde_json::json;
use wiremock::{
    matchers::{body_json, method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const TYPE: &str = "22222222-2222-4222-8222-222222222222";
const ID: &str = "11111111-1111-4111-8111-111111111111";
const KEY: &str = "33333333-3333-4333-8333-333333333333";

#[tokio::test]
async fn types_keep_valid_entries_and_drop_untrusted_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/frame/types"))
        .and(query_param("q", "design system"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"types":[
            {"slug":TYPE,"title":"Slides","description":"Decks","owner":{"email":"x@example.test"}},
            {"slug":"../escape","title":"Bad"}
        ]})))
        .expect(1)
        .mount(&server)
        .await;
    let listed = ApiClient::mock(&server.uri())
        .types(Some("design system"))
        .await
        .unwrap();
    assert_eq!(
        listed,
        json!({"types":[{"type_id":TYPE,"title":"Slides","description":"Decks"}],"skipped_entries":1})
    );
}

#[tokio::test]
async fn create_from_type_sends_idempotency_key_and_validates_response() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/types/{TYPE}/create")))
        .and(query_param("idempotency_key", KEY))
        .and(body_json(
            json!({"target_type_version":null,"title":"Deck"}),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v1","read":"owner","replayed":false})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let created = ApiClient::mock(&server.uri())
        .create_from_type(TYPE, "Deck", KEY)
        .await
        .unwrap();
    assert_eq!(created.artifact_id, ID);
    assert_eq!(created.version, "v1");
    assert_eq!(
        created.artifact_url,
        format!("https://claude.ai/artifact/{ID}")
    );
}

#[tokio::test]
async fn create_from_type_reports_incomplete_responses() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":"not-a-uuid"})))
        .mount(&server)
        .await;
    let client = ApiClient::mock(&server.uri());
    let error = client
        .create_from_type(TYPE, "Deck", KEY)
        .await
        .err()
        .unwrap();
    // The artifact may already exist, so the outcome is reported as unknown.
    assert!(matches!(
        error,
        Error::OutcomeUnknown {
            retry: crate::error::Retry::None,
            ..
        }
    ));
    assert_eq!(error.exit_code(), 5);
    assert!(client.create_from_type("../x", "Deck", KEY).await.is_err());
    assert!(client
        .create_from_type(TYPE, "Deck", "key&x=1")
        .await
        .is_err());
}
