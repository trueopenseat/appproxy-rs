//! The JSON API of the server, under /api/v1.
//!
//! Everything a frontend needs is here: what a visitor may open without
//! signing in, how to sign in, which applications a user may use, and the
//! instances they have. docs/API.md describes every endpoint, and the
//! server answers with it at /api/v1/docs.

use crate::admin;
use crate::auth::User;
use crate::files;
use crate::server::{json, read_body, respond, set_cookie};
use crate::session;
use crate::state::AppState;
use containerproxy::model::{LoadBalancing, Proxy, ProxyStatus};
use containerproxy::proxy::ProxyBody;
use http::{Request, Response, StatusCode};
use hyper::body::Incoming;
use serde::Serialize;
use serde_json::json;

/// What an endpoint needs: nothing, a signed-in user, or an administrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Needs {
    Nobody,
    User,
    Admin,
}

/// One endpoint of the API.
#[derive(Serialize)]
struct Endpoint {
    method: &'static str,
    path: &'static str,
    needs: Needs,
    what: &'static str,
}

const ENDPOINTS: &[Endpoint] = &[
    Endpoint {
        method: "GET",
        path: "/api/v1",
        needs: Needs::Nobody,
        what: "this list",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/docs",
        needs: Needs::Nobody,
        what: "the description of the API, as Markdown",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/health",
        needs: Needs::Nobody,
        what: "whether the server answers",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/public",
        needs: Needs::Nobody,
        what: "the applications and the files a visitor may open without signing in",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/login",
        needs: Needs::Nobody,
        what: "how this server signs a user in",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/login",
        needs: Needs::Nobody,
        what: "sign in with a name and a password; sets the session cookie",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/logout",
        needs: Needs::Nobody,
        what: "end the session and clear the cookie",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/me",
        needs: Needs::User,
        what: "who is signed in",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/apps",
        needs: Needs::User,
        what: "the applications the user may use",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/apps/{id}/start",
        needs: Needs::User,
        what: "the instance that serves the user, started when it is not running",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/instances",
        needs: Needs::User,
        what: "the instances the user may open",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/instances/{id}",
        needs: Needs::User,
        what: "one of them",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/instances/{id}/pause",
        needs: Needs::User,
        what: "pause it",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/instances/{id}/resume",
        needs: Needs::User,
        what: "start it again",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/instances/{id}/stop",
        needs: Needs::User,
        what: "stop it",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/admin/apps",
        needs: Needs::Admin,
        what: "every application, with the instances of each",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/admin/instances",
        needs: Needs::Admin,
        what: "every instance",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/admin/shared",
        needs: Needs::Admin,
        what: "the containers that serve several users",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/admin/events",
        needs: Needs::Admin,
        what: "what just happened",
    },
    Endpoint {
        method: "GET",
        path: "/api/v1/admin/unknown",
        needs: Needs::Admin,
        what: "the containers whose definition is gone",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/admin/unknown/{id}/stop",
        needs: Needs::Admin,
        what: "stop one of them",
    },
    Endpoint {
        method: "POST",
        path: "/api/v1/admin/instances/{id}/stop",
        needs: Needs::Admin,
        what: "stop any instance",
    },
];

const DOCS: &str = include_str!("../../../docs/API.md");

const UNAUTHORIZED: &str = "{\"error\":\"sign in first\"}";
const FORBIDDEN: &str = "{\"error\":\"you may not do this\"}";
const NOT_FOUND: &str = "{\"error\":\"no such endpoint\"}";

/// One application, as the API shows it.
#[derive(Serialize)]
struct AppView<'a> {
    id: &'a str,
    display_name: Option<&'a str>,
    /// per-user, single or pool.
    mode: &'static str,
    replicas: u32,
    load_balancing: &'static str,
    public: bool,
    slots: u32,
    /// How many instances of it the user may open right now.
    instances: usize,
    url: String,
}

