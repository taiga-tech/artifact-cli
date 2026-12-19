use crate::commands::{sync::diff, Context};
use crate::{
    config::{Project, State},
    files::collect,
};
use serde_json::json;
use std::fs;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const PAGE: &str = "<!doctype html><title>Page</title>";
/// Latin-1 text: valid `text/plain`, not valid UTF-8.
const NOTES: &[u8] = b"caf\xe9";

#[tokio::test]
async fn remote_diff_accepts_files_that_pull_accepts() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1","live":"v1","title":"Example","assetToken":"asset-token",
            "files":[
                {"path":"index.html","contentType":"text/html","size":PAGE.len()},
                {"path":"notes.txt","contentType":"text/plain","size":NOTES.len()}
            ]
        })))
        .mount(&server)
        .await;
    Mock::given(path("/_f/v1/_src/index.html"))
        .respond_with(ResponseTemplate::new(200).set_body_string(PAGE))
        .mount(&server)
        .await;
    Mock::given(path("/_f/v1/_src/notes.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(NOTES))
        .mount(&server)
        .await;
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("index.html"), PAGE).unwrap();
    let project = Project::for_source(directory.path(), ID.into(), None).unwrap();
    project.save_new().unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes))
        .unwrap();
    let context = Context {
        config_dir: None,
        test_base: Some(server.uri()),
    };
    let result = diff::diff_remote(&context, directory.path()).await.unwrap();
    assert_eq!(
        result["changes"],
        json!({"changed":true,"added":[],"modified":[],"deleted":["notes.txt"]})
    );
}
