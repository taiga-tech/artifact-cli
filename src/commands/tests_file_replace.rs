//! `file replace`: one text edit, based on the version it was read from.
use crate::commands::file_cmd;
use crate::commands::tests_file_cmd::{context, mount_deploy, posts, replace, serve};
use crate::error::Error;
use serde_json::json;
use wiremock::{
    matchers::{method, path},
    Mock, ResponseTemplate,
};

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
async fn a_replace_all_that_would_exceed_18_mib_is_refused_before_building_it() {
    let server = serve("v1").await;
    mount_deploy(&server, "v2").await;
    let huge = "x".repeat(crate::files::MAX_STAGED_FILE_BYTES);
    let error = file_cmd::run(
        &context(&server),
        replace("notes.txt", "two", &huge, true, false),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("18 MiB"), "{error}");
    assert!(posts(&server).await.is_empty());
}
