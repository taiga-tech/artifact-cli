//! `push --resend-attempt`: resending an attempt whose outcome was unknown.
use crate::commands::{sync::publish, Context};
use crate::{
    config::{Project, State},
    error::Error,
    files::collect,
};
use serde_json::json;
use std::fs;
use tempfile::TempDir;
use wiremock::{
    matchers::{method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const ATTEMPT: &str = "22222222-2222-4222-8222-222222222222";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

/// A project pulled at v1 whose index.html was then edited and pushed with an
/// unknown outcome.
fn edited_project() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("index.html"), "<title>Before</title>").unwrap();
    let project = Project::for_source(directory.path(), ID.into(), Some("Example".into())).unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project.save_new().unwrap();
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes))
        .unwrap();
    fs::write(directory.path().join("index.html"), "<title>After</title>").unwrap();
    directory
}

fn options(directory: &TempDir, attempt: Option<&str>, dry_run: bool) -> publish::PushOptions {
    publish::PushOptions {
        artifact: Some(ID.into()),
        source: Some(directory.path().to_owned()),
        title: None,
        label: None,
        base_version: None,
        dry_run,
        resend_attempt: attempt.map(str::to_owned),
        declaration: None,
    }
}

/// The detail served before the first send: v1 is live.
pub(super) async fn mount_live_once(server: &MockServer, body: serde_json::Value) {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .up_to_n_times(1)
        .with_priority(2)
        .mount(server)
        .await;
}

/// The first send times out, so its outcome is unknown.
pub(super) async fn mount_unknown_first_send(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(504))
        .mount(server)
        .await;
}

/// Push with a new attempt whose outcome is unknown and return its ID.
pub(super) async fn unknown_attempt(context: &Context, options: publish::PushOptions) -> String {
    match publish::push(context, options).await {
        Err(Error::OutcomeUnknown {
            attempt_id: Some(id),
            ..
        }) => id,
        other => panic!("expected outcome_unknown, got {other:?}"),
    }
}

/// Deploy requests that resent an attempt.
pub(super) async fn resends(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/frame/deploy/direct")
        .filter(|r| r.url.query().is_some_and(|q| q.contains("resend=1")))
        .count()
}

/// v1 is live until the first send, which lands as v2 although its answer is
/// lost. A resend is then answered as a replay.
async fn replayed_server(replayed_sha: &str) -> MockServer {
    let server = MockServer::start().await;
    mount_live_once(&server, json!({"ver":"v1","live":"v1","title":"Example"})).await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .and(query_param("ver", "v2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ver":"v2","live":"v2","title":"Example",
            "files":[{"path":"index.html","contentType":"text/html","sha256":replayed_sha}]
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v2","live":"v2","title":"Example"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(query_param("resend", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v2","replayed":true})),
        )
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    mount_unknown_first_send(&server).await;
    server
}

fn base_version(directory: &TempDir) -> String {
    let project = Project::required(directory.path()).unwrap();
    project.state().unwrap().unwrap().base_version
}

#[tokio::test]
async fn a_replay_with_the_same_files_advances_the_local_baseline() {
    let directory = edited_project();
    let sha = collect(directory.path()).unwrap().sha256["index.html"].clone();
    let server = replayed_server(&sha).await;
    let context = context(&server);
    let attempt = unknown_attempt(&context, options(&directory, None, false)).await;
    let result = publish::push(&context, options(&directory, Some(&attempt), false))
        .await
        .unwrap();
    assert_eq!(result["replayed"], true);
    assert_eq!(result["attempt_id"], attempt.as_str());
    assert_eq!(result["local_state_saved"], true);
    assert_eq!(base_version(&directory), "v2");
    // The outcome is now known, so the attempt cannot be resent again.
    let again = publish::push(&context, options(&directory, Some(&attempt), false)).await;
    assert!(matches!(again, Err(Error::Validation(_))), "{again:?}");
    assert_eq!(resends(&server).await, 1);
}

