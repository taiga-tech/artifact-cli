//! `db edit --idem` and the duplicate check of `db batch` after `me` is resolved.
use crate::cli::DbAction;
use crate::cli::{DbScope, RequiredCondition};
use crate::commands::db_cmd::run;
use crate::commands::db_input::parse_idem;
use crate::commands::Context;
use crate::error::Error;
use serde_json::{json, Value};
use wiremock::{
    matchers::{body_partial_json, method},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const TOKEN: &str = "probe0token0abcdef12345";

fn context(server: &MockServer) -> Context {
    Context {
        config_dir: None,
        test_base: Some(server.uri()),
    }
}

fn scope() -> DbScope {
    DbScope {
        target: ID.into(),
        as_level: None,
    }
}

fn edit(idem: Option<&str>) -> DbAction {
    DbAction::Edit {
        scope: scope(),
        collection: "tasks".into(),
        doc: "t1".into(),
        field: "title".into(),
        old: "a".into(),
        new: "b".into(),
        replace_all: false,
        idem: idem.map(str::to_owned),
        condition: RequiredCondition {
            if_version: None,
            unconditional: true,
        },
    }
}

async fn bodies(server: &MockServer) -> Vec<Value> {
    let requests = server.received_requests().await.unwrap();
    requests
        .iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[test]
fn idem_tokens_are_url_safe_and_sized() {
    assert!(parse_idem(TOKEN).is_ok());
    for bad in [
        "",
        "short",
        "has space 0123456789",
        &"a".repeat(65),
        "ünïcode0123456789x",
    ] {
        assert!(parse_idem(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn an_edit_sends_the_given_token_and_a_fresh_one_otherwise() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version":2})))
        .mount(&server)
        .await;
    run(&context(&server), edit(Some(TOKEN))).await.unwrap();
    run(&context(&server), edit(None)).await.unwrap();
    run(&context(&server), edit(None)).await.unwrap();
    let sent = bodies(&server).await;
    assert_eq!(sent[0]["args"]["idem"], TOKEN);
    assert_ne!(sent[1]["args"]["idem"], sent[2]["args"]["idem"]);
    assert!(parse_idem(sent[1]["args"]["idem"].as_str().unwrap()).is_ok());
}

#[tokio::test]
async fn an_unknown_edit_outcome_reports_the_token_to_rerun_with() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let given = run(&context(&server), edit(Some(TOKEN))).await.unwrap_err();
    let fresh = run(&context(&server), edit(None)).await.unwrap_err();
    let sent = bodies(&server).await;
    for (error, token) in [
        (given, TOKEN.to_owned()),
        (fresh, sent[1]["args"]["idem"].as_str().unwrap().to_owned()),
    ] {
        assert_eq!(error.exit_code(), 5);
        let json = error.as_json();
        assert_eq!(json["error"]["attempt_id"], token);
        let hint = json["error"]["hint"].as_str().unwrap();
        assert!(
            hint.contains("--idem <attempt_id>") && hint.contains("db get"),
            "{hint}"
        );
    }
}

#[tokio::test]
async fn a_batch_rejects_one_document_spelled_two_ways_before_sending() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({"verb":"whoami"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"u_me"})))
        .mount(&server)
        .await;
    let batch = json!([
        {"op":"set","collection":"data/users/me","doc_id":"prefs","data":{"a":1}},
        {"op":"set","collection":"data/users/u_me","doc_id":"prefs","data":{"a":2}}
    ]);
    let action = DbAction::Batch {
        scope: scope(),
        file: batch.to_string(),
        unconditional: false,
    };
    let error = run(&context(&server), action).await.unwrap_err();
    assert!(matches!(&error, Error::Validation(m) if m.contains("data/users/u_me/prefs")));
    assert!(bodies(&server)
        .await
        .iter()
        .all(|body| body["verb"] == "whoami"));
}
