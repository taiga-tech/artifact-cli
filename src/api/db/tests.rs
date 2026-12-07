use crate::api::*;
use serde_json::json;
use wiremock::{
    matchers::{body_json, method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn collections_and_document_ids_are_validated() {
    for ok in [
        "tasks",
        "boards/b1/columns",
        "data/users/u_abc",
        "a.b~c:d@e+f-g_h",
    ] {
        assert!(validate_collection(ok).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "tasks/t1",
        "a/../b",
        "..",
        "a//b",
        "a b",
        "a/b/c/%2e",
        &"a/b/".repeat(6),
    ] {
        assert!(validate_collection(bad).is_err(), "{bad}");
    }
    assert!(validate_doc_id("t1").is_ok());
    for bad in ["", ".", "..", "a/b", "a?b", &"x".repeat(201)] {
        assert!(validate_doc_id(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn calls_carry_the_verb_level_and_version_requirement() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/frame/db/agent"))
        .and(body_json(json!({
            "slug": ID, "verb": "update",
            "args": {"path":"tasks/t1","data":{"done":true},"ifVersion":3},
            "asLevel": "view", "requireVersion": true
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"version":4,"usage":{"docs":1,"x":"s"}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let raw = ApiClient::mock(&server.uri())
        .db(
            ID,
            "update",
            json!({"path":"tasks/t1","data":{"done":true},"ifVersion":3}),
            Some("view"),
            true,
        )
        .await
        .unwrap();
    assert_eq!(write_view(&raw), json!({"version":4,"usage":{"docs":1}}));
    assert!(ApiClient::mock(&server.uri())
        .db(ID, "get", json!({}), Some("owner"), false)
        .await
        .is_err());
}

#[tokio::test]
async fn database_errors_are_classified() {
    for (status, body, verb, code, exit) in [
        (
            409,
            json!({"error":{"code":"version_mismatch","version":5}}),
            "update",
            "version_conflict",
            4,
        ),
        (
            404,
            json!({"error":{"code":"not-found","asLevel":"view"}}),
            "get",
            "not_found",
            1,
        ),
        (
            404,
            json!({"error":{"code":"not_declared"}}),
            "get",
            "capability_not_declared",
            2,
        ),
        (503, json!({}), "set", "outcome_unknown", 5),
        (503, json!({}), "get", "service_unavailable", 6),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        let error = ApiClient::mock(&server.uri())
            .db(ID, verb, json!({}), None, false)
            .await
            .unwrap_err();
        assert_eq!(
            (error.code(), error.exit_code()),
            (code, exit),
            "{status} {verb}"
        );
        if code == "outcome_unknown" {
            assert!(error.as_json()["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("db get"));
        }
    }
}

#[tokio::test]
async fn whoami_returns_a_safe_person_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_json(json!({"slug":ID,"verb":"whoami","args":{}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"u_abc"})))
        .mount(&server)
        .await;
    assert_eq!(
        ApiClient::mock(&server.uri())
            .db_whoami(ID, None)
            .await
            .unwrap(),
        "u_abc"
    );
    let bad = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"../x"})))
        .mount(&bad)
        .await;
    assert!(ApiClient::mock(&bad.uri())
        .db_whoami(ID, None)
        .await
        .is_err());
}

#[test]
fn documents_keep_known_keys_and_pass_data_through() {
    let doc = json!({"id":"t1","data":{"any":["shape",1]},"version":2,"updatedAt":"2026-12-02","secret":"x"});
    assert_eq!(
        document_view(&doc),
        json!({"data":{"any":["shape",1]},"version":2,"updated_at":"2026-12-02"})
    );
}
