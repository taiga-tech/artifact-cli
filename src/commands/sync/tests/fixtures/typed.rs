//! A pulled typed artifact and its mock service.
use crate::commands::{sync::publish, Context};
use crate::{
    config::{Project, State},
    files::collect,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs};
use tempfile::TempDir;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

pub(in crate::commands) const ID: &str = "11111111-1111-4111-8111-111111111111";
pub(in crate::commands) const TYPE: &str = "22222222-2222-4222-8222-222222222222";
pub(in crate::commands) const PAGE: &str = "<!doctype html><title>Type page</title>";
pub(in crate::commands) const RUNTIME: &str = "console.log('type runtime');";
pub(in crate::commands) const README: &str = "# Own content\n";

pub(in crate::commands) fn sha(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(in crate::commands) fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

pub(in crate::commands) fn type_paths() -> BTreeSet<String> {
    BTreeSet::from(["index.html".into(), "artifact-type/app.js".into()])
}

/// A pulled typed artifact: two type files and one own file, baseline v1.
pub(in crate::commands) fn typed_source() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir_all(directory.path().join("artifact-type")).unwrap();
    fs::create_dir_all(directory.path().join("project")).unwrap();
    fs::write(directory.path().join("index.html"), PAGE).unwrap();
    fs::write(directory.path().join("artifact-type/app.js"), RUNTIME).unwrap();
    fs::write(directory.path().join("project/README.md"), README).unwrap();
    let project = Project::for_source(directory.path(), ID.into(), Some("Typed".into())).unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project.save_new().unwrap();
    let state = State::new(&project.config, "v1".into(), hashes).with_type_files(type_paths());
    project.save_state(&state).unwrap();
    directory
}

pub(in crate::commands) fn detail() -> Value {
    let src = json!({"slug":TYPE,"ver":"t1"});
    json!({"ver":"v1","live":"v1","title":"Typed","favicon":"*","assetToken":"asset-token","files":[
        {"path":"index.html","contentType":"text/html","size":PAGE.len(),"sha256":sha(PAGE),"src":src},
        {"path":"artifact-type/app.js","contentType":"text/javascript","size":RUNTIME.len(),"sha256":sha(RUNTIME),"src":src},
        {"path":"project/README.md","contentType":"text/markdown","size":README.len(),"sha256":sha(README)}
    ]})
}

pub(in crate::commands) async fn mount_detail(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(detail()))
        .mount(server)
        .await;
}

pub(in crate::commands) fn push_options(
    directory: &TempDir,
    dry_run: bool,
) -> publish::PushOptions {
    publish::PushOptions {
        artifact: None,
        source: Some(directory.path().to_owned()),
        title: None,
        label: None,
        base_version: None,
        dry_run,
        resend_attempt: None,
        declaration: None,
    }
}

pub(in crate::commands) async fn posted_manifest_paths(server: &MockServer) -> Vec<String> {
    let requests = server.received_requests().await.unwrap();
    let post = requests
        .iter()
        .find(|r| r.method.as_str() == "POST")
        .unwrap();
    let body: Value = serde_json::from_slice(&post.body).unwrap();
    assert_eq!(body["mode"], "replace");
    body["manifest"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}
