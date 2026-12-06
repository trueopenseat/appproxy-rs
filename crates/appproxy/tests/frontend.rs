//! A frontend somebody brings: server.frontend names a directory, which is
//! served at /ui, and / goes there.

mod common;

use common::{get, sign_in, start};
use std::path::{Path, PathBuf};

fn directory(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("appproxy-frontend-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(path.join("assets")).expect("a directory");
    std::fs::write(path.join("index.html"), "<h1>my hub</h1>\n").expect("a file");
    std::fs::write(path.join("assets/app.js"), "console.log(1);\n").expect("a file");
    path
}

fn config(frontend: &Path) -> String {
    format!(
        "
server:
  frontend: '{}'
proxy:
  container-wait-time: 2000
  users:
    - name: alice
      password: secret
  specs:
    - id: demo
      container-image: image
",
        frontend.display()
    )
}

#[tokio::test]
async fn the_frontend_is_the_front_page_and_needs_no_user() {
    let dir = directory("front");
    let (mut server, _state) = start(&config(&dir)).await;
    let addr = server.addr;

    let answer = get(addr, "/", &[]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    assert_eq!(answer.header("location"), "/ui/");

    let answer = get(addr, "/ui/", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("my hub"), "{}", answer.body);
    assert!(answer.header("content-type").starts_with("text/html"));

    let answer = get(addr, "/ui/assets/app.js", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.body, "console.log(1);\n");
    assert!(answer.header("content-type").starts_with("text/javascript"));

    // A route of the browser is answered with the index.
    let answer = get(addr, "/ui/apps/demo", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("my hub"), "{}", answer.body);

    // A file that is not there is not there.
    let answer = get(addr, "/ui/assets/missing.js", &[]).await;
    assert_eq!(answer.status, 404, "{}", answer.body);

    // Nothing outside the directory is served.
    for path in ["/ui/../application.yml", "/ui/%2e%2e/%2e%2e/etc/passwd"] {
        let answer = get(addr, path, &[]).await;
        assert_eq!(answer.status, 404, "{path}: {}", answer.body);
    }
    server.stop();
}

#[tokio::test]
async fn the_built_in_pages_are_still_there() {
    let dir = directory("classic");
    let (mut server, _state) = start(&config(&dir)).await;
    let addr = server.addr;
    let alice = sign_in(addr, "alice", "secret").await;

    let answer = get(addr, "/classic", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("demo"), "{}", answer.body);

    // An application still starts, and the API still answers.
    let answer = get(addr, "/app/demo", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let answer = get(addr, "/api/v1/apps", &[("cookie", &alice)]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_server_without_a_frontend_answers_404_for_it() {
    let (mut server, _state) =
        start("proxy:\n  specs:\n    - id: demo\n      container-image: image\n").await;
    let addr = server.addr;

    let answer = get(addr, "/ui/", &[]).await;
    assert_eq!(answer.status, 404, "{}", answer.body);
    let answer = get(addr, "/public/anything", &[]).await;
    assert_eq!(answer.status, 404, "{}", answer.body);
    // Without a frontend, / is the list of applications.
    let answer = get(addr, "/", &[]).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    server.stop();
}