/// One instance, as the API shows it.
#[derive(Serialize)]
struct InstanceView {
    id: String,
    spec_id: String,
    user_id: String,
    instance: String,
    status: ProxyStatus,
    /// Requests being forwarded into it, and WebSocket tunnels.
    connections: u32,
    url: String,
    proxy_url: String,
}

fn app_view<'a>(state: &'a AppState, spec_id: &str, user: Option<&User>) -> Option<AppView<'a>> {
    let spec = state.spec(spec_id)?;
    let instances = state
        .engine
        .list()
        .into_iter()
        .filter(|proxy| {
            proxy.spec_id == spec.id && proxy.status.is_alive() && state.may_open(user, proxy)
        })
        .count();
    Some(AppView {
        id: &spec.id,
        display_name: spec.display_name.as_deref(),
        mode: state.mode_name(&spec.id),
        replicas: spec.replicas.unwrap_or(1),
        load_balancing: load_balancing_name(spec.load_balancing),
        public: state.is_public(&spec.id),
        slots: spec.slots.unwrap_or(1),
        instances,
        url: format!("/app/{}", spec.id),
    })
}

fn load_balancing_name(how: LoadBalancing) -> &'static str {
    match how {
        LoadBalancing::Sticky => "sticky",
        LoadBalancing::RoundRobin => "round-robin",
        LoadBalancing::LeastConnections => "least-connections",
    }
}

fn instance_view(state: &AppState, proxy: &Proxy) -> InstanceView {
    InstanceView {
        id: proxy.id.clone(),
        spec_id: proxy.spec_id.clone(),
        user_id: proxy.user_id.clone(),
        instance: proxy.instance.clone(),
        status: proxy.status,
        connections: state.engine.connections().open(&proxy.id),
        url: format!("/app_i/{}", proxy.id),
        proxy_url: format!("/app_proxy/{}/", proxy.id),
    }
}

fn answer<T: Serialize>(value: &T) -> Response<ProxyBody> {
    json(
        StatusCode::OK,
        serde_json::to_string(value)
            .unwrap_or_else(|error| json!({ "error": error.to_string() }).to_string()),
    )
}

fn refused(status: StatusCode, body: &str) -> Response<ProxyBody> {
    json(status, body.to_string())
}

/// Every route of /api/v1. The user is who made the request, when they are
/// signed in.
pub async fn handle(
    state: &AppState,
    user: Option<&User>,
    parts: &[&str],
    request: Request<Incoming>,
) -> Response<ProxyBody> {
    let method = request.method().clone();
    let read = method == http::Method::GET;
    match parts {
        [] if read => answer(&json!({
            "version": 1,
            "docs": "/api/v1/docs",
            "endpoints": ENDPOINTS,
        })),
        ["docs"] if read => respond(
            StatusCode::OK,
            "text/markdown; charset=utf-8",
            DOCS.to_string(),
        ),
        ["health"] if read => answer(&json!({ "status": "ok" })),
        ["public"] if read => public(state),
        ["login"] if read => login_methods(state).await,
        ["login"] if method == http::Method::POST => login(state, request).await,
        ["logout"] if method == http::Method::POST => logout(state, &request),
        ["me"] if read => match user {
            Some(user) => answer(&json!({
                "id": user.id,
                "name": user.name,
                "groups": user.groups,
                "admin": user.admin,
            })),
            None => refused(StatusCode::UNAUTHORIZED, UNAUTHORIZED),
        },
        ["apps"] if read => apps(state, user),
        ["apps", id, "start"] if method == http::Method::POST => start(state, user, id),
        ["instances"] if read => instances(state, user),
        ["instances", id] if read => match state.engine.get(id) {
            Some(proxy) if state.may_open(user, &proxy) => answer(&instance_view(state, &proxy)),
            Some(_) => refused(StatusCode::FORBIDDEN, FORBIDDEN),
            None => refused(StatusCode::NOT_FOUND, "{\"error\":\"no such instance\"}"),
        },
        ["instances", id, what @ ("pause" | "resume" | "stop")] if method == http::Method::POST => {
            change(state, user, id, what).await
        }
        ["admin", rest @ ..] => match user {
            Some(user) if user.admin => admin::api(state, user, rest, &request).await,
            Some(_) => refused(StatusCode::FORBIDDEN, FORBIDDEN),
            None => refused(StatusCode::UNAUTHORIZED, UNAUTHORIZED),
        },
        _ => refused(StatusCode::NOT_FOUND, NOT_FOUND),
    }
}

