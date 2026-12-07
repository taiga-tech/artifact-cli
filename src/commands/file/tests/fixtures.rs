//! Mock service shared by the file command tests.
use crate::cli::FileAction;
use crate::commands::Context;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

pub(in crate::commands) const ID: &str = "11111111-1111-4111-8111-111111111111";
pub(in crate::commands) const NOTES: &str = "one two two\n";
pub(in crate::commands) const TYPE_JS: &str = "console.log('type');";

pub(in crate::commands) fn sha(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(in crate::commands) fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

pub(in crate::commands) fn detail(version: &str) -> Value {
    json!({"ver":version,"live":version,"title":"Notes","favicon":"*","assetToken":"asset-token","files":[
        {"path":"index.html","contentType":"text/html","size":2,"sha256":sha("hi")},
        {"path":"notes.txt","contentType":"text/plain","size":NOTES.len(),"sha256":sha(NOTES)},
        {"path":"artifact-type/app.js","contentType":"text/javascript","size":TYPE_JS.len(),"sha256":sha(TYPE_JS),
         "src":{"slug":"t","ver":"t1"}}
    ]})
}

pub(in crate::commands) async fn serve(version: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(detail(version)))
        .mount(&server)
        .await;
    for (file, text) in [("notes.txt", NOTES), ("artifact-type/app.js", TYPE_JS)] {
        Mock::given(method("GET"))
            .and(path(format!("/_f/{version}/_src/{file}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(text))
            .mount(&server)
            .await;
    }
    server
}

pub(in crate::commands) async fn mount_deploy(server: &MockServer, version: &str) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":version})),
        )
        .mount(server)
        .await;
}

pub(in crate::commands) async fn posts(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

pub(in crate::commands) fn replace(
    path: &str,
    old: &str,
    new: &str,
    all: bool,
    dry_run: bool,
) -> FileAction {
    FileAction::Replace {
        target: ID.into(),
        path: path.into(),
        old: old.into(),
        new: new.into(),
        all,
        dry_run,
        label: None,
    }
}

pub(in crate::commands) fn patch(
    base: &str,
    put: Vec<String>,
    delete: Vec<&str>,
    split: bool,
    dry_run: bool,
) -> FileAction {
    FileAction::Patch {
        target: ID.into(),
        base_version: base.into(),
        put,
        delete: delete.into_iter().map(String::from).collect(),
        split,
        dry_run,
        label: None,
        copy_from: None,
        source_version: None,
        copy: Vec::new(),
    }
}
