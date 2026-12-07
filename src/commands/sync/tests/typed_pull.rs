//! Typed artifacts: pulling records which files belong to the type.
use crate::commands::sync::pull;
use crate::commands::sync::tests::fixtures::typed::{
    context, detail, mount_detail, type_paths, ID, PAGE, README, RUNTIME,
};
use crate::config::Project;
use serde_json::json;
use wiremock::{
    matchers::{method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

#[tokio::test]
async fn pull_records_type_files_in_the_baseline() {
    let server = MockServer::start().await;
    mount_detail(&server).await;
    for (file, text) in [
        ("index.html", PAGE),
        ("artifact-type/app.js", RUNTIME),
        ("project/README.md", README),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/_f/v1/_src/{file}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(text))
            .mount(&server)
            .await;
    }
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("typed");
    let result = pull::pull(&context(&server), ID, &destination, None)
        .await
        .unwrap();
    assert_eq!(result["files"], 3);
    assert_eq!(result["type_files"], 2);
    let state = Project::required(&destination)
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.type_files, type_paths());
    assert_eq!(state.sha256.len(), 3);
}

#[tokio::test]
async fn pulling_an_old_version_records_type_files_from_the_live_version() {
    let server = MockServer::start().await;
    // The historical detail has no `src` markers; the live one does.
    let mut old = detail();
    for file in old["files"].as_array_mut().unwrap() {
        file.as_object_mut().unwrap().remove("src");
    }
    old["ver"] = json!("v0");
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .and(query_param("ver", "v0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(old))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_detail(&server).await;
    for (file, text) in [
        ("index.html", PAGE),
        ("artifact-type/app.js", RUNTIME),
        ("project/README.md", README),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/_f/v0/_src/{file}")))
            .respond_with(ResponseTemplate::new(200).set_body_string(text))
            .mount(&server)
            .await;
    }
    let directory = tempfile::tempdir().unwrap();
    let destination = directory.path().join("old");
    let result = pull::pull(&context(&server), ID, &destination, Some("v0"))
        .await
        .unwrap();
    assert_eq!(result["type_files"], 2);
    let state = Project::required(&destination)
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.base_version, "v0");
    assert_eq!(state.type_files, type_paths());
}
