//! Signing in through an OpenID Connect provider, against a provider that runs
//! in this test: it hands out a code, insists on PKCE and on the client
//! credentials, and signs an id_token with a key of its own.

use appproxy::config::Config;
use appproxy::server;
use appproxy::state::AppState;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64URL;
use bytes::Bytes;
use containerproxy::store::MemoryStore;
use containerproxy_test::TestBackend;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A key made for this test alone. It signs nothing outside it.
const KEY: &str = "-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQDRiHfuOaLjV3aA
3kUzfuIUbjBrWSoiYrsA1Zu44W36t0yMtQ8O6fwr0xW8v4o/Y/ipEA9Uzd/ZZSZ7
sy2FEergTJnE3Cfj2INiOwHXuwenne63lPKSolAoJo8PQ2FlTHADxdzsT3jvGGyw
mNUWzvkWHEL6VPHeC9gVI0G2XTo/ij+kCQkpMchFHgt7Pfu3KNWE6lRZiOejTE9i
7K92wMT5SQ++x5hSEfjZfuZE5l3SLckL0c1/++1AJEyl7X/hRd0rBdic50vRunsw
3h7TPYw519Gnah7r67dAVU+j8acxoRZunmifC8HXC6L1XUzBsozef8YxXkKSBtYo
q92ru7BvAgMBAAECggEAZ7Lc/AL9WPs31FZstCwnEopoHzCdODBZsXOGIo06w1rF
IVwYTD7EBSJuPyAiePXuoiknFUbgcrRrQ8wtCo8QCZsPfQyiF1LXzx05770J8Ewq
0SN/m8+F0SEoKxsjUCFwzIU3raI1TUtuu0WgLC4Zu3YYNdEldMmy0t9Ejc783WWW
dXuVT5SlH956B7v9OerKP8ZlUwkKPKVXfEGKA2eC0XUa5PEGVsErbYfRW3S6anXW
hIDTywseiK/GSSag7tidQnAPYY6Ev+vrdQpu15i3pAVquWv8xtHiM+a7Px7aYkuO
vJitJUjcsUdigsYIJAwpc8Qw5yYvKGtohmalG2rMeQKBgQDvGzQGSdfHvqFTwlEj
uYnBqPBlIseDYgPqMgztt9EbVr7SXP0fhKys8DvhaZ6vlO86YB3wiOs6KA6DYBYC
/qZ+AGnRCfVIGp1T1+Liq3uHVREm4MlVQgbuUvgSaTL1cf6k/0r9l+OVRtXSTNuW
am2yCwsvQqQxKEIzn00v3etryQKBgQDgVl1vvKq4bJoSZ8Ze1B/tPTkEYAcyloFI
JP/EnIPugAd5+pS5M6CkKs9Pm35Q2Iimw8vzIRJSKeymJXhQv606Dc9aqTEtrI5O
Z9Mg5KsZtIXUWkcPfDJnHPFVywp0IMmwoKokgHtEGkJXuBY4chgkVBuAeosuo7V3
H6PdC8bmdwKBgAMY9h6SvFHhHVPpc4Wj9K3mk16sCauhDG3vQg2eUP4qrIQrIjhT
Tq1a21u7M4wQwNyfvCOOkoWJWU7IYuCdDekZ9kT3/Q53EcyxQkYvdIU3S+aWCOWq
2k4iEwaiCD/3vxXCHOWWHyOi7EgyKLIVJOCmlfmBwoDEhb8HdEeHd3JJAoGBAIr9
d05vOeahgqO8n+7Ixi8aK2VGia8SCG9GXSDXR/ZQZFFyqwpDrleIHoFX+V7liWSp
EodECjHVv8UAmhaNayn4vGuTP+DodBKnyOssQcXfTrtOY5B4hlHUYMGi1os0dUF1
iXSsFbMQAeKPL1Uxezum0JM9WVZAH4H6nG+riEPpAoGASVmwv809AKXQJ6ICov7i
CVeC85Bk5d+w2p5ZAunE+QGPieYxb/McGycQkEvvYrYIlJB8LyGLXxMmRdS/jsiO
Egg7yeVMpKt9jYGzQIjNqOtGjyQQxEDtWc5p7IhhoAF7tSpTkcSVIyi97bk7n6p0
6wlFkSDrmfijW0zW5GSamz8=
-----END PRIVATE KEY-----";

