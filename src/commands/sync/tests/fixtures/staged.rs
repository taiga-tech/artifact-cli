//! A source too large for one request and its mock service.
use crate::commands::{sync::publish, Context};
use crate::{
    config::{Project, State},
    files::collect,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use tempfile::TempDir;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

pub(in crate::commands) const ID: &str = "11111111-1111-4111-8111-111111111111";
pub(in crate::commands) const PAGE: &str = "<!doctype html><title>Big</title>";

pub(in crate::commands) fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

pub(in crate::commands) fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// 17 MiB of text: more than one direct request can carry.
pub(in crate::commands) fn big() -> String {
    "x".repeat(17 * 1024 * 1024)
}

pub(in crate::commands) fn source() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("index.html"), PAGE).unwrap();
    fs::write(directory.path().join("big.txt"), big()).unwrap();
    directory
}

pub(in crate::commands) fn initialized() -> TempDir {
    let directory = source();
    let project = Project::for_source(directory.path(), ID.into(), Some("Big".into())).unwrap();
    project.save_new().unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes))
        .unwrap();
    directory
}

pub(in crate::commands) fn push_options(
    directory: &TempDir,
    dry_run: bool,
) -> publish::PushOptions {
    publish::PushOptions {
        artifact: Some(ID.into()),
        source: Some(directory.path().to_owned()),
        title: None,
        label: None,
        base_version: None,
        dry_run,
        resend_attempt: None,
        declaration: None,
    }
}

pub(in crate::commands) async fn mount_detail(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Big","favicon":"*"})),
        )
        .mount(server)
        .await;
}

pub(in crate::commands) async fn mount_prepare(server: &MockServer, missing: &[String]) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/prepare"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"missing":missing})),
        )
        .mount(server)
        .await;
}

pub(in crate::commands) async fn mount_upload_echo(server: &MockServer, hash: &str, size: usize) {
    Mock::given(method("POST"))
        .and(path("/api/frame/upload"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"files":[{"path":"big.txt","sha256":hash,"size":size}]})),
        )
        .mount(server)
        .await;
}

pub(in crate::commands) async fn mount_deploy(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .mount(server)
        .await;
}

/// The bodies of the POSTs sent, in order, by path.
pub(in crate::commands) async fn posts(server: &MockServer) -> Vec<(String, Value)> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .map(|request| {
            (
                request.url.path().to_owned(),
                serde_json::from_slice(&request.body).unwrap(),
            )
        })
        .collect()
}
