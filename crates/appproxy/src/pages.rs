//! The HTML the server answers with.

use crate::admin;
use crate::auth::User;
use crate::files::Entry;
use crate::state::{AppState, PublicContent};
use containerproxy::events::Event;
use containerproxy::model::{Proxy, ProxySpec, ProxyStatus, SharedContainer};
use std::path::Path;

/// Make text safe to put into HTML.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

const STYLE: &str = "\
:root { color-scheme: light dark; --bg: #f5f6f8; --card: #ffffff; --line: #dfe3e8; --text: #1b1f24; --muted: #5b6470; --accent: #1a56db; --ok: #0f7b3f; --warn: #9a5b00; --bad: #b3261e; }
@media (prefers-color-scheme: dark) { :root { --bg: #14171c; --card: #1c2027; --line: #2c333d; --text: #e8eaed; --muted: #9aa3ae; --accent: #7aa7ff; --ok: #5fd08a; --warn: #e0b060; --bad: #ff8a80; } }
* { box-sizing: border-box; }
[hidden] { display: none !important; }
body { font-family: system-ui, -apple-system, 'Segoe UI', sans-serif; margin: 0; background: var(--bg); color: var(--text); line-height: 1.5; }
header { display: flex; align-items: baseline; gap: 1rem; flex-wrap: wrap; padding: 1rem 1.5rem; border-bottom: 1px solid var(--line); background: var(--card); }
header h1 { font-size: 1.15rem; margin: 0; }
header nav { margin-left: auto; display: flex; gap: 1rem; font-size: 0.9rem; }
main { padding: 1.5rem; max-width: 70rem; margin: 0 auto; }
h2 { font-size: 1rem; margin: 1.5rem 0 0.75rem; }
a { color: var(--accent); }
.small { color: var(--muted); font-size: 0.9rem; }
.error { color: var(--bad); }
.grid { display: grid; gap: 1rem; grid-template-columns: repeat(auto-fill, minmax(18rem, 1fr)); }
.card { background: var(--card); border: 1px solid var(--line); border-radius: 0.6rem; padding: 1rem; }
.card h3 { margin: 0 0 0.25rem; font-size: 1rem; }
.card p { margin: 0.4rem 0 0; }
.badge { display: inline-block; font-size: 0.75rem; padding: 0.1rem 0.45rem; border-radius: 1rem; border: 1px solid var(--line); color: var(--muted); margin-right: 0.3rem; }
.badge.up { color: var(--ok); border-color: var(--ok); }
.badge.paused { color: var(--warn); border-color: var(--warn); }
.badge.gone { color: var(--bad); border-color: var(--bad); }
button, .button { font: inherit; padding: 0.35rem 0.8rem; border-radius: 0.4rem; border: 1px solid var(--line); background: var(--card); color: var(--text); cursor: pointer; }
button.primary { background: var(--accent); border-color: var(--accent); color: #fff; }
form.inline { display: inline; }
label { display: block; margin-bottom: 0.75rem; }
input { font: inherit; display: block; width: 100%; margin-top: 0.25rem; padding: 0.45rem 0.5rem; border: 1px solid var(--line); border-radius: 0.4rem; background: var(--bg); color: var(--text); }
table { border-collapse: collapse; width: 100%; background: var(--card); border: 1px solid var(--line); border-radius: 0.6rem; overflow: hidden; }
td, th { text-align: left; padding: 0.5rem 0.75rem; border-bottom: 1px solid var(--line); font-size: 0.92rem; }
tr:last-child td { border-bottom: none; }
.split { display: grid; gap: 1.5rem; grid-template-columns: minmax(16rem, 22rem) 1fr; align-items: start; }
@media (max-width: 48rem) { .split { grid-template-columns: 1fr; } }
#app { width: 100%; height: calc(100vh - 9rem); border: 1px solid var(--line); border-radius: 0.6rem; background: #fff; }
ul.plain { list-style: none; padding: 0; margin: 0; }
ul.plain li { padding: 0.3rem 0; border-bottom: 1px solid var(--line); }
ul.plain li:last-child { border-bottom: none; }
";

/// The page every answer of this server is wrapped in.
fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\n{STYLE}</style>\n</head>\n<body>\n{body}\n</body>\n</html>\n",
        escape(title)
    )
}

fn header(title: &str, links: &[(&str, &str)]) -> String {
    let mut out = format!("<header>\n<h1>{}</h1>\n", escape(title));
    if !links.is_empty() {
        out.push_str("<nav>");
        for (label, href) in links {
            out.push_str(&format!(
                "<a href=\"{}\">{}</a>",
                escape(href),
                escape(label)
            ));
        }
        out.push_str("</nav>\n");
    }
    out.push_str("</header>\n");
    out
}

fn status_badge(proxy: &Proxy) -> String {
    let status = format!("{:?}", proxy.status).to_lowercase();
    let class = match proxy.status {
        ProxyStatus::Up => "up",
        ProxyStatus::Paused => "paused",
        _ => "",
    };
    format!("<span class=\"badge {class}\">{status}</span>")
}

/// The page that lists the applications the user may use.
pub fn index(state: &AppState, user: &User, specs: &[&ProxySpec], running: &[Proxy]) -> String {
    let title = state.config.title();
    let mut links = Vec::new();
    if user.admin {
        links.push(("Administration", "/admin"));
    }
    if !state.open {
        links.push(("Sign out", "/logout"));
    }
    let mut body = header(title, &links);
    body.push_str(&format!(
        "<main>\n<p class=\"small\">Signed in as {}</p>\n",
        escape(&user.name)
    ));
    if specs.is_empty() {
        body.push_str("<p>No applications are available to you.</p>\n</main>\n");
        return page(title, &body);
    }
    body.push_str("<div class=\"grid\">\n");
    for spec in specs {
        let name = spec.display_name.as_deref().unwrap_or(&spec.id);
        let mode = state.mode_name(&spec.id);
        let mut card = format!(
            "<div class=\"card\">\n<h3><a href=\"/app/{}\">{}</a></h3>\n<p class=\"small\">{}</p>\n<p><span class=\"badge\">{mode}</span>",
            escape(&spec.id),
            escape(name),
            escape(&spec.id)
        );
        if state.is_public(&spec.id) {
            card.push_str("<span class=\"badge\">public</span>");
        }
        card.push_str("</p>\n");
        match running.iter().find(|proxy| proxy.spec_id == spec.id) {
            Some(proxy) => {
                let id = escape(&proxy.id);
                card.push_str(&format!(
                    "<p>{} <a href=\"/app_i/{id}\">open</a></p>\n",
                    status_badge(proxy)
                ));
                if proxy.status == ProxyStatus::Paused {
                    card.push_str(&format!(
                        "<p><form class=\"inline\" method=\"post\" action=\"/resume/{id}\"><button type=\"submit\">Resume</button></form></p>\n"
                    ));
                }
            }
            None => card.push_str("<p class=\"small\">Not running.</p>\n"),
        }
        card.push_str("</div>\n");
        body.push_str(&card);
    }
    body.push_str("</div>\n</main>\n");
    page(title, &body)
}

/// The page that shows one instance: it waits for the container to answer,
/// then loads the application into a frame and keeps it alive. An instance
/// that may be paused has a button for it, and one that is paused has a button
/// to start it again.
pub fn wrapper(proxy_id: &str, name: &str, can_pause: bool) -> String {
    let id = escape(proxy_id);
    let pause = if can_pause {
        format!(
            "<form class=\"inline\" id=\"pause\" method=\"post\" action=\"/pause/{id}\" hidden><button type=\"submit\">Pause</button></form>\n"
        )
    } else {
        String::new()
    };
    let mut body = header(name, &[("Applications", "/")]);
    body.push_str(&format!(
        "<main>\n<p class=\"small\" id=\"state\">Starting…</p>\n{pause}<form class=\"inline\" id=\"resume\" method=\"post\" action=\"/resume/{id}\" hidden><button type=\"submit\">Resume</button></form>\n<iframe id=\"app\" title=\"application\" data-src=\"/app_proxy/{id}/\"></iframe>\n<script>\nconst id = \"{id}\";\nconst state = document.getElementById(\"state\");\nconst frame = document.getElementById(\"app\");\nconst pauseForm = document.getElementById(\"pause\");\nconst resumeForm = document.getElementById(\"resume\");\nlet loaded = false;\nfunction show(form, visible) {{\n  if (form) {{ form.hidden = !visible; }}\n}}\nasync function poll() {{\n  try {{\n    const answer = await fetch(\"/status/\" + id);\n    const status = await answer.json();\n    if (status.status === \"up\") {{\n      state.textContent = \"Running\";\n      show(pauseForm, true);\n      show(resumeForm, false);\n      if (!loaded) {{ frame.src = frame.dataset.src; loaded = true; }}\n      return;\n    }}\n    if (status.status === \"paused\") {{\n      state.textContent = \"Paused\";\n      show(pauseForm, false);\n      show(resumeForm, true);\n      if (loaded) {{ frame.removeAttribute(\"src\"); loaded = false; }}\n    }}\n    if (status.status === \"gone\") {{\n      state.textContent = \"The application is no longer running.\";\n      return;\n    }}\n  }} catch (error) {{}}\n  setTimeout(poll, 500);\n}}\npoll();\nsetInterval(() => fetch(\"/heartbeat/\" + id).catch(() => {{}}), 10000);\n</script>\n</main>\n",
    ));
    page(name, &body)
}

/// The page that asks for a name and a password, and shows what a visitor
/// may open without signing in.
pub fn login(message: Option<&str>, next: &str, public: &PublicContent) -> String {
    let mut body = header("Sign in", &[]);
    body.push_str("<main>\n<div class=\"split\">\n<div class=\"card\">\n<h2>Sign in</h2>\n");
    if let Some(message) = message {
        body.push_str(&format!("<p class=\"error\">{}</p>\n", escape(message)));
    }
    body.push_str(&format!(
        "<form method=\"post\" action=\"/login\">\n<input type=\"hidden\" name=\"next\" value=\"{}\">\n<label>Name <input name=\"name\" autocomplete=\"username\" autofocus></label>\n<label>Password <input name=\"password\" type=\"password\" autocomplete=\"current-password\"></label>\n<p><button class=\"primary\" type=\"submit\">Sign in</button></p>\n</form>\n</div>\n",
        escape(next)
    ));
    if public.apps.is_empty() && public.files.is_empty() {
        body.push_str("<div></div>\n</div>\n</main>\n");
        return page("Sign in", &body);
    }
    body.push_str("<div>\n<h2>Open without signing in</h2>\n");
    if !public.apps.is_empty() {
        body.push_str("<div class=\"grid\">\n");
        for app in &public.apps {
            body.push_str(&format!(
                "<div class=\"card\">\n<h3><a href=\"/app/{}\">{}</a></h3>\n<p><span class=\"badge\">public</span></p>\n</div>\n",
                escape(&app.id),
                escape(app.display_name.as_deref().unwrap_or(&app.id))
            ));
        }
        body.push_str("</div>\n");
    }
    if !public.files.is_empty() {
        body.push_str("<div class=\"card\">\n<h3>Files</h3>\n<ul class=\"plain\">\n");
        for entry in &public.files {
            body.push_str(&format!(
                "<li><a href=\"{}\">{}{}</a></li>\n",
                escape(&file_url("/public/", entry)),
                escape(&entry.name),
                if entry.directory { "/" } else { "" }
            ));
        }
        body.push_str("</ul>\n</div>\n");
    }
    body.push_str("</div>\n</div>\n</main>\n");
    page("Sign in", &body)
}

/// The link to an entry of a directory that is served at a prefix.
pub fn file_url(prefix: &str, entry: &Entry) -> String {
    let name = crate::login::encode(&entry.name);
    if entry.directory {
        format!("{prefix}{name}/")
    } else {
        format!("{prefix}{name}")
    }
}

/// The listing of a directory of public files.
pub fn directory(path: &Path, prefix: &str, entries: &[Entry]) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "/".to_string());
    let mut body = header(&name, &[("Sign in", "/login")]);
    body.push_str("<main>\n<div class=\"card\">\n<ul class=\"plain\">\n");
    if entries.is_empty() {
        body.push_str("<li class=\"small\">Nothing here.</li>\n");
    }
    for entry in entries {
        body.push_str(&format!(
            "<li><a href=\"{}\">{}{}</a></li>\n",
            escape(&file_url(prefix, entry)),
            escape(&entry.name),
            if entry.directory { "/" } else { "" }
        ));
    }
    body.push_str("</ul>\n</div>\n</main>\n");
    page(&name, &body)
}

