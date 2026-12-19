use crate::api::*;
use serde_json::json;
use wiremock::{
    matchers::{body_partial_json, method, path, query_param},
    Mock, MockServer, Request, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const ATTEMPT: &str = "22222222-2222-4222-8222-222222222222";

fn update() -> Value {
    json!({"slug":ID,"baseVersion":"v1","title":"Example","manifest":{}})
}

fn created() -> Value {
    json!({"title":"Example","manifest":{}})
}

async fn respond(template: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(template)
        .expect(1)
        .mount(&server)
        .await;
    server
}

fn query(request: &Request) -> Vec<(String, String)> {
    request.url.query_pairs().into_owned().collect()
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
    assert!(matches!(
        ApiClient::mock(&server.uri())
            .deploy(&update(), &Attempt::new())
            .await,
        Err(Error::Conflict)
    ));
}

#[tokio::test]
async fn every_send_carries_an_attempt_id_and_only_a_resend_is_marked() {
    let server =
        respond(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"}))).await;
    let attempt = Attempt::new();
    let deployed = ApiClient::mock(&server.uri())
        .deploy(&update(), &attempt)
        .await
        .unwrap();
    assert_eq!(deployed.attempt_id.as_deref(), Some(attempt.id().as_str()));
    assert!(!deployed.replayed);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(query(&requests[0]), [("attempt_id".into(), attempt.id())]);
}

#[tokio::test]
async fn a_resend_reuses_the_attempt_and_reports_a_replay() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(query_param("attempt_id", ATTEMPT))
        .and(query_param("resend", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v2","replayed":true})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let deployed = ApiClient::mock(&server.uri())
        .deploy(&update(), &Attempt::resend(ATTEMPT).unwrap())
        .await
        .unwrap();
    assert!(deployed.replayed);
    assert_eq!(deployed.version, "v2");
}

#[tokio::test]
async fn a_new_artifact_cannot_be_resent_and_nothing_is_sent() {
    let server = MockServer::start().await;
    let error = ApiClient::mock(&server.uri())
        .deploy(&created(), &Attempt::resend(ATTEMPT).unwrap())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Validation(_)));
    assert!(server.received_requests().await.unwrap().is_empty());
    assert!(Attempt::resend("not-a-uuid").is_err());
}

#[tokio::test]
async fn an_update_without_a_base_version_is_refused_before_sending() {
    let server = MockServer::start().await;
    let payload = json!({"slug":ID,"title":"Example","manifest":{}});
    for attempt in [Attempt::new(), Attempt::for_files()] {
        let error = ApiClient::mock(&server.uri())
            .deploy(&payload, &attempt)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Validation(_)), "{error:?}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn unparseable_response_is_an_unknown_outcome_with_the_attempt() {
    let server =
        respond(ResponseTemplate::new(200).set_body_string("unexpected; dummy-credential")).await;
    let attempt = Attempt::new();
    let error = ApiClient::mock(&server.uri())
        .deploy(&update(), &attempt)
        .await
        .unwrap_err();
    assert_eq!((error.code(), error.exit_code()), ("outcome_unknown", 5));
    let json = error.as_json();
    assert_eq!(json["error"]["attempt_id"], attempt.id());
    assert!(json["error"]["hint"]
        .as_str()
        .unwrap()
        .contains("--resend-attempt"));
    assert!(!json.to_string().contains("dummy-credential"));
}

#[tokio::test]
async fn gateway_and_unavailable_failures_are_unknown_outcomes_and_not_retried() {
    for status in [504, 503, 408] {
        let server =
            respond(ResponseTemplate::new(status).set_body_string("secret-server-body")).await;
        let error = ApiClient::mock(&server.uri())
            .deploy(&created(), &Attempt::new())
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                Error::OutcomeUnknown {
                    retry: crate::error::Retry::None,
                    ..
                }
            ),
            "HTTP {status}"
        );
        assert!(!error.as_json().to_string().contains("secret-server-body"));
    }
}

#[tokio::test]
async fn refusals_are_classified_and_not_retried() {
    let server = respond(
        ResponseTemplate::new(409)
            .insert_header("Retry-After", "5")
            .set_body_json(json!({"reason":"publish_settling"})),
    )
    .await;
    let error = ApiClient::mock(&server.uri())
        .deploy(&update(), &Attempt::new())
        .await
        .unwrap_err();
    assert_eq!((error.code(), error.exit_code()), ("publish_settling", 6));
    assert_eq!(error.as_json()["error"]["retry_after_seconds"], 5);

    let server = respond(ResponseTemplate::new(422).set_body_json(
        json!({"error":"this file belongs to the artifact's type and can't be changed here"}),
    ))
    .await;
    let error = ApiClient::mock(&server.uri())
        .deploy(&update(), &Attempt::new())
        .await
        .unwrap_err();
    assert_eq!((error.code(), error.exit_code()), ("type_file_locked", 2));
}