/// What a visitor who is not signed in may open.
fn public(state: &AppState) -> Response<ProxyBody> {
    let content = state.public_content();
    let apps: Vec<serde_json::Value> = content
        .apps
        .iter()
        .map(|app| {
            json!({
                "id": app.id,
                "display_name": app.display_name,
                "url": format!("/app/{}", app.id),
            })
        })
        .collect();
    let files: Vec<serde_json::Value> = content
        .files
        .iter()
        .map(|entry: &files::Entry| {
            json!({
                "name": entry.name,
                "directory": entry.directory,
                "url": public_url(entry),
            })
        })
        .collect();
    answer(&json!({
        "title": state.config.title(),
        "apps": apps,
        "files": files,
    }))
}

fn public_url(entry: &files::Entry) -> String {
    let name = crate::login::encode(&entry.name);
    if entry.directory {
        format!("/public/{name}/")
    } else {
        format!("/public/{name}")
    }
}

/// How this server signs a user in.
async fn login_methods(state: &AppState) -> Response<ProxyBody> {
    let Some(flow) = state.login.clone() else {
        return answer(&json!({ "method": "none" }));
    };
    match flow.kind() {
        "password" => answer(&json!({ "method": "password", "url": "/api/v1/login" })),
        _ => match flow.begin("/").await {
            Ok(Some(url)) => answer(&json!({ "method": "oidc", "url": url })),
            Ok(None) => answer(&json!({ "method": "oidc", "url": "/login/oidc" })),
            Err(message) => answer(&json!({ "method": "oidc", "error": message })),
        },
    }
}

/// Sign in with a name and a password, sent as JSON or as a form.
async fn login(state: &AppState, request: Request<Incoming>) -> Response<ProxyBody> {
    let Some(flow) = state.login.clone() else {
        return answer(&json!({ "method": "none" }));
    };
    if flow.kind() != "password" {
        let url = match flow.begin("/").await {
            Ok(Some(url)) => url,
            _ => "/login/oidc".to_string(),
        };
        return json(
            StatusCode::CONFLICT,
            json!({
                "error": "this server signs in with a provider",
                "url": url,
            })
            .to_string(),
        );
    }
    let body = match read_body(request).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let (name, password) = credentials(&body);
    let form = format!(
        "name={}&password={}",
        crate::login::encode(&name),
        crate::login::encode(&password)
    );
    match flow.submit(&form).await {
        crate::login::Outcome::SignedIn(user, _) => {
            let token = state.sessions.create(user.clone());
            let mut response = answer(&json!({
                "id": user.id,
                "name": user.name,
                "groups": user.groups,
                "admin": user.admin,
            }));
            set_cookie(
                &mut response,
                &session::cookie(&token, state.sessions.ttl(), state.secure_cookies),
            );
            response
        }
        crate::login::Outcome::Refused(message) => json(
            StatusCode::UNAUTHORIZED,
            json!({ "error": message }).to_string(),
        ),
    }
}

/// The name and the password of a body that is JSON or a form.
fn credentials(body: &str) -> (String, String) {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        let name = value
            .get("name")
            .and_then(|name| name.as_str())
            .unwrap_or_default()
            .to_string();
        let password = value
            .get("password")
            .and_then(|password| password.as_str())
            .unwrap_or_default()
            .to_string();
        return (name, password);
    }
    let fields = crate::login::parse_form(body);
    (
        fields.get("name").cloned().unwrap_or_default(),
        fields.get("password").cloned().unwrap_or_default(),
    )
}