#[tokio::test]
async fn a_replay_with_different_files_keeps_the_old_baseline() {
    let directory = edited_project();
    let server = replayed_server(&"0".repeat(64)).await;
    let context = context(&server);
    let attempt = unknown_attempt(&context, options(&directory, None, false)).await;
    let error = publish::push(&context, options(&directory, Some(&attempt), false))
        .await
        .unwrap_err();
    let result = error.as_json();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(result["ok"], false);
    assert_eq!(result["error"]["code"], "replay_differs");
    assert_eq!(result["local_state_saved"], false);
    assert_eq!(base_version(&directory), "v1");
}

#[tokio::test]
async fn a_resend_of_other_content_or_base_is_refused_and_sends_nothing() {
    let directory = edited_project();
    // The first send never landed: v1 stays live.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Example"})),
        )
        .mount(&server)
        .await;
    mount_unknown_first_send(&server).await;
    let context = context(&server);
    let attempt = unknown_attempt(&context, options(&directory, None, false)).await;
    let mut other_base = options(&directory, Some(&attempt), false);
    other_base.base_version = Some("v0".into());
    let result = publish::push(&context, other_base).await;
    assert!(matches!(result, Err(Error::Validation(_))), "{result:?}");
    fs::write(directory.path().join("index.html"), "<title>Later</title>").unwrap();
    let result = publish::push(&context, options(&directory, Some(&attempt), false)).await;
    assert!(matches!(result, Err(Error::Validation(_))), "{result:?}");
    assert_eq!(resends(&server).await, 0);
}

#[tokio::test]
async fn an_unrecorded_attempt_is_refused_before_any_request() {
    let directory = edited_project();
    let server = MockServer::start().await;
    let result = publish::push(&context(&server), options(&directory, Some(ATTEMPT), false)).await;
    assert!(matches!(result, Err(Error::Validation(_))), "{result:?}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_or_dry_run_resends_send_nothing() {
    let directory = edited_project();
    let server = MockServer::start().await;
    for (attempt, dry_run) in [("not-a-uuid", false), (ATTEMPT, true)] {
        let result = publish::push(
            &context(&server),
            options(&directory, Some(attempt), dry_run),
        )
        .await;
        assert!(matches!(result, Err(Error::Validation(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

mod settings;
mod typed;
mod unrecorded;

/// A rate-limited resend says nothing about the original send, so the record
/// stays and the attempt can be resent once the limit clears.
#[tokio::test]
async fn a_rate_limited_resend_keeps_the_attempt_resendable() {
    let directory = edited_project();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Example"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(query_param("resend", "1"))
        .respond_with(ResponseTemplate::new(429))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_unknown_first_send(&server).await;
    let context = context(&server);
    let attempt = unknown_attempt(&context, options(&directory, None, false)).await;
    for _ in 0..2 {
        let result = publish::push(&context, options(&directory, Some(&attempt), false)).await;
        assert!(matches!(result, Err(Error::Refused { .. })), "{result:?}");
    }
    assert_eq!(resends(&server).await, 2);
}

/// Any failed resend other than a conflict leaves the original send unknown, so
/// an expired login must not cost the record.
#[tokio::test]
async fn a_resend_refused_for_authentication_keeps_the_attempt_resendable() {
    let directory = edited_project();
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Example"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .and(query_param("resend", "1"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(1)
        .mount(&server)
        .await;
    mount_unknown_first_send(&server).await;
    let context = context(&server);
    let attempt = unknown_attempt(&context, options(&directory, None, false)).await;
    for _ in 0..2 {
        let result = publish::push(&context, options(&directory, Some(&attempt), false)).await;
        let error = result.expect_err("the resend is refused");
        assert_eq!(error.exit_code(), 3, "{error:?}");
    }
    assert_eq!(resends(&server).await, 2);
}
