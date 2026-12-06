//! What an application is told about the server it runs in.

mod common;

use appproxy::config::Config;
use appproxy::state::AppState;
use containerproxy::store::MemoryStore;
use containerproxy_test::TestBackend;
use std::sync::Arc;

const WITH_USERS: &str = "
proxy:
  heartbeat-timeout: 0
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
  specs:
    - id: demo
      container-image: image
";

const OPEN: &str = "
proxy:
  heartbeat-timeout: 0
  container-wait-time: 2000
  specs:
    - id: demo
      container-image: image
";

const OWN: &str = "
proxy:
  heartbeat-timeout: 0
  container-wait-time: 2000
  specs:
    - id: demo
      container-image: image
      container-env:
        SHINYPROXY_AUTH_STATUS: mine
";

/// A server with a backend the test keeps, so that it can read what the
/// containers were started with.
async fn start_with(config: &str) -> (appproxy::server::Server, Arc<TestBackend>) {
    let config = Arc::new(Config::from_yaml(config).expect("a valid configuration"));
    let backend = Arc::new(TestBackend::new());
    let state = AppState::with_parts(config, backend.clone(), Arc::new(MemoryStore::new()));
    let server = appproxy::server::serve(state, "127.0.0.1:0")
        .await
        .expect("serve");
    (server, backend)
}

fn value(env: &[(String, String)], key: &str) -> Option<String> {
    env.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
}

#[tokio::test]
async fn an_application_is_told_that_sign_in_is_asked_for() {
    let (server, backend) = start_with(WITH_USERS).await;
    let cookie = common::sign_in(server.addr, "alice", "secret").await;
    let id = common::open_app(server.addr, &cookie, "demo").await;

    let env = backend.environment(&id);
    assert_eq!(
        value(&env, "SHINYPROXY_AUTH_STATUS").as_deref(),
        Some("enabled"),
        "{env:?}"
    );
}

#[tokio::test]
async fn an_application_is_told_that_nobody_is_asked() {
    let (server, backend) = start_with(OPEN).await;
    let id = common::open_app(server.addr, "", "demo").await;

    let env = backend.environment(&id);
    assert_eq!(
        value(&env, "SHINYPROXY_AUTH_STATUS").as_deref(),
        Some("disabled"),
        "{env:?}"
    );
}

#[tokio::test]
async fn a_definition_that_sets_the_variable_keeps_its_own_value() {
    let (server, backend) = start_with(OWN).await;
    let id = common::open_app(server.addr, "", "demo").await;

    let env = backend.environment(&id);
    assert_eq!(
        value(&env, "SHINYPROXY_AUTH_STATUS").as_deref(),
        Some("mine"),
        "{env:?}"
    );
}
