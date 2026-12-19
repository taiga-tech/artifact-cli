//! `assets` commands: local file checks, partial uploads and safe downloads.
use crate::cli::AssetAction;
use crate::commands::assets::{check_file, content_type, run};
use crate::commands::Context;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const ASSET: &str = "0123456789abcdef0123456789abcdef";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

#[test]
fn content_types_come_from_the_extension_or_an_explicit_type() {
    assert_eq!(content_type(Path::new("a.PNG"), None).unwrap(), "image/png");
    assert_eq!(
        content_type(Path::new("a.svg"), None).unwrap(),
        "image/svg+xml"
    );
    assert!(content_type(Path::new("a.exe"), None).is_err());
    assert!(content_type(Path::new("noext"), None).is_err());
    assert_eq!(
        content_type(Path::new("a.exe"), Some("application/octet-stream")).unwrap(),
        "application/octet-stream"
    );
    for bad in ["text", "a/b\r\nx: y", "/plain"] {
        assert!(
            content_type(Path::new("a.txt"), Some(bad)).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn only_regular_files_of_an_accepted_size_are_uploaded() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.png");
    fs::write(&file, b"png").unwrap();
    assert_eq!(check_file(&file, "image/png").unwrap(), 3);
    let empty = dir.path().join("empty.png");
    fs::write(&empty, b"").unwrap();
    assert!(check_file(&empty, "image/png").is_err());
    let svg = dir.path().join("big.svg");
    fs::write(&svg, vec![b'a'; 2 * 1024 * 1024 + 1]).unwrap();
    assert!(check_file(&svg, "image/svg+xml").is_err());
    assert!(check_file(&svg, "image/svg+xml; charset=utf-8").is_err());
    assert!(check_file(&svg, "text/plain").is_ok());
    assert!(check_file(dir.path(), "text/plain").is_err());
    assert!(check_file(&dir.path().join("missing.png"), "image/png").is_err());
    #[cfg(unix)]
    {
        let link = dir.path().join("link.png");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(check_file(&link, "image/png").is_err());
    }
}

#[tokio::test]
async fn an_invalid_file_stops_the_upload_before_anything_is_sent() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("a.png");
    fs::write(&good, b"png").unwrap();
    let action = AssetAction::Upload {
        target: ID.into(),
        files: vec![good, dir.path().join("b.exe")],
        content_type: None,
    };
    assert!(run(&context(&server), action).await.is_err());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_second_upload_reports_the_first() {
    let server = MockServer::start().await;
    let first = b"first".to_vec();
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "opaque_id":ASSET,"sha256":format!("{:x}", Sha256::digest(&first))
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(413))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = ["a.txt", "b.txt"]
        .iter()
        .map(|name| dir.path().join(name))
        .collect();
    fs::write(&files[0], &first).unwrap();
    fs::write(&files[1], b"second").unwrap();
    let action = AssetAction::Upload {
        target: ID.into(),
        files,
        content_type: None,
    };
    let error = run(&context(&server), action).await.unwrap_err();
    let result = error.as_json();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(result["ok"], false);
    assert_eq!(result["uploaded"][0]["asset_id"], ASSET);
    assert_eq!(result["error"]["code"], "remote_error");
}

#[tokio::test]
async fn an_unknown_second_upload_exits_as_an_unknown_outcome() {
    let server = MockServer::start().await;
    let first = b"first".to_vec();
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "opaque_id":ASSET,"sha256":format!("{:x}", Sha256::digest(&first))
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = ["a.txt", "b.txt"]
        .iter()
        .map(|name| dir.path().join(name))
        .collect();
    fs::write(&files[0], &first).unwrap();
    fs::write(&files[1], b"second").unwrap();
    let action = AssetAction::Upload {
        target: ID.into(),
        files: files.clone(),
        content_type: None,
    };
    let error = run(&context(&server), action)
        .await
        .expect_err("a partial upload is an error");
    assert_eq!(error.exit_code(), 5);
    let value = error.as_json();
    assert_eq!(value["ok"], false);
    assert_eq!(value["uploaded"].as_array().unwrap().len(), 1);
    assert_eq!(value["failed_file"], json!(files[1]));
    assert_eq!(value["error"]["code"], "outcome_unknown");
}

async fn download_server(served: &[u8], listed: &[u8]) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/blob/{ID}/agent-list")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"assets":[{
            "opaque_id":ASSET,"size_bytes":listed.len(),"sha256":format!("{:x}", Sha256::digest(listed))
        }]})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","assetToken":"token"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/_f/v1/_blob/{ASSET}")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(served.to_vec()))
        .mount(&server)
        .await;
    server
}

fn get(output: &Path) -> AssetAction {
    AssetAction::Get {
        target: ID.into(),
        asset: ASSET.into(),
        output: output.to_owned(),
    }
}

#[tokio::test]
async fn get_writes_a_verified_asset_to_a_new_file_only() {
    let server = download_server(b"bytes", b"bytes").await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.bin");
    let result = run(&context(&server), get(&output)).await.unwrap();
    assert_eq!(result["verified"], true);
    assert_eq!(fs::read(&output).unwrap(), b"bytes");
    // An existing file is never overwritten.
    assert!(run(&context(&server), get(&output)).await.is_err());
    assert_eq!(fs::read(&output).unwrap(), b"bytes");
}

#[tokio::test]
async fn a_corrupted_download_writes_nothing() {
    let server = download_server(b"tampered", b"original").await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("out.bin");
    assert!(run(&context(&server), get(&output)).await.is_err());
    assert!(!output.exists());
}