/// The modulus of that key, as a JSON Web Key spells it.
const MODULUS: &str = "0Yh37jmi41d2gN5FM37iFG4wa1kqImK7ANWbuOFt-rdMjLUPDun8K9MVvL-KP2P4qRAPVM3f2WUme7MthRHq4EyZxNwn49iDYjsB17sHp53ut5TykqJQKCaPD0NhZUxwA8Xc7E947xhssJjVFs75FhxC-lTx3gvYFSNBtl06P4o_pAkJKTHIRR4Lez37tyjVhOpUWYjno0xPYuyvdsDE-UkPvseYUhH42X7mROZd0i3JC9HNf_vtQCRMpe1_4UXdKwXYnOdL0bp7MN4e0z2MOdfRp2oe6-u3QFVPo_GnMaEWbp5onwvB1wui9V1MwbKM3n_GMV5CkgbWKKvdq7uwbw";

const CLIENT_ID: &str = "test-client";
const CLIENT_SECRET: &str = "test-secret";
const CODE: &str = "the-code";

/// What the provider remembers between the two requests of one sign-in.
#[derive(Default)]
struct ProviderState {
    state: String,
    nonce: String,
    challenge: String,
}

struct Answer {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> Answer {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    if let Some(body) = body {
        head.push_str(&format!(
            "Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    head.push_str("\r\n");
    if let Some(body) = body {
        head.push_str(body);
    }
    stream.write_all(head.as_bytes()).await.expect("write");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("read");
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_lowercase(), value.trim().to_string());
        }
    }
    Answer {
        status,
        headers,
        body: body.to_string(),
    }
}

async fn get(addr: SocketAddr, path: &str, headers: &[(&str, &str)]) -> Answer {
    send(addr, "GET", path, headers, None).await
}

fn cookie_of(answer: &Answer) -> String {
    answer
        .headers
        .get("set-cookie")
        .expect("a cookie")
        .split(';')
        .next()
        .unwrap_or_default()
        .to_string()
}

fn answer(status: StatusCode, content_type: &str, body: String) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, content_type)
        .body(Full::new(Bytes::from(body)))
        .expect("a response")
}

fn redirect(location: &str) -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::FOUND)
        .header(http::header::LOCATION, location)
        .body(Full::new(Bytes::new()))
        .expect("a response")
}

fn fields(text: &str) -> HashMap<String, String> {
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (name.to_string(), value.to_string())
        })
        .collect()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a clock")
        .as_secs()
}

