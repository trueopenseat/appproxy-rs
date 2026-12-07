//! The HTTP server: the pages, the routes into the applications, and the
//! endpoints an application and a browser use to keep an instance alive.

use crate::admin;
use crate::api;
use crate::auth::User;
use crate::files;
use crate::login::{Outcome, encode, parse_query, safe_next};
use crate::pages;
use crate::session;
use crate::state::{AppState, PublicContent};
use bytes::Bytes;
use containerproxy::model::{Proxy, ProxyStatus};
use containerproxy::proxy::{ProxyBody, forward};
use http::{Request, Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

/// A running server.
pub struct Server {
    pub addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Server {
    /// Stop accepting connections.
    pub fn stop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Wait for the interrupt that asks the server to stop.
pub async fn wait_for_shutdown() {
    let _ = tokio::signal::ctrl_c().await;
}

/// Serve on the given address, which may name a port on every interface or on
/// one address.
pub async fn serve(state: AppState, addr: &str) -> std::io::Result<Server> {
    let listener = TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let (shutdown, mut shutdown_receiver) = oneshot::channel();
    state.engine.spawn_maintenance();
    // Containers that are started ahead of time, so that the next user of a
    // shared application does not wait for one.
    state.engine.pre_initialise(&state.specs);
    // The applications that serve everybody from one container.
    state.engine.ensure_singles(&state.specs);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_receiver => break,
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { break };
                    let state = state.clone();
                    tokio::spawn(async move {
                        let io = TokioIo::new(stream);
                        let service = service_fn(move |request| {
                            let state = state.clone();
                            async move {
                                let path = request.uri().path().to_string();
                                let mut response = handle(state.clone(), request).await?;
                                // The pages of this server may be framed only
                                // by what the configuration allows; what an
                                // application answers is its own business.
                                if !path.starts_with("/app_proxy/")
                                    && let Some(allowed) = state.config.frame_ancestors()
                                    && let Ok(value) = http::HeaderValue::from_str(&format!(
                                        "frame-ancestors {allowed}"
                                    ))
                                {
                                    response.headers_mut().insert(
                                        http::header::CONTENT_SECURITY_POLICY,
                                        value,
                                    );
                                }
                                Ok::<_, Infallible>(response)
                            }
                        });
                        let _ = hyper::server::conn::http1::Builder::new()
                            .serve_connection(io, service)
                            .with_upgrades()
                            .await;
                    });
                }
            }
        }
    });
    Ok(Server {
        addr,
        shutdown: Some(shutdown),
    })
}

pub(crate) fn full(body: impl Into<Bytes>) -> ProxyBody {
    Full::new(body.into())
        .map_err(|never| match never {})
        .boxed()
}

pub(crate) fn respond(status: StatusCode, content_type: &str, body: String) -> Response<ProxyBody> {
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, content_type)
        .body(full(body))
        .expect("response")
}

pub(crate) fn text(status: StatusCode, body: &str) -> Response<ProxyBody> {
    respond(status, "text/plain; charset=utf-8", body.to_string())
}

pub(crate) fn html(status: StatusCode, body: String) -> Response<ProxyBody> {
    respond(status, "text/html; charset=utf-8", body)
}

pub(crate) fn json(status: StatusCode, body: String) -> Response<ProxyBody> {
    respond(status, "application/json", body)
}

pub(crate) fn redirect(location: &str) -> Response<ProxyBody> {
    Response::builder()
        .status(StatusCode::FOUND)
        .header(http::header::LOCATION, location)
        .body(full(""))
        .expect("response")
}

/// The instance, when it exists and the user may open it. The containers of
/// a definition that serves everybody belong to nobody, and are open to
/// everybody who may use the application, and to any visitor when the
/// application is public.
fn owned(state: &AppState, user: &User, proxy_id: &str) -> Option<Proxy> {
    let proxy = state.engine.get(proxy_id)?;
    state.may_open(Some(user), &proxy).then_some(proxy)
}

