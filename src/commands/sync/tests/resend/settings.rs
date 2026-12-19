//! A resend must send the same title, label and declaration as the first
//! send: a replay keeps what the first send published, so a resend with other
//! settings would report settings that never went live.
use super::{
    context, edited_project, mount_unknown_first_send, options, resends, unknown_attempt, ID,
};
use crate::cli::DeclarationArgs;
use crate::commands::sync::declare::Declaration;
use crate::commands::sync::publish::PushOptions;
use crate::error::Error;
use serde_json::{json, Value};
use tempfile::TempDir;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

/// v1 stays live and the artifact stores contract 0.2.40; every first send
/// times out.
async fn server() -> MockServer {
    let server = MockServer::start().await;
    let get = |route: String, body: Value| {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
    };
    get(
        format!("/api/frame/{ID}"),
        json!({"ver":"v1","live":"v1","title":"Example"}),
    )
    .mount(&server)
    .await;
    get(
        format!("/api/frame/read/{ID}"),
        json!({"contract":"0.2.40","capabilities":{}}),
    )
    .mount(&server)
    .await;
    get(
        "/api/frame/contract/0.2.40".into(),
        json!({"version":"0.2.40","capabilities":["db","user"]}),
    )
    .mount(&server)
    .await;
    mount_unknown_first_send(&server).await;
    server
}

fn declaring(
    directory: &TempDir,
    attempt: Option<&str>,
    capabilities: &[&str],
    clear: bool,
) -> PushOptions {
    let args = DeclarationArgs {
        capabilities: capabilities.iter().map(|s| s.to_string()).collect(),
        clear_capabilities: clear,
        contract: None,
    };
    PushOptions {
        declaration: Declaration::parse(&args).unwrap(),
        ..options(directory, attempt, false)
    }
}

async fn refused(
    server: &MockServer,
    first: PushOptions,
    resend: impl FnOnce(&str) -> PushOptions,
    field: &str,
) {
    let context = context(server);
    let attempt = unknown_attempt(&context, first).await;
    let error = crate::commands::sync::publish::push(&context, resend(&attempt))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Validation(_)), "{error:?}");
    assert!(error.to_string().contains(field), "{error}");
    assert_eq!(resends(server).await, 0);
}

#[tokio::test]
async fn a_resend_with_another_declaration_is_refused() {
    let directory = edited_project();
    let server = server().await;
    refused(
        &server,
        declaring(&directory, None, &[], true),
        |attempt| declaring(&directory, Some(attempt), &["db"], false),
        "declaration",
    )
    .await;
}

#[tokio::test]
async fn a_resend_with_another_title_is_refused() {
    let directory = edited_project();
    let server = server().await;
    refused(
        &server,
        PushOptions {
            title: Some("First".into()),
            ..options(&directory, None, false)
        },
        |attempt| PushOptions {
            title: Some("Second".into()),
            ..options(&directory, Some(attempt), false)
        },
        "title",
    )
    .await;
}

#[tokio::test]
async fn a_resend_with_another_label_is_refused() {
    let directory = edited_project();
    let server = server().await;
    refused(
        &server,
        options(&directory, None, false),
        |attempt| PushOptions {
            label: Some("later".into()),
            ..options(&directory, Some(attempt), false)
        },
        "label",
    )
    .await;
}

/// Omitting `--title` on the resend resolves to the title the first send used.
#[tokio::test]
async fn a_resend_with_the_same_settings_is_sent() {
    let directory = edited_project();
    let server = server().await;
    let context = context(&server);
    let attempt = unknown_attempt(&context, declaring(&directory, None, &["db"], false)).await;
    let result = crate::commands::sync::publish::push(
        &context,
        declaring(&directory, Some(&attempt), &["db"], false),
    )
    .await;
    assert!(
        matches!(result, Err(Error::OutcomeUnknown { .. })),
        "{result:?}"
    );
    assert_eq!(resends(&server).await, 1);
}
