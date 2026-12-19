//! Waits for an answer: silence is bounded, and a large body gets time to be sent.
use crate::api::*;
use crate::error::Error;
use reqwest::{header::HeaderMap, Method};
use std::time::Duration;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

async fn answering_after(delay: Duration) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/slow"))
        .respond_with(ResponseTemplate::new(200).set_delay(delay))
        .mount(&server)
        .await;
    server
}

fn client(server: &MockServer, idle: Duration) -> ApiClient {
    let mut client = ApiClient::mock(&server.uri());
    client.idle = idle;
    client
}

#[test]
fn the_answer_wait_grows_with_the_body_so_a_large_upload_can_finish() {
    let wait = answer_wait(Duration::from_secs(60), 18 * 1024 * 1024);
    assert_eq!(wait, Duration::from_secs(60 + 576));
    assert!(wait < TOTAL);
    assert_eq!(answer_wait(IDLE, 0), IDLE);
}

#[tokio::test]
async fn a_silent_server_fails_after_the_idle_time() {
    let server = answering_after(Duration::from_secs(2)).await;
    let error = client(&server, Duration::from_millis(200))
        .send(Method::POST, "/slow", Some(vec![0; 16]), HeaderMap::new())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Network));
}

#[tokio::test]
async fn a_large_body_is_given_time_before_its_answer() {
    // One second of upload time on top of the idle time covers the delay.
    let server = answering_after(Duration::from_millis(600)).await;
    let body = vec![0; MIN_UPLOAD_BYTES_PER_SEC as usize];
    client(&server, Duration::from_millis(200))
        .send(Method::POST, "/slow", Some(body), HeaderMap::new())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_body_that_stops_arriving_fails_after_the_idle_time() {
    // wiremock delays only the headers, so a raw socket sends part of a body.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut socket, _) = listener.accept().unwrap();
        let _ = socket.read(&mut [0; 4096]);
        let _ = socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 10\r\n\r\n{\"a\"");
        std::thread::sleep(Duration::from_secs(5));
    });
    let mut client = ApiClient::mock(&origin);
    client.idle = Duration::from_millis(200);
    let started = std::time::Instant::now();
    let error = client
        .send(Method::GET, "/stalled", None, HeaderMap::new())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Network));
    assert!(started.elapsed() < Duration::from_secs(2));
}