async fn handle(
    state: AppState,
    request: Request<Incoming>,
) -> Result<Response<ProxyBody>, Infallible> {
    let path = request.uri().path().to_string();
    let query = request
        .uri()
        .query()
        .map(|query| format!("?{query}"))
        .unwrap_or_default();

    if path == "/health" {
        return Ok(text(StatusCode::OK, "ok\n"));
    }

    let raw_query = request.uri().query().unwrap_or_default().to_string();
    let segments: Vec<String> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_string)
        .collect();
    let parts: Vec<&str> = segments.iter().map(String::as_str).collect();

    let read = request.method() == http::Method::GET;

    // What needs no user at all.
    match parts.as_slice() {
        ["login"] => return Ok(login(&state, request, &raw_query).await),
        ["login", "oidc"] => return Ok(begin_oidc(&state, &raw_query).await),
        ["login", "oidc", "callback"] => return Ok(callback_oidc(&state, &raw_query).await),
        // The typefaces the pages carry are part of this server, not of a site.
        ["fonts", name] if read => return Ok(font(name)),
        ["logout"] => return Ok(logout(&state, &request)),
        ["public", rest @ ..] if read => return Ok(public_files(&state, rest).await),
        ["ui", rest @ ..] if read => return Ok(frontend(&state, rest).await),
        ["api", "v1", rest @ ..] => {
            let user = state.auth.identify(&request);
            return Ok(api::handle(&state, user.as_ref(), rest, request).await);
        }
        // A frontend somebody brings is the front page of this server.
        [] if state.frontend.is_some() => return Ok(redirect("/ui/")),
        _ => {}
    }

    let Some(user) = state.auth.identify(&request) else {
        if path == "/metrics" && state.config.metrics_public() {
            return Ok(admin::metrics(&state, &crate::auth::User::new("metrics")));
        }
        return Ok(guest(&state, request, &parts, &path, &query).await);
    };

    let response = match parts.as_slice() {
        [] | ["classic"] => index(&state, &user),
        ["app", spec_id] => start_app(&state, &user, spec_id),
        ["app_i", proxy_id] => wrapper(&state, &user, proxy_id),
        ["app_proxy", proxy_id, rest @ ..] => {
            proxy_into(&state, &user, proxy_id, rest, &query, request).await
        }
        ["heartbeat", proxy_id] => heartbeat(&state, &user, proxy_id),
        ["status", proxy_id] => status(&state, &user, proxy_id).await,
        ["pause", proxy_id] => change_run_state(&state, &user, proxy_id, &request, true).await,
        ["resume", proxy_id] => change_run_state(&state, &user, proxy_id, &request, false).await,
        ["metrics"] => admin::metrics(&state, &user),
        ["admin"] => admin::page(&state, &user),
        ["admin", "instances", proxy_id, "stop"] => {
            admin::stop_from_page(&state, &user, proxy_id, &request).await
        }
        ["admin", "unknown", id, "stop"] => {
            admin::stop_unknown_from_page(&state, &user, id, &request).await
        }
        ["api", rest @ ..] => admin::api(&state, &user, rest, &request).await,
        _ => html(
            StatusCode::NOT_FOUND,
            pages::error(state.config.title(), "Not found", "There is no such page."),
        ),
    };
    Ok(response)
}

/// One of the two typefaces the pages carry. They are embedded in the binary,
/// so a page needs no other site to look as it is meant to.
fn font(name: &str) -> Response<ProxyBody> {
    let bytes: &[u8] = match name {
        "familjen-grotesk.woff2" => include_bytes!("../assets/fonts/familjen-grotesk.woff2"),
        "ibm-plex-mono.woff2" => include_bytes!("../assets/fonts/ibm-plex-mono.woff2"),
        _ => return text(StatusCode::NOT_FOUND, "no such font\n"),
    };
    Response::builder()
        .status(StatusCode::OK)
        .header(http::header::CONTENT_TYPE, "font/woff2")
        .header(http::header::CACHE_CONTROL, "public, max-age=2592000")
        .body(full(bytes.to_vec()))
        .expect("a response")
}

/// The files of the public directory, which need no user.
async fn public_files(state: &AppState, rest: &[&str]) -> Response<ProxyBody> {
    match &state.public_dir {
        Some(root) => {
            files::serve(
                state.config.title(),
                root,
                "/public/",
                rest,
                Some("index.html"),
                true,
            )
            .await
        }
        None => text(StatusCode::NOT_FOUND, "this server has no public files\n"),
    }
}