/// The provider: discovery, keys, the authorization endpoint and the token
/// endpoint.
async fn handle(
    request: Request<Incoming>,
    state: Arc<Mutex<ProviderState>>,
    issuer: String,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let path = request.uri().path().to_string();
    let query = request.uri().query().unwrap_or_default().to_string();
    let authorization = request
        .headers()
        .get(http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let body = match request.into_body().collect().await {
        Ok(collected) => String::from_utf8_lossy(&collected.to_bytes()).to_string(),
        Err(_) => String::new(),
    };

    let response = match path.as_str() {
        "/.well-known/openid-configuration" => answer(
            StatusCode::OK,
            "application/json",
            json!({
                "issuer": issuer,
                "authorization_endpoint": format!("{issuer}/authorize"),
                "token_endpoint": format!("{issuer}/token"),
                "jwks_uri": format!("{issuer}/jwks"),
            })
            .to_string(),
        ),
        "/jwks" => answer(
            StatusCode::OK,
            "application/json",
            json!({
                "keys": [{
                    "kty": "RSA",
                    "kid": "test-key",
                    "alg": "RS256",
                    "use": "sig",
                    "n": MODULUS,
                    "e": "AQAB",
                }]
            })
            .to_string(),
        ),
        "/authorize" => {
            let query = fields(&query);
            {
                let mut state = state.lock().expect("the provider state");
                state.state = query.get("state").cloned().unwrap_or_default();
                state.nonce = query.get("nonce").cloned().unwrap_or_default();
                state.challenge = query.get("code_challenge").cloned().unwrap_or_default();
            }
            redirect(&format!(
                "/callback?code={CODE}&state={}",
                query.get("state").cloned().unwrap_or_default()
            ))
        }
        "/token" => {
            let form = fields(&body);
            let (nonce, challenge) = {
                let state = state.lock().expect("the provider state");
                (state.nonce.clone(), state.challenge.clone())
            };
            let expected = format!(
                "Basic {}",
                base64::engine::general_purpose::STANDARD
                    .encode(format!("{CLIENT_ID}:{CLIENT_SECRET}"))
            );
            let verifier = form.get("code_verifier").cloned().unwrap_or_default();
            let computed = BASE64URL.encode(Sha256::digest(verifier.as_bytes()));
            let refused = if authorization != expected {
                Some("the client credentials are wrong")
            } else if form.get("grant_type").map(String::as_str) != Some("authorization_code") {
                Some("the grant type is wrong")
            } else if form.get("code").map(String::as_str) != Some(CODE) {
                Some("the code is wrong")
            } else if computed != challenge {
                Some("the code verifier does not match the challenge")
            } else {
                None
            };
            match refused {
                Some(reason) => answer(
                    StatusCode::BAD_REQUEST,
                    "application/json",
                    json!({"error": "invalid_grant", "error_description": reason}).to_string(),
                ),
                None => {
                    let mut header = Header::new(Algorithm::RS256);
                    header.kid = Some("test-key".to_string());
                    let claims = json!({
                        "iss": issuer,
                        "aud": CLIENT_ID,
                        "sub": "carol-id",
                        "iat": now(),
                        "exp": now() + 300,
                        "nonce": nonce,
                        "preferred_username": "carol",
                        "name": "Carol Example",
                        "groups": ["analysts"],
                    });
                    let key = EncodingKey::from_rsa_pem(KEY.as_bytes()).expect("the test key");
                    let id_token = encode(&header, &claims, &key).expect("a signed token");
                    answer(
                        StatusCode::OK,
                        "application/json",
                        json!({
                            "access_token": "an-access-token",
                            "token_type": "Bearer",
                            "expires_in": 300,
                            "id_token": id_token,
                        })
                        .to_string(),
                    )
                }
            }
        }
        _ => answer(StatusCode::NOT_FOUND, "text/plain", "no\n".to_string()),
    };
    Ok(response)
}

async fn start_provider() -> (SocketAddr, Arc<Mutex<ProviderState>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("an address");
    let state = Arc::new(Mutex::new(ProviderState::default()));
    let issuer = format!("http://{addr}");
    let shared = state.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let state = shared.clone();
            let issuer = issuer.clone();
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let service =
                    service_fn(move |request| handle(request, state.clone(), issuer.clone()));
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    (addr, state)
}

fn config(issuer: &str) -> String {
    format!(
        "
proxy:
  title: Test applications
  heartbeat-timeout: 0
  container-wait-time: 2000
  oidc:
    issuer: {issuer}
    client-id: {CLIENT_ID}
    client-secret: {CLIENT_SECRET}
    redirect-uri: http://127.0.0.1:9999/login/oidc/callback
    username-claim: preferred_username
    groups-claim: groups
  specs:
    - id: demo
      container-image: image
    - id: private
      container-image: image
      access-groups: [analysts]
"
    )
}

async fn start(issuer: &str) -> (server::Server, AppState) {
    let config = Arc::new(Config::from_yaml(&config(issuer)).expect("valid"));
    let state = AppState::with_parts(
        config,
        Arc::new(TestBackend::new()),
        Arc::new(MemoryStore::new()),
    );
    let server = server::serve(state.clone(), "127.0.0.1:0")
        .await
        .expect("serve");
    (server, state)
}

/// The path and query of a URL that points at the provider.
fn path_of(url: &str, issuer: &str) -> String {
    url.strip_prefix(issuer).unwrap_or(url).to_string()
}

#[tokio::test]
async fn a_trip_through_the_provider_signs_a_user_in() {
    let (provider, _provider_state) = start_provider().await;
    let issuer = format!("http://{provider}");
    let (mut server, state) = start(&issuer).await;
    let addr = server.addr;

    // Nobody is signed in yet.
    let answer = get(addr, "/", &[]).await;
    assert_eq!(answer.status, 302);
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/login?next=%2F")
    );

    // There is no form: the sign-in page sends the browser to the provider.
    let answer = get(addr, "/login?next=%2F", &[]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let authorize = answer.headers.get("location").expect("a location").clone();
    assert!(
        authorize.starts_with(&format!("{issuer}/authorize?")),
        "{authorize}"
    );
    assert!(
        authorize.contains("code_challenge_method=S256"),
        "{authorize}"
    );

    // The provider sends the browser back with a code and the state.
    let answer = get(provider, &path_of(&authorize, &issuer), &[]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    let back = answer.headers.get("location").expect("a location").clone();
    let query = back.split_once('?').expect("a query").1;

    // The callback exchanges the code, checks the token and signs the user in.
    let answer = get(addr, &format!("/login/oidc/callback?{query}"), &[]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    assert_eq!(
        answer.headers.get("location").map(String::as_str),
        Some("/")
    );
    let cookie = cookie_of(&answer);
    assert!(cookie.starts_with("appproxy_session="), "{cookie}");
    assert_eq!(state.sessions.len(), 1);

    let answer = get(addr, "/", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 200);
    assert!(
        answer.body.contains("Signed in as Carol Example"),
        "{}",
        answer.body
    );
    // The groups of the token decide what the user may use.
    assert!(answer.body.contains("/app/private"), "{}", answer.body);

    let answer = get(addr, "/app/private", &[("cookie", &cookie)]).await;
    assert_eq!(answer.status, 302, "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_callback_that_did_not_start_here_is_refused() {
    let (provider, _provider_state) = start_provider().await;
    let issuer = format!("http://{provider}");
    let (mut server, state) = start(&issuer).await;

    let answer = get(
        server.addr,
        "/login/oidc/callback?code=the-code&state=made-up",
        &[],
    )
    .await;
    assert_eq!(answer.status, 401, "{}", answer.body);
    assert!(
        answer.body.contains("not one that started here"),
        "{}",
        answer.body
    );
    assert!(state.sessions.is_empty());
    server.stop();
}

#[tokio::test]
async fn a_refusal_of_the_provider_reaches_the_user() {
    let (provider, _provider_state) = start_provider().await;
    let issuer = format!("http://{provider}");
    let (mut server, _state) = start(&issuer).await;

    let answer = get(
        server.addr,
        "/login/oidc/callback?error=access_denied&error_description=The+user+said+no",
        &[],
    )
    .await;
    assert_eq!(answer.status, 401, "{}", answer.body);
    assert!(answer.body.contains("access_denied"), "{}", answer.body);
    server.stop();
}

#[tokio::test]
async fn a_code_that_is_used_twice_signs_nobody_in_the_second_time() {
    let (provider, _provider_state) = start_provider().await;
    let issuer = format!("http://{provider}");
    let (mut server, _state) = start(&issuer).await;
    let addr = server.addr;

    let answer = get(addr, "/login?next=%2F", &[]).await;
    let authorize = answer.headers.get("location").expect("a location").clone();
    let answer = get(provider, &path_of(&authorize, &issuer), &[]).await;
    let back = answer.headers.get("location").expect("a location").clone();
    let query = back.split_once('?').expect("a query").1;

    let first = get(addr, &format!("/login/oidc/callback?{query}"), &[]).await;
    assert_eq!(first.status, 302, "{}", first.body);

    // The state is used up, so the same callback cannot be replayed.
    let second = get(addr, &format!("/login/oidc/callback?{query}"), &[]).await;
    assert_eq!(second.status, 401, "{}", second.body);
    server.stop();
}
