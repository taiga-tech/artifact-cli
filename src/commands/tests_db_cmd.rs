//! `db` commands: input parsing, version conditions, `me` and paging.
use crate::cli::DbAction;
use crate::cli::{DbPaging, DbScope, OptionalCondition, RequiredCondition};
use crate::commands::db_cmd::run;
use crate::commands::db_input::{batch_ops, idem, parse_data, parse_order, parse_where};
use crate::commands::Context;
use crate::error::Error;
use serde_json::{json, Value};
use std::fs;
use wiremock::{
    matchers::{body_partial_json, method},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";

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

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

async fn bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

#[test]
fn where_clauses_map_operators_and_parse_values() {
    let parsed = parse_where(&strings(&[
        "done",
        "==",
        "false",
        "n",
        ">=",
        "2",
        "name",
        "in",
        "[\"a\"]",
        "tag",
        "!=",
        "plain text",
    ]))
    .unwrap();
    assert_eq!(
        parsed,
        vec![
            json!({"field":"done","op":"eq","value":false}),
            json!({"field":"n","op":"gte","value":2}),
            json!({"field":"name","op":"in","value":["a"]}),
            json!({"field":"tag","op":"ne","value":"plain text"}),
        ]
    );
    assert!(parse_where(&strings(&["a", "~=", "1"])).is_err());
    assert!(parse_where(&strings(&["a", "=="])).is_err());
    assert_eq!(
        parse_order("n:desc").unwrap(),
        json!({"field":"n","direction":"desc"})
    );
    assert_eq!(
        parse_order("a:b").unwrap(),
        json!({"field":"a:b","direction":"asc"})
    );
}

#[test]
fn data_comes_from_json_stdin_or_a_regular_file() {
    assert_eq!(parse_data(r#"{"a":1}"#, &b""[..]).unwrap(), json!({"a":1}));
    assert_eq!(parse_data("-", &br#"{"b":2}"#[..]).unwrap(), json!({"b":2}));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("d.json");
    fs::write(&file, r#"{"c":3}"#).unwrap();
    assert_eq!(
        parse_data(&format!("@{}", file.display()), &b""[..]).unwrap(),
        json!({"c":3})
    );
    for bad in ["[1]", "not json", "@/nonexistent/file.json"] {
        assert!(parse_data(bad, &b""[..]).is_err(), "{bad}");
    }
    #[cfg(unix)]
    {
        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(parse_data(&format!("@{}", link.display()), &b""[..]).is_err());
    }
    let token = idem();
    assert_eq!(token.len(), 22);
    assert!(token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
}

#[test]
fn batches_are_translated_and_checked_offline() {
    let raw = json!([
        {"op":"set","collection":"tasks","doc_id":"t1","data":{"a":1}},
        {"op":"update","collection":"tasks","doc_id":"t2","data":{"b":2},"if_version":4},
        {"op":"delete","collection":"tasks","doc_id":"t3","if_version":1}
    ]);
    assert_eq!(
        batch_ops(&raw, false).unwrap(),
        vec![
            json!({"op":"set","path":"tasks/t1","data":{"a":1},"replace":true}),
            json!({"op":"update","path":"tasks/t2","data":{"b":2},"ifVersion":4}),
            json!({"op":"delete","path":"tasks/t3","ifVersion":1}),
        ]
    );
    let unversioned = json!([{"op":"delete","collection":"tasks","doc_id":"t3"}]);
    assert!(batch_ops(&unversioned, false).is_err());
    assert!(batch_ops(&unversioned, true).is_ok());
    let duplicate = json!([
        {"op":"delete","collection":"tasks","doc_id":"t1","if_version":1},
        {"op":"delete","collection":"tasks","doc_id":"t1","if_version":2}
    ]);
    assert!(batch_ops(&duplicate, false).is_err());
    let too_many: Vec<Value> = (0..51)
        .map(|i| json!({"op":"set","collection":"c","doc_id":format!("d{i}"),"data":{}}))
        .collect();
    assert!(batch_ops(&json!(too_many), false).is_err());
    assert!(batch_ops(&json!([]), false).is_err());
    assert!(batch_ops(&json!([{"op":"drop","collection":"c","doc_id":"d"}]), false).is_err());
}

#[tokio::test]
async fn writes_require_a_version_unless_explicitly_unconditional() {
    let server = MockServer::start().await;
    let update = |condition| DbAction::Update {
        scope: scope(),
        collection: "tasks".into(),
        doc: "t1".into(),
        data: r#"{"done":true}"#.into(),
        condition,
    };
    let missing = RequiredCondition {
        if_version: None,
        unconditional: false,
    };
    assert!(matches!(
        run(&context(&server), update(missing)).await,
        Err(Error::Validation(_))
    ));
    assert!(bodies(&server).await.is_empty());

    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version":5})))
        .mount(&server)
        .await;
    let versioned = RequiredCondition {
        if_version: Some(4),
        unconditional: false,
    };
    let result = run(&context(&server), update(versioned)).await.unwrap();
    assert_eq!(result["version"], 5);
    let unconditional = RequiredCondition {
        if_version: None,
        unconditional: true,
    };
    run(&context(&server), update(unconditional)).await.unwrap();
    let sent = bodies(&server).await;
    assert_eq!(sent[0]["requireVersion"], true);
    assert_eq!(sent[0]["args"]["ifVersion"], 4);
    assert!(sent[1].get("requireVersion").is_none());
    assert!(sent[1]["args"].get("ifVersion").is_none());
}

#[tokio::test]
async fn set_creates_without_a_version_but_asks_the_service_to_require_one() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"version":1})))
        .mount(&server)
        .await;
    let action = DbAction::Set {
        scope: scope(),
        collection: "tasks".into(),
        doc: "t1".into(),
        data: r#"{"title":"x"}"#.into(),
        condition: OptionalCondition {
            if_version: None,
            unconditional: false,
        },
    };
    run(&context(&server), action).await.unwrap();
    let sent = &bodies(&server).await[0];
    assert_eq!(sent["verb"], "set");
    assert_eq!(sent["requireVersion"], true);
    assert_eq!(
        sent["args"],
        json!({"path":"tasks/t1","data":{"title":"x"},"replace":true})
    );
}

#[tokio::test]
async fn me_resolves_to_the_callers_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({"verb":"whoami"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id":"u_me"})))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({"verb":"get"})))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"exists":true,"data":{"theme":"dark"},"version":2})),
        )
        .mount(&server)
        .await;
    let action = DbAction::Get {
        scope: scope(),
        collection: "data/users/me".into(),
        doc: "prefs".into(),
    };
    let result = run(&context(&server), action).await.unwrap();
    assert_eq!(result["path"], "data/users/u_me/prefs");
    assert_eq!(result["exists"], true);
    assert_eq!(
        bodies(&server).await[1]["args"]["path"],
        "data/users/u_me/prefs"
    );
}

#[tokio::test]
async fn listing_all_pages_stops_on_a_repeated_cursor() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({"args":{"cursor":"c2"}})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"docs":[{"id":"b","data":{},"version":1}],"nextCursor":null}),
            ),
        )
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"docs":[{"id":"a","data":{},"version":1},{"id":"../x"}],"nextCursor":"c2"}),
        ))
        .mount(&server)
        .await;
    let list = |all| DbAction::List {
        scope: scope(),
        collection: "tasks".into(),
        paging: DbPaging {
            limit: None,
            cursor: None,
            all,
        },
    };
    let one = run(&context(&server), list(false)).await.unwrap();
    assert_eq!(one["docs"].as_array().unwrap().len(), 1);
    assert_eq!(one["next_cursor"], "c2");
    assert_eq!(one["skipped_entries"], 1);
    let all = run(&context(&server), list(true)).await.unwrap();
    assert_eq!(all["docs"].as_array().unwrap().len(), 2);
    assert_eq!(all["next_cursor"], Value::Null);

    let looping = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"docs":[],"nextCursor":"same"})),
        )
        .mount(&looping)
        .await;
    assert!(run(&context(&looping), list(true)).await.is_err());
}
