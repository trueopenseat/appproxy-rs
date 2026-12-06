//! A definition with mode pool: several containers that serve everybody, are
//! started with the server and are never released. A request is served by one
//! of them, the way the definition says.

mod common;

use common::{get, open_app, sign_in, start};
use std::collections::HashSet;
use std::time::Duration;

const USERS: &str = "
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
    - name: bob
      password: secret
";

fn config(how: &str) -> String {
    format!(
        "
proxy:{USERS}  specs:
    - id: board
      container-image: image
      mode: pool
      replicas: 3
      load-balancing: {how}
"
    )
}

#[tokio::test]
async fn a_pool_is_started_with_the_server() {
    let (mut server, state) = start(&config("round-robin")).await;
    let running = state.engine.list();
    assert_eq!(running.len(), 3, "three containers, before anybody asks");
    assert!(running.iter().all(|proxy| proxy.user_id.is_empty()));
    server.stop();
}

#[tokio::test]
async fn round_robin_hands_out_the_containers_in_turn() {
    let (mut server, state) = start(&config("round-robin")).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    let mut handed_out = Vec::new();
    for _ in 0..3 {
        handed_out.push(open_app(addr, &alice, "board").await);
    }
    assert_eq!(
        handed_out.iter().collect::<HashSet<_>>().len(),
        3,
        "every request went to another container: {handed_out:?}"
    );

    // The fourth goes to the first again, and another user is served too.
    let fourth = open_app(addr, &bob, "board").await;
    assert!(handed_out.contains(&fourth), "{fourth} is one of the three");

    // No container was started for anybody: still three.
    assert_eq!(state.engine.list().len(), 3);
    server.stop();
}

#[tokio::test]
async fn sticky_hands_out_the_same_container_to_everybody() {
    let (mut server, _state) = start(&config("sticky")).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    let first = open_app(addr, &alice, "board").await;
    for _ in 0..3 {
        assert_eq!(open_app(addr, &alice, "board").await, first);
    }
    assert_eq!(open_app(addr, &bob, "board").await, first);

    // The application answers from that container.
    let answer = get(addr, &format!("/app_proxy/{first}/"), &[("cookie", &bob)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn least_connections_hands_out_a_container_nobody_uses() {
    let (mut server, state) = start(&config("least-connections")).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;

    // With nothing open anywhere, the containers are handed out in turn.
    let mut handed_out = HashSet::new();
    for _ in 0..3 {
        handed_out.insert(open_app(addr, &alice, "board").await);
    }
    assert_eq!(handed_out.len(), 3);

    // A connection into one of them sends the next request to another.
    let busy = handed_out.iter().next().expect("one container").clone();
    let _open = state.engine.connections().guard(&busy);
    let quiet = open_app(addr, &alice, "board").await;
    assert_ne!(quiet, busy, "the busy container is not handed out");
    server.stop();
}

#[tokio::test]
async fn a_pool_is_not_released_when_nobody_uses_it() {
    let text = config("round-robin").replace(
        "  container-wait-time: 2000",
        "  container-wait-time: 2000\n  heartbeat-rate: 20\n  heartbeat-timeout: 50",
    );
    let (mut server, state) = start(&text).await;

    // Long enough for the idle cleanup to run several times.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let running = state.engine.list();
    assert_eq!(running.len(), 3, "the pool is still there");
    assert!(running.iter().all(|proxy| proxy.status.is_alive()));
    server.stop();
}
