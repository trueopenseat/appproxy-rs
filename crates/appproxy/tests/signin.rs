//! Signing in with the users of the configuration file: the page, the session
//! cookie, signing out, and who may use what.

use appproxy::config::Config;
use appproxy::server;
use appproxy::state::AppState;
use containerproxy::store::MemoryStore;
use containerproxy_test::TestBackend;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The SHA-256 of "secret".
const SECRET_DIGEST: &str = "2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b";

const CONFIG: &str = "
proxy:
  title: Test applications
  heartbeat-timeout: 0
  container-wait-time: 2000
  session-timeout: 30
  users:
    - name: alice
      password: secret
      groups: [analysts]
      admin: true
    - name: bob
      password-sha256: 2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b
  specs:
    - id: demo
      container-image: image
    - id: private
      container-image: image
      access-groups: [analysts]
";

struct Answer {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Answer {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = body {
        head.push_str(&format!(
            "Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    head.push_str("\r\n");
    if let Some(body) = body {
        head.push_str(body);
    }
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

async fn get(addr: SocketAddr, path: &str, headers: &[(&str, &str)]) -> Answer {
    send(addr, "GET", path, headers, None).await
}

/// The value to send back as a Cookie header.
fn cookie_of(answer: &Answer) -> String {
    answer
        .headers
        .get("set-cookie")
        .expect("a cookie")
        .split(';')
        .next()
        .unwrap_or_default()
        .to_string()
}

async fn start() -> (server::Server, AppState) {
    let config = Arc::new(Config::from_yaml(CONFIG).expect("valid"));
    assert!(config.report("application.yml").contains("ok"));
    let state = AppState::with_parts(
        config,
        Arc::new(TestBackend::new()),
        Arc::new(MemoryStore::new()),
    );
    let server = server::serve(state.clone(), "127.0.0.1:0")
        .await
        .expect("serve");
    (server, state)
}

#[tokio::test]
async fn a_request_without_a_user_goes_to_the_sign_in_page() {
    let (mut server, _state) = start().await;
    let addr = server.addr;

    let answer = get(addr, "/", &[]).await;
    assert_eq!(answer.status, 302);
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/login?next=%2F")
    );

    // The routes an application calls are refused outright, not redirected.
    let answer = get(addr, "/app_proxy/whatever/", &[]).await;
    assert_eq!(answer.status, 401);
    assert_eq!(answer.body, "sign in first\n");

    // The health check needs no user.
    assert_eq!(get(addr, "/health", &[]).await.status, 200);
    server.stop();
}

#[tokio::test]
async fn the_sign_in_page_asks_for_a_name_and_a_password() {
    let (mut server, _state) = start().await;
    let answer = get(server.addr, "/login?next=%2Fapp%2Fdemo", &[]).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains("name=\"password\""), "{}", answer.body);
    assert!(
        answer.body.contains("value=\"/app/demo\""),
        "{}",
        answer.body
    );
    server.stop();
}

#[tokio::test]
async fn a_name_and_a_password_sign_a_user_in() {
    let (mut server, state) = start().await;
    let addr = server.addr;

    let answer = send(
        addr,
        "POST",
        "/login",
        &[],
        Some("name=alice&password=secret&next=%2F"),
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/")
    );
    let cookie = cookie_of(&answer);
    assert!(cookie.starts_with("appproxy_session="), "{cookie}");
    assert_eq!(state.sessions.len(), 1);

    let answer = get(addr, "/", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 200);
    assert!(
        answer.body.contains("Signed in as alice"),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("/app/demo"), "{}", answer.body);
    // alice is in the analysts group.
    assert!(answer.body.contains("/app/private"), "{}", answer.body);
    assert!(answer.body.contains("/logout"), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_wrong_password_is_refused() {
    let (mut server, state) = start().await;
    let answer = send(
        server.addr,
        "POST",
        "/login",
        &[],
        Some("name=alice&password=wrong"),
    )
    .await;
    assert_eq!(answer.status, 401);
    assert!(answer.body.contains("do not match"), "{}", answer.body);
    assert!(!answer.headers.contains_key("set-cookie"));
    assert!(state.sessions.is_empty());
    server.stop();
}

#[tokio::test]
async fn a_password_kept_as_its_digest_still_signs_in() {
    let (mut server, _state) = start().await;
    let answer = send(
        server.addr,
        "POST",
        "/login",
        &[],
        Some("name=bob&password=secret"),
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let cookie = cookie_of(&answer);

    let answer = get(server.addr, "/", &[("cookie", &cookie)]).await;
    assert!(answer.body.contains("Signed in as bob"), "{}", answer.body);
    // bob is not in the analysts group.
    assert!(!answer.body.contains("/app/private"), "{}", answer.body);

    let answer = get(server.addr, "/app/private", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 403);
    server.stop();
}

#[tokio::test]
async fn signing_out_ends_the_session() {
    let (mut server, state) = start().await;
    let addr = server.addr;

    let answer = send(
        addr,
        "POST",
        "/login",
        &[],
        Some("name=alice&password=secret"),
    )
    .await;
    let cookie = cookie_of(&answer);

    let answer = get(addr, "/logout", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 302);
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/login")
    );
    assert_eq!(cookie_of(&answer), "appproxy_session=");
    assert!(
        answer
            .headers
            .get("set-cookie")
            .is_some_and(|cookie| cookie.contains("Max-Age=0")),
        "{:?}",
        answer.headers
    );
    assert!(state.sessions.is_empty());

    // The old cookie is worth nothing now.
    let answer = get(addr, "/", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 302);
    assert!(
        answer
            .headers
            .get("location")
            .is_some_and(|location| location.starts_with("/login"))
    );
    server.stop();
}

#[tokio::test]
async fn the_page_asked_for_before_signing_in_is_where_the_user_lands() {
    let (mut server, _state) = start().await;
    let addr = server.addr;

    let answer = get(addr, "/app/demo", &[]).await;
    assert_eq!(answer.status, 302);
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/login?next=%2Fapp%2Fdemo")
    );

    let answer = send(
        addr,
        "POST",
        "/login",
        &[],
        Some("name=alice&password=secret&next=%2Fapp%2Fdemo"),
    )
    .await;
    assert_eq!(answer.status, 302);
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/app/demo")
    );

    // A next page that names another site is dropped.
    let answer = send(
        addr,
        "POST",
        "/login",
        &[],
        Some("name=alice&password=secret&next=https%3A%2F%2Fexample.com"),
    )
    .await;
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/")
    );
    server.stop();
}

#[tokio::test]
async fn a_client_that_cannot_hold_a_cookie_may_send_the_name_and_password() {
    let (mut server, _state) = start().await;
    let addr = server.addr;
    let basic = format!("Basic {}", base64("bob:secret"));

    let answer = get(addr, "/", &[("authorization", &basic)]).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains("Signed in as bob"), "{}", answer.body);

    let wrong = format!("Basic {}", base64("bob:other"));
    assert_eq!(
        get(addr, "/", &[("authorization", &wrong)]).await.status,
        302
    );
    server.stop();
}

#[tokio::test]
async fn a_session_of_one_user_is_not_the_session_of_another() {
    let (mut server, _state) = start().await;
    let addr = server.addr;

    let alice = cookie_of(
        &send(
            addr,
            "POST",
            "/login",
            &[],
            Some("name=alice&password=secret"),
        )
        .await,
    );
    let bob = cookie_of(
        &send(
            addr,
            "POST",
            "/login",
            &[],
            Some("name=bob&password=secret"),
        )
        .await,
    );
    assert_ne!(alice, bob);

    let answer = get(addr, "/", &[("cookie", &alice)]).await;
    assert!(answer.body.contains("Signed in as alice"));
    let answer = get(addr, "/", &[("cookie", &bob)]).await;
    assert!(answer.body.contains("Signed in as bob"));
    server.stop();
}

#[tokio::test]
async fn the_digest_of_the_test_password_is_the_one_the_configuration_holds() {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(b"secret")
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(digest, SECRET_DIGEST);
}

fn base64(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(text)
}