/// The frontend somebody brings, which needs no user either: it signs in
/// through the API.
async fn frontend(state: &AppState, rest: &[&str]) -> Response<ProxyBody> {
    match &state.frontend {
        Some(root) => {
            files::serve(
                state.config.title(),
                root,
                "/ui/",
                rest,
                Some("index.html"),
                false,
            )
            .await
        }
        None => text(StatusCode::NOT_FOUND, "this server has no frontend\n"),
    }
}

/// What a request without a user gets when it asks for something public: an
/// application that opens without signing in, or one of its instances.
/// Anything else is sent to the sign-in page, or refused.
async fn guest(
    state: &AppState,
    request: Request<Incoming>,
    parts: &[&str],
    path: &str,
    query: &str,
) -> Response<ProxyBody> {
    let visitor = User::guest();
    let read = request.method() == http::Method::GET;
    let open = |id: &str| {
        state
            .engine
            .get(id)
            .is_some_and(|proxy| state.may_open(None, &proxy))
    };
    match parts {
        ["app", spec_id] if read && state.is_public(spec_id) => start_app(state, &visitor, spec_id),
        ["app_i", id] if read && open(id) => wrapper(state, &visitor, id),
        ["app_proxy", id, rest @ ..] if open(id) => {
            proxy_into(state, &visitor, id, rest, query, request).await
        }
        ["heartbeat", id] if read && open(id) => heartbeat(state, &visitor, id),
        ["status", id] if read && open(id) => status(state, &visitor, id).await,
        _ => unauthenticated(state, &request, path, query),
    }
}

fn index(state: &AppState, user: &User) -> Response<ProxyBody> {
    let specs = state.visible_specs(user);
    let running: Vec<Proxy> = state
        .engine
        .list()
        .into_iter()
        .filter(|proxy| {
            proxy.status.is_alive()
                && (proxy.user_id == user.id
                    || (state.engine.is_single(&proxy.id) && state.may_use(user, &proxy.spec_id)))
        })
        .collect();
    html(StatusCode::OK, pages::index(state, user, &specs, &running))
}

fn start_app(state: &AppState, user: &User, spec_id: &str) -> Response<ProxyBody> {
    let Some(spec) = state.spec(spec_id) else {
        return html(
            StatusCode::NOT_FOUND,
            pages::error(
                state.config.title(),
                "No such application",
                "This server does not have that application.",
            ),
        );
    };
    if !state.may_use(user, spec_id) && !state.is_public(spec_id) {
        return html(
            StatusCode::FORBIDDEN,
            pages::error(
                state.config.title(),
                "Not allowed",
                "You may not use this application.",
            ),
        );
    }
    // An instance that is already there: the user's own, or one of the
    // containers that serve everybody, chosen the way the definition says.
    let id = match state.engine.select(&spec.id, &user.id) {
        Some(id) => id,
        None => match state.engine.request_start(spec, &user.id, "default") {
            Ok(id) => id,
            Err(error) => {
                return html(
                    StatusCode::CONFLICT,
                    pages::error(state.config.title(), "Cannot start", &error.to_string()),
                );
            }
        },
    };
    redirect(&format!("/app_i/{id}"))
}

fn wrapper(state: &AppState, user: &User, proxy_id: &str) -> Response<ProxyBody> {
    let Some(proxy) = owned(state, user, proxy_id) else {
        return html(
            StatusCode::NOT_FOUND,
            pages::error(
                state.config.title(),
                "No such instance",
                "This instance is not yours, or it is gone.",
            ),
        );
    };
    let name = state
        .spec(&proxy.spec_id)
        .and_then(|spec| spec.display_name.clone())
        .unwrap_or_else(|| proxy.spec_id.clone());
    // An instance in a container that serves several users cannot be
    // paused, and neither can one of a runtime that has no pause.
    let can_pause =
        !user.guest && proxy.shared.is_none() && state.engine.backend().capabilities().pause;
    html(
        StatusCode::OK,
        pages::wrapper(state.config.title(), proxy_id, &name, can_pause),
    )
}

