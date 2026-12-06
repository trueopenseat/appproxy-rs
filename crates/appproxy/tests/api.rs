//! The JSON API under /api/v1.

mod common;

use common::{get, send, sign_in, start};
use serde_json::Value;

const CONFIG: &str = "
proxy:
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
      admin: true
    - name: bob
      password: secret
  specs:
    - id: demo
      container-image: image
    - id: board
      container-image: image
      mode: single
      public: true
";

fn json(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|error| panic!("{error}: {body}"))
}

#[tokio::test]
async fn the_api_lists_its_endpoints_and_describes_itself() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;

    let answer = get(addr, "/api/v1", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let index = json(&answer.body);
    assert_eq!(index["version"], 1);
    let endpoints = index["endpoints"].as_array().expect("endpoints");
    assert!(
        endpoints
            .iter()
            .any(|endpoint| endpoint["path"] == "/api/v1/public"),
        "{}",
        answer.body
    );

    let answer = get(addr, "/api/v1/docs", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        answer.body.contains("# The appproxyd API"),
        "{}",
        answer.body
    );
    assert!(answer.header("content-type").starts_with("text/markdown"));

    let answer = get(addr, "/api/v1/health", &[]).await;
    assert_eq!(answer.status, 200);
    assert_eq!(json(&answer.body)["status"], "ok");
    server.stop();
}

#[tokio::test]
async fn a_user_signs_in_through_the_api() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;

    let answer = get(addr, "/api/v1/login", &[]).await;
    assert_eq!(json(&answer.body)["method"], "password");

    let answer = send(
        addr,
        "POST",
        "/api/v1/login",
        &[],
        Some("{\"name\":\"alice\",\"password\":\"wrong\"}"),
    )
    .await;
    assert_eq!(answer.status, 401, "{}", answer.body);
    assert!(answer.body.contains("error"), "{}", answer.body);

    let answer = send(
        addr,
        "POST",
        "/api/v1/login",
        &[],
        Some("{\"name\":\"alice\",\"password\":\"secret\"}"),
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(json(&answer.body)["id"], "alice");
    assert_eq!(json(&answer.body)["admin"], true);
    let cookie = common::cookie_of(&answer);

    let answer = get(addr, "/api/v1/me", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(json(&answer.body)["name"], "alice");

    let answer = send(addr, "POST", "/api/v1/logout", &[("cookie", &cookie)], None).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let answer = get(addr, "/api/v1/me", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 401, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_user_starts_an_application_and_works_with_its_instance() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;

    let answer = get(addr, "/api/v1/apps", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let apps = json(&answer.body);
    assert_eq!(apps[0]["id"], "demo");
    assert_eq!(apps[0]["mode"], "per-user");
    assert_eq!(apps[1]["id"], "board");
    assert_eq!(apps[1]["mode"], "single");
    assert_eq!(apps[1]["public"], true);

    let answer = send(
        addr,
        "POST",
        "/api/v1/apps/demo/start",
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let started = json(&answer.body);
    let id = started["id"].as_str().expect("an id").to_string();
    assert_eq!(started["url"], format!("/app_i/{id}"));
    assert_eq!(started["proxy_url"], format!("/app_proxy/{id}/"));

    // Starting again answers with the same instance.
    let answer = send(
        addr,
        "POST",
        "/api/v1/apps/demo/start",
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(json(&answer.body)["id"], id);

    let answer = get(addr, "/api/v1/instances", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        json(&answer.body)
            .as_array()
            .expect("instances")
            .iter()
            .any(|instance| instance["id"] == id),
        "{}",
        answer.body
    );

    let answer = get(
        addr,
        &format!("/api/v1/instances/{id}"),
        &[("cookie", &alice)],
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(json(&answer.body)["status"], "up");

    let answer = send(
        addr,
        "POST",
        &format!("/api/v1/instances/{id}/pause"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let answer = send(
        addr,
        "POST",
        &format!("/api/v1/instances/{id}/resume"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let answer = send(
        addr,
        "POST",
        &format!("/api/v1/instances/{id}/stop"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(json(&answer.body)["stopped"], true);
    server.stop();
}

#[tokio::test]
async fn an_instance_of_another_user_is_not_yours() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    let answer = send(
        addr,
        "POST",
        "/api/v1/apps/demo/start",
        &[("cookie", &alice)],
        None,
    )
    .await;
    let id = json(&answer.body)["id"]
        .as_str()
        .expect("an id")
        .to_string();

    let answer = get(
        addr,
        &format!("/api/v1/instances/{id}"),
        &[("cookie", &bob)],
    )
    .await;
    assert_eq!(answer.status, 403, "{}", answer.body);

    let answer = send(
        addr,
        "POST",
        &format!("/api/v1/instances/{id}/stop"),
        &[("cookie", &bob)],
        None,
    )
    .await;
    assert_eq!(answer.status, 403, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_visitor_who_is_not_signed_in_reaches_only_what_is_public() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;

    let answer = get(addr, "/api/v1/me", &[]).await;
    assert_eq!(answer.status, 401, "{}", answer.body);

    let answer = get(addr, "/api/v1/apps", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let apps = json(&answer.body);
    assert_eq!(apps.as_array().expect("apps").len(), 1);
    assert_eq!(apps[0]["id"], "board");

    let answer = send(addr, "POST", "/api/v1/apps/demo/start", &[], None).await;
    assert_eq!(answer.status, 403, "{}", answer.body);

    let answer = send(addr, "POST", "/api/v1/apps/board/start", &[], None).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let id = json(&answer.body)["id"]
        .as_str()
        .expect("an id")
        .to_string();

    // A visitor may not stop or pause what serves everybody.
    for what in ["stop", "pause"] {
        let answer = send(
            addr,
            "POST",
            &format!("/api/v1/instances/{id}/{what}"),
            &[],
            None,
        )
        .await;
        assert_eq!(answer.status, 401, "{what}: {}", answer.body);
    }
    server.stop();
}

#[tokio::test]
async fn the_administration_endpoints_need_an_administrator() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    for path in [
        "/api/v1/admin/apps",
        "/api/v1/admin/instances",
        "/api/v1/admin/shared",
        "/api/v1/admin/events",
        "/api/v1/admin/unknown",
    ] {
        let answer = get(addr, path, &[("cookie", &alice)]).await;
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        let answer = get(addr, path, &[("cookie", &bob)]).await;
        assert_eq!(answer.status, 403, "{path}: {}", answer.body);
        let answer = get(addr, path, &[]).await;
        assert_eq!(answer.status, 401, "{path}: {}", answer.body);
    }
    server.stop();
}
