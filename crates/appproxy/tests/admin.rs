//! What an administrator may see and do, and what everybody else may not.

mod common;

use common::{get, open_app, send, sign_in, start};
use containerproxy::model::{Proxy, ProxyStatus};

const CONFIG: &str = "
proxy:
  title: Test applications
  heartbeat-timeout: 0
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
      admin: true
    - name: bob
      password: secret
  specs:
    - id: demo
      display-name: The demo
      container-image: image
";

const PUBLIC_METRICS: &str = "
server:
  metrics-public: true
proxy:
  title: Test applications
  heartbeat-timeout: 0
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
      admin: true
  specs:
    - id: demo
      container-image: image
";

#[tokio::test]
async fn the_api_answers_only_an_administrator() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    for path in [
        "/api/apps",
        "/api/instances",
        "/api/shared",
        "/api/events",
        "/metrics",
        "/admin",
    ] {
        let answer = get(addr, path, &[("cookie", &bob)]).await;
        assert_eq!(answer.status, 403, "{path}: {}", answer.body);
    }

    let answer = get(addr, "/api/apps", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("\"id\":\"demo\""), "{}", answer.body);
    assert!(
        answer.body.contains("\"display_name\":\"The demo\""),
        "{}",
        answer.body
    );

    // The index of an administrator links to the page.
    let answer = get(addr, "/", &[("cookie", &alice)]).await;
    assert!(answer.body.contains("/admin"), "{}", answer.body);
    let answer = get(addr, "/", &[("cookie", &bob)]).await;
    assert!(!answer.body.contains("/admin"), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn the_api_lists_the_instances_and_stops_one() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;
    let id = open_app(addr, &bob, "demo").await;

    let answer = get(addr, "/api/instances", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains(&id), "{}", answer.body);
    assert!(
        answer.body.contains("\"user_id\":\"bob\""),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("\"status\":\"up\""), "{}", answer.body);

    let answer = get(addr, &format!("/api/instances/{id}"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains(&id), "{}", answer.body);

    // Stopping an instance that is not there says so.
    let answer = send(
        addr,
        "POST",
        "/api/instances/nope/stop",
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 404, "{}", answer.body);

    let answer = send(
        addr,
        "POST",
        &format!("/api/instances/{id}/stop"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("\"stopped\":true"), "{}", answer.body);
    assert!(state.engine.get(&id).is_none(), "the instance is gone");

    let answer = get(addr, "/api/instances", &[("cookie", &alice)]).await;
    assert_eq!(answer.body, "[]");
    server.stop();
}

#[tokio::test]
async fn an_instance_may_also_be_stopped_with_delete() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let id = open_app(addr, &alice, "demo").await;

    let answer = send(
        addr,
        "DELETE",
        &format!("/api/instances/{id}"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);

    let answer = get(addr, &format!("/api/instances/{id}"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 404);
    server.stop();
}

#[tokio::test]
async fn the_administration_page_shows_the_instances_and_stops_them() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;
    let id = open_app(addr, &bob, "demo").await;

    let answer = get(addr, "/admin", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("Instances"), "{}", answer.body);
    assert!(answer.body.contains(&id), "{}", answer.body);
    assert!(answer.body.contains("bob"), "{}", answer.body);
    assert!(
        answer.body.contains(&format!("/admin/instances/{id}/stop")),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("Recent events"), "{}", answer.body);

    // The button is a POST; a GET changes nothing.
    let answer = get(
        addr,
        &format!("/admin/instances/{id}/stop"),
        &[("cookie", &alice)],
    )
    .await;
    assert_eq!(answer.status, 405);
    assert!(state.engine.get(&id).is_some());

    let answer = send(
        addr,
        "POST",
        &format!("/admin/instances/{id}/stop"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    assert_eq!(answer.header("location"), "/admin");
    assert!(state.engine.get(&id).is_none());
    server.stop();
}

#[tokio::test]
async fn the_events_of_the_engine_are_listed() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    open_app(addr, &alice, "demo").await;

    let answer = get(addr, "/api/events", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200);
    assert!(
        answer.body.contains("\"event\":\"start-requested\""),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("\"event\":\"up\""), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn the_metrics_are_prometheus_text_for_an_administrator() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    open_app(addr, &alice, "demo").await;

    let answer = get(addr, "/metrics", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        answer.header("content-type").starts_with("text/plain"),
        "{}",
        answer.header("content-type")
    );
    assert!(
        answer
            .body
            .contains("containerproxy_instances{status=\"up\"} 1"),
        "{}",
        answer.body
    );
    assert!(
        answer
            .body
            .contains("# TYPE containerproxy_events_total counter"),
        "{}",
        answer.body
    );
    assert!(
        answer
            .body
            .contains("containerproxy_events_total{event=\"up\"} 1"),
        "{}",
        answer.body
    );

    // Without a session, and without the setting, the metrics are refused
    // outright: a monitoring system is not sent to a sign-in page.
    assert_eq!(get(addr, "/metrics", &[]).await.status, 401);
    assert_eq!(get(addr, "/api/apps", &[]).await.status, 401);
    server.stop();
}

#[tokio::test]
async fn the_metrics_may_be_opened_to_a_monitoring_system() {
    let (mut server, _state) = start(PUBLIC_METRICS).await;
    let answer = get(server.addr, "/metrics", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        answer
            .body
            .contains("containerproxy_instances{status=\"up\"} 0"),
        "{}",
        answer.body
    );
    // The text holds counts and no names.
    assert!(!answer.body.contains("alice"), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_container_of_a_removed_definition_can_be_listed_and_stopped() {
    let (server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    // A previous run left an instance of a definition that is gone.
    state
        .engine
        .store()
        .save(&Proxy {
            id: "orphan".to_string(),
            spec_id: "gone".to_string(),
            user_id: "alice".to_string(),
            instance: "default".to_string(),
            status: ProxyStatus::Up,
            containers: Vec::new(),
            shared: None,
        })
        .expect("saved");
    let report = state.recover().await;
    assert_eq!(report.unknown, vec!["orphan".to_string()]);

    let answer = get(addr, "/api/unknown", &[("cookie", &bob)]).await;
    assert_eq!(answer.status, 403, "{}", answer.body);

    let answer = get(addr, "/api/unknown", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.body, "[\"orphan\"]");

    let answer = get(addr, "/admin", &[("cookie", &alice)]).await;
    assert!(
        answer.body.contains("/admin/unknown/orphan/stop"),
        "{}",
        answer.body
    );

    let answer = send(
        addr,
        "POST",
        "/api/unknown/orphan/stop",
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);

    let answer = get(addr, "/api/unknown", &[("cookie", &alice)]).await;
    assert_eq!(answer.body, "[]");

    let answer = send(
        addr,
        "POST",
        "/api/unknown/orphan/stop",
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 404, "{}", answer.body);
}

#[tokio::test]
async fn the_metrics_count_what_crashed() {
    let (server, _state) = start(CONFIG).await;
    let alice = sign_in(server.addr, "alice", "secret").await;
    let answer = get(server.addr, "/metrics", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("crashed"), "{}", answer.body);
}
