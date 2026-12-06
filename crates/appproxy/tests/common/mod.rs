//! What the tests of the server share: a small HTTP client that speaks to a
//! server on a port, and a server started from a configuration.
#![allow(dead_code)]

use appproxy::config::Config;
use appproxy::server::Server;
use appproxy::state::AppState;
use containerproxy::store::MemoryStore;
use containerproxy_test::TestBackend;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// What a server answered.
pub struct Answer {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
}

impl Answer {
    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map(String::as_str)
            .unwrap_or_else(|| panic!("no {name} header in {:?}", self.headers))
    }
}

/// One request, written to the socket by hand so that a test can send
/// anything, including a request a browser would not.
pub async fn send(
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

pub async fn get(addr: SocketAddr, path: &str, headers: &[(&str, &str)]) -> Answer {
    send(addr, "GET", path, headers, None).await
}

/// The value to send back as a Cookie header.
pub fn cookie_of(answer: &Answer) -> String {
    answer
        .headers
        .get("set-cookie")
        .expect("a cookie")
        .split(';')
        .next()
        .unwrap_or_default()
        .to_string()
}

pub fn base64(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(text)
}

/// A server on a free port, with the engine's in-process backend and the
/// sign-in of the configuration.
pub async fn start(config: &str) -> (Server, AppState) {
    let config = Arc::new(Config::from_yaml(config).expect("a valid configuration"));
    let state = AppState::with_parts(
        config,
        Arc::new(TestBackend::new()),
        Arc::new(MemoryStore::new()),
    );
    let server = appproxy::server::serve(state.clone(), "127.0.0.1:0")
        .await
        .expect("serve");
    (server, state)
}

/// Start an app for a user and wait until it is up, as the browser would.
pub async fn open_app(addr: SocketAddr, cookie: &str, spec_id: &str) -> String {
    let answer = get(addr, &format!("/app/{spec_id}"), &[("cookie", cookie)]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let id = answer
        .header("location")
        .trim_start_matches("/app_i/")
        .to_string();
    let answer = get(addr, &format!("/status/{id}"), &[("cookie", cookie)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("\"up\""), "{}", answer.body);
    id
}

/// The cookie of a user who signed in with a name and a password.
pub async fn sign_in(addr: SocketAddr, name: &str, password: &str) -> String {
    let answer = send(
        addr,
        "POST",
        "/login",
        &[],
        Some(&format!("name={name}&password={password}&next=%2F")),
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    cookie_of(&answer)
}
