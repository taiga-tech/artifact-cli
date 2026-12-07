//! Declaring runtime capabilities on publish. Without a flag nothing is sent,
//! so the stored declaration is kept.
use crate::cli::DeclarationArgs;
use crate::commands::sync::declare::Declaration;
use crate::commands::{sync::publish, Context};
use crate::config::{Project, State};
use crate::error::Error;
use crate::files::collect;
use serde_json::{json, Value};
use std::fs;
use tempfile::TempDir;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

fn args(capabilities: &[&str], clear: bool, contract: Option<&str>) -> DeclarationArgs {
    DeclarationArgs {
        capabilities: capabilities.iter().map(|s| s.to_string()).collect(),
        clear_capabilities: clear,
        contract: contract.map(str::to_owned),
    }
}

fn declaration(capabilities: &[&str], clear: bool) -> Option<Declaration> {
    Declaration::parse(&args(capabilities, clear, None)).unwrap()
}

fn project() -> TempDir {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("index.html"), "<title>x</title>").unwrap();
    let project = Project::for_source(directory.path(), ID.into(), None).unwrap();
    project.save_new().unwrap();
    let hashes = collect(directory.path()).unwrap().sha256;
    project
        .save_state(&State::new(&project.config, "v1".into(), hashes))
        .unwrap();
    directory
}

fn push_options(directory: &TempDir, declaration: Option<Declaration>) -> publish::PushOptions {
    publish::PushOptions {
        artifact: Some(ID.into()),
        source: Some(directory.path().to_owned()),
        title: None,
        label: None,
        base_version: None,
        dry_run: false,
        resend_attempt: None,
        declaration,
    }
}

/// v1 is live, the artifact stores contract 0.2.40, which offers db and user.
async fn server() -> MockServer {
    let server = MockServer::start().await;
    let get = |route: String, body: Value| {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    get(
        format!("/api/frame/{ID}"),
        json!({"ver":"v1","live":"v1","title":"T"}),
    )
    .mount(&server)
    .await;
    get(
        format!("/api/frame/read/{ID}"),
        json!({"contract":"0.2.40","capabilities":{"db":{}}}),
    )
    .mount(&server)
    .await;
    get(
        "/api/frame/contract/0.2.40".into(),
        json!({"version":"0.2.40","capabilities":["db","user"]}),
    )
    .mount(&server)
    .await;
    get(
        format!("/api/frame/perm/{ID}"),
        json!({"read":{"mode":"owner","users":[]},"version":"p1"}),
    )
    .mount(&server)
    .await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .mount(&server)
        .await;
    server
}

async fn deploy_bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/api/frame/deploy/direct")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[tokio::test]
async fn publishing_without_flags_never_sends_a_declaration() {
    let server = server().await;
    let directory = project();
    publish::push(&context(&server), push_options(&directory, None))
        .await
        .unwrap();
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("index.html"), "<title>new</title>").unwrap();
    publish::create(&context(&server), source.path(), None, None, false, None)
        .await
        .unwrap();
    let bodies = deploy_bodies(&server).await;
    assert_eq!(bodies.len(), 2);
    for body in bodies {
        assert!(body.get("capabilities").is_none(), "{body}");
        assert!(body.get("contract").is_none(), "{body}");
    }
}

#[tokio::test]
async fn a_declaration_uses_the_stored_contract_and_checks_names() {
    let server = server().await;
    let directory = project();
    let result = publish::push(
        &context(&server),
        push_options(&directory, declaration(&["db", r#"user={"a":1}"#], false)),
    )
    .await
    .unwrap();
    assert_eq!(result["declaration"]["contract"], "0.2.40");
    let body = &deploy_bodies(&server).await[0];
    assert_eq!(body["contract"], "0.2.40");
    assert_eq!(body["capabilities"], json!({"db":{},"user":{"a":1}}));

    let unknown = publish::push(
        &context(&server),
        push_options(&project(), declaration(&["camera"], false)),
    )
    .await
    .unwrap_err();
    assert!(matches!(unknown, Error::Validation(_)));
    assert_eq!(
        deploy_bodies(&server).await.len(),
        1,
        "nothing more was sent"
    );
}

#[tokio::test]
async fn clearing_sends_an_empty_declaration() {
    let server = server().await;
    let directory = project();
    publish::push(
        &context(&server),
        push_options(&directory, declaration(&[], true)),
    )
    .await
    .unwrap();
    assert_eq!(deploy_bodies(&server).await[0]["capabilities"], json!({}));
}

#[test]
fn invalid_flags_are_refused_offline() {
    assert!(Declaration::parse(&args(&[], false, None))
        .unwrap()
        .is_none());
    for bad in [
        args(&["Bad"], false, None),
        args(&["db=[1]"], false, None),
        args(&["db=not json"], false, None),
        args(&["db", "db"], false, None),
        args(&[], false, Some("1.2")),
    ] {
        assert!(Declaration::parse(&bad).is_err(), "{bad:?}");
    }
    let huge = format!(r#"db={{"x":"{}"}}"#, "a".repeat(70 * 1024));
    assert!(Declaration::parse(&args(&[&huge], false, None)).is_err());
}

#[tokio::test]
async fn a_dry_run_declaration_sends_nothing() {
    let server = MockServer::start().await;
    let directory = project();
    let mut options = push_options(&directory, declaration(&["db"], false));
    options.dry_run = true;
    let result = publish::push(&context(&server), options).await.unwrap();
    assert_eq!(result["declaration"]["contract_checked"], false);
    assert!(server.received_requests().await.unwrap().is_empty());
}
