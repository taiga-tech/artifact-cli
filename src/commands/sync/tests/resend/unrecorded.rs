//! A push whose attempt record cannot be written still deploys; only a later
//! resend of that attempt is unavailable.
use super::{context, edited_project, mount_unknown_first_send, options, ID};
use crate::commands::sync::publish;
use crate::config::REFUSE_SAVE;
use crate::error::{Error, Retry};
use serde_json::json;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

async fn mount_live(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/{ID}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"ver":"v1","live":"v1","title":"Example"})),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_push_deploys_when_its_attempt_cannot_be_recorded() {
    let directory = edited_project();
    let server = MockServer::start().await;
    mount_live(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/frame/deploy/direct"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"slug":ID,"version":"v2"})))
        .expect(1)
        .mount(&server)
        .await;
    REFUSE_SAVE.set(true);
    let result = publish::push(&context(&server), options(&directory, None, false)).await;
    REFUSE_SAVE.set(false);
    let result = result.unwrap();
    assert_eq!(result["version"], "v2");
    assert_eq!(result["attempt_recorded"], false);
}

#[tokio::test]
async fn an_unknown_outcome_without_a_record_does_not_offer_a_resend() {
    let directory = edited_project();
    let server = MockServer::start().await;
    mount_live(&server).await;
    mount_unknown_first_send(&server).await;
    REFUSE_SAVE.set(true);
    let result = publish::push(&context(&server), options(&directory, None, false)).await;
    REFUSE_SAVE.set(false);
    match result {
        Err(Error::OutcomeUnknown {
            attempt_id: Some(_),
            retry: Retry::None,
        }) => {}
        other => panic!("expected an unknown outcome without a resend, got {other:?}"),
    }
}
