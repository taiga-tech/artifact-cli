//! A staged create: the service reserves the ID before the deploy.
use crate::commands::sync::publish;
use crate::commands::sync::tests::fixtures::staged::{
    big, context, mount_deploy, mount_prepare, mount_upload_echo, posts, sha, source, ID,
};
use crate::config::Project;
use serde_json::json;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

fn create_mocks_perm(server: &MockServer) -> impl std::future::Future<Output = ()> + '_ {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"read":{"mode":"owner","users":[]},"version":"p1"})),
        )
        .mount(server)
}

#[tokio::test]
async fn create_reserves_an_id_then_deploys_to_it_without_a_base_version() {
    let server = MockServer::start().await;
    let hash = sha(big().as_bytes());
    mount_prepare(&server, std::slice::from_ref(&hash)).await;
    mount_upload_echo(&server, &hash, big().len()).await;
    mount_deploy(&server).await;
    create_mocks_perm(&server).await;
    let directory = source();
    let result = publish::create(&context(&server), directory.path(), None, None, false, None)
        .await
        .unwrap();
    assert_eq!(result["route"], "staged");
    assert_eq!(result["artifact_id"], ID);
    let sent = posts(&server).await;
    assert!(
        sent[0].1.get("slug").is_none(),
        "the first prepare asks for an ID"
    );
    assert_eq!(sent[2].1["slug"], ID);
    assert!(sent[2].1.get("baseVersion").is_none());
    assert_eq!(sent[2].1["manifest"]["big.txt"]["sha256"], hash);
    assert!(Project::required(directory.path()).is_ok());
}

#[tokio::test]
async fn a_failed_upload_reports_the_reserved_id_and_never_deploys() {
    let server = MockServer::start().await;
    mount_prepare(&server, &[sha(big().as_bytes())]).await;
    Mock::given(method("POST"))
        .and(path("/api/frame/upload"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    mount_deploy(&server).await;
    let directory = source();
    let error = publish::create(&context(&server), directory.path(), None, None, false, None)
        .await
        .unwrap_err();
    let json = error.as_json();
    assert_eq!(json["error"]["reserved_artifact_id"], ID);
    assert!(error.to_string().contains("info"), "{error}");
    assert!(posts(&server)
        .await
        .iter()
        .all(|(path, _)| path != "/api/frame/deploy/direct"));
    assert!(
        Project::required(directory.path()).is_err(),
        "nothing is saved locally before the artifact exists"
    );
}

#[tokio::test]
async fn an_unusable_prepare_answer_for_a_new_artifact_still_reports_the_reserved_id() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/prepare"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"missing":["not-a-hash"]})),
        )
        .mount(&server)
        .await;
    let directory = source();
    let error = publish::create(&context(&server), directory.path(), None, None, false, None)
        .await
        .unwrap_err();
    assert_eq!(error.as_json()["error"]["reserved_artifact_id"], ID);
}
