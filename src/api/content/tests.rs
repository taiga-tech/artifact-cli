use crate::api::*;
use serde_json::json;
use sha2::{Digest, Sha256};
use wiremock::{
    matchers::{method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";

#[tokio::test]
async fn snapshots_preserve_original_bytes_and_assets_receive_no_oauth_header() {
    let server = MockServer::start().await;
    let html = b"\xef\xbb\xbf<!doctype html><title>Original</title>".to_vec();
    let png = vec![137, 80, 78, 71, 0, 255];
    let files = [
        ("index.html", "text/html", html),
        ("assets/pixel.png", "image/png", png),
    ];
    let manifest: Vec<_> = files.iter().map(|(path, mime, bytes)| json!({
            "path":path,"contentType":mime,"size":bytes.len(),"sha256":format!("{:X}",Sha256::digest(bytes))
    })).collect();
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1","live":"v1","assetToken":"asset-secret","files":manifest,"fileCount":2
        })))
        .expect(1)
        .mount(&server)
        .await;
    for (file, _, bytes) in &files {
        Mock::given(method("GET"))
            .and(path(format!("/_f/v1/_src/{file}")))
            .and(query_param("__frame_t", "asset-secret"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.clone()))
            .expect(1)
            .mount(&server)
            .await;
    }
    let snapshot = ApiClient::mock(&server.uri())
        .snapshot(ID, None)
        .await
        .unwrap();
    assert_eq!(snapshot.assets.len(), 2);
    for (actual, (_, _, expected)) in snapshot.assets.iter().zip(&files) {
        assert_eq!(&actual.bytes, expected);
    }
    for request in server.received_requests().await.unwrap() {
        if request.url.path().starts_with("/_f/") {
            assert!(request.headers.get("authorization").is_none());
        }
    }
}

#[tokio::test]
async fn malicious_paths_are_rejected_before_any_asset_download() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1","assetToken":"asset-secret","files":[
                {"path":"index.html","contentType":"text/html"},
                {"path":"../outside.html","contentType":"text/html"}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    assert!(ApiClient::mock(&server.uri())
        .snapshot(ID, None)
        .await
        .is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn historical_manifest_is_complete_and_version_specific() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .and(query_param("ver", "v1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v2","assetToken":"secret","fileCount":1})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/_f/v1/_files.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v2","files":{"index.html":{"contentType":"text/html"}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        ApiClient::mock(&server.uri())
            .snapshot(ID, Some("v1"))
            .await,
        Err(Error::Protocol(_))
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn missing_multifile_manifest_never_falls_back_to_partial_html() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","assetToken":"secret","fileCount":2})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/_f/v1/_files.json"))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    assert!(ApiClient::mock(&server.uri())
        .snapshot(ID, None)
        .await
        .is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn changed_download_bytes_fail_checksum_validation() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1","assetToken":"secret","files":[{"path":"index.html","contentType":"text/html","sha256":"0".repeat(64)}]
        }))).expect(1).mount(&server).await;
    Mock::given(method("GET"))
        .and(path("/_f/v1/_src/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string("changed"))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        ApiClient::mock(&server.uri()).snapshot(ID, None).await,
        Err(Error::Protocol(_))
    ));
}
