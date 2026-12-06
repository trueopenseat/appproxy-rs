//! A definition with mode single: one container that serves everybody, is
//! started with the server and is never released.

mod common;

use appproxy::config::Config;
use common::{get, open_app, send, sign_in, start};
use std::time::Duration;

const CONFIG: &str = "
proxy:
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
    - name: bob
      password: secret
    - name: carol
      password: secret
  specs:
    - id: board
      container-image: image
      mode: single
    - id: private-board
      container-image: image
      mode: single
      access: [alice]
";

#[tokio::test]
async fn everybody_is_sent_to_the_one_container() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let bob = sign_in(addr, "bob", "secret").await;

    // The server starts both containers by itself.
    assert_eq!(state.engine.list().len(), 2, "started with the server");

    let first = open_app(addr, &alice, "board").await;
    let second = open_app(addr, &bob, "board").await;
    assert_eq!(first, second, "one container serves everybody");
    assert!(state.engine.is_single(&first));
    assert_eq!(
        state.engine.get(&first).map(|proxy| proxy.user_id),
        Some(String::new()),
        "it belongs to nobody"
    );

    // The application answers both of them, from the same container.
    for cookie in [&alice, &bob] {
        let answer = get(addr, &format!("/app_proxy/{first}/"), &[("cookie", cookie)]).await;
        assert_eq!(answer.status, 200, "{}", answer.body);
        assert!(answer.body.contains(&first), "{}", answer.body);
    }

    // Nobody else gets a container: still two.
    assert_eq!(state.engine.list().len(), 2);
    server.stop();
}

#[tokio::test]
async fn a_single_container_is_open_only_to_those_who_may_use_the_app() {
    let (mut server, state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;
    let carol = sign_in(addr, "carol", "secret").await;

    let private = state
        .engine
        .list()
        .into_iter()
        .find(|proxy| proxy.spec_id == "private-board")
        .expect("the private container")
        .id;

    let answer = get(addr, "/app/private-board", &[("cookie", &carol)]).await;
    assert_eq!(answer.status, 403, "{}", answer.body);
    let answer = get(addr, &format!("/app_i/{private}"), &[("cookie", &carol)]).await;
    assert_eq!(answer.status, 404, "{}", answer.body);
    let answer = get(
        addr,
        &format!("/app_proxy/{private}/"),
        &[("cookie", &carol)],
    )
    .await;
    assert_eq!(answer.status, 404, "{}", answer.body);

    let answer = get(
        addr,
        &format!("/app_proxy/{private}/"),
        &[("cookie", &alice)],
    )
    .await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_single_container_is_not_released_when_nobody_uses_it() {
    let config = CONFIG.replace(
        "  container-wait-time: 2000",
        "  container-wait-time: 2000\n  heartbeat-rate: 20\n  heartbeat-timeout: 50",
    );
    let (mut server, state) = start(&config).await;

    // Long enough for the idle cleanup to run several times.
    tokio::time::sleep(Duration::from_millis(400)).await;
    let running = state.engine.list();
    assert_eq!(running.len(), 2, "both single containers are still there");
    assert!(running.iter().all(|proxy| proxy.status.is_alive()));
    server.stop();
}

#[tokio::test]
async fn a_single_container_can_be_paused_and_resumed() {
    let (mut server, _state) = start(CONFIG).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;

    let first = open_app(addr, &alice, "board").await;
    let answer = send(
        addr,
        "POST",
        &format!("/pause/{first}"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let answer = get(addr, &format!("/status/{first}"), &[("cookie", &alice)]).await;
    assert!(answer.body.contains("paused"), "{}", answer.body);

    let answer = send(
        addr,
        "POST",
        &format!("/resume/{first}"),
        &[("cookie", &alice)],
        None,
    )
    .await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let answer = get(addr, &format!("/status/{first}"), &[("cookie", &alice)]).await;
    assert!(answer.body.contains("up"), "{}", answer.body);
    server.stop();
}

#[test]
fn a_single_definition_takes_nothing_that_counts_containers() {
    for (extra, message) in [
        ("      slots: 2\n", "mode single does not take slots"),
        (
            "      pre-initialise: 1\n",
            "mode single does not take pre-initialise",
        ),
        (
            "      max-instances: 2\n",
            "mode single does not take max-instances",
        ),
        (
            "      heartbeat-timeout: 1000\n",
            "mode single does not take heartbeat-timeout",
        ),
        (
            "      max-lifetime: 10\n",
            "mode single does not take max-lifetime",
        ),
    ] {
        let text = format!(
            "proxy:\n  specs:\n    - id: board\n      container-image: image\n      mode: single\n{extra}"
        );
        let error = Config::from_yaml(&text).expect_err("refused");
        assert!(
            error.to_string().contains(message),
            "{extra:?} is refused as {message}: {error}"
        );
    }
}

#[test]
fn the_report_says_that_a_definition_is_single() {
    let config = Config::from_yaml(CONFIG).expect("valid");
    let report = config.report("application.yml");
    assert!(report.contains("spec board: "), "{report}");
    assert!(report.contains(" mode=single"), "{report}");
    let json = config.report_json("application.yml");
    assert!(json.contains("\"mode\": \"single\""), "{json}");
}
