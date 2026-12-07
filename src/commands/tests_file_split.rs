//! `file patch --split`: changes larger than one request.
use crate::commands::file_cmd;
use crate::commands::tests_file_cmd::{context, patch, posts, serve, ID};
use serde_json::json;
use std::fs;
use wiremock::{
    matchers::{method, path},
    Mock, ResponseTemplate,
};
fn many(dir: &tempfile::TempDir, count: usize) -> Vec<String> {
    (0..count)
        .map(|i| {
            let file = dir.path().join(format!("f{i}.txt"));
            fs::write(&file, format!("n{i}")).unwrap();
            format!("bulk/f{i:03}.txt={}", file.display())
        })
        .collect()
}

#[tokio::test]
async fn a_change_over_256_files_needs_split_and_chains_the_versions() {
    let server = serve("v1").await;
    let dir = tempfile::tempdir().unwrap();
    let error = file_cmd::run(
        &context(&server),
        patch("v1", many(&dir, 300), vec![], false, false),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("--split"));
    assert!(posts(&server).await.is_empty());

    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v3"})))
        .mount(&server)
        .await;
    let result = file_cmd::run(
        &context(&server),
        patch("v1", many(&dir, 300), vec![], true, false),
    )
    .await
    .unwrap();
    assert_eq!(result["applied_versions"], json!(["v2", "v3"]));
    let bodies = posts(&server).await;
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0]["baseVersion"], "v1");
    assert_eq!(
        bodies[1]["baseVersion"], "v2",
        "each part builds on the one before"
    );
    assert_eq!(bodies[0]["manifest"].as_object().unwrap().len(), 256);
    assert_eq!(bodies[1]["manifest"].as_object().unwrap().len(), 44);
}

#[tokio::test]
async fn a_failure_part_way_reports_what_is_live_and_what_is_pending() {
    let server = serve("v1").await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let error = file_cmd::run(
        &context(&server),
        patch("v1", many(&dir, 300), vec![], true, false),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), "outcome_unknown");
    assert_eq!(error.exit_code(), 5);
    let json = error.as_json();
    assert_eq!(json["error"]["applied_versions"], json!(["v2"]));
    assert_eq!(json["error"]["pending_paths"].as_array().unwrap().len(), 44);
    assert_eq!(
        posts(&server).await.len(),
        2,
        "nothing is sent after a failure"
    );
    let hint = json["error"]["hint"].as_str().unwrap();
    assert!(hint.contains("file list"), "{hint}");
}

#[tokio::test]
async fn the_middle_part_failing_leaves_two_parts_pending() {
    let server = serve("v1").await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let error = file_cmd::run(
        &context(&server),
        patch("v1", many(&dir, 600), vec![], true, false),
    )
    .await
    .unwrap_err();
    let json = error.as_json();
    assert_eq!(json["error"]["applied_versions"], json!(["v2"]));
    let pending: Vec<_> = json["error"]["pending_paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap())
        .collect();
    assert_eq!(pending.len(), 344);
    assert_eq!(
        pending[0], "bulk/f256.txt",
        "the part that failed is listed first"
    );
    assert_eq!(pending[343], "bulk/f599.txt");
    assert!(error.to_string().contains("v2"), "{error}");
    assert_eq!(posts(&server).await.len(), 2);
}

#[tokio::test]
async fn a_bad_label_stops_a_split_change_before_the_first_part() {
    let server = serve("v1").await;
    let dir = tempfile::tempdir().unwrap();
    let mut action = patch("v1", many(&dir, 300), vec![], true, false);
    if let crate::cli::FileAction::Patch { label, .. } = &mut action {
        *label = Some("bad\nlabel".into());
    }
    assert!(file_cmd::run(&context(&server), action).await.is_err());
    assert!(posts(&server).await.is_empty());
}

#[tokio::test]
async fn a_dry_run_reports_a_base_that_is_no_longer_live() {
    let server = serve("v1").await;
    let dry = file_cmd::run(
        &context(&server),
        patch("v1", vec![], vec!["notes.txt"], false, true),
    )
    .await
    .unwrap();
    assert_eq!(dry["live_version"], "v1");
    assert_eq!(dry["would_conflict"], false);
}

#[tokio::test]
async fn a_dry_run_flags_a_base_when_another_version_is_live() {
    let server = serve("v2").await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path(format!("/api/frame/{ID}")))
        .and(wiremock::matchers::query_param("ver", "v1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v1","live":"v2","title":"Notes","favicon":"*","assetToken":"asset-token",
            "files":[{"path":"index.html","contentType":"text/html","size":2},
                     {"path":"notes.txt","contentType":"text/plain","size":12}]
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    let dry = file_cmd::run(
        &context(&server),
        patch("v1", vec![], vec!["notes.txt"], false, true),
    )
    .await
    .unwrap();
    assert_eq!(dry["live_version"], "v2");
    assert_eq!(dry["would_conflict"], true);
}
