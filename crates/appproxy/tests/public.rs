//! What opens without signing in: an application with public: true, and the
//! files of server.public-dir. The sign-in page shows both.

mod common;

use appproxy::config::Config;
use common::{get, send, sign_in, start};
use std::path::{Path, PathBuf};

fn directory(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("appproxy-public-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(path.join("reports")).expect("a directory");
    std::fs::write(path.join("handbook.txt"), "the handbook\n").expect("a file");
    std::fs::write(path.join("reports/q1.txt"), "first quarter\n").expect("a file");
    path
}

fn config(public_dir: &Path) -> String {
    format!(
        "
server:
  public-dir: '{}'
proxy:
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
    - name: bob
      password: secret
  specs:
    - id: board
      display-name: Status board
      container-image: image
      mode: single
      public: true
    - id: private-board
      container-image: image
      mode: single
      access: [alice]
",
        public_dir.display()
    )
}

#[tokio::test]
async fn a_public_application_opens_without_signing_in() {
    let dir = directory("app");
    let (mut server, state) = start(&config(&dir)).await;
    let addr = server.addr;
    let id = state
        .engine
        .list()
        .into_iter()
        .find(|proxy| proxy.spec_id == "board")
        .expect("the public container")
        .id;

    let answer = get(addr, "/app/board", &[]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    assert_eq!(answer.header("location"), format!("/app_i/{id}"));

    let answer = get(addr, &format!("/app_i/{id}"), &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("Status board"), "{}", answer.body);

    let answer = get(addr, &format!("/status/{id}"), &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("up"), "{}", answer.body);

    let answer = get(addr, &format!("/app_proxy/{id}/"), &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);

    let answer = get(addr, &format!("/heartbeat/{id}"), &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);

    // A visitor may not pause what serves everybody: they are told to sign in.
    let answer = send(addr, "POST", &format!("/pause/{id}"), &[], None).await;
    assert_eq!(answer.status, 401, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn an_application_that_is_not_public_still_needs_a_user() {
    let dir = directory("private");
    let (mut server, state) = start(&config(&dir)).await;
    let addr = server.addr;
    let id = state
        .engine
        .list()
        .into_iter()
        .find(|proxy| proxy.spec_id == "private-board")
        .expect("the private container")
        .id;

    let answer = get(addr, "/app/private-board", &[]).await;
    assert_eq!(answer.status, 302, "a browser is sent to sign in");
    assert!(
        answer.header("location").starts_with("/login"),
        "{}",
        answer.body
    );

    let answer = get(addr, &format!("/app_i/{id}"), &[]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);

    let answer = get(addr, &format!("/app_proxy/{id}/"), &[]).await;
    assert_eq!(answer.status, 401, "{}", answer.body);

    // The user it is for may open it.
    let alice = sign_in(addr, "alice", "secret").await;
    let answer = get(addr, &format!("/app_proxy/{id}/"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn the_sign_in_page_shows_what_is_public() {
    let dir = directory("login");
    let (mut server, _state) = start(&config(&dir)).await;
    let addr = server.addr;

    let answer = get(addr, "/login", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        answer.body.contains("Open without signing in"),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("Status board"), "{}", answer.body);
    assert!(answer.body.contains("/app/board"), "{}", answer.body);
    // The public files are served at /public and are not advertised here.
    assert!(!answer.body.contains("handbook.txt"), "{}", answer.body);
    assert!(
        !answer.body.contains("private-board"),
        "an application that is not public is not shown: {}",
        answer.body
    );
    server.stop();
}

#[tokio::test]
async fn a_signed_in_browser_is_not_shown_what_is_public() {
    let dir = directory("signed-in");
    let (mut server, _state) = start(&config(&dir)).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;

    // The sign-in page sends a signed-in user on.
    let answer = get(addr, "/login", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);

    // A refused attempt from a browser that is signed in shows no public list.
    let answer = send(
        addr,
        "POST",
        "/login",
        &[("cookie", &alice)],
        Some("name=alice&password=wrong&next=%2F"),
    )
    .await;
    assert_eq!(answer.status, 401, "{}", answer.body);
    assert!(
        !answer.body.contains("Open without signing in"),
        "{}",
        answer.body
    );
    server.stop();
}

#[tokio::test]
async fn the_public_files_are_served_without_signing_in() {
    let dir = directory("files");
    let (mut server, _state) = start(&config(&dir)).await;
    let addr = server.addr;

    let answer = get(addr, "/public/handbook.txt", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.body, "the handbook\n");
    assert!(answer.header("content-type").starts_with("text/plain"));

    // A directory without an index is listed, and its links lead to its own
    // files: a link that dropped the directory would answer 404.
    let answer = get(addr, "/public/reports/", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("q1.txt"), "{}", answer.body);
    assert!(
        answer.body.contains("/public/reports/q1.txt"),
        "the listing links to the file of this directory: {}",
        answer.body
    );

    let answer = get(addr, "/public/reports/q1.txt", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.body, "first quarter\n");

    // Nothing outside the directory is served.
    for path in [
        "/public/../application.yml",
        "/public/%2e%2e/%2e%2e/etc/passwd",
        "/public/reports/../../application.yml",
        "/public/nothing.txt",
    ] {
        let answer = get(addr, path, &[]).await;
        assert_eq!(answer.status, 404, "{path}: {}", answer.body);
    }

    // The API says what a visitor may open.
    let answer = get(addr, "/api/v1/public", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("\"id\":\"board\""), "{}", answer.body);
    assert!(answer.body.contains("handbook.txt"), "{}", answer.body);
    assert!(!answer.body.contains("private-board"), "{}", answer.body);
    server.stop();
}

#[test]
fn only_a_definition_that_serves_everybody_may_be_public() {
    for (mode, extra, message) in [
        ("", "", "public needs mode single or pool"),
        (
            "      mode: single\n",
            "      access: [alice]\n",
            "public does not take access or access-groups",
        ),
    ] {
        let text = format!(
            "proxy:\n  specs:\n    - id: board\n      container-image: image\n      public: true\n{mode}{extra}"
        );
        let error = Config::from_yaml(&text).expect_err("refused");
        assert!(
            error.to_string().contains(message),
            "{extra:?} is refused as {message}: {error}"
        );
    }
}
