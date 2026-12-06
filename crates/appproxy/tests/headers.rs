//! The header that says who may put the pages of this server in a frame.

mod common;

use common::{get, open_app, start};

const FRAMED: &str = "
server:
  frame-ancestors: \"'self' https://example.com\"
proxy:
  heartbeat-timeout: 0
  container-wait-time: 2000
  specs:
    - id: demo
      container-image: image
";

const UNFRAMED: &str = "
proxy:
  heartbeat-timeout: 0
  container-wait-time: 2000
  specs:
    - id: demo
      container-image: image
";

#[tokio::test]
async fn the_pages_say_who_may_frame_them() {
    let (server, _state) = start(FRAMED).await;
    let addr = server.addr;

    let answer = get(addr, "/", &[]).await;
    assert_eq!(answer.status, 200);
    assert_eq!(
        answer.header("content-security-policy"),
        "frame-ancestors 'self' https://example.com"
    );

    // What an application answers is its own business.
    let id = open_app(addr, "", "demo").await;
    let answer = get(addr, &format!("/app_proxy/{id}/"), &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        !answer.headers.contains_key("content-security-policy"),
        "{:?}",
        answer.headers
    );
}

#[tokio::test]
async fn without_the_setting_no_header_is_sent() {
    let (server, _state) = start(UNFRAMED).await;
    let answer = get(server.addr, "/", &[]).await;
    assert_eq!(answer.status, 200);
    assert!(!answer.headers.contains_key("content-security-policy"));
}
