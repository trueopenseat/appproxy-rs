//! Signing in with the users of the configuration file: the page, the session
//! cookie, signing out, and who may use what.

mod common;

use common::{base64, cookie_of, get, send, start as start_with};
use std::net::SocketAddr;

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

async fn start() -> (appproxy::server::Server, appproxy::state::AppState) {
    start_with(CONFIG).await
}

async fn sign_in(addr: SocketAddr, name: &str) -> String {
    common::sign_in(addr, name, "secret").await
}

#[tokio::test]
async fn a_request_without_a_user_goes_to_the_sign_in_page() {
    let (mut server, _state) = start().await;
    let addr = server.addr;

    let answer = get(addr, "/", &[]).await;
    assert_eq!(answer.status, 302);
    assert_eq!(answer.header("location"), "/login?next=%2F");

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
    assert_eq!(answer.header("location"), "/");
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
    let cookie = sign_in(server.addr, "bob").await;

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
    let cookie = sign_in(addr, "alice").await;

    let answer = get(addr, "/logout", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 302);
    assert_eq!(answer.header("location"), "/login");
    assert_eq!(cookie_of(&answer), "appproxy_session=");
    assert!(answer.header("set-cookie").contains("Max-Age=0"));
    assert!(state.sessions.is_empty());

    // The old cookie is worth nothing now.
    let answer = get(addr, "/", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 302);
    assert!(answer.header("location").starts_with("/login"));
    server.stop();
}

#[tokio::test]
async fn the_page_asked_for_before_signing_in_is_where_the_user_lands() {
    let (mut server, _state) = start().await;
    let addr = server.addr;

    let answer = get(addr, "/app/demo", &[]).await;
    assert_eq!(answer.status, 302);
    assert_eq!(answer.header("location"), "/login?next=%2Fapp%2Fdemo");

    let answer = send(
        addr,
        "POST",
        "/login",
        &[],
        Some("name=alice&password=secret&next=%2Fapp%2Fdemo"),
    )
    .await;
    assert_eq!(answer.status, 302);
    assert_eq!(answer.header("location"), "/app/demo");

    // A next page that names another site is dropped.
    let answer = send(
        addr,
        "POST",
        "/login",
        &[],
        Some("name=alice&password=secret&next=https%3A%2F%2Fexample.com"),
    )
    .await;
    assert_eq!(answer.header("location"), "/");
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

    let alice = sign_in(addr, "alice").await;
    let bob = sign_in(addr, "bob").await;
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
