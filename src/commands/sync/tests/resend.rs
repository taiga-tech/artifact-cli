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

fn options(directory: &TempDir, attempt: &str, dry_run: bool) -> publish::PushOptions {
    publish::PushOptions {
        artifact: Some(ID.into()),
        source: Some(directory.path().to_owned()),
        title: None,
        label: None,
        base_version: None,
        dry_run,
        resend_attempt: Some(attempt.into()),
        declaration: None,
    }
}

/// The first send landed: v2 is live and a resend is answered as a replay.
async fn replayed_server(replayed_sha: &str) -> MockServer {
    let server = MockServer::start().await;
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
        .and(query_param("attempt_id", ATTEMPT))
        .and(query_param("resend", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"slug":ID,"version":"v2","replayed":true})),
        )
        .expect(1)
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn a_replay_with_the_same_files_advances_the_local_baseline() {
    let directory = edited_project();
    let sha = collect(directory.path()).unwrap().sha256["index.html"].clone();
    let server = replayed_server(&sha).await;
    let result = publish::push(&context(&server), options(&directory, ATTEMPT, false))
        .await
        .unwrap();
    assert_eq!(result["replayed"], true);
    assert_eq!(result["attempt_id"], ATTEMPT);
    assert_eq!(result["local_state_saved"], true);
    let state = Project::required(directory.path())
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.base_version, "v2");
}

#[tokio::test]
async fn a_replay_with_different_files_keeps_the_old_baseline() {
    let directory = edited_project();
    let server = replayed_server(&"0".repeat(64)).await;
    let error = publish::push(&context(&server), options(&directory, ATTEMPT, false))
        .await
        .unwrap_err();
    let result = error.as_json();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(result["ok"], false);
    assert_eq!(result["error"]["code"], "replay_differs");
    assert_eq!(result["local_state_saved"], false);
    let state = Project::required(directory.path())
        .unwrap()
        .state()
        .unwrap()
        .unwrap();
    assert_eq!(state.base_version, "v1");
}

#[tokio::test]
async fn invalid_or_dry_run_resends_send_nothing() {
    let directory = edited_project();
    let server = MockServer::start().await;
    for (attempt, dry_run) in [("not-a-uuid", false), (ATTEMPT, true)] {
        let result = publish::push(&context(&server), options(&directory, attempt, dry_run)).await;
        assert!(matches!(result, Err(Error::Validation(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

mod typed {
    use super::ATTEMPT;
    use crate::commands::sync::tests::fixtures::typed::{
        context, detail, ID, PAGE, README, RUNTIME,
    };
    use crate::commands::{sync, sync::publish};
    use crate::{
        config::{Project, State},
        error::Error,
        files::collect,
    };
    use serde_json::json;
    use std::fs;
    use wiremock::{
        matchers::{method, path, query_param},
        Mock, MockServer, ResponseTemplate,
    };

    fn at(version: &str, keep_src: bool) -> serde_json::Value {
        let mut value = detail();
        value["ver"] = json!(version);
        value["live"] = json!("v2");
        if !keep_src {
            for file in value["files"].as_array_mut().unwrap() {
                file.as_object_mut().unwrap().remove("src");
            }
        }
        value
    }

    async fn mount(server: &MockServer, version: &str, body: serde_json::Value, priority: u8) {
        Mock::given(method("GET"))
            .and(path(format!("/api/frame/{ID}")))
            .and(query_param("ver", version))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .with_priority(priority)
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn a_typed_replay_matches_on_own_files_even_without_src_markers() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir_all(directory.path().join("artifact-type")).unwrap();
        fs::create_dir_all(directory.path().join("project")).unwrap();
        fs::write(directory.path().join("index.html"), PAGE).unwrap();
        fs::write(directory.path().join("artifact-type/app.js"), RUNTIME).unwrap();
        fs::write(directory.path().join("project/README.md"), README).unwrap();
        let project = Project::for_source(directory.path(), ID.into(), None).unwrap();
        project.save_new().unwrap();
        let hashes = collect(directory.path()).unwrap().sha256;
        project
            .save_state(&State::new(&project.config, "v1".into(), hashes))
            .unwrap();
        let server = MockServer::start().await;
        // The replayed version's detail omits `src`; the live one carries it.
        mount(&server, "v2", at("v2", false), 1).await;
        Mock::given(method("GET"))
            .and(path(format!("/api/frame/{ID}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(at("v2", true)))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/frame/deploy/direct"))
            .and(query_param("resend", "1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"slug":ID,"version":"v2","replayed":true})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let mut options = super::options(&directory, ATTEMPT, false);
        options.artifact = None;
        let result = publish::push(&context(&server), options).await.unwrap();
        assert_eq!(result["replayed"], true);
        assert_eq!(result["local_state_saved"], true, "{result}");
    }

    /// Version v1 is retained and v2 is live; the type files and own file are served.
    async fn rollback_server(deploy: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/frame/versions/{ID}")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"live":"v2","history":["v2","v1"]})),
            )
            .mount(&server)
            .await;
        let mut old = at("v1", true);
        old["live"] = json!("v2");
        mount(&server, "v1", old, 1).await;
        Mock::given(method("GET"))
            .and(path(format!("/api/frame/{ID}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(at("v2", true)))
            .mount(&server)
            .await;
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
        Mock::given(method("POST"))
            .and(path("/api/frame/deploy/direct"))
            .respond_with(deploy)
            .expect(1)
            .mount(&server)
            .await;
        server
    }

    #[tokio::test]
    async fn a_rollback_states_that_only_files_are_restored() {
        let server = rollback_server(
            ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v3"})),
        )
        .await;
        let result = sync::rollback(&context(&server), Some(ID), "v1", None, None, false)
            .await
            .unwrap();
        assert_eq!(result["restored"], "files_only");
        assert!(result["message"].as_str().unwrap().contains("database"));
        // Rollback keeps the stored capability declaration: it never sends one.
        let requests = server.received_requests().await.unwrap();
        let deploy = requests
            .iter()
            .find(|r| r.url.path() == "/api/frame/deploy/direct")
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&deploy.body).unwrap();
        assert!(body.get("capabilities").is_none() && body.get("contract").is_none());
    }

    #[tokio::test]
    async fn an_unknown_rollback_outcome_is_not_offered_for_push_resend() {
        let server = rollback_server(ResponseTemplate::new(504)).await;
        let error = sync::rollback(&context(&server), Some(ID), "v1", None, None, false)
            .await
            .unwrap_err();
        assert!(
            matches!(
                error,
                Error::OutcomeUnknown {
                    attempt_id: Some(_),
                    retry: crate::error::Retry::None
                }
            ),
            "{error:?}"
        );
        assert!(!error.as_json()["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("--resend-attempt"));
    }
}
