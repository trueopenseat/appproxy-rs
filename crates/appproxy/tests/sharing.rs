//! Applications that serve several users from one container: slots, the
//! containers that are started ahead of time, and pause and resume.

mod common;

use common::{get, open_app, send, sign_in, start};
use containerproxy::model::{ProxyStatus, SharedContainer};
use std::time::{Duration, Instant};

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
    - id: shared-app
      container-image: image
      slots: 2
    - id: warm
      container-image: image
      slots: 4
      pre-initialise: 1
    - id: private-app
      container-image: image
";

/// The containers of one application.
fn containers_of(state: &appproxy::state::AppState, spec_id: &str) -> Vec<SharedContainer> {
    state
        .engine
        .shared()
        .into_iter()
        .filter(|container| container.spec_id == spec_id)
        .collect()
}

async fn wait_for_container(state: &appproxy::state::AppState, spec_id: &str) -> SharedContainer {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let containers = containers_of(state, spec_id);
        if let Some(container) = containers
            .into_iter()
            .find(|container| container.status == ProxyStatus::Up)
        {
            return container;
        }
        assert!(Instant::now() < deadline, "{spec_id} did not come up");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn two_users_share_one_container() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    let alice_id = open_app(addr, &alice, "shared-app").await;
    let bob_id = open_app(addr, &bob, "shared-app").await;
    assert_ne!(alice_id, bob_id);

    // One container, two slots, both taken.
    let containers = containers_of(&state, "shared-app");
    assert_eq!(containers.len(), 1, "{containers:?}");
    let container = &containers[0];
    assert_eq!(container.slots.len(), 2);
    assert_eq!(container.claimed_slots().count(), 2);
    assert_eq!(container.free_slots().count(), 0);
    assert_eq!(container.status, ProxyStatus::Up);

    // Each instance is one slot of that container.
    for id in [&alice_id, &bob_id] {
        let proxy = state.engine.get(id).expect("an instance");
        let shared = proxy.shared.as_ref().expect("a slot");
        assert_eq!(shared.container_id, container.id);
    }
    let alice_slot = state
        .engine
        .get(&alice_id)
        .and_then(|proxy| proxy.shared)
        .expect("a slot");
    let bob_slot = state
        .engine
        .get(&bob_id)
        .and_then(|proxy| proxy.shared)
        .expect("a slot");
    assert_ne!(alice_slot.slot, bob_slot.slot);

    // Traffic reaches each user's own slot of the container.
    let answer = get(
        addr,
        &format!("/app_proxy/{alice_id}/"),
        &[("cookie", &alice)],
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("hello from"), "{}", answer.body);
    assert!(answer.body.contains(&container.id), "{}", answer.body);
    let other = get(addr, &format!("/app_proxy/{bob_id}/"), &[("cookie", &bob)]).await;
    assert_eq!(other.status, 200, "{}", other.body);
    assert_ne!(answer.body, other.body, "each slot answers for itself");

    // The administration API shows the container and its slots.
    let answer = get(addr, "/api/shared", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200);
    assert!(answer.body.contains(&container.id), "{}", answer.body);
    assert!(answer.body.contains("\"slot-0\""), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_slot_is_freed_and_the_container_stays_for_the_others() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;
    let alice_id = open_app(addr, &alice, "shared-app").await;
    let bob_id = open_app(addr, &bob, "shared-app").await;

    let answer = send(
        addr,
        "POST",
        &format!("/api/instances/{alice_id}/stop"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);

    let containers = containers_of(&state, "shared-app");
    assert_eq!(containers.len(), 1, "the container stays");
    assert_eq!(containers[0].claimed_slots().count(), 1);
    assert_eq!(containers[0].free_slots().count(), 1);
    assert!(state.engine.get(&bob_id).is_some(), "bob keeps his slot");
    let answer = get(addr, &format!("/app_proxy/{bob_id}/"), &[("cookie", &bob)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);

    // The freed slot goes to the next user who asks.
    let carol = sign_in(addr, "alice", "secret").await;
    let again = open_app(addr, &carol, "shared-app").await;
    let containers = containers_of(&state, "shared-app");
    assert_eq!(containers.len(), 1, "no second container was started");
    assert_eq!(containers[0].claimed_slots().count(), 2);
    assert_ne!(again, alice_id);

    // When the last slot is given back, the container goes too.
    for id in [&bob_id, &again] {
        let answer = send(
            addr,
            "POST",
            &format!("/api/instances/{id}/stop"),
            &[("cookie", &alice)],
            None,
        )
        .await;
        assert_eq!(answer.status, 200, "{}", answer.body);
    }
    assert!(containers_of(&state, "shared-app").is_empty());
    server.stop();
}

#[tokio::test]
async fn a_container_is_started_ahead_of_time_and_kept_warm() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;

    // The server starts it when it starts.
    let container = wait_for_container(&state, "warm").await;
    assert_eq!(container.slots.len(), 4);
    assert_eq!(container.free_slots().count(), 4, "nobody holds a slot yet");

    let before = state.engine.shared().len();
    let alice = sign_in(addr, "alice", "secret").await;
    let id = open_app(addr, &alice, "warm").await;
    assert_eq!(state.engine.shared().len(), before, "no new container");

    let containers = containers_of(&state, "warm");
    assert_eq!(containers[0].claimed_slots().count(), 1);
    assert_eq!(containers[0].free_slots().count(), 3);
    let answer = get(addr, &format!("/app_proxy/{id}/"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);

    // The container stays when the slot is given back: it is kept warm.
    let answer = send(
        addr,
        "POST",
        &format!("/api/instances/{id}/stop"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let containers = containers_of(&state, "warm");
    assert_eq!(containers.len(), 1, "it is kept for the next user");
    assert_eq!(containers[0].free_slots().count(), 4);
    server.stop();
}

#[tokio::test]
async fn an_instance_in_a_shared_container_cannot_be_paused() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let id = open_app(addr, &alice, "shared-app").await;

    // The page offers no pause button for it.
    let answer = get(addr, &format!("/app_i/{id}"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200);
    assert!(!answer.body.contains("/pause/"), "{}", answer.body);

    // And asking for it anyway is refused: it would pause everybody.
    let answer = send(
        addr,
        "POST",
        &format!("/pause/{id}"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 409, "{}", answer.body);
    assert!(answer.body.contains("shared container"), "{}", answer.body);
    assert_eq!(
        state.engine.get(&id).map(|proxy| proxy.status),
        Some(ProxyStatus::Up)
    );

    // The API says the same.
    let answer = send(
        addr,
        "POST",
        &format!("/api/instances/{id}/pause"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 409, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn an_instance_of_its_own_may_be_paused_and_started_again() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;
    let id = open_app(addr, &alice, "private-app").await;

    // The page has a pause button for it.
    let answer = get(addr, &format!("/app_i/{id}"), &[("cookie", &alice)]).await;
    assert!(
        answer.body.contains(&format!("/pause/{id}")),
        "{}",
        answer.body
    );

    // Another user may not pause it, and neither may a GET.
    let answer = send(
        addr,
        "POST",
        &format!("/pause/{id}"),
        &[("cookie", &bob)],
        None,
    )
    .await;
    assert_eq!(answer.status, 404, "{}", answer.body);
    let answer = get(addr, &format!("/pause/{id}"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 405);

    let answer = send(
        addr,
        "POST",
        &format!("/pause/{id}"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    assert_eq!(answer.header("location"), format!("/app_i/{id}").as_str());
    assert_eq!(
        state.engine.get(&id).map(|proxy| proxy.status),
        Some(ProxyStatus::Paused)
    );

    // While it is paused the application does not answer.
    let answer = get(addr, &format!("/status/{id}"), &[("cookie", &alice)]).await;
    assert!(answer.body.contains("\"paused\""), "{}", answer.body);
    let answer = get(addr, &format!("/app_proxy/{id}/"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 503, "{}", answer.body);
    assert!(answer.body.contains("paused"), "{}", answer.body);

    // The list of applications offers to start it again.
    let answer = get(addr, "/", &[("cookie", &alice)]).await;
    assert!(
        answer.body.contains(&format!("/resume/{id}")),
        "{}",
        answer.body
    );

    // An administrator may start it again for its owner.
    let admin = sign_in(addr, "alice", "secret").await;
    let answer = send(
        addr,
        "POST",
        &format!("/resume/{id}"),
        &[("cookie", &admin)],
        None,
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let answer = get(addr, &format!("/app_proxy/{id}/"), &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("hello from"), "{}", answer.body);
    server.stop();
}
