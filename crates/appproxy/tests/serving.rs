//! The server end to end, against the engine's in-process backend: the pages,
//! starting an application, the routes into it, and who may see what.

use appproxy::auth::{Auth, User};
use appproxy::config::Config;
use appproxy::server;
use appproxy::state::AppState;
use containerproxy::store::MemoryStore;
use containerproxy_test::TestBackend;
use hyper::Request;
use hyper::body::Incoming;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const CONFIG: &str = "
proxy:
  title: Test applications
  heartbeat-timeout: 0
  container-wait-time: 2000
  specs:
    - id: demo
      display-name: The demo
      container-image: image
    - id: private
      container-image: image
      access: [alice]
";

/// Who the request says it is, through a header.
struct HeaderUser;

impl Auth for HeaderUser {
    fn identify(&self, request: &Request<Incoming>) -> Option<User> {
        let name = request
            .headers()
            .get("x-user")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("anonymous");
        Some(User::new(name))
    }
}

struct Answer {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn request(addr: SocketAddr, path: &str, user: Option<&str>) -> Answer {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let mut head = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if let Some(user) = user {
        head.push_str(&format!("x-user: {user}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await.expect("write");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read");
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_lowercase(), value.trim().to_string());
        }
    }
    Answer {
        status,
        headers,
        body: body.to_string(),
    }
}

async fn start() -> (server::Server, AppState) {
    let config = Arc::new(Config::from_yaml(CONFIG).expect("valid"));
    let state = AppState::new(
        config,
        Arc::new(TestBackend::new()),
        Arc::new(HeaderUser),
        Arc::new(MemoryStore::new()),
    );
    let server = server::serve(state.clone(), "127.0.0.1:0")
        .await
        .expect("serve");
    (server, state)
}

/// Ask for an app and wait until it is up, as the browser would.
async fn open_app(addr: SocketAddr, spec_id: &str, user: &str) -> String {
    let answer = request(addr, &format!("/app/{spec_id}"), Some(user)).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let location = answer.headers.get("location").expect("a location").clone();
    let id = location.trim_start_matches("/app_i/").to_string();
    let answer = request(addr, &format!("/status/{id}"), Some(user)).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("\"up\""), "{}", answer.body);
    id
}

#[tokio::test]
async fn the_index_lists_the_applications_a_user_may_use() {
    let (mut server, _state) = start().await;
    let addr = server.addr;

    let answer = request(addr, "/", Some("alice")).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains("Test applications"), "{}", answer.body);
    assert!(answer.body.contains("/app/demo"), "{}", answer.body);
    assert!(answer.body.contains("/app/private"), "{}", answer.body);

    let answer = request(addr, "/", Some("bob")).await;
    assert!(answer.body.contains("/app/demo"), "{}", answer.body);
    assert!(
        !answer.body.contains("/app/private"),
        "bob may not use it: {}",
        answer.body
    );
    server.stop();
}

#[tokio::test]
async fn asking_for_an_app_starts_it_and_redirects_to_its_page() {
    let (mut server, state) = start().await;
    let addr = server.addr;

    let id = open_app(addr, "demo", "alice").await;
    assert_eq!(state.engine.list().len(), 1);
    let proxy = state.engine.get(&id).expect("the instance");
    assert_eq!(proxy.user_id, "alice");

    // Asking again goes to the instance that is already running.
    let answer = request(addr, "/app/demo", Some("alice")).await;
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some(format!("/app_i/{id}").as_str())
    );
    assert_eq!(state.engine.list().len(), 1, "no second instance");
    server.stop();
}

#[tokio::test]
async fn the_wrapper_page_points_at_the_instance() {
    let (mut server, _state) = start().await;
    let addr = server.addr;
    let id = open_app(addr, "demo", "alice").await;

    let answer = request(addr, &format!("/app_i/{id}"), Some("alice")).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains("The demo"), "{}", answer.body);
    assert!(
        answer.body.contains(&format!("/app_proxy/{id}/")),
        "{}",
        answer.body
    );
    server.stop();
}

#[tokio::test]
async fn traffic_reaches_the_container() {
    let (mut server, _state) = start().await;
    let addr = server.addr;
    let id = open_app(addr, "demo", "alice").await;

    let answer = request(addr, &format!("/app_proxy/{id}/"), Some("alice")).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("hello from"), "{}", answer.body);

    let answer = request(addr, &format!("/app_proxy/{id}/echo?x=1"), Some("alice")).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains("/echo?x=1"), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_heartbeat_answers_and_keeps_the_instance() {
    let (mut server, _state) = start().await;
    let addr = server.addr;
    let id = open_app(addr, "demo", "alice").await;

    let answer = request(addr, &format!("/heartbeat/{id}"), Some("alice")).await;
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, "ok\n");
    server.stop();
}

#[tokio::test]
async fn an_unknown_application_is_not_found() {
    let (mut server, _state) = start().await;
    let answer = request(server.addr, "/app/nope", Some("alice")).await;
    assert_eq!(answer.status, 404);
    server.stop();
}

#[tokio::test]
async fn an_application_a_user_may_not_use_is_refused() {
    let (mut server, state) = start().await;
    let answer = request(server.addr, "/app/private", Some("bob")).await;
    assert_eq!(answer.status, 403);
    assert!(state.engine.list().is_empty(), "nothing was started");
    server.stop();
}

#[tokio::test]
async fn an_instance_of_another_user_is_out_of_reach() {
    let (mut server, _state) = start().await;
    let addr = server.addr;
    let id = open_app(addr, "demo", "alice").await;

    for path in [
        format!("/app_i/{id}"),
        format!("/app_proxy/{id}/"),
        format!("/heartbeat/{id}"),
        format!("/status/{id}"),
    ] {
        let answer = request(addr, &path, Some("bob")).await;
        assert_eq!(answer.status, 404, "{path}: {}", answer.body);
    }
    server.stop();
}

#[tokio::test]
async fn the_status_of_an_instance_that_is_gone_says_so() {
    let (mut server, state) = start().await;
    let addr = server.addr;
    let id = open_app(addr, "demo", "alice").await;

    state.engine.stop(&id, "test").await.expect("stopped");
    let answer = request(addr, &format!("/status/{id}"), Some("alice")).await;
    assert_eq!(answer.status, 404);
    assert!(answer.body.contains("gone"), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn the_health_endpoint_answers_without_a_user() {
    let (mut server, _state) = start().await;
    let answer = request(server.addr, "/health", None).await;
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, "ok\n");
    server.stop();
}
