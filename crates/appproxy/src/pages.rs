//! The HTML the server answers with.

use crate::admin;
use crate::auth::User;
use containerproxy::events::Event;
use containerproxy::model::{Proxy, ProxySpec, ProxyStatus, SharedContainer};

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

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\nbody {{ font-family: system-ui, sans-serif; margin: 2rem; color: #1c1c1c; }}\nh1 {{ font-size: 1.4rem; }}\ntable {{ border-collapse: collapse; }}\ntd, th {{ text-align: left; padding: 0.4rem 0.8rem; border-bottom: 1px solid #ddd; }}\na {{ color: #1a56db; }}\n#app {{ width: 100%; height: 80vh; border: 1px solid #ddd; }}\n.small {{ color: #555; font-size: 0.9rem; }}\n.error {{ color: #b91c1c; }}\ninput {{ padding: 0.3rem; }}\n</style>\n</head>\n<body>\n{body}\n</body>\n</html>\n",
        escape(title)
    )
}

/// The page that lists the applications.
pub fn index(
    title: &str,
    user: &User,
    specs: &[&ProxySpec],
    running: &[Proxy],
    open: bool,
) -> String {
    let mut body = format!(
        "<h1>{}</h1>\n<p class=\"small\">Signed in as {}",
        escape(title),
        escape(&user.name)
    );
    if !open {
        body.push_str(" &middot; <a href=\"/logout\">Sign out</a>");
    }
    if user.admin {
        body.push_str(" &middot; <a href=\"/admin\">Administration</a>");
    }
    body.push_str("</p>\n");
    if specs.is_empty() {
        body.push_str("<p>No applications are available to you.</p>\n");
        return page(title, &body);
    }
    body.push_str("<table>\n<tr><th>Application</th><th>Your instance</th></tr>\n");
    for spec in specs {
        let name = spec.display_name.as_deref().unwrap_or(&spec.id);
        let instance = running
            .iter()
            .find(|proxy| proxy.spec_id == spec.id)
            .map(|proxy| {
                let id = escape(&proxy.id);
                let mut cell = format!(
                    "<a href=\"/app_i/{id}\">{}</a>",
                    escape(&format!("{:?}", proxy.status).to_lowercase())
                );
                if proxy.status == ProxyStatus::Paused {
                    cell.push_str(&format!(
                        " <form method=\"post\" action=\"/resume/{id}\"><button type=\"submit\">Resume</button></form>"
                    ));
                }
                cell
            })
            .unwrap_or_else(|| "-".to_string());
        body.push_str(&format!(
            "<tr><td><a href=\"/app/{}\">{}</a></td><td>{instance}</td></tr>\n",
            escape(&spec.id),
            escape(name)
        ));
    }
    body.push_str("</table>\n");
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
            "<form id=\"pause\" method=\"post\" action=\"/pause/{id}\" hidden><button type=\"submit\">Pause</button></form>\n"
        )
    } else {
        String::new()
    };
    let body = format!(
        "<h1>{}</h1>\n<p class=\"small\" id=\"state\">Starting…</p>\n{pause}<form id=\"resume\" method=\"post\" action=\"/resume/{id}\" hidden><button type=\"submit\">Resume</button></form>\n<iframe id=\"app\" title=\"application\" data-src=\"/app_proxy/{id}/\"></iframe>\n<script>\nconst id = \"{id}\";\nconst state = document.getElementById(\"state\");\nconst frame = document.getElementById(\"app\");\nconst pauseForm = document.getElementById(\"pause\");\nconst resumeForm = document.getElementById(\"resume\");\nlet loaded = false;\nfunction show(form, visible) {{\n  if (form) {{ form.hidden = !visible; }}\n}}\nasync function poll() {{\n  try {{\n    const answer = await fetch(\"/status/\" + id);\n    const status = await answer.json();\n    if (status.status === \"up\") {{\n      state.textContent = \"Running\";\n      show(pauseForm, true);\n      show(resumeForm, false);\n      if (!loaded) {{ frame.src = frame.dataset.src; loaded = true; }}\n      return;\n    }}\n    if (status.status === \"paused\") {{\n      state.textContent = \"Paused\";\n      show(pauseForm, false);\n      show(resumeForm, true);\n      if (loaded) {{ frame.removeAttribute(\"src\"); loaded = false; }}\n    }}\n    if (status.status === \"gone\") {{\n      state.textContent = \"The application is no longer running.\";\n      return;\n    }}\n  }} catch (error) {{}}\n  setTimeout(poll, 500);\n}}\npoll();\nsetInterval(() => fetch(\"/heartbeat/\" + id).catch(() => {{}}), 10000);\n</script>\n",
        escape(name)
    );
    page(name, &body)
}

/// The page that asks for a name and a password.
pub fn login(message: Option<&str>, next: &str) -> String {
    let mut body = String::from("<h1>Sign in</h1>\n");
    if let Some(message) = message {
        body.push_str(&format!("<p class=\"error\">{}</p>\n", escape(message)));
    }
    body.push_str(&format!(
        "<form method=\"post\" action=\"/login\">\n<input type=\"hidden\" name=\"next\" value=\"{}\">\n<p><label>Name <input name=\"name\" autocomplete=\"username\" autofocus></label></p>\n<p><label>Password <input name=\"password\" type=\"password\" autocomplete=\"current-password\"></label></p>\n<p><button type=\"submit\">Sign in</button></p>\n</form>\n",
        escape(next)
    ));
    page("Sign in", &body)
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
    let mut body = format!(
        "<h1>{}</h1>\n<p class=\"small\">Signed in as {} &middot; <a href=\"/\">Applications</a> &middot; <a href=\"/logout\">Sign out</a></p>\n",
        escape(title),
        escape(&user.name)
    );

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
                "<tr><td><a href=\"/app_i/{id}\">{id}</a></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><form method=\"post\" action=\"/admin/instances/{id}/stop\"><button type=\"submit\">Stop</button></form></td></tr>\n",
                escape(&proxy.spec_id),
                if proxy.user_id.is_empty() {
                    "everybody".to_string()
                } else {
                    escape(&proxy.user_id)
                },
                escape(&proxy.instance),
                escape(&format!("{:?}", proxy.status).to_lowercase()),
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
                "<tr><td>{id}</td><td><form method=\"post\" action=\"/admin/unknown/{id}/stop\"><button type=\"submit\">Stop</button></form></td></tr>\n"
            ));
        }
        body.push_str("</table>\n");
    }

    body.push_str("<h2>Recent events</h2>\n");
    if events.is_empty() {
        body.push_str("<p>Nothing has happened yet.</p>\n");
    } else {
        body.push_str("<ul>\n");
        for event in events.iter().rev().take(50) {
            let text = serde_json::to_string(event).unwrap_or_else(|_| format!("{event:?}"));
            body.push_str(&format!("<li><code>{}</code></li>\n", escape(&text)));
        }
        body.push_str("</ul>\n");
    }
    page(title, &body)
}

/// The page shown when something is wrong.
pub fn error(title: &str, message: &str) -> String {
    page(
        title,
        &format!(
            "<h1>{}</h1>\n<p>{}</p>\n<p><a href=\"/\">Back to the applications</a></p>\n",
            escape(title),
            escape(message)
        ),
    )
}
