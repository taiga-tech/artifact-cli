//! `file patch` with large content (staged) and with files copied from another artifact.
use crate::cli::FileAction;
use crate::commands::file;
use crate::commands::file::tests::fixtures::{context, mount_deploy, posts, serve, ID};
use crate::error::Error;
use serde_json::{json, Value};
use std::fs;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const SRC: &str = "33333333-3333-4333-8333-333333333333";
const CHART: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

fn action(
    put: Vec<String>,
    from: Option<&str>,
    copy: &[&str],
    split: bool,
    dry_run: bool,
) -> FileAction {
    FileAction::Patch {
        target: ID.into(),
        base_version: "v1".into(),
        put,
        delete: Vec::new(),
        split,
        dry_run,
        label: None,
        copy_from: from.map(String::from),
        source_version: None,
        copy: copy.iter().map(|spec| spec.to_string()).collect(),
    }
}

async fn mount_source(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{SRC}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"s9","live":"s9","title":"Source","favicon":"*","assetToken":"asset-token",
            "files":[
                {"path":"data/chart.png","contentType":"image/png","size":5,"sha256":CHART},
                {"path":"index.html","contentType":"text/html","size":2,"sha256":CHART},
                {"path":"page.html","contentType":"text/html","size":2,"sha256":CHART},
                {"path":"unchecked.png","contentType":"image/png"},
                {"path":"lib/app.js","contentType":"text/javascript","size":2,"sha256":CHART},
                {"path":"typed.js","contentType":"text/javascript","size":2,"sha256":CHART,"src":{"slug":"t","ver":"t1"}}
            ]
        })))
        .mount(server)
        .await;
}

async fn mount_copy_answer(server: &MockServer, sha: &str) {
    Mock::given(method("POST"))
        .and(path("/api/frame/upload"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files":[
            {"path":"img/chart.png","sha256":sha,"size":5,"contentType":"image/png"}]})))
        .mount(server)
        .await;
}

fn paths(sent: &[(String, Value)]) -> Vec<&str> {
    sent.iter().map(|(path, _)| path.as_str()).collect()
}

async fn all_posts(server: &MockServer) -> Vec<(String, Value)> {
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

#[tokio::test]
async fn a_copy_fixes_the_source_version_and_the_deploy_refers_to_its_hash() {
    let server = serve("v1").await;
    mount_source(&server).await;
    mount_copy_answer(&server, CHART).await;
    mount_deploy(&server, "v2").await;
    let result = file::run(
        &context(&server),
        action(
            vec![],
            Some(SRC),
            &["data/chart.png=img/chart.png"],
            false,
            false,
        ),
    )
    .await
    .unwrap();
    assert_eq!(result["copy"]["source_version"], "s9");
    assert_eq!(result["version"], "v2");
    let sent = all_posts(&server).await;
    assert_eq!(
        paths(&sent),
        ["/api/frame/upload", "/api/frame/deploy/direct"]
    );
    assert_eq!(
        sent[0].1,
        json!({"slug":ID,"files":[{"path":"img/chart.png",
            "from":{"slug":SRC,"path":"data/chart.png","ver":"s9"}}]})
    );
    assert_eq!(sent[1].1["mode"], "patch");
    assert_eq!(sent[1].1["baseVersion"], "v1");
    assert_eq!(
        sent[1].1["manifest"]["img/chart.png"],
        json!({"sha256":CHART,"contentType":"image/png"})
    );
}

#[tokio::test]
async fn files_that_must_not_be_copied_are_refused_before_anything_is_sent() {
    let server = serve("v1").await;
    mount_source(&server).await;
    mount_copy_answer(&server, CHART).await;
    mount_deploy(&server, "v2").await;
    for (from, why, reason) in [
        ("index.html=other.html", "entry document", "entry document"),
        ("page.html", "html page", "pages and XML"),
        (
            "typed.js",
            "type file",
            "belongs to the source artifact's type",
        ),
        (
            "unchecked.png",
            "no hash to check against",
            "no hash or size",
        ),
        ("absent.png", "missing", "has no file named"),
        (
            "data/chart.png=index.html",
            "page destination",
            "cannot be a copy destination",
        ),
        (
            "data/chart.png=img/chart.html",
            "html destination",
            "pages and XML",
        ),
        (
            "data/chart.png=img/chart.exe",
            "unsupported destination",
            "not a supported file type",
        ),
        (
            "data/chart.png=img/chart.jpg",
            "other type",
            "different file type",
        ),
    ] {
        let error = file::run(
            &context(&server),
            action(vec![], Some(SRC), &[from], false, false),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, Error::Validation(_)), "{why}: {error:?}");
        assert!(error.to_string().contains(reason), "{why}: {error}");
    }
    assert!(all_posts(&server).await.is_empty());
}