fn logout(state: &AppState, request: &Request<Incoming>) -> Response<ProxyBody> {
    if let Some(token) = session::token_from(request) {
        state.sessions.remove(&token);
    }
    let mut response = answer(&json!({ "signed_out": true }));
    set_cookie(
        &mut response,
        &session::cleared_cookie(state.secure_cookies),
    );
    response
}

/// The applications the user may use; a visitor who is not signed in sees
/// the public ones.
fn apps(state: &AppState, user: Option<&User>) -> Response<ProxyBody> {
    let views: Vec<AppView<'_>> = state
        .specs
        .iter()
        .filter(|spec| match user {
            Some(user) => state.may_use(user, &spec.id) || state.is_public(&spec.id),
            None => state.is_public(&spec.id),
        })
        .filter_map(|spec| app_view(state, &spec.id, user))
        .collect();
    answer(&views)
}

/// The instance that serves this user for this application.
fn start(state: &AppState, user: Option<&User>, spec_id: &str) -> Response<ProxyBody> {
    let Some(spec) = state.spec(spec_id) else {
        return refused(StatusCode::NOT_FOUND, "{\"error\":\"no such application\"}");
    };
    let allowed = match user {
        Some(user) => state.may_use(user, spec_id) || state.is_public(spec_id),
        None => state.is_public(spec_id),
    };
    if !allowed {
        return refused(StatusCode::FORBIDDEN, FORBIDDEN);
    }
    let who = user.map(|user| user.id.clone()).unwrap_or_default();
    let id = match state.engine.select(&spec.id, &who) {
        Some(id) => id,
        None => match state.engine.request_start(spec, &who, "default") {
            Ok(id) => id,
            Err(error) => {
                return json(
                    StatusCode::CONFLICT,
                    json!({ "error": error.to_string() }).to_string(),
                );
            }
        },
    };
    match state.engine.get(&id) {
        Some(proxy) => answer(&instance_view(state, &proxy)),
        None => refused(StatusCode::NOT_FOUND, "{\"error\":\"no such instance\"}"),
    }
}

fn instances(state: &AppState, user: Option<&User>) -> Response<ProxyBody> {
    let views: Vec<InstanceView> = state
        .engine
        .list()
        .into_iter()
        .filter(|proxy| proxy.status.is_alive() && state.may_open(user, proxy))
        .map(|proxy| instance_view(state, &proxy))
        .collect();
    answer(&views)
}

/// Pause, start again or stop an instance its owner may open. A visitor who
/// is not signed in may not: an instance that serves everybody is not theirs
/// to stop.
async fn change(
    state: &AppState,
    user: Option<&User>,
    proxy_id: &str,
    what: &str,
) -> Response<ProxyBody> {
    let Some(proxy) = state.engine.get(proxy_id) else {
        return refused(StatusCode::NOT_FOUND, "{\"error\":\"no such instance\"}");
    };
    if !state.may_open(user, &proxy) {
        return refused(StatusCode::FORBIDDEN, FORBIDDEN);
    }
    let Some(user) = user else {
        return refused(StatusCode::UNAUTHORIZED, UNAUTHORIZED);
    };
    if user.guest {
        return refused(StatusCode::FORBIDDEN, FORBIDDEN);
    }
    // Stopping a container that serves everybody stops it for everybody.
    if what == "stop" && state.engine.is_single(proxy_id) && !user.admin {
        return refused(StatusCode::FORBIDDEN, FORBIDDEN);
    }
    let result = match what {
        "pause" => state.engine.pause(proxy_id).await,
        "resume" => state.engine.resume(proxy_id).await,
        _ => state.engine.stop(proxy_id, "stopped by its owner").await,
    };
    let done = match what {
        "pause" => "paused",
        "resume" => "resumed",
        _ => "stopped",
    };
    match result {
        Ok(()) => answer(&json!({ done: true })),
        Err(error) => json(
            StatusCode::CONFLICT,
            json!({ "error": error.to_string() }).to_string(),
        ),
    }
}
