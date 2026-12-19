use crate::commands::{sync::publish, Context};
use crate::{
    config::{Project, State},
    files::collect,
};
use sha2::{Digest, Sha256};
use std::fs;
use tempfile::TempDir;
use wiremock::MockServer;

const ID: &str = "11111111-1111-4111-8111-111111111111";
const SKIPPED: &str = "assets/Target/icon.png";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

/// A pulled copy whose saved state lists a file under a directory that
/// source collection skips. Pull accepts such a path, so it writes it.
fn pulled_source() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("index.html"),
        "<!doctype html><p>Hi</p>",
    )
    .unwrap();
    fs::create_dir_all(directory.path().join("assets/Target")).unwrap();
    let icon = b"\x89PNG\r\n\x1a\n";
    fs::write(directory.path().join(SKIPPED), icon).unwrap();
    let project = Project::for_source(directory.path(), ID.into(), Some("Example".into())).unwrap();
    project.save_new().unwrap();
    let mut hashes = collect(directory.path()).unwrap().sha256;
    hashes.insert(SKIPPED.into(), format!("{:x}", Sha256::digest(icon)));
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes))
        .unwrap();
    directory
}

fn push_options(directory: &TempDir, dry_run: bool) -> publish::PushOptions {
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

#[tokio::test]
async fn push_refuses_to_drop_pulled_files_that_collection_skips() {
    for dry_run in [true, false] {
        let server = MockServer::start().await;
        let directory = pulled_source();
        let error = publish::push(&context(&server), push_options(&directory, dry_run))
            .await
            .expect_err("push must not omit a pulled file");
        assert_eq!(error.code(), "invalid_input", "dry run: {dry_run}");
        assert!(error.to_string().contains(SKIPPED), "{error}");
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "dry run: {dry_run}"
        );
    }
}

/// A skipped directory the CLI cannot search might still hold the file, so
/// the push stops instead of treating the file as deleted.
#[cfg(unix)]
#[tokio::test]
async fn push_stops_when_a_skipped_path_cannot_be_inspected() {
    use std::os::unix::fs::PermissionsExt;
    for dry_run in [true, false] {
        let server = MockServer::start().await;
        let directory = pulled_source();
        let locked = directory.path().join("assets/Target");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::symlink_metadata(directory.path().join(SKIPPED)).is_ok() {
            // Running with privileges that ignore permissions: nothing to check.
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let outcome = publish::push(&context(&server), push_options(&directory, dry_run)).await;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        let error = outcome.expect_err("push must not assume the file was deleted");
        assert_eq!(error.code(), "filesystem_error", "dry run: {dry_run}");
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "dry run: {dry_run}"
        );
    }
}

mod typed {
    use super::*;
    use crate::commands::sync::tests::fixtures::typed::{
        posted_manifest_paths, push_options, sha, PAGE, README, RUNTIME, TYPE,
    };
    use serde_json::json;
    use std::collections::BTreeSet;
    use wiremock::{
        matchers::{method, path},
        Mock, ResponseTemplate,
    };

    const RUNTIME_PATH: &str = "target/runtime.js";

    /// A pulled typed artifact whose type serves a file under `target/`.
    fn typed_source() -> TempDir {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir_all(directory.path().join("target")).unwrap();
        fs::create_dir_all(directory.path().join("project")).unwrap();
        fs::write(directory.path().join("index.html"), PAGE).unwrap();
        fs::write(directory.path().join(RUNTIME_PATH), RUNTIME).unwrap();
        fs::write(directory.path().join("project/README.md"), README).unwrap();
        let project =
            Project::for_source(directory.path(), ID.into(), Some("Typed".into())).unwrap();
        project.save_new().unwrap();
        let mut hashes = collect(directory.path()).unwrap().sha256;
        hashes.insert(RUNTIME_PATH.into(), sha(RUNTIME));
        let type_files = BTreeSet::from(["index.html".into(), RUNTIME_PATH.into()]);
        let state = State::new(&project.config, "v1".into(), hashes).with_type_files(type_files);
        project.save_state(&state).unwrap();
        directory
    }

    /// The live version; `runtime_typed` says whether the type still owns the runtime.
    async fn mount_detail(server: &MockServer, runtime_typed: bool) {
        let src = json!({"slug":TYPE,"ver":"t1"});
        let mut runtime = json!({"path":RUNTIME_PATH,"contentType":"text/javascript","size":RUNTIME.len(),"sha256":sha(RUNTIME)});
        if runtime_typed {
            runtime["src"] = src.clone();
        }
        let detail = json!({"ver":"v1","live":"v1","title":"Typed","favicon":"*","assetToken":"asset-token","files":[
            {"path":"index.html","contentType":"text/html","size":PAGE.len(),"sha256":sha(PAGE),"src":src},
            runtime,
            {"path":"project/README.md","contentType":"text/markdown","size":README.len(),"sha256":sha(README)}
        ]});
        Mock::given(method("GET"))
            .and(path(format!("/api/frame/{ID}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(detail))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn type_files_under_skipped_directories_do_not_block_push() {
        let server = MockServer::start().await;
        let directory = typed_source();
        publish::push(&context(&server), push_options(&directory, true))
            .await
            .expect("a dry run keeps the recorded type file");
        mount_detail(&server, true).await;
        Mock::given(method("POST"))
            .and(path("/api/frame/deploy/direct"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        publish::push(&context(&server), push_options(&directory, false))
            .await
            .expect("a replace upload keeps the type's file");
        assert_eq!(
            posted_manifest_paths(&server).await,
            vec!["project/README.md"]
        );
    }

    #[tokio::test]
    async fn push_refuses_a_skipped_file_the_type_no_longer_owns() {
        let server = MockServer::start().await;
        let directory = typed_source();
        mount_detail(&server, false).await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let error = publish::push(&context(&server), push_options(&directory, false))
            .await
            .expect_err("the replace upload would delete the file");
        assert_eq!(error.code(), "invalid_input");
        assert!(error.to_string().contains(RUNTIME_PATH), "{error}");
    }
}
