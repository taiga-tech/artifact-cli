use crate::api::*;
use crate::error::Retry;
use serde_json::json;
use sha2::{Digest, Sha256};
use wiremock::{
    matchers::{body_json, header, method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const OTHER: &str = "22222222-2222-4222-8222-222222222222";
const ASSET: &str = "0123456789abcdef0123456789abcdef";
const ASSET2: &str = "fedcba9876543210fedcba9876543210";

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[tokio::test]
async fn listing_follows_cursors_and_keeps_known_fields() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/blob/{ID}/agent-list")))
        .and(body_json(json!({"limit":100})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "assets":[{"opaque_id":ASSET,"url":format!("/_blob/{ASSET}"),"size_bytes":3,
                "content_type":"image/png","sha256":"aa","uploader":"private@example.test"},
                {"opaque_id":"../x"}],
            "usage":{"files":2,"max_files":100,"bytes":9,"max_bytes":1000,"owner":"secret"},
            "next":"c2"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/blob/{ID}/agent-list")))
        .and(body_json(json!({"limit":100,"after":"c2"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "assets":[{"opaque_id":ASSET2,"size_bytes":6}],
            "usage":{"files":2,"max_files":100,"bytes":9,"max_bytes":1000}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let list = ApiClient::mock(&server.uri())
        .list_assets(ID)
        .await
        .unwrap();
    assert_eq!(list["assets"].as_array().unwrap().len(), 2);
    assert_eq!(list["assets"][0]["asset_id"], ASSET);
    assert_eq!(list["skipped_entries"], 1);
    assert_eq!(
        list["usage"],
        json!({"files":2,"max_files":100,"bytes":9,"max_bytes":1000})
    );
    let text = list.to_string();
    assert!(!text.contains("private@example.test") && !text.contains("secret"));
}

#[tokio::test]
async fn a_repeated_cursor_stops_the_listing() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"assets":[],"next":"same"})))
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .list_assets(ID)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)));
}

#[tokio::test]
async fn upload_sends_raw_bytes_and_checks_the_stored_hash() {
    let server = MockServer::start().await;
    let bytes = b"\x89PNG data".to_vec();
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/blob/{ID}/agent-upload")))
        .and(header("content-type", "image/png"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "opaque_id":ASSET,"url":format!("/_blob/{ASSET}"),"size_bytes":bytes.len(),
            "content_type":"image/png","sha256":sha(&bytes)
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = ApiClient::mock(&server.uri());
    let asset = client
        .upload_asset(ID, bytes.clone(), "image/png")
        .await
        .unwrap();
    assert_eq!(asset["asset_id"], ASSET);
    let request = &server.received_requests().await.unwrap()[0];
    assert_eq!(request.body, bytes);

    let mismatch = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"opaque_id":ASSET,"sha256":"00"})),
        )
        .mount(&mismatch)
        .await;
    // The upload was accepted, so the stored asset exists whatever its hash.
    let error = ApiClient::mock(&mismatch.uri())
        .upload_asset(ID, bytes, "image/png")
        .await
        .unwrap_err();
    assert!(
        matches!(
            error,
            Error::OutcomeUnknown {
                retry: Retry::CheckAssets,
                ..
            }
        ),
        "{error:?}"
    );
    // SVG is sanitized by the service, so a different stored hash is expected.
    for content_type in ["image/svg+xml", "Image/SVG+XML; charset=utf-8"] {
        let svg = ApiClient::mock(&mismatch.uri())
            .upload_asset(ID, b"<svg/>".to_vec(), content_type)
            .await
            .unwrap();
        assert_eq!(svg["sanitized"], true);
    }
}

#[tokio::test]
async fn fetch_uses_the_asset_token_and_verifies_the_bytes() {
    let server = MockServer::start().await;
    let bytes = b"asset bytes".to_vec();
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","assetToken":"asset-token"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/_f/v1/_blob/{ASSET}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.clone()))
        .mount(&server)
        .await;
    let client = ApiClient::mock(&server.uri());
    let fetched = client
        .fetch_asset(ID, ASSET, bytes.len() as u64, &sha(&bytes))
        .await
        .unwrap();
    assert_eq!(fetched, bytes);
    let requests = server.received_requests().await.unwrap();
    let blob = requests
        .iter()
        .find(|r| r.url.path().contains("_blob"))
        .unwrap();
    assert!(blob.headers.get("authorization").is_none());
    assert!(blob.url.query().unwrap().contains("__frame_t=asset-token"));
    assert!(client
        .fetch_asset(ID, ASSET, bytes.len() as u64, &"0".repeat(64))
        .await
        .is_err());
    assert!(client
        .fetch_asset(ID, ASSET, 999, &sha(&bytes))
        .await
        .is_err());
}

#[tokio::test]
async fn copy_and_delete_validate_and_report() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/blob/{ID}/agent-copy")))
        .and(body_json(json!({"from":OTHER,"ids":[ASSET]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"assets":[
            {"from_id":ASSET,"opaque_id":ASSET2,"url":format!("/_blob/{ASSET2}")}
        ]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/blob/{ID}/{ASSET}/agent-delete")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"deleted":true})))
        .expect(1)
        .mount(&server)
        .await;
    let client = ApiClient::mock(&server.uri());
    let copied = client
        .copy_assets(ID, OTHER, &[ASSET.into()])
        .await
        .unwrap();
    assert_eq!(copied["copied"][0]["from_id"], ASSET);
    assert_eq!(copied["copied"][0]["asset_id"], ASSET2);
    assert!(client.delete_asset(ID, ASSET).await.unwrap());
    assert!(client.copy_assets(ID, ID, &[ASSET.into()]).await.is_err());
    assert!(client.copy_assets(ID, OTHER, &[]).await.is_err());
    let eleven: Vec<String> = (0..11).map(|_| ASSET.into()).collect();
    assert!(client.copy_assets(ID, OTHER, &eleven).await.is_err());
    assert!(client.delete_asset(ID, "ABCDEF").await.is_err());
}

#[tokio::test]
async fn failed_writes_point_to_the_asset_list() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .upload_asset(ID, b"x".to_vec(), "text/plain")
        .await
        .unwrap_err();
    assert_eq!(error.code(), "outcome_unknown");
    assert!(error.as_json()["error"]["hint"]
        .as_str()
        .unwrap()
        .contains("assets list"));
}
