//! `file list|get|replace|patch` against a local HTTP fixture.
use super::{file_cmd, Context};
use crate::cli::FileAction;
use crate::error::Error;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

pub(super) const ID: &str = "11111111-1111-4111-8111-111111111111";
const NOTES: &str = "one two two\n";
const TYPE_JS: &str = "console.log('type');";

fn sha(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub(super) fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

fn detail(version: &str) -> Value {
    json!({"ver":version,"live":version,"title":"Notes","favicon":"*","assetToken":"asset-token","files":[
        {"path":"index.html","contentType":"text/html","size":2,"sha256":sha("hi")},
        {"path":"notes.txt","contentType":"text/plain","size":NOTES.len(),"sha256":sha(NOTES)},
        {"path":"artifact-type/app.js","contentType":"text/javascript","size":TYPE_JS.len(),"sha256":sha(TYPE_JS),
         "src":{"slug":"t","ver":"t1"}}
    ]})
}

pub(super) async fn serve(version: &str) -> MockServer {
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

pub(super) async fn mount_deploy(server: &MockServer, version: &str) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":version})),
        )
        .mount(server)
        .await;
}

pub(super) async fn posts(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|request| request.method.as_str() == "POST")
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

pub(super) fn replace(path: &str, old: &str, new: &str, all: bool, dry_run: bool) -> FileAction {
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

pub(super) fn patch(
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
    }
}

#[tokio::test]
async fn list_marks_files_that_belong_to_the_type() {
    let server = serve("v1").await;
    let result = file_cmd::run(
        &context(&server),
        FileAction::List {
            target: ID.into(),
            version: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(result["version"], "v1");
    let locked: Vec<_> = result["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|file| file["type_managed"] == true)
        .map(|file| file["path"].as_str().unwrap())
        .collect();
    assert_eq!(locked, ["artifact-type/app.js"]);
}

#[tokio::test]
async fn replace_patches_one_file_against_the_version_it_read() {
    let server = serve("v1").await;
    mount_deploy(&server, "v2").await;
    let result = file_cmd::run(
        &context(&server),
        replace("notes.txt", "one", "1", false, false),
    )
    .await
    .unwrap();
    assert_eq!(result["base_version"], "v1");
    assert_eq!(result["version"], "v2");
    let body = &posts(&server).await[0];
    assert_eq!(body["mode"], "patch");
    assert_eq!(body["baseVersion"], "v1");
    assert_eq!(
        body["title"], "Notes",
        "a patch must not rename the artifact"
    );
    assert_eq!(body["favicon"], "*");
    assert_eq!(body["manifest"].as_object().unwrap().len(), 1);
    assert_eq!(body["manifest"]["notes.txt"]["content"], "1 two two\n");
    assert!(body.get("force").is_none());
}

#[tokio::test]
async fn replace_refuses_unsafe_edits_before_sending_anything() {
    let server = serve("v1").await;
    mount_deploy(&server, "v2").await;
    for (action, why) in [
        (
            replace("notes.txt", "absent", "x", false, false),
            "no match",
        ),
        (replace("notes.txt", "two", "2", false, false), "ambiguous"),
        (
            replace("notes.txt", "one", "one", false, false),
            "no change",
        ),
        (replace("notes.txt", "", "x", false, false), "empty"),
        (
            replace("artifact-type/app.js", "type", "own", false, false),
            "type file",
        ),
    ] {
        let error = file_cmd::run(&context(&server), action).await.unwrap_err();
        assert!(matches!(error, Error::Validation(_)), "{why}");
    }
    assert!(posts(&server).await.is_empty());
}

#[tokio::test]
async fn replace_all_and_dry_run() {
    let server = serve("v1").await;
    mount_deploy(&server, "v2").await;
    let dry = file_cmd::run(
        &context(&server),
        replace("notes.txt", "two", "2", true, true),
    )
    .await
    .unwrap();
    assert_eq!(dry["replacements"], 2);
    assert_eq!(dry["remote_written"], false);
    assert!(posts(&server).await.is_empty());
    file_cmd::run(
        &context(&server),
        replace("notes.txt", "two", "2", true, false),
    )
    .await
    .unwrap();
    assert_eq!(
        posts(&server).await[0]["manifest"]["notes.txt"]["content"],
        "one 2 2\n"
    );
}

#[tokio::test]
async fn a_conflict_stops_the_edit_and_points_to_a_fresh_pull() {
    let server = serve("v1").await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(409).set_body_json(json!({"error":"version_conflict"})))
        .mount(&server)
        .await;
    let error = file_cmd::run(
        &context(&server),
        replace("notes.txt", "one", "1", false, false),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, Error::Conflict), "{error:?}");
    assert_eq!(error.exit_code(), 4);
    assert!(error.to_string().contains("new directory"));
}

#[tokio::test]
async fn patch_sends_deletes_as_null_and_keeps_other_files_out_of_the_body() {
    let server = serve("v1").await;
    mount_deploy(&server, "v2").await;
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("extra.txt"), "extra").unwrap();
    let local = dir.path().join("extra.txt").display().to_string();
    let result = file_cmd::run(
        &context(&server),
        patch(
            "v1",
            vec![format!("extra.txt={local}")],
            vec!["notes.txt"],
            false,
            false,
        ),
    )
    .await
    .unwrap();
    assert_eq!(result["applied_versions"], json!(["v2"]));
    let body = &posts(&server).await[0];
    assert_eq!(body["baseVersion"], "v1");
    assert_eq!(body["manifest"]["notes.txt"], Value::Null);
    assert_eq!(body["manifest"]["extra.txt"]["content"], "extra");
    assert_eq!(body["manifest"].as_object().unwrap().len(), 2);
}

