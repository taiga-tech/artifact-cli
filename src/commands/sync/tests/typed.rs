//! Typed artifacts: files served from the artifact's type are never uploaded.
use crate::commands::sync::tests::fixtures::typed::*;
use crate::commands::{sync::publish, Context};
use crate::{
    config::{Project, State},
    error::Error,
    files::collect,
};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs};
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

#[tokio::test]
async fn push_uploads_only_the_artifacts_own_files() {
    let server = MockServer::start().await;
    let directory = typed_source();
    fs::write(directory.path().join("project/README.md"), "# Edited\n").unwrap();
    mount_detail(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .expect(1)
        .mount(&server)
        .await;
    let result = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap();
    assert_eq!(result["files"], 1);
    assert_eq!(result["type_files_excluded"], 2);
    assert_eq!(
        posted_manifest_paths(&server).await,
        vec!["project/README.md"]
    );
    let state = Project::required(directory.path())
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.base_version, "v2");
    assert_eq!(state.type_files, type_paths());
    assert_eq!(state.sha256, collect(directory.path()).unwrap().sha256);
}

#[tokio::test]
async fn push_refuses_an_edited_type_file_before_writing() {
    let server = MockServer::start().await;
    let directory = typed_source();
    fs::write(directory.path().join("index.html"), "<!doctype html><p>x").unwrap();
    mount_detail(&server).await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let error = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Validation(_)));
    assert!(error.to_string().contains("index.html"));
}

/// `init` + `--base-version`: no pulled hashes, and the live entry has no sha256.
#[tokio::test]
async fn push_refuses_a_type_file_it_cannot_verify() {
    let server = MockServer::start().await;
    let directory = typed_source();
    fs::remove_file(directory.path().join(".artifact-state.json")).unwrap();
    fs::write(directory.path().join("index.html"), "<!doctype html><p>x").unwrap();
    let mut live = detail();
    live["files"][0].as_object_mut().unwrap().remove("sha256");
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(live))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let mut options = push_options(&directory, false);
    options.base_version = Some("v1".into());
    let error = publish::push(&context(&server), options).await.unwrap_err();
    assert!(matches!(error, Error::Validation(_)));
    assert!(error.to_string().contains("index.html"));
}

#[tokio::test]
async fn dry_run_excludes_recorded_type_files_offline() {
    let directory = typed_source();
    let offline = Context {
        config_dir: None,
        test_base: None,
    };
    let result = publish::push(&offline, push_options(&directory, true))
        .await
        .unwrap();
    assert_eq!(result["paths"], json!(["project/README.md"]));
    assert_eq!(result["type_files_excluded"], 2);
    assert_eq!(result["raw_bytes"], README.len());
    fs::write(directory.path().join("artifact-type/app.js"), "changed").unwrap();
    assert!(publish::push(&offline, push_options(&directory, true))
        .await
        .is_err());
}

#[tokio::test]
async fn upload_without_own_files_is_refused_offline() {
    let directory = typed_source();
    fs::remove_dir_all(directory.path().join("project")).unwrap();
    let offline = Context {
        config_dir: None,
        test_base: None,
    };
    let error = publish::push(&offline, push_options(&directory, true))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("own files"));
}

#[tokio::test]
async fn deleting_a_type_file_locally_keeps_the_state_consistent() {
    let server = MockServer::start().await;
    let directory = typed_source();
    fs::remove_file(directory.path().join("artifact-type/app.js")).unwrap();
    mount_detail(&server).await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .expect(1)
        .mount(&server)
        .await;
    let result = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap();
    assert_eq!(result["local_state_saved"], true);
    let state = Project::required(directory.path())
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.base_version, "v2");
    assert_eq!(state.type_files, BTreeSet::from(["index.html".to_owned()]));
}

#[tokio::test]
async fn type_files_do_not_count_toward_the_upload_file_limit() {
    let offline = Context {
        config_dir: None,
        test_base: None,
    };
    // 300 type files plus one own file: the upload carries only the own file.
    let directory = typed_source();
    let mut types = type_paths();
    for n in 0..300 {
        let path = format!("artifact-type/i18n/{n}.js");
        fs::create_dir_all(directory.path().join("artifact-type/i18n")).unwrap();
        fs::write(directory.path().join(&path), "x").unwrap();
        types.insert(path);
    }
    let project = Project::required(directory.path()).unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes).with_type_files(types))
        .unwrap();
    let result = publish::push(&offline, push_options(&directory, true))
        .await
        .unwrap();
    assert_eq!(result["files"], 1);
    assert_eq!(result["type_files_excluded"], 302);
    // The same files as an ordinary artifact exceed the per-upload limit.
    fs::remove_file(directory.path().join(".artifact-state.json")).unwrap();
    let error = publish::push(&offline, push_options(&directory, true))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("at most 256 files"));
}

#[tokio::test]
async fn untouched_type_files_are_excluded_after_the_type_moves_on() {
    // The live version serves a newer type release than the pulled copy.
    let server = MockServer::start().await;
    let directory = typed_source();
    fs::write(directory.path().join("project/README.md"), "# Edited\n").unwrap();
    let mut live = detail();
    live["files"][0]["sha256"] = json!(sha("<!doctype html><title>Newer type</title>"));
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(live))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .expect(1)
        .mount(&server)
        .await;
    let result = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap();
    assert_eq!(result["type_files_excluded"], 2);
    assert_eq!(
        posted_manifest_paths(&server).await,
        vec!["project/README.md"]
    );
}

/// Details that omit `files`: the type markers appear only in `_files.json`.
#[tokio::test]
async fn push_excludes_type_files_found_only_in_the_version_file_list() {
    let server = MockServer::start().await;
    let directory = typed_source();
    fs::write(directory.path().join("project/README.md"), "# Edited\n").unwrap();
    let mut bare = detail();
    bare.as_object_mut().unwrap().remove("files");
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(bare))
        .mount(&server)
        .await;
    let listed: serde_json::Map<String, Value> = detail()["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            let mut entry = file.clone();
            let path = entry.as_object_mut().unwrap().remove("path").unwrap();
            (path.as_str().unwrap().to_owned(), entry)
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/_f/v1/_files.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ver":"v1","files":listed})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .expect(1)
        .mount(&server)
        .await;
    let result = publish::push(&context(&server), push_options(&directory, false))
        .await
        .unwrap();
    assert_eq!(result["type_files_excluded"], 2);
    assert_eq!(
        posted_manifest_paths(&server).await,
        vec!["project/README.md"]
    );
}