async fn proxy_into(
    state: &AppState,
    user: &User,
    proxy_id: &str,
    rest: &[&str],
    query: &str,
    request: Request<Incoming>,
) -> Response<ProxyBody> {
    if owned(state, user, proxy_id).is_none() {
        return text(StatusCode::NOT_FOUND, "no such instance\n");
    }
    let Some(target) = state.engine.target(proxy_id) else {
        return text(
            StatusCode::SERVICE_UNAVAILABLE,
            "the instance is not up yet\n",
        );
    };
    let path = if rest.is_empty() {
        format!("/{query}")
    } else {
        format!("/{}{query}", rest.join("/"))
    };
    match forward(
        &state.engine.proxy_context(),
        proxy_id,
        &target,
        &path,
        request,
    )
    .await
    {
        Ok(response) => response,
        Err(error) => text(StatusCode::BAD_GATEWAY, &format!("{error}\n")),
    }
}

fn heartbeat(state: &AppState, user: &User, proxy_id: &str) -> Response<ProxyBody> {
    if owned(state, user, proxy_id).is_none() {
        return text(StatusCode::NOT_FOUND, "no such instance\n");
    }
    state.engine.heartbeat(proxy_id);
    text(StatusCode::OK, "ok\n")
}

/// Wait until the instance is no longer starting, then say what it is. This
/// is what the wrapper page polls.
async fn status(state: &AppState, user: &User, proxy_id: &str) -> Response<ProxyBody> {
    if owned(state, user, proxy_id).is_none() {
        return json(StatusCode::NOT_FOUND, "{\"status\":\"gone\"}".to_string());
    }
    let deadline = Instant::now() + state.config.container_wait_time() + Duration::from_secs(5);
    loop {
        match state.engine.get(proxy_id) {
            Some(proxy) if proxy.status != ProxyStatus::New => break,
            Some(_) => {}
            None => return json(StatusCode::NOT_FOUND, "{\"status\":\"gone\"}".to_string()),
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    match state.engine.get(proxy_id) {
        Some(proxy) => {
            let status = serde_json::to_string(&proxy.status).unwrap_or_default();
            json(StatusCode::OK, format!("{{\"status\":{status}}}"))
        }
        None => json(StatusCode::NOT_FOUND, "{\"status\":\"gone\"}".to_string()),
    }
}

/// Pause an instance, or start it again. The owner of the instance, or an
/// administrator, may do this; an instance in a container that serves several
/// users cannot be paused, because that would pause everybody in it.
async fn change_run_state(
    state: &AppState,
    user: &User,
    proxy_id: &str,
    request: &Request<Incoming>,
    pause: bool,
) -> Response<ProxyBody> {
    let what = if pause { "pause" } else { "resume" };
    if request.method() != http::Method::POST {
        return html(
            StatusCode::METHOD_NOT_ALLOWED,
            pages::error(
                state.config.title(),
                "Not allowed",
                "This is done with a POST.",
            ),
        );
    }
    if owned(state, user, proxy_id).is_none() {
        return html(
            StatusCode::NOT_FOUND,
            pages::error(
                state.config.title(),
                "No such instance",
                "This instance is not yours, or it is gone.",
            ),
        );
    }
    if user.guest {
        return html(
            StatusCode::FORBIDDEN,
            pages::error(
                state.config.title(),
                "Not allowed",
                "Sign in to pause this application or to start it again.",
            ),
        );
    }
    let result = if pause {
        state.engine.pause(proxy_id).await
    } else {
        state.engine.resume(proxy_id).await
    };
    match result {
        Ok(()) => redirect(&format!("/app_i/{proxy_id}")),
        Err(error) => html(
            StatusCode::CONFLICT,
            pages::error(
                state.config.title(),
                if pause {
                    "Cannot pause"
                } else {
                    "Cannot resume"
                },
                &format!("This instance cannot be {what}d: {error}"),
            ),
        ),
    }
}

/// What a request without a user gets: the sign-in page for a browser, and a
/// plain refusal for the routes an application calls.
fn unauthenticated(
    state: &AppState,
    request: &Request<Incoming>,
    path: &str,
    query: &str,
) -> Response<ProxyBody> {
    // A monitoring system and a script are not browsers: they are told to
    // sign in rather than sent to a page.
    let browser = request.method() == http::Method::GET
        && !path.starts_with("/app_proxy/")
        && !path.starts_with("/heartbeat/")
        && !path.starts_with("/status/")
        && !path.starts_with("/api/")
        && path != "/metrics";
    if browser && state.login.is_some() {
        let next = encode(&format!("{path}{query}"));
        return redirect(&format!("/login?next={next}"));
    }
    text(StatusCode::UNAUTHORIZED, "sign in first\n")
}

/// The sign-in page, and the answer to what that page sends.
async fn login(state: &AppState, request: Request<Incoming>, query: &str) -> Response<ProxyBody> {
    let Some(flow) = state.login.clone() else {
        return redirect("/");
    };
    let next = safe_next(parse_query(query).get("next").map(String::as_str));
    if request.method() != http::Method::POST {
        if state.auth.identify(&request).is_some() {
            return redirect(&next);
        }
        return match flow.page(state.config.title(), &next, &state.public_content()) {
            Some(page) => html(StatusCode::OK, page),
            None => match flow.begin(&next).await {
                Ok(Some(url)) => redirect(&url),
                Ok(None) => redirect(&next),
                Err(message) => html(
                    StatusCode::BAD_GATEWAY,
                    pages::error(state.config.title(), "Cannot sign in", &message),
                ),
            },
        };
    }
    // Who asks: a browser that already has a session is not shown what is
    // open without signing in.
    let already = state.auth.identify(&request).is_some();
    let body = match read_body(request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    match flow.submit(&body).await {
        Outcome::SignedIn(user, next) => signed_in(state, user, &next),
        Outcome::Refused(message) => {
            let nothing = PublicContent::default();
            let public = if already {
                &nothing
            } else {
                &state.public_content()
            };
            html(
                StatusCode::UNAUTHORIZED,
                pages::login(state.config.title(), Some(&message), &next, public),
            )
        }
    }
}

/// Where the browser goes to sign in with the provider.
async fn begin_oidc(state: &AppState, query: &str) -> Response<ProxyBody> {
    let Some(flow) = state.login.clone() else {
        return redirect("/");
    };
    let next = safe_next(parse_query(query).get("next").map(String::as_str));
    match flow.begin(&next).await {
        Ok(Some(url)) => redirect(&url),
        Ok(None) => redirect(&next),
        Err(message) => html(
            StatusCode::BAD_GATEWAY,
            pages::error(state.config.title(), "Cannot sign in", &message),
        ),
    }
}

/// What the provider sends the browser back to.
async fn callback_oidc(state: &AppState, query: &str) -> Response<ProxyBody> {
    let Some(flow) = state.login.clone() else {
        return redirect("/");
    };
    match flow.callback(query).await {
        Outcome::SignedIn(user, next) => signed_in(state, user, &next),
        Outcome::Refused(message) => html(
            StatusCode::UNAUTHORIZED,
            pages::error(state.config.title(), "Cannot sign in", &message),
        ),
    }
}

fn logout(state: &AppState, request: &Request<Incoming>) -> Response<ProxyBody> {
    if let Some(token) = session::token_from(request) {
        state.sessions.remove(&token);
    }
    let mut response = redirect(if state.login.is_some() { "/login" } else { "/" });
    set_cookie(
        &mut response,
        &session::cleared_cookie(state.secure_cookies),
    );
    response
}

fn signed_in(state: &AppState, user: User, next: &str) -> Response<ProxyBody> {
    let token = state.sessions.create(user);
    let mut response = redirect(next);
    set_cookie(
        &mut response,
        &session::cookie(&token, state.sessions.ttl(), state.secure_cookies),
    );
    response
}

pub(crate) fn set_cookie(response: &mut Response<ProxyBody>, cookie: &str) {
    if let Ok(value) = http::HeaderValue::from_str(cookie) {
        response
            .headers_mut()
            .insert(http::header::SET_COOKIE, value);
    }
}

pub(crate) async fn read_body(request: Request<Incoming>) -> Result<String, Response<ProxyBody>> {
    match request.into_body().collect().await {
        Ok(collected) => {
            let bytes = collected.to_bytes();
            if bytes.len() > 64 * 1024 {
                return Err(text(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "the sign-in form is too large\n",
                ));
            }
            Ok(String::from_utf8_lossy(&bytes).to_string())
        }
        Err(error) => Err(text(
            StatusCode::BAD_REQUEST,
            &format!("cannot read the request: {error}\n"),
        )),
    }
}
