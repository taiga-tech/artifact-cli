//! A 2xx answer that does not show what a write did is an unknown outcome.
use crate::api::*;
use crate::error::Error;
use serde_json::{json, Value};
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";
const ASSET: &str = "0123456789abcdef0123456789abcdef";

async fn answering(route: String, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn unknown(error: Error, hint: &str) {
    assert_eq!((error.code(), error.exit_code()), ("outcome_unknown", 5));
    let json = error.as_json();
    let text = json["error"]["hint"].as_str().unwrap();
    assert!(text.starts_with("Do not rerun"), "{text}");
    assert!(text.contains(hint), "{text}");
}

#[tokio::test]
async fn a_rename_without_a_version_is_unknown() {
    for body in [json!({}), json!({"title":"New"}), json!({"version":"../x"})] {
        let server = answering(format!("/api/frame/retitle/{ID}"), body).await;
        let error = ApiClient::mock(&server.uri())
            .retitle(ID, "New")
            .await
            .unwrap_err();
        unknown(error, "history");
    }
}

#[tokio::test]
async fn single_database_writes_without_a_version_are_unknown() {
    for verb in ["set", "update", "str_replace"] {
        for body in [json!({}), json!({"version":null}), json!({"version":"3"})] {
            let server = answering("/api/frame/db/agent".into(), body).await;
            let error = ApiClient::mock(&server.uri())
                .db(ID, verb, json!({"path":"c/d"}), None, false)
                .await
                .unwrap_err();
            unknown(error, "db get");
        }
    }
}

#[tokio::test]
async fn a_database_batch_must_answer_for_every_operation() {
    let ops = json!({"ops":[{"op":"set","path":"c/a"},{"op":"delete","path":"c/b"}]});
    for body in [
        json!({}),
        json!({"results":[]}),
        json!({"results":[{"version":1}]}),
        json!({"results":[{"version":1},{}, {"version":2}]}),
        json!({"results":[{}, {}]}),
        json!({"results":[1, {}]}),
    ] {
        let server = answering("/api/frame/db/agent".into(), body).await;
        let error = ApiClient::mock(&server.uri())
            .db(ID, "batch", ops.clone(), None, false)
            .await
            .unwrap_err();
        unknown(error, "db get");
    }
    // A delete in a batch needs no version of its own.
    let server = answering(
        "/api/frame/db/agent".into(),
        json!({"results":[{"version":1},{}]}),
    )
    .await;
    assert!(ApiClient::mock(&server.uri())
        .db(ID, "batch", ops, None, false)
        .await
        .is_ok());
}

#[tokio::test]
async fn asset_copy_must_return_every_new_asset() {
    let one = json!({"opaque_id":ASSET,"from_id":ASSET});
    let wrong = [
        json!({}),
        json!({"assets":[]}),
        json!({"assets":[one.clone(), one.clone()]}),
        json!({"assets":[{"opaque_id":"../x"}]}),
    ];
    for body in wrong {
        let server = answering(format!("/api/frame/blob/{ID}/agent-copy"), body).await;
        let error = ApiClient::mock(&server.uri())
            .copy_assets(ID, OTHER, &[ASSET.to_owned()])
            .await
            .unwrap_err();
        unknown(error, "assets list");
    }
}

#[tokio::test]
async fn asset_delete_must_say_it_deleted() {
    for body in [
        json!({}),
        json!({"deleted":false}),
        json!({"deleted":"yes"}),
    ] {
        let server = answering(format!("/api/frame/blob/{ID}/{ASSET}/agent-delete"), body).await;
        let error = ApiClient::mock(&server.uri())
            .delete_asset(ID, ASSET)
            .await
            .unwrap_err();
        unknown(error, "assets list");
    }
}

#[tokio::test]
async fn an_incomplete_upload_answer_checks_the_asset_list() {
    for body in [
        json!({}),
        json!({"url":"/_blob/x"}),
        json!({"opaque_id":"bad"}),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!("/api/frame/blob/{ID}/agent-upload")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
        let error = ApiClient::mock(&server.uri())
            .upload_asset(ID, b"x".to_vec(), "text/plain")
            .await
            .unwrap_err();
        unknown(error, "assets list");
    }
}