#[tokio::test]
async fn patch_rejects_type_files_index_deletion_and_dry_runs_offline_of_writes() {
    let server = serve("v1").await;
    mount_deploy(&server, "v2").await;
    for delete in ["artifact-type/app.js", "index.html"] {
        let error = file_cmd::run(
            &context(&server),
            patch("v1", vec![], vec![delete], false, false),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, Error::Validation(_)), "{delete}");
    }
    let dry = file_cmd::run(
        &context(&server),
        patch("v1", vec![], vec!["notes.txt"], false, true),
    )
    .await
    .unwrap();
    assert_eq!(dry["remote_written"], false);
    assert!(posts(&server).await.is_empty());
}

#[tokio::test]
async fn an_unknown_outcome_never_suggests_resending_a_full_push() {
    let server = serve("v1").await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let error = file_cmd::run(
        &context(&server),
        replace("notes.txt", "one", "1", false, false),
    )
    .await
    .unwrap_err();
    let json = error.as_json();
    assert!(json["error"]["attempt_id"].is_string());
    assert!(json["error"]["hint"]
        .as_str()
        .unwrap()
        .contains("do not use push --resend-attempt"));
}

#[tokio::test]
async fn get_writes_only_a_new_file_and_reports_the_version() {
    let server = serve("v1").await;
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("notes.txt");
    let get = |output: Option<std::path::PathBuf>| FileAction::Get {
        target: ID.into(),
        path: "notes.txt".into(),
        version: Some("v1".into()),
        output,
    };
    let inline = file_cmd::run(&context(&server), get(None)).await.unwrap();
    assert_eq!(inline["content"], NOTES);
    assert_eq!(inline["version"], "v1");
    assert_eq!(inline["sha256"], sha(NOTES));
    file_cmd::run(&context(&server), get(Some(output.clone())))
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&output).unwrap(), NOTES);
    let error = file_cmd::run(&context(&server), get(Some(output.clone())))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Validation(_)));
    #[cfg(unix)]
    {
        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&output, &link).unwrap();
        assert!(file_cmd::run(&context(&server), get(Some(link)))
            .await
            .is_err());
    }
}

/// Details that omit `files`: the type marker only appears in `_files.json`.
#[tokio::test]
async fn type_files_are_rejected_even_when_the_details_omit_the_file_list() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"ver":"v1","live":"v1","title":"Notes","favicon":"*","assetToken":"asset-token"}),
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/_f/v1/_files.json"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"ver":"v1","files":{
                "index.html":{"contentType":"text/html","size":2,"sha256":sha("hi")},
                "notes.txt":{"contentType":"text/plain","size":NOTES.len(),"sha256":sha(NOTES)},
                "artifact-type/app.js":{"contentType":"text/javascript","size":TYPE_JS.len(),
                    "sha256":sha(TYPE_JS),"src":{"slug":"t","ver":"t1"}}
            }})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/_f/v1/_src/artifact-type/app.js"))
        .respond_with(ResponseTemplate::new(200).set_body_string(TYPE_JS))
        .mount(&server)
        .await;
    mount_deploy(&server, "v2").await;
    let replaced = file_cmd::run(
        &context(&server),
        replace("artifact-type/app.js", "type", "own", false, false),
    )
    .await
    .unwrap_err();
    assert!(
        replaced
            .to_string()
            .contains("belong to the artifact's type"),
        "{replaced:?}"
    );
    let patched = file_cmd::run(
        &context(&server),
        patch("v1", vec![], vec!["artifact-type/app.js"], false, false),
    )
    .await
    .unwrap_err();
    assert!(
        patched
            .to_string()
            .contains("belong to the artifact's type"),
        "{patched:?}"
    );
    assert!(posts(&server).await.is_empty());
}

#[tokio::test]
async fn a_replace_all_that_would_exceed_16_mib_is_refused_before_building_it() {
    let server = serve("v1").await;
    mount_deploy(&server, "v2").await;
    let huge = "x".repeat(crate::files::MAX_BYTES);
    let error = file_cmd::run(
        &context(&server),
        replace("notes.txt", "two", &huge, true, false),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("16 MiB"), "{error}");
    assert!(posts(&server).await.is_empty());
}