/// The page an administrator sees: every application, every instance, the
/// containers that serve several users, and what just happened.
pub fn admin(
    title: &str,
    user: &User,
    specs: &[ProxySpec],
    instances: &[Proxy],
    shared: &[SharedContainer],
    unknown: &[String],
    events: &[Event],
) -> String {
    let mut body = header(title, &[("Applications", "/"), ("Sign out", "/logout")]);
    body.push_str(&format!(
        "<main>\n<p class=\"small\">Signed in as {}</p>\n",
        escape(&user.name)
    ));

    body.push_str("<h2>Applications</h2>\n<table>\n<tr><th>Id</th><th>Name</th><th>Image</th><th>Slots</th><th>Instances</th></tr>\n");
    for spec in specs {
        let running = instances
            .iter()
            .filter(|proxy| proxy.spec_id == spec.id)
            .count();
        body.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{running}</td></tr>\n",
            escape(&spec.id),
            escape(spec.display_name.as_deref().unwrap_or("-")),
            escape(&spec.container_image),
            spec.slots.unwrap_or(1),
        ));
    }
    body.push_str("</table>\n");

    body.push_str("<h2>Instances</h2>\n");
    if instances.is_empty() {
        body.push_str("<p>None are running.</p>\n");
    } else {
        body.push_str("<table>\n<tr><th>Id</th><th>Application</th><th>User</th><th>Name</th><th>Status</th><th>Shared</th><th></th></tr>\n");
        for proxy in instances {
            let id = escape(&proxy.id);
            body.push_str(&format!(
                "<tr><td><a href=\"/app_i/{id}\">{id}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><form class=\"inline\" method=\"post\" action=\"/admin/instances/{id}/stop\"><button type=\"submit\">Stop</button></form></td></tr>\n",
                escape(&proxy.spec_id),
                if proxy.user_id.is_empty() {
                    "everybody".to_string()
                } else {
                    escape(&proxy.user_id)
                },
                escape(&proxy.instance),
                status_badge(proxy),
                escape(&admin::describe(proxy, shared)),
            ));
        }
        body.push_str("</table>\n");
    }

    body.push_str("<h2>Shared containers</h2>\n");
    if shared.is_empty() {
        body.push_str("<p>None exist.</p>\n");
    } else {
        body.push_str("<table>\n<tr><th>Id</th><th>Application</th><th>Status</th><th>Slots in use</th><th>Slots free</th></tr>\n");
        for container in shared {
            body.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                escape(&container.id),
                escape(&container.spec_id),
                escape(&format!("{:?}", container.status).to_lowercase()),
                container.claimed_slots().count(),
                container.free_slots().count(),
            ));
        }
        body.push_str("</table>\n");
    }

    body.push_str("<h2>Containers of removed definitions</h2>\n");
    if unknown.is_empty() {
        body.push_str("<p>None exist.</p>\n");
    } else {
        body.push_str(
            "<p class=\"small\">A previous run started these, and the configuration no longer defines their application. They still run, and nothing else touches them.</p>\n<table>\n<tr><th>Id</th><th></th></tr>\n",
        );
        for id in unknown {
            let id = escape(id);
            body.push_str(&format!(
                "<tr><td>{id}</td><td><form class=\"inline\" method=\"post\" action=\"/admin/unknown/{id}/stop\"><button type=\"submit\">Stop</button></form></td></tr>\n"
            ));
        }
        body.push_str("</table>\n");
    }

    body.push_str("<h2>Recent events</h2>\n");
    if events.is_empty() {
        body.push_str("<p>Nothing has happened yet.</p>\n");
    } else {
        body.push_str("<ul class=\"plain\">\n");
        for event in events.iter().rev().take(50) {
            let text = serde_json::to_string(event).unwrap_or_else(|_| format!("{event:?}"));
            body.push_str(&format!("<li><code>{}</code></li>\n", escape(&text)));
        }
        body.push_str("</ul>\n");
    }
    body.push_str("</main>\n");
    page(title, &body)
}

/// The page shown when something is wrong.
pub fn error(title: &str, message: &str) -> String {
    let body = format!(
        "<main>\n<div class=\"card\">\n<h2>{}</h2>\n<p>{}</p>\n<p><a href=\"/\">Back to the applications</a></p>\n</div>\n</main>\n",
        escape(title),
        escape(message)
    );
    page(title, &body)
}
