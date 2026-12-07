use crate::api::comments::{answered, awaiting};
use crate::api::*;
use serde_json::json;
use wiremock::{
    matchers::{body_json, method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const CLIENT: &str = "22222222-2222-4222-8222-222222222222";

fn person(to_claude: bool) -> Value {
    json!({"is_claude": false, "to_claude_at": if to_claude { json!("t") } else { Value::Null }})
}

fn claude() -> Value {
    json!({"is_claude": true, "to_claude_at": null})
}

#[test]
fn awaiting_and_answered_follow_the_last_request() {
    let cases = [
        (vec![], false, false),
        (vec![person(false)], false, false),
        (vec![person(true)], true, false),
        (vec![person(true), claude()], false, true),
        (vec![person(true), claude(), person(true)], true, false),
        (vec![person(true), claude(), person(false)], false, true),
    ];
    for (comments, waiting, done) in cases {
        assert_eq!(awaiting(&comments), waiting, "{comments:?}");
        assert_eq!(answered(&comments), done, "{comments:?}");
    }
}

#[tokio::test]
async fn threads_keep_known_fields_names_and_flags() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/comments/{ID}")))
        .and(query_param("names", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "names": {"acct-1": "Alice"},
            "viewer": {"account": "acct-0", "email": "private@example.test"},
            "threads": [
                {"id":"th_1","created_at":"c","claude_activated_at":"a",
                 "anchor":{"path":"index.html","label":"Title","file_sha":"secret-sha"},
                 "comments":[
                    {"id":"c1","author":{"account":"acct-1"},"text":"Please fix","to_claude_at":"t"},
                    {"id":"../bad","author":{"account":"acct-1"},"text":"x"}
                 ]},
                {"id":"th 2","comments":[]}
            ]
        })))
        .mount(&server)
        .await;
    let result = ApiClient::mock(&server.uri()).comments(ID).await.unwrap();
    assert_eq!(result["viewer"], "acct-0");
    assert_eq!(result["skipped_entries"], 2);
    let thread = &result["threads"][0];
    assert_eq!(thread["awaiting_claude"], true);
    assert_eq!(thread["answered"], false);
    assert_eq!(
        thread["anchor"],
        json!({"path":"index.html","label":"Title"})
    );
    let comment = &thread["comments"][0];
    assert_eq!(comment["author"]["name"], "Alice");
    assert_eq!(comment["is_claude"], false);
    let text = result.to_string();
    assert!(!text.contains("private@example.test"));
    assert!(!text.contains("secret-sha"));
}

#[tokio::test]
async fn a_reply_sends_the_client_id_and_reports_a_replay() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/comments/{ID}/th_1")))
        .and(body_json(
            json!({"id": CLIENT, "text": "Done", "answers_summon": true}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(
            json!({"thread_id":"th_1","comment_id":"c9","replayed":true,"payload":{"secret":1}}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let result = ApiClient::mock(&server.uri())
        .reply(ID, "th_1", "Done", CLIENT, true)
        .await
        .unwrap();
    assert_eq!(result["comment_id"], "c9");
    assert_eq!(result["replayed"], true);
    assert!(!result.to_string().contains("secret"));
}

#[tokio::test]
async fn a_failed_reply_points_to_retrying_with_the_same_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .reply(ID, "th_1", "Done", CLIENT, false)
        .await
        .unwrap_err();
    let json = error.as_json();
    assert_eq!(json["error"]["code"], "outcome_unknown");
    assert_eq!(json["error"]["attempt_id"], CLIENT);
    assert!(json["error"]["hint"].as_str().unwrap().contains("--id"));
    assert_eq!(error.exit_code(), 5);
}

#[tokio::test]
async fn resolve_and_profiles_send_the_documented_requests() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/api/frame/comments/{ID}/th_1/session-resolve"
        )))
        .and(body_json(json!({"resolved": true})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/api/frame/user/profiles/{ID}")))
        .and(body_json(json!({"ids": ["u_a", "u_b"]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"profiles":{
            "u_a":{"name":"Ann","guest":false,"email":"hidden@example.test"},
            "u_other":{"name":"Not asked"}
        }})))
        .expect(1)
        .mount(&server)
        .await;
    let client = ApiClient::mock(&server.uri());
    client.resolve_thread(ID, "th_1").await.unwrap();
    let profiles = client
        .profiles(ID, &["u_a".into(), "u_b".into()])
        .await
        .unwrap();
    assert_eq!(
        profiles["profiles"],
        json!({"u_a":{"name":"Ann","guest":false}})
    );
    assert!(client.profiles(ID, &[]).await.is_err());
    assert!(client.profiles(ID, &["../x".into()]).await.is_err());
    let many: Vec<String> = (0..65).map(|i| format!("u_{i}")).collect();
    assert!(client.profiles(ID, &many).await.is_err());
    assert!(client.resolve_thread(ID, "a/b").await.is_err());
}

#[tokio::test]
async fn an_undeclared_capability_is_explained() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"error":"not_declared"})))
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .profiles(ID, &["u_a".into()])
        .await
        .unwrap_err();
    assert_eq!(
        (error.code(), error.exit_code()),
        ("capability_not_declared", 2)
    );
}
