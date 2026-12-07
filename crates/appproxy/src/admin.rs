//! What an administrator may see and do: the applications, the instances, the
//! containers that serve several users, the last events and the metrics.

use crate::auth::User;
use crate::pages;
use crate::server::{full, html, json, redirect, text};
use crate::state::AppState;
use containerproxy::error::Error;
use containerproxy::metrics;
use containerproxy::model::{Proxy, SharedContainer};
use containerproxy::proxy::ProxyBody;
use http::{Request, Response, StatusCode};
use hyper::body::Incoming;
use serde::Serialize;
use serde_json::json;

const FORBIDDEN: &str = "{\"error\":\"only an administrator may do this\"}";
const NOT_FOUND: &str = "{\"error\":\"no such instance\"}";

/// One application, as the API shows it.
#[derive(Serialize)]
struct AppView<'a> {
    id: &'a str,
    display_name: Option<&'a str>,
    container_image: &'a str,
    slots: u32,
    pre_initialise: u32,
    max_instances: Option<u32>,
    instances: usize,
    shared_containers: usize,
}

fn apps(state: &AppState) -> String {
    let instances = state.engine.list();
    let shared = state.engine.shared();
    let views: Vec<AppView<'_>> = state
        .specs
        .iter()
        .map(|spec| AppView {
            id: &spec.id,
            display_name: spec.display_name.as_deref(),
            container_image: &spec.container_image,
            slots: spec.slots.unwrap_or(1),
            pre_initialise: spec.pre_initialise.unwrap_or(0),
            max_instances: spec.max_instances,
            instances: instances
                .iter()
                .filter(|proxy| proxy.spec_id == spec.id)
                .count(),
            shared_containers: shared
                .iter()
                .filter(|container| container.spec_id == spec.id)
                .count(),
        })
        .collect();
    json_string(&views)
}

fn instances(state: &AppState) -> String {
    json_string(&state.engine.list())
}

fn shared(state: &AppState) -> String {
    json_string(&state.engine.shared())
}

fn events(state: &AppState) -> String {
    json_string(&state.recent.events())
}

fn unknown(state: &AppState) -> String {
    json_string(&state.unknown())
}

fn json_string<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|error| {
        json!({ "error": format!("cannot write the answer: {error}") }).to_string()
    })
}

/// The administration page.
pub fn page(state: &AppState, user: &User) -> Response<ProxyBody> {
    if !user.admin {
        return html(
            StatusCode::FORBIDDEN,
            pages::error(
                state.config.title(),
                "Not allowed",
                "Only an administrator may see this page.",
            ),
        );
    }
    let instances = state.engine.list();
    let shared = state.engine.shared();
    let events = state.recent.events();
    let unknown = state.unknown();
    html(
        StatusCode::OK,
        pages::admin(
            state.config.title(),
            user,
            &state.specs,
            &instances,
            &shared,
            &unknown,
            &events,
        ),
    )
}

/// What a monitoring system reads.
pub fn metrics(state: &AppState, user: &User) -> Response<ProxyBody> {
    if !user.admin && !state.config.metrics_public() {
        return text(
            StatusCode::FORBIDDEN,
            "only an administrator may read the metrics\n",
        );
    }
    let body = metrics::prometheus(&state.engine, &state.statistics);
    Response::builder()
        .status(StatusCode::OK)
        .header(
            http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )
        .body(full(body))
        .expect("a response")
}

/// The JSON API. Every route needs an administrator.
pub async fn api(
    state: &AppState,
    user: &User,
    parts: &[&str],
    request: &Request<Incoming>,
) -> Response<ProxyBody> {
    if !user.admin {
        return json(StatusCode::FORBIDDEN, FORBIDDEN.to_string());
    }
    let method = request.method().clone();
    let read = method == http::Method::GET;
    match parts {
        ["apps"] if read => json(StatusCode::OK, apps(state)),
        ["instances"] if read => json(StatusCode::OK, instances(state)),
        ["shared"] if read => json(StatusCode::OK, shared(state)),
        ["events"] if read => json(StatusCode::OK, events(state)),
        ["unknown"] if read => json(StatusCode::OK, unknown(state)),
        ["unknown", id] if method == http::Method::DELETE => stop_unknown(state, id).await,
        ["unknown", id, "stop"] if method == http::Method::POST => stop_unknown(state, id).await,
        ["instances", id] if read => match state.engine.get(id) {
            Some(proxy) => json(StatusCode::OK, json_string(&proxy)),
            None => json(StatusCode::NOT_FOUND, NOT_FOUND.to_string()),
        },
        ["instances", id] if method == http::Method::DELETE => stop(state, id).await,
        ["instances", id, "stop"] if method == http::Method::POST => stop(state, id).await,
        ["instances", id, "pause"] if method == http::Method::POST => change(state, id, true).await,
        ["instances", id, "resume"] if method == http::Method::POST => {
            change(state, id, false).await
        }
        _ => json(
            StatusCode::NOT_FOUND,
            "{\"error\":\"no such endpoint\"}".to_string(),
        ),
    }
}

