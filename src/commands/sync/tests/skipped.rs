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
