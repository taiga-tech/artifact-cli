//! `comments` commands: filtering, reply guards and partial resolves.
use crate::cli::CommentAction;
use crate::commands::comments::{filter, reply_text, run};
use crate::commands::Context;
use crate::error::Error;
use serde_json::{json, Value};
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

/// th_open: sent to Claude, unanswered. th_done: answered. th_plain: never
/// sent to Claude. th_closed: resolved.
async fn server() -> MockServer {
    let server = MockServer::start().await;
    let ask =
        |id: &str| json!({"id":id,"author":{"account":"a"},"text":"Please","to_claude_at":"t"});
    let answer = json!({"id":"c_answer","author":{"account":"x","role":"assistant"},"text":"Done"});
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/comments/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"threads":[
            {"id":"th_open","claude_activated_at":"a","comments":[ask("c1")]},
            {"id":"th_done","claude_activated_at":"a","comments":[ask("c2"), answer]},
            {"id":"th_plain","comments":[{"id":"c3","author":{"account":"a"},"text":"Hi"}]},
            {"id":"th_closed","resolved_at":"r","comments":[]}
        ]})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/comments/{ID}/th_open")))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"thread_id":"th_open","comment_id":"c9"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/comments/{ID}/th_done")))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"thread_id":"th_done","comment_id":"c10"})),
        )
        .mount(&server)
        .await;
    server
}

fn reply(thread: &str, id: Option<&str>) -> CommentAction {
    CommentAction::Reply {
        target: ID.into(),
        thread: thread.into(),
        text: "Fixed it".into(),
        id: id.map(str::to_owned),
    }
}

async fn posts(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "POST")
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[test]
fn filters_keep_open_awaiting_or_one_thread() {
    let threads = json!({"threads":[
        {"id":"a","resolved_at":null,"awaiting_claude":true},
        {"id":"b","resolved_at":"r","awaiting_claude":false},
        {"id":"c","resolved_at":null,"awaiting_claude":false}
    ]});
    let ids = |all, awaiting, thread: Option<&str>| {
        let mut value = threads.clone();
        filter(&mut value, all, awaiting, thread).unwrap();
        value["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(false, false, None), ["a", "c"]);
    assert_eq!(ids(true, false, None), ["a", "b", "c"]);
    assert_eq!(ids(false, true, None), ["a"]);
    assert_eq!(ids(false, false, Some("b")), ["b"]);
    let mut value = threads.clone();
    assert!(filter(&mut value, false, false, Some("zzz")).is_err());
}

#[test]
fn reply_text_comes_from_the_argument_or_stdin_and_is_bounded() {
    assert_eq!(reply_text("  hi  ", &b""[..]).unwrap(), "hi");
    assert_eq!(reply_text("-", &b"from stdin\n"[..]).unwrap(), "from stdin");
    assert!(reply_text("   ", &b""[..]).is_err());
    assert!(reply_text(&"あ".repeat(1366), &b""[..]).is_err());
    assert!(reply_text(&"a".repeat(4096), &b""[..]).is_ok());
}

#[tokio::test]
async fn a_reply_to_a_waiting_thread_answers_the_summons() {
    let server = server().await;
    let result = run(&context(&server), reply("th_open", None))
        .await
        .unwrap();
    assert_eq!(result["comment_id"], "c9");
    assert_eq!(result["answers_summon"], true);
    assert!(result["note"].as_str().unwrap().contains("Claude"));
    let body = &posts(&server).await[0];
    assert_eq!(body["answers_summon"], true);
    assert_eq!(body["id"], result["id"]);
}

#[tokio::test]
async fn replies_are_refused_on_unsent_and_answered_threads() {
    let server = server().await;
    let unsent = run(&context(&server), reply("th_plain", None))
        .await
        .unwrap_err();
    assert!(matches!(unsent, Error::Validation(_)));
    let answered = run(&context(&server), reply("th_done", None))
        .await
        .unwrap_err();
    assert_eq!(
        (answered.code(), answered.exit_code()),
        ("summon_already_answered", 2)
    );
    assert!(posts(&server).await.is_empty(), "nothing was posted");
    // A retry of an earlier post carries its --id and is still sent.
    let retry = "33333333-3333-4333-8333-333333333333";
    run(&context(&server), reply("th_done", Some(retry)))
        .await
        .unwrap();
    let bodies = posts(&server).await;
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0]["id"], retry);
    assert!(bodies[0].get("answers_summon").is_none());
}

#[tokio::test]
async fn a_missing_thread_or_invalid_id_sends_nothing() {
    let server = server().await;
    assert!(run(&context(&server), reply("th_missing", None))
        .await
        .is_err());
    assert!(run(&context(&server), reply("th_open", Some("not-a-uuid")))
        .await
        .is_err());
    assert!(posts(&server).await.is_empty());
}

#[tokio::test]
async fn a_partial_resolve_reports_what_was_resolved() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/api/frame/comments/{ID}/th_1/session-resolve"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/api/frame/comments/{ID}/th_2/session-resolve"
        )))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let action = CommentAction::Resolve {
        target: ID.into(),
        threads: vec!["th_1".into(), "th_2".into()],
    };
    let error = run(&context(&server), action).await.unwrap_err();
    let result = error.as_json();
    assert_eq!(error.exit_code(), 1);
    assert_eq!(result["ok"], false);
    assert_eq!(result["resolved"], json!(["th_1"]));
    assert_eq!(result["failed_thread"], "th_2");
    assert_eq!(result["error"]["code"], "permission_denied");
}

#[tokio::test]
async fn a_refused_retry_says_the_earlier_reply_may_have_posted() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/comments/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"threads":[
            {"id":"th_open","claude_activated_at":"a","comments":[
                {"id":"c1","author":{"account":"a"},"text":"Please","to_claude_at":"t"}
            ]}
        ]})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(409).set_body_json(json!({"error":"summon_already_answered"})),
        )
        .mount(&server)
        .await;
    let retry = "33333333-3333-4333-8333-333333333333";
    let error = run(&context(&server), reply("th_open", Some(retry)))
        .await
        .unwrap_err();
    let result = error.as_json();
    assert_eq!(error.exit_code(), 2);
    assert_eq!(result["ok"], false);
    assert_eq!(result["error"]["code"], "summon_already_answered");
    assert_eq!(result["id"], retry);
    assert!(result["error"]["hint"]
        .as_str()
        .unwrap()
        .contains("comments list --thread"));
    // Without --id the same refusal is an ordinary error.
    let error = run(&context(&server), reply("th_open", None))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "summon_already_answered");
}
