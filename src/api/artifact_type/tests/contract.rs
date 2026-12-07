use crate::api::*;
use serde_json::json;
use wiremock::{
    matchers::{method, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

const TYPE: &str = "22222222-2222-4222-8222-222222222222";
const ID: &str = "11111111-1111-4111-8111-111111111111";

async fn get(server: &MockServer, route: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

#[tokio::test]
async fn type_info_keeps_only_known_fields() {
    let server = MockServer::start().await;
    get(
        &server,
        &format!("/api/frame/types/{TYPE}"),
        ResponseTemplate::new(200).set_body_json(json!({
            "title":"Slides","description":"Decks","url":"https://claude.ai/artifact/x",
            "release":{"version":"t7","assetToken":"secret-token"},
            "files":[
                {"path":"SKILL.md","size":10,"content_type":"text/markdown","signed":"https://secret.test/"},
                {"path":"../escape","size":1}
            ]
        })),
    )
    .await;
    let info = ApiClient::mock(&server.uri())
        .type_info(TYPE)
        .await
        .unwrap();
    assert_eq!(info["release"], "t7");
    assert_eq!(
        info["files"],
        json!([{"path":"SKILL.md","size":10,"content_type":"text/markdown"}])
    );
    let text = info.to_string();
    assert!(!text.contains("secret"));
}

#[tokio::test]
async fn type_file_validates_and_encodes_the_path() {
    let server = MockServer::start().await;
    get(
        &server,
        &format!("/api/frame/types/{TYPE}/files/docs/A%20B.md"),
        ResponseTemplate::new(200)
            .set_body_json(json!({"text":"# Guide","truncated":true,"chars":7,"size_bytes":900})),
    )
    .await;
    let client = ApiClient::mock(&server.uri());
    let file = client.type_file(TYPE, "docs/A B.md").await.unwrap();
    assert_eq!(file["text"], "# Guide");
    assert_eq!(file["truncated"], true);
    for bad in ["../SKILL.md", "/etc/passwd", "a/%2e%2e/b", ".hidden"] {
        assert!(client.type_file(TYPE, bad).await.is_err(), "{bad}");
    }
}

#[tokio::test]
async fn type_instances_filter_by_relation_and_skip_bad_rows() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/types/{TYPE}/instances")))
        .and(query_param("rel", "mine"))
        .and(query_param("limit", "5"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"instances":[
                {"slug":ID,"rel":"mine","title":"Deck","published_at":"2026-12-01"},
                {"slug":"../bad"}
            ]})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let client = ApiClient::mock(&server.uri());
    let list = client.type_instances(TYPE, 5, "mine").await.unwrap();
    assert_eq!(list["instances"][0]["artifact_id"], ID);
    assert_eq!(list["instances"][0]["relation"], "mine");
    assert_eq!(list["skipped_entries"], 1);
    assert!(client.type_instances(TYPE, 0, "all").await.is_err());
    assert!(client.type_instances(TYPE, 5, "pinned").await.is_err());
}

#[tokio::test]
async fn contract_resolves_versions_and_reads_text_answers() {
    let server = MockServer::start().await;
    get(
        &server,
        "/api/frame/contract/latest",
        ResponseTemplate::new(200).set_body_json(json!({
            "version":"0.2.47","capabilities":["db","user","Bad Name"],"core":["artifact"],"claude":{}
        })),
    )
    .await;
    get(
        &server,
        "/api/frame/contract/0.2.47/prompt",
        ResponseTemplate::new(200).set_body_string("# Author guide"),
    )
    .await;
    get(
        &server,
        "/api/frame/contract/0.2.47/db.d.ts",
        ResponseTemplate::new(200).set_body_json(json!("declare const db: Db;")),
    )
    .await;
    let client = ApiClient::mock(&server.uri());
    let contract = client.contract("latest").await.unwrap();
    assert_eq!(contract["version"], "0.2.47");
    assert_eq!(contract["capabilities"], json!(["db", "user"]));
    assert_eq!(contract["claude"], true);
    assert_eq!(
        client.contract_prompt("0.2.47").await.unwrap(),
        "# Author guide"
    );
    assert_eq!(
        client.contract_definitions("0.2.47", "db").await.unwrap(),
        "declare const db: Db;"
    );
    for bad in ["1.2", "0.2.47/../x", "v1.0.0", ""] {
        assert!(client.contract(bad).await.is_err(), "{bad}");
    }
    assert!(client
        .contract_definitions("0.2.47", "../db")
        .await
        .is_err());
}