#[tokio::test]
async fn a_copy_that_does_not_match_the_source_listing_stops_before_the_deploy() {
    let server = serve("v1").await;
    mount_source(&server).await;
    mount_copy_answer(&server, &"b".repeat(64)).await;
    mount_deploy(&server, "v2").await;
    let error = file::run(
        &context(&server),
        action(
            vec![],
            Some(SRC),
            &["data/chart.png=img/chart.png"],
            false,
            false,
        ),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error:?}");
    assert_eq!(paths(&all_posts(&server).await), ["/api/frame/upload"]);
}

#[tokio::test]
async fn a_copy_dry_run_reads_the_source_and_sends_nothing() {
    let server = serve("v1").await;
    mount_source(&server).await;
    let result = file::run(
        &context(&server),
        action(
            vec![],
            Some(SRC),
            // The service may name a type differently from the extension table.
            &["data/chart.png=img/chart.png", "lib/app.js=js/app.mjs"],
            false,
            true,
        ),
    )
    .await
    .unwrap();
    assert_eq!(result["copy"]["source_version"], "s9");
    assert_eq!(result["copy"]["files"][0]["to"], "img/chart.png");
    assert_eq!(result["copy"]["files"][1]["to"], "js/app.mjs");
    assert_eq!(result["remote_written"], false);
    assert!(all_posts(&server).await.is_empty());
}

/// Files whose extension the CLI does not know (a type or another client can
/// create them) still copy when the destination keeps a compatible name.
#[tokio::test]
async fn files_without_a_known_extension_copy_when_the_type_cannot_change() {
    let server = serve("v1").await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{SRC}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"s9","live":"s9","title":"Source","favicon":"*","assetToken":"asset-token",
            "files":[
                {"path":"index.html","contentType":"text/html","size":2,"sha256":CHART},
                {"path":"LICENSE","contentType":"text/plain","size":2,"sha256":CHART},
                {"path":"data.bin","contentType":"application/octet-stream","size":2,"sha256":CHART}
            ]
        })))
        .mount(&server)
        .await;
    let result = file::run(
        &context(&server),
        action(
            vec![],
            Some(SRC),
            &["LICENSE", "data.bin=blob/x.bin"],
            false,
            true,
        ),
    )
    .await
    .unwrap();
    assert_eq!(result["copy"]["files"][0]["to"], "LICENSE");
    assert_eq!(result["copy"]["files"][1]["to"], "blob/x.bin");
    assert!(all_posts(&server).await.is_empty());
}

#[tokio::test]
async fn copy_flags_must_go_together() {
    let server = serve("v1").await;
    let (a, b) = (
        action(vec![], None, &["x.png"], false, false),
        action(vec![], Some(SRC), &[], false, false),
    );
    for bad in [a, b] {
        let error = file::run(&context(&server), bad).await.unwrap_err();
        assert!(matches!(error, Error::Validation(_)), "{error:?}");
    }
}

#[tokio::test]
async fn a_big_local_file_is_staged_and_the_write_refers_to_its_hash() {
    let server = serve("v1").await;
    let big = "y".repeat(17 * 1024 * 1024);
    let hash = format!("{:x}", sha2::Sha256::digest(big.as_bytes()));
    use sha2::Digest;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/prepare"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"missing":[hash]})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/upload"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"files":[{"path":"data/big.txt","sha256":hash,"size":big.len()}]}),
        ))
        .mount(&server)
        .await;
    mount_deploy(&server, "v2").await;
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("big.txt");
    fs::write(&local, &big).unwrap();
    let put = format!("data/big.txt={}", local.display());
    let dry = file::run(
        &context(&server),
        action(vec![put.clone()], None, &[], false, true),
    )
    .await
    .unwrap();
    assert_eq!(dry["route"], "staged");
    assert!(posts(&server).await.is_empty(), "a dry run stages nothing");
    let result = file::run(
        &context(&server),
        action(vec![put], None, &[], false, false),
    )
    .await
    .unwrap();
    assert_eq!(result["route"], "staged");
    let sent = all_posts(&server).await;
    assert_eq!(
        paths(&sent),
        [
            "/api/frame/deploy/prepare",
            "/api/frame/upload",
            "/api/frame/deploy/direct"
        ]
    );
    assert_eq!(
        sent[2].1["manifest"]["data/big.txt"],
        json!({"sha256":hash,"contentType":"text/plain"})
    );
}
