use crate::api::sharing::change::{applied, patch_body};
use crate::api::*;
use serde_json::json;
use wiremock::{
    matchers::{body_json, header, method, path},
    Mock, MockServer, ResponseTemplate,
};

const ID: &str = "11111111-1111-4111-8111-111111111111";
const OWNER: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const ALICE: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const BOB: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

fn settings(mode: &str, users: &[&str]) -> Value {
    json!({"read":{"mode":mode,"users":users},"viewers":[],"commenters":[],
        "viewersEnabled":true,"commentersEnabled":true,"owner_account":OWNER,"version":"p1"})
}

fn change(add: &[&str], remove: &[&str], access: Access) -> MemberChange {
    let ids = |list: &[&str]| list.iter().map(|id| id.to_string()).collect::<Vec<_>>();
    MemberChange::new(&ids(add), &ids(remove), access).unwrap()
}

#[test]
fn member_changes_follow_the_sharing_rules() {
    let cases = [
        // Adding to a private artifact shares with specific people, commenting by default.
        (
            settings("owner", &[]),
            change(&[ALICE], &[], Access::Comment),
            Some(json!({"read":{"mode":"users","users":[ALICE]},"commenters":[ALICE]})),
        ),
        // View-only adds a viewer, not a commenter.
        (
            settings("owner", &[]),
            change(&[ALICE], &[], Access::View),
            Some(json!({"read":{"mode":"users","users":[ALICE]},"viewers":[ALICE]})),
        ),
        // Removing the last person makes it private again.
        (
            settings("users", &[ALICE]),
            change(&[], &[ALICE], Access::Comment),
            Some(json!({"read":{"mode":"owner","users":[]}})),
        ),
        // Organization sharing stays organization sharing.
        (
            settings("org", &[]),
            change(&[BOB], &[], Access::Comment),
            Some(json!({"read":{"mode":"org","users":[BOB]},"commenters":[BOB]})),
        ),
        // The owner is never added; nothing to change.
        (
            settings("owner", &[]),
            change(&[OWNER], &[], Access::Comment),
            None,
        ),
        // Removing someone who is not there changes nothing.
        (
            settings("users", &[ALICE]),
            change(&[], &[BOB], Access::Comment),
            None,
        ),
    ];
    for (current, change, expected) in cases {
        assert_eq!(
            patch_body(&current, &change).unwrap(),
            expected,
            "{change:?}"
        );
    }
}

#[test]
fn invalid_member_changes_are_refused() {
    let public = settings("public", &[]);
    assert!(patch_body(&public, &change(&[ALICE], &[], Access::Comment)).is_err());
    let mut no_viewers = settings("owner", &[]);
    no_viewers["viewersEnabled"] = json!(false);
    assert!(patch_body(&no_viewers, &change(&[ALICE], &[], Access::View)).is_err());
    assert!(MemberChange::new(&["not-a-uuid".into()], &[], Access::Comment).is_err());
    assert!(MemberChange::new(&[ALICE.into()], &[ALICE.into()], Access::Comment).is_err());
    assert!(MemberChange::new(&[], &[], Access::Comment).is_err());
    // Mixed-case input is normalized.
    let upper = MemberChange::new(&[ALICE.to_uppercase()], &[], Access::Comment).unwrap();
    assert_eq!(upper.add, [ALICE]);
}

#[test]
fn applied_detects_missing_additions_and_lingering_removals() {
    let added = change(&[ALICE], &[], Access::Comment);
    assert!(applied(&settings("users", &[ALICE]), &added).unwrap());
    assert!(!applied(&settings("owner", &[]), &added).unwrap());
    let removed = change(&[], &[ALICE], Access::Comment);
    let mut lingering = settings("owner", &[]);
    lingering["commenters"] = json!([ALICE]);
    assert!(!applied(&lingering, &removed).unwrap());
}

#[tokio::test]
async fn set_members_patches_with_if_match_and_verifies() {
    let server = MockServer::start().await;
    let after = settings("users", &[ALICE]);
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(settings("owner", &[])))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(after))
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .and(header("if-match", "p1"))
        .and(body_json(
            json!({"read":{"mode":"users","users":[ALICE]},"commenters":[ALICE]}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let result = ApiClient::mock(&server.uri())
        .set_members(ID, &change(&[ALICE], &[], Access::Comment))
        .await
        .unwrap();
    assert_eq!(result["changed"], true);
    assert_eq!(result["users"], json!([ALICE]));
    assert_eq!(result["commenters"], json!([]));
}

#[tokio::test]
async fn set_members_without_a_change_sends_no_patch() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(settings("users", &[ALICE])))
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let result = ApiClient::mock(&server.uri())
        .set_members(ID, &change(&[], &[BOB], Access::Comment))
        .await
        .unwrap();
    assert_eq!(result["changed"], false);
}

#[tokio::test]
async fn set_members_reports_conflicts_unconfirmed_and_unknown_outcomes() {
    for (status, verify, expected) in [
        (409, None, "version_conflict"),
        (503, None, "outcome_unknown"),
        (200, Some(settings("owner", &[])), "unexpected_response"),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("/api/frame/perm/{ID}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(verify.unwrap_or(settings("owner", &[]))),
            )
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let error = ApiClient::mock(&server.uri())
            .set_members(ID, &change(&[ALICE], &[], Access::Comment))
            .await
            .unwrap_err();
        assert_eq!(error.code(), expected, "HTTP {status}");
    }
}

#[tokio::test]
async fn set_members_is_refused_while_sharing_is_frozen() {
    let server = MockServer::start().await;
    let mut frozen = settings("owner", &[]);
    frozen["readModeFrozen"] = json!(true);
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(frozen))
        .mount(&server)
        .await;
    let error = ApiClient::mock(&server.uri())
        .set_members(ID, &change(&[ALICE], &[], Access::Comment))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Protocol(_)), "{error:?}");
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        1,
        "no PATCH"
    );
}

/// The PATCH succeeded, so sharing may already have changed even though the
/// follow-up read failed. That is an unknown outcome, not an ordinary failure.
async fn failing_verification(server: &MockServer, before: Value, status: u16) {
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(before))
        .up_to_n_times(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(status))
        .mount(server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("/api/frame/perm/{ID}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn failed_verification_after_a_mode_change_is_an_unknown_outcome() {
    let server = MockServer::start().await;
    failing_verification(&server, settings("owner", &[]), 500).await;
    let error = ApiClient::mock(&server.uri())
        .set_sharing(ID, "org")
        .await
        .unwrap_err();
    assert!(matches!(error, Error::OutcomeUnknown { .. }), "{error:?}");
}

#[tokio::test]
async fn failed_verification_after_a_member_change_is_an_unknown_outcome() {
    let server = MockServer::start().await;
    failing_verification(&server, settings("owner", &[]), 500).await;
    let error = ApiClient::mock(&server.uri())
        .set_members(ID, &change(&[ALICE], &[], Access::Comment))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::OutcomeUnknown { .. }), "{error:?}");
}

/// Any failed read-back after the PATCH leaves the change unconfirmed, whatever
/// the status: rate limits, expired sessions and missing pages included.
#[tokio::test]
async fn every_failed_verification_status_is_an_unknown_outcome() {
    for status in [401, 403, 404, 429] {
        let server = MockServer::start().await;
        failing_verification(&server, settings("owner", &[]), status).await;
        let error = ApiClient::mock(&server.uri())
            .set_sharing(ID, "org")
            .await
            .unwrap_err();
        assert!(
            matches!(error, Error::OutcomeUnknown { .. }),
            "status {status}: {error:?}"
        );
    }
}
