//! The HTML the server answers with.

use crate::auth::User;
use containerproxy::model::{Proxy, ProxySpec};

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
    if open {
        body.push_str("</p>\n");
    } else {
        body.push_str(" &middot; <a href=\"/logout\">Sign out</a></p>\n");
    }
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
                format!(
                    "<a href=\"/app_i/{}\">{}</a>",
                    escape(&proxy.id),
                    escape(&format!("{:?}", proxy.status).to_lowercase())
                )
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
/// then loads the application into a frame and keeps it alive.
pub fn wrapper(proxy_id: &str, name: &str) -> String {
    let id = escape(proxy_id);
    let body = format!(
        "<h1>{}</h1>\n<p class=\"small\" id=\"state\">Starting…</p>\n<iframe id=\"app\" title=\"application\" data-src=\"/app_proxy/{id}/\"></iframe>\n<script>\nconst id = \"{id}\";\nconst state = document.getElementById(\"state\");\nconst frame = document.getElementById(\"app\");\nasync function poll() {{\n  try {{\n    const answer = await fetch(\"/status/\" + id);\n    const status = await answer.json();\n    if (status.status === \"up\") {{\n      state.textContent = \"Running\";\n      frame.src = frame.dataset.src;\n      return;\n    }}\n    if (status.status === \"gone\") {{\n      state.textContent = \"The application is no longer running.\";\n      return;\n    }}\n  }} catch (error) {{}}\n  setTimeout(poll, 500);\n}}\npoll();\nsetInterval(() => fetch(\"/heartbeat/\" + id).catch(() => {{}}), 10000);\n</script>\n",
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