/// The stop button of the administration page.
pub async fn stop_from_page(
    state: &AppState,
    user: &User,
    proxy_id: &str,
    request: &Request<Incoming>,
) -> Response<ProxyBody> {
    if !user.admin {
        return html(
            StatusCode::FORBIDDEN,
            pages::error(
                state.config.title(),
                "Not allowed",
                "Only an administrator may stop an instance.",
            ),
        );
    }
    if request.method() != http::Method::POST {
        return html(
            StatusCode::METHOD_NOT_ALLOWED,
            pages::error(
                state.config.title(),
                "Not allowed",
                "Stopping an instance is a POST.",
            ),
        );
    }
    if state.engine.get(proxy_id).is_none() {
        return html(
            StatusCode::NOT_FOUND,
            pages::error(
                state.config.title(),
                "No such instance",
                "This instance is already gone.",
            ),
        );
    }
    match state
        .engine
        .stop(proxy_id, "stopped by an administrator")
        .await
    {
        Ok(()) => redirect("/admin"),
        Err(error) => html(
            StatusCode::CONFLICT,
            pages::error(state.config.title(), "Cannot stop", &error.to_string()),
        ),
    }
}

async fn change(state: &AppState, proxy_id: &str, pause: bool) -> Response<ProxyBody> {
    if state.engine.get(proxy_id).is_none() {
        return json(StatusCode::NOT_FOUND, NOT_FOUND.to_string());
    }
    let result = if pause {
        state.engine.pause(proxy_id).await
    } else {
        state.engine.resume(proxy_id).await
    };
    match result {
        Ok(()) => json(
            StatusCode::OK,
            json!({ if pause { "paused" } else { "resumed" }: true }).to_string(),
        ),
        Err(error) => json(
            StatusCode::CONFLICT,
            json!({ "error": error.to_string() }).to_string(),
        ),
    }
}

async fn stop(state: &AppState, proxy_id: &str) -> Response<ProxyBody> {
    if state.engine.get(proxy_id).is_none() {
        return json(StatusCode::NOT_FOUND, NOT_FOUND.to_string());
    }
    match state
        .engine
        .stop(proxy_id, "stopped by an administrator")
        .await
    {
        Ok(()) => json(StatusCode::OK, "{\"stopped\":true}".to_string()),
        Err(error) => json(
            StatusCode::CONFLICT,
            json!({ "error": error.to_string() }).to_string(),
        ),
    }
}

/// Stop a container a previous run left behind whose definition is gone.
async fn stop_unknown(state: &AppState, id: &str) -> Response<ProxyBody> {
    match state.engine.stop_unknown(id).await {
        Ok(()) => {
            state.forget_unknown(id);
            json(StatusCode::OK, "{\"stopped\":true}".to_string())
        }
        Err(Error::UnknownProxy(_)) => json(
            StatusCode::NOT_FOUND,
            "{\"error\":\"no such container\"}".to_string(),
        ),
        Err(error) => json(
            StatusCode::CONFLICT,
            json!({ "error": error.to_string() }).to_string(),
        ),
    }
}

/// The stop button of the administration page, for such a container.
pub async fn stop_unknown_from_page(
    state: &AppState,
    user: &User,
    id: &str,
    request: &Request<Incoming>,
) -> Response<ProxyBody> {
    if !user.admin {
        return html(
            StatusCode::FORBIDDEN,
            pages::error(
                state.config.title(),
                "Not allowed",
                "Only an administrator may stop a container.",
            ),
        );
    }
    if request.method() != http::Method::POST {
        return html(
            StatusCode::METHOD_NOT_ALLOWED,
            pages::error(
                state.config.title(),
                "Not allowed",
                "Stopping a container is a POST.",
            ),
        );
    }
    match state.engine.stop_unknown(id).await {
        Ok(()) => {
            state.forget_unknown(id);
            redirect("/admin")
        }
        Err(error) => html(
            StatusCode::CONFLICT,
            pages::error(state.config.title(), "Cannot stop", &error.to_string()),
        ),
    }
}

/// The instance and the shared container of a proxy, for a page that shows
/// both.
pub fn describe(proxy: &Proxy, containers: &[SharedContainer]) -> String {
    match &proxy.shared {
        Some(shared) => {
            let slots = containers
                .iter()
                .find(|container| container.id == shared.container_id)
                .map(|container| container.slots.len())
                .unwrap_or(0);
            format!("{} slot {} of {slots}", shared.container_id, shared.slot)
        }
        None => "-".to_string(),
    }
}
