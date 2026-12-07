//! The HTML the server answers with.
//!
//! Every page is one shell: a bar that names the server, the page itself in a
//! container, and a quiet foot. A page carries its own stylesheet, so it needs
//! nothing but the two typefaces, which the server answers from `/fonts`.
//!
//! The stylesheet is one system: one ground, one ink, one accent, one hairline,
//! one radius family, one button pair, one link look. The colours and the
//! typefaces are the ones the design skill dealt for this kind of product.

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

/// A count in words: "1 application", "3 applications".
fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

/// The stylesheet every page carries.
const STYLE: &str = r#"
@font-face {
  font-family: "Familjen Grotesk";
  font-style: normal;
  font-weight: 400 700;
  font-display: swap;
  src: url("/fonts/familjen-grotesk.woff2") format("woff2");
}
@font-face {
  font-family: "IBM Plex Mono";
  font-style: normal;
  font-weight: 400;
  font-display: swap;
  src: url("/fonts/ibm-plex-mono.woff2") format("woff2");
}
:root {
  color-scheme: light;
  /* the palette dealt for a developer tool: cool grey, cobalt */
  --p-bg: #eef0f3;
  --p-surface: #e2e5ea;
  --p-ink: #0b0c0e;
  --p-muted: #5d6470;
  --p-action: #1f2de6;
  --p-action-ink: #ffffff;
  --p-action-hover: #404ce8;
  --p-action-press: #1b26bb;
  --card: #ffffff;
  --c-text: #323335;
  --line: #d9dce1;
  --line-strong: #c3c8cf;
  --font-display: "Familjen Grotesk", system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
  --font-text: "Familjen Grotesk", system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
  --font-mono: "IBM Plex Mono", ui-monospace, "SFMono-Regular", Menlo, Consolas, monospace;
  --display-weight: 400;
  --display-tracking: -0.03em;
  --display-tracking-xl: -0.04em;
  --s-1: 4px; --s-2: 8px; --s-3: 12px; --s-4: 16px; --s-5: 24px;
  --s-6: 32px; --s-7: 48px; --s-8: 64px; --s-9: 96px; --s-10: 128px;
  --container: 1280px;
  --gut: 80px;
  --gutter: 24px;
  --nav: 72px;
  --padt: 64px;
  --padb: 96px;
  --r-lg: 8px; --r-md: 6px; --r-sm: 4px; --r-btn: 4px;
  --btn-h: 44px;
  --t-h1: 36px; --t-h2: 26px; --t-h3: 20px; --t-card: 20px;
  --t-lead: 18px; --t-body: 16px; --t-small: 14px; --t-label: 13px;
  --m-in: 150ms; --m-out: 120ms; --m-press: 90ms;
  --ease: cubic-bezier(.2, .8, .2, 1);
  --m-ease-enter: cubic-bezier(.22, 1, .36, 1);
  --tap: 0px;
}
@media (max-width: 1023px) {
  :root { --gut: 48px; --nav: 64px; --padt: 48px; --padb: 64px; --t-h1: 32px; --t-h2: 24px; }
}
@media (max-width: 639px) {
  :root { --gut: 24px; --gutter: 12px; --nav: 56px; --padt: 32px; --padb: 64px;
          --t-h1: 28px; --t-h2: 22px; --t-card: 18px; --t-lead: 17px; --tap: 18px; }
}

* { box-sizing: border-box; }
[hidden] { display: none !important; }
html { -webkit-text-size-adjust: 100%; scroll-padding-top: calc(var(--nav) + var(--s-4)); }
body {
  margin: 0; min-height: 100vh; min-height: 100svh;
  display: flex; flex-direction: column;
  background: var(--p-bg); color: var(--p-ink);
  font-family: var(--font-text); font-size: var(--t-body); line-height: 1.5;
  -webkit-font-smoothing: antialiased;
}
h1, h2, h3, p, ul, ol, dl, figure, table, form { margin: 0; }
ul, ol { padding: 0; list-style: none; }
iframe { display: block; }
a { color: inherit; }
:focus-visible { outline: 2px solid var(--p-action); outline-offset: 2px; border-radius: 2px; }
::selection { background: rgba(31, 45, 230, .18); }

/* type */
h1, h2 { font-family: var(--font-display); font-weight: var(--display-weight); letter-spacing: var(--display-tracking); }
h1 { font-size: var(--t-h1); line-height: 1.15; }
h2 { font-size: var(--t-h2); line-height: 1.2; }
h3 { font-size: var(--t-h3); font-weight: 500; line-height: 1.3; letter-spacing: -0.01em; }
.lead { font-size: var(--t-lead); line-height: 1.5; max-width: 62ch; }
.meta { font-size: var(--t-small); color: var(--p-muted); }
.label { font-size: var(--t-label); font-weight: 500; color: var(--p-muted); }
.muted { color: var(--p-muted); }
code { font-family: var(--font-mono); font-size: var(--t-small); }
/* identifiers and file names speak in the second face of the pairing */
.label.mono { font-family: var(--font-mono); font-size: var(--t-small); }
.draw.mono { font-family: var(--font-mono); }

/* the container every block stands in */
.wrap { width: min(100% - 2 * var(--gut), var(--container)); margin-inline: auto; }
main { flex: 1 1 auto; min-height: 0; padding-block: var(--padt) var(--padb); }
/* the space under a page belongs to the block that ends it */
body:not(.is-app) main { padding-bottom: 0; }
body:not(.is-app) main > .wrap { padding-bottom: var(--padb); }
/* a short page stands in the middle of the screen, not at its top */
body.is-centred main { display: flex; flex-direction: column; }
body.is-centred main > .wrap { margin-block: auto; }
.page-head { margin-bottom: var(--s-7); }
.page-head .meta { margin-top: var(--s-3); }
.block { margin-top: var(--s-8); }
/* two lists with nothing in them stand side by side */
.pair { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); column-gap: var(--s-7); margin-top: var(--s-8); }
.pair > .block { margin-top: 0; }
@media (max-width: 1023px) { .pair { grid-template-columns: minmax(0, 1fr); row-gap: var(--s-8); } }
.block > h2 { margin-bottom: var(--s-6); }
@media (max-width: 639px) { .page-head { margin-bottom: var(--s-6); } }

/* the bar */
.nav { position: sticky; top: 0; z-index: 10; flex: 0 0 auto; background: var(--p-bg); border-bottom: 1px solid var(--line); }
.nav .wrap { display: flex; align-items: center; gap: var(--s-5); min-height: var(--nav); padding-block: var(--s-2); }
.nav__logo {
  flex: 0 1 auto; min-width: 0; display: inline-flex; align-items: center; min-height: 44px;
  font-family: var(--font-display); font-size: 22px; font-weight: 500; line-height: 1;
  letter-spacing: -0.02em; text-decoration: none; color: var(--p-ink); overflow-wrap: anywhere;
}
.nav__actions { flex: none; margin-left: auto; display: flex; align-items: center; gap: var(--s-4); }
.skip-link {
  position: absolute; left: max(var(--gut), (100% - var(--container)) / 2); top: 50%; z-index: 2;
  width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); transform: translateY(-50%);
  background: var(--p-ink); color: var(--p-bg); border-radius: var(--r-btn);
  font-weight: 500; text-decoration: none;
}
.skip-link:focus {
  width: auto; height: var(--btn-h); padding: 0 var(--s-5); clip-path: none;
  display: inline-flex; align-items: center;
}
@media (max-width: 639px) {
  .nav .wrap { flex-wrap: wrap; row-gap: 0; }
  .nav__logo { font-size: 20px; }
}

/* links: a line that draws from the left and leaves to the right */
.nav__word, .link, .draw {
  position: relative; display: inline-flex; align-items: center;
  padding-top: var(--tap); text-decoration: none;
}
.nav__word {
  padding-bottom: 4px; font-size: 15px; font-weight: 500; color: var(--p-ink);
  background-image: linear-gradient(currentColor, currentColor);
  background-repeat: no-repeat; background-size: 0% 1px; background-position: right 0 bottom 0;
  transition: background-size var(--m-out) var(--ease);
}
.nav__word:hover, .nav__word:focus-visible {
  background-size: 100% 1px; background-position: left 0 bottom 0; transition-duration: var(--m-in);
}
.link {
  padding-bottom: 2px; color: var(--p-action);
  background-image: linear-gradient(currentColor, currentColor), linear-gradient(var(--line-strong), var(--line-strong));
  background-repeat: no-repeat; background-size: 0% 1px, 100% 1px;
  background-position: right 0 bottom 0, left 0 bottom 0;
  transition: background-size var(--m-out) var(--ease), color var(--m-out) var(--ease);
}
.link:hover, .link:focus-visible {
  background-size: 100% 1px, 100% 1px;
  background-position: left 0 bottom 0, left 0 bottom 0; transition-duration: var(--m-in);
}
.draw {
  padding-bottom: 2px; color: inherit;
  background-image: linear-gradient(currentColor, currentColor);
  background-repeat: no-repeat; background-size: 0% 1px; background-position: right 0 bottom 0;
  transition: background-size var(--m-out) var(--ease);
}
.draw:hover, .draw:focus-visible, .card--link:hover .card__title .draw {
  background-size: 100% 1px; background-position: left 0 bottom 0; transition-duration: var(--m-in);
}

/* buttons: one pair, one height */
.btn {
  display: inline-flex; align-items: center; justify-content: center; gap: var(--s-2);
  min-height: var(--btn-h); padding: 0 var(--s-5);
  font-family: var(--font-text); font-size: var(--t-body); font-weight: 500; line-height: 1;
  text-decoration: none; white-space: nowrap; cursor: pointer;
  border: 1px solid transparent; border-radius: var(--r-btn);
  transition: background-color var(--m-out) var(--ease), color var(--m-out) var(--ease),
              border-color var(--m-out) var(--ease), box-shadow var(--m-out) var(--ease),
              transform var(--m-press) var(--ease);
}
.btn--primary { background: var(--p-action); border-color: var(--p-action); color: var(--p-action-ink); }
.btn--secondary { background: transparent; border-color: var(--line-strong); color: var(--p-ink); }
.btn--primary:hover { background: var(--p-action-hover); border-color: var(--p-action-hover); }
.btn--secondary:hover { background: rgba(11, 12, 14, .08); border-color: rgba(11, 12, 14, .32); }
.btn:active { transform: translateY(1px) scale(.985); }
@media (hover: hover) and (pointer: fine) {
  .btn:hover {
    transform: translateY(-1px);
    transition-duration: var(--m-in), var(--m-in), var(--m-in), var(--m-in), var(--m-press);
  }
  .btn:active { transform: translateY(1px) scale(.985); }
}

/* cards */
.grid { display: grid; grid-template-columns: repeat(12, minmax(0, 1fr)); column-gap: var(--gutter); row-gap: var(--s-5); }
.grid--apps { grid-template-columns: repeat(3, minmax(0, 1fr)); }
@media (max-width: 1279px) { .grid--apps { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
@media (max-width: 639px) { .grid--apps { grid-template-columns: minmax(0, 1fr); } }
.card {
  display: flex; flex-direction: column; gap: var(--s-2); min-width: 0;
  background: var(--card); border: 1px solid var(--line); border-radius: var(--r-lg); padding: var(--s-6);
}
@media (max-width: 1023px) { .card { padding: 28px; } }
@media (max-width: 639px) { .card { padding: var(--s-5); } }
.card__title {
  font-family: var(--font-text); font-size: var(--t-card); font-weight: 500;
  line-height: 1.3; letter-spacing: -0.01em;
}
.card__state {
  display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-3);
  margin-top: auto; padding-top: var(--s-4);
}
.card--link {
  transition: transform var(--m-out) var(--ease), border-color var(--m-out) var(--ease),
              box-shadow var(--m-out) var(--ease);
}
@media (hover: hover) and (pointer: fine) {
  .card--link:hover {
    transform: translateY(-2px); border-color: rgba(11, 12, 14, .16);
    box-shadow: 0 1px 2px rgba(11, 12, 14, .06), 0 14px 32px -18px rgba(11, 12, 14, .20);
    transition-duration: 180ms;
  }
}

/* chips: ink tints, never a row of colours */
.chips { display: flex; flex-wrap: wrap; gap: var(--s-2); }
.chip {
  display: inline-flex; align-items: center; gap: 6px; height: 24px; padding: 0 var(--s-2);
  border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--card);
  font-size: var(--t-label); font-weight: 500; color: var(--p-muted);
}
.chip__dot { flex: none; width: 7px; height: 7px; border-radius: 50%; background: var(--p-ink); }
.chip--new .chip__dot { background: transparent; box-shadow: inset 0 0 0 1.5px var(--p-muted); }
.chip--paused .chip__dot { background: transparent; box-shadow: inset 0 0 0 1.5px var(--p-ink); }
.chip--other .chip__dot { background: var(--p-muted); }

/* rows */
.rows { border-top: 1px solid var(--line); }
.rows > li { border-bottom: 1px solid var(--line); }
.row-link {
  display: flex; align-items: center; justify-content: space-between; gap: var(--s-4);
  min-height: 48px; padding-block: var(--s-2); text-decoration: none;
}
.row-link .label { flex: none; }
.rows--mono > li { padding-block: var(--s-3); }
.rows--mono code { display: block; overflow-wrap: anywhere; color: var(--c-text); }

/* tables: a rule closes every row */
.table { width: 100%; border-collapse: collapse; }
.table th {
  padding: 0 var(--s-4) var(--s-2) 0; text-align: left; white-space: nowrap;
  font-size: var(--t-label); font-weight: 500; color: var(--p-muted);
  border-bottom: 1px solid var(--line);
}
.table td { padding: var(--s-3) var(--s-4) var(--s-3) 0; border-bottom: 1px solid var(--line); vertical-align: top; }
.table th:last-child, .table td:last-child { padding-right: 0; }
@media (max-width: 639px) {
  .table, .table tbody, .table tr, .table td { display: block; }
  .table thead {
    position: absolute; width: 1px; height: 1px; overflow: hidden;
    clip-path: inset(50%); white-space: nowrap;
  }
  .table tr { padding-block: var(--s-3); border-bottom: 1px solid var(--line); }
  /* a label column of one width: every value starts on the same line */
  .table td {
    display: grid; grid-template-columns: 96px minmax(0, 1fr); align-items: baseline;
    column-gap: var(--s-3); padding: 3px 0; border: 0; overflow-wrap: anywhere;
  }
  .table td::before {
    content: attr(data-label);
    font-size: var(--t-label); font-weight: 500; color: var(--p-muted);
  }
}

/* forms */
.form { display: grid; gap: var(--s-4); max-width: 420px; }
.form .btn { width: 100%; }
.field { display: grid; gap: var(--s-2); }
.field__label { font-size: var(--t-small); font-weight: 500; }
.field__input {
  height: 48px; padding: 0 var(--s-3);
  font-family: var(--font-text); font-size: var(--t-body); color: var(--p-ink);
  background: var(--card); border: 1px solid var(--line-strong); border-radius: var(--r-sm);
  transition: border-color 140ms var(--ease), box-shadow 140ms var(--ease);
}
.field__input:hover { border-color: rgba(11, 12, 14, .48); }
.field__input:focus {
  outline: 2px solid var(--p-action); outline-offset: 1px;
  border-color: var(--p-action);
  transition-duration: 0s;
}
.form__error {
  padding: var(--s-3); background: var(--card);
  border: 1px solid var(--line); border-left: 2px solid var(--p-ink); border-radius: var(--r-sm);
}

/* the sign-in page: words on the left, what is open on the right */
.split {
  display: grid; grid-template-columns: repeat(12, minmax(0, 1fr));
  column-gap: var(--gutter); row-gap: var(--s-7); align-items: start;
}
.split__main { grid-column: 1 / span 6; min-width: 0; }
.split__side { grid-column: 7 / span 6; min-width: 0; }
.split__main > * + *, .split__side > * + * { margin-top: var(--s-4); }
@media (max-width: 1023px) { .split__main, .split__side { grid-column: 1 / -1; } }
.wordmark {
  font-family: var(--font-display); font-size: clamp(40px, 5vw, 72px);
  font-weight: var(--display-weight); line-height: 1.05; letter-spacing: var(--display-tracking-xl);
}

/* the page around a running application */
body.is-app main { display: flex; flex-direction: column; padding-block: var(--s-5); }
body.is-app main > .wrap { flex: 1 1 auto; display: flex; flex-direction: column; gap: var(--s-4); min-height: 0; }
.appbar {
  display: grid; grid-template-columns: minmax(0, 1fr) auto;
  column-gap: var(--s-5); row-gap: 2px; align-items: center;
}
.appbar__title {
  grid-column: 1; grid-row: 1;
  font-family: var(--font-text); font-size: var(--t-h3); font-weight: 500;
  line-height: 1.3; letter-spacing: -0.01em;
}
.appbar__state { grid-column: 1; grid-row: 2; font-size: var(--t-small); color: var(--p-muted); }
.appbar__actions { grid-column: 2; grid-row: 1 / span 2; justify-self: end; display: flex; gap: var(--s-3); }
@media (max-width: 639px) {
  .appbar { grid-template-columns: minmax(0, 1fr); }
  .appbar__actions { grid-column: 1; grid-row: 3; justify-self: start; margin-top: var(--s-2); }
}
#app {
  flex: 1 1 auto; width: 100%; min-height: 320px;
  border: 1px solid var(--line); border-radius: var(--r-lg); background: #fff;
}
/* the frame takes the focus into its own document, so it never matches :focus:
   the script marks it instead */
#app.is-focused { border-color: var(--p-action); box-shadow: 0 0 0 2px var(--p-action); }

/* the foot */
.foot { flex: none; border-top: 1px solid var(--line); padding-block: var(--s-5); }

/* the one entrance: the words of the first screen arrive, then stand */
@media screen and (prefers-reduced-motion: no-preference) {
  html.m-enter [data-enter] > * { animation: enter-up 520ms var(--m-ease-enter) both; }
  html.m-enter:not(.m-enter-done) [data-enter] > * { opacity: 0; }
  html.m-enter [data-enter] > *:nth-child(2) { animation-delay: 80ms; }
  html.m-enter [data-enter] > *:nth-child(3) { animation-delay: 160ms; }
  html.m-enter [data-enter] > *:nth-child(4) { animation-delay: 240ms; }
}
@keyframes enter-up {
  from { opacity: 0; transform: translateY(12px); }
  to { opacity: 1; transform: none; }
}

/* reduced motion: colours still change, nothing travels */
@media (prefers-reduced-motion: reduce) {
  .btn, .card--link { transition-property: background-color, border-color, color, box-shadow; }
  .btn:hover, .btn:active, .card--link:hover { transform: none; }
  .btn--primary:active { background: var(--p-action-press); border-color: var(--p-action-press); }
  .btn--secondary:active { background: rgba(11, 12, 14, .14); }
  .link, .nav__word, .draw { transition-property: color, background-color; }
  html.m-enter [data-enter] > * { animation: none; opacity: 1; }
}
"#;

/// The bar every page starts with: the name of the server, and what the
/// reader may do from here.
fn nav(site: &str, actions: &[(&str, &str)]) -> String {
    let mut out = String::from(
        "<header class=\"nav\">\n<div class=\"wrap\">\n<a class=\"skip-link\" href=\"#top\">Skip to content</a>\n",
    );
    out.push_str(&format!(
        "<a class=\"nav__logo\" href=\"/\">{}</a>\n",
        escape(site)
    ));
    if !actions.is_empty() {
        out.push_str("<nav class=\"nav__actions\" aria-label=\"Account\">\n");
        for (label, href) in actions {
            out.push_str(&format!(
                "<a class=\"nav__word\" href=\"{}\">{}</a>\n",
                escape(href),
                escape(label)
            ));
        }
        out.push_str("</nav>\n");
    }
    out.push_str("</div>\n</header>\n");
    out
}

/// The foot every page but the one around an application ends with.
fn foot(site: &str) -> String {
    format!(
        "<footer class=\"foot\">\n<div class=\"wrap\">\n<p class=\"label\">{}</p>\n</div>\n</footer>\n",
        escape(site)
    )
}

/// The shell every page is wrapped in. `class` names the kind of page, and
/// is empty for the ordinary ones.
fn page(
    site: &str,
    title: &str,
    description: &str,
    actions: &[(&str, &str)],
    class: &str,
    body: &str,
) -> String {
    let heading = if site.is_empty() {
        escape(title)
    } else {
        format!("{} · {}", escape(title), escape(site))
    };
    let mut out = String::with_capacity(body.len() + STYLE.len() + 2048);
    out.push_str("<!doctype html>\n<html lang=\"en\" data-type=\"software\" data-radius=\"sharp\" data-buttons=\"solid\">\n<head>\n");
    out.push_str("<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\n");
    out.push_str(&format!("<title>{heading}</title>\n"));
    out.push_str(&format!(
        "<meta name=\"description\" content=\"{}\">\n",
        escape(description)
    ));
    out.push_str("<meta name=\"page-type\" content=\"software\">\n");
    out.push_str("<meta name=\"site-kind\" content=\"software\">\n");
    out.push_str("<meta name=\"theme-color\" content=\"#eef0f3\">\n");
    out.push_str("<link rel=\"icon\" href=\"data:,\">\n");
    // The words of the first screen wait for the stylesheet, so that they
    // never flash before their entrance.
    out.push_str("<script>document.documentElement.classList.add('m-enter');setTimeout(()=>document.documentElement.classList.add('m-enter-done'),700)</script>\n");
    out.push_str(&format!("<style>{STYLE}</style>\n"));
    out.push_str("</head>\n");
    if class.is_empty() {
        out.push_str("<body>\n");
    } else {
        out.push_str(&format!("<body class=\"{class}\">\n"));
    }
    out.push_str(&nav(site, actions));
    out.push_str(body);
    if class != "is-app" {
        out.push_str(&foot(site));
    }
    out.push_str("</body>\n</html>\n");
    out
}

/// What an instance is doing, in a word and in the shape of its dot.
fn status_chip(proxy: &Proxy) -> String {
    let (class, word) = match proxy.status {
        ProxyStatus::New => ("new", "Starting"),
        ProxyStatus::Up => ("up", "Running"),
        ProxyStatus::Paused => ("paused", "Paused"),
        ProxyStatus::Stopping => ("other", "Stopping"),
        ProxyStatus::Pausing => ("other", "Pausing"),
        ProxyStatus::Resuming => ("other", "Resuming"),
        ProxyStatus::Stopped => ("other", "Stopped"),
    };
    format!("<span class=\"chip chip--{class}\"><span class=\"chip__dot\"></span>{word}</span>")
}

/// One application of the list: its name opens it, and its state says what
/// is there already.
fn app_card(state: &AppState, spec: &ProxySpec, running: &[Proxy]) -> String {
    let name = spec.display_name.as_deref().unwrap_or(&spec.id);
    let mode = state.mode_name(&spec.id);
    let mut card = format!(
        "<article class=\"card card--link\">\n<h2 class=\"card__title\"><a class=\"draw\" href=\"/app/{}\">{}</a></h2>\n<p class=\"label mono\">{}</p>\n<p class=\"chips\"><span class=\"chip\">{}</span>",
        escape(&spec.id),
        escape(name),
        escape(&spec.id),
        escape(mode),
    );
    if state.is_public(&spec.id) {
        card.push_str("<span class=\"chip\">public</span>");
    }
    card.push_str("</p>\n<div class=\"card__state\">\n");
    match running.iter().find(|proxy| proxy.spec_id == spec.id) {
        Some(proxy) => {
            let id = escape(&proxy.id);
            card.push_str(&status_chip(proxy));
            card.push('\n');
            if proxy.status == ProxyStatus::Paused {
                card.push_str(&format!(
                    "<form class=\"inline\" method=\"post\" action=\"/resume/{id}\"><button class=\"btn btn--secondary\" type=\"submit\">Resume app</button></form>\n"
                ));
            } else {
                card.push_str(&format!(
                    "<a class=\"btn btn--secondary\" href=\"/app_i/{id}\">Open app</a>\n"
                ));
            }
        }
        None => card.push_str("<p class=\"muted\">Not running.</p>\n"),
    }
    card.push_str("</div>\n</article>\n");
    card
}

/// The page that lists the applications the user may use.
pub fn index(state: &AppState, user: &User, specs: &[&ProxySpec], running: &[Proxy]) -> String {
    let site = state.config.title();
    let mut links = Vec::new();
    if user.admin {
        links.push(("Administration", "/admin"));
    }
    if !state.open {
        links.push(("Sign out", "/logout"));
    }
    let mut body = String::from(
        "<main id=\"top\">\n<div class=\"wrap\">\n<div class=\"page-head\">\n<h1>Applications</h1>\n",
    );
    body.push_str(&format!(
        "<p class=\"meta\">Signed in as {} · {}</p>\n</div>\n",
        escape(&user.name),
        count(specs.len(), "application", "applications"),
    ));
    if specs.is_empty() {
        body.push_str("<p class=\"muted\">No applications are available to you.</p>\n");
    } else {
        body.push_str("<div class=\"grid grid--apps\">\n");
        for spec in specs {
            body.push_str(&app_card(state, spec, running));
        }
        body.push_str("</div>\n");
    }
    body.push_str("</div>\n</main>\n");
    page(
        site,
        "Applications",
        "Start an application, or open one that is already running.",
        &links,
        "",
        &body,
    )
}

/// The page that shows one instance: it waits for the container to answer,
/// then loads the application into a frame and keeps it alive. An instance
/// that may be paused has a button for it, and one that is paused has a button
/// to start it again.
pub fn wrapper(site: &str, proxy_id: &str, name: &str, can_pause: bool) -> String {
    let id = escape(proxy_id);
    let pause = if can_pause {
        format!(
            "<form class=\"inline\" id=\"pause\" method=\"post\" action=\"/pause/{id}\" hidden><button class=\"btn btn--secondary\" type=\"submit\">Pause app</button></form>\n"
        )
    } else {
        String::new()
    };
    // The frame takes the focus into its own document, so the element itself
    // never matches :focus; the script marks it from the events the browser sends.
    let body = format!(
        "<main id=\"top\">\n<div class=\"wrap\">\n<div class=\"appbar\">\n<h1 class=\"appbar__title\">{}</h1>\n<p class=\"appbar__state\" id=\"state\" aria-live=\"polite\">Starting…</p>\n<div class=\"appbar__actions\">\n{pause}<form class=\"inline\" id=\"resume\" method=\"post\" action=\"/resume/{id}\" hidden><button class=\"btn btn--secondary\" type=\"submit\">Resume app</button></form>\n</div>\n</div>\n<iframe id=\"app\" title=\"application\" data-src=\"/app_proxy/{id}/\"></iframe>\n<script>\nconst id = \"{id}\";\nconst state = document.getElementById(\"state\");\nconst frame = document.getElementById(\"app\");\nfunction mark() {{ frame.classList.toggle(\"is-focused\", document.activeElement === frame); }}\nwindow.addEventListener(\"blur\", mark);\nwindow.addEventListener(\"focus\", mark);\ndocument.addEventListener(\"focusin\", mark);\ndocument.addEventListener(\"focusout\", mark);\nfunction watch() {{ try {{ const inside = frame.contentWindow; if (inside) {{ inside.addEventListener(\"focus\", mark); inside.addEventListener(\"blur\", mark); }} }} catch (error) {{}} }}\nwatch();\nframe.addEventListener(\"load\", watch);\nconst pauseForm = document.getElementById(\"pause\");\nconst resumeForm = document.getElementById(\"resume\");\nlet loaded = false;\nfunction show(form, visible) {{\n  if (form) {{ form.hidden = !visible; }}\n}}\nasync function poll() {{\n  try {{\n    const answer = await fetch(\"/status/\" + id);\n    const status = await answer.json();\n    if (status.status === \"up\") {{\n      state.textContent = \"Running\";\n      show(pauseForm, true);\n      show(resumeForm, false);\n      if (!loaded) {{ frame.src = frame.dataset.src; loaded = true; }}\n      return;\n    }}\n    if (status.status === \"paused\") {{\n      state.textContent = \"Paused\";\n      show(pauseForm, false);\n      show(resumeForm, true);\n      if (loaded) {{ frame.removeAttribute(\"src\"); loaded = false; }}\n    }}\n    if (status.status === \"gone\") {{\n      state.textContent = \"The application is no longer running.\";\n      return;\n    }}\n  }} catch (error) {{}}\n  setTimeout(poll, 500);\n}}\npoll();\nsetInterval(() => fetch(\"/heartbeat/\" + id).catch(() => {{}}), 10000);\n</script>\n</div>\n</main>\n",
        escape(name)
    );
    page(
        site,
        name,
        "This application runs in a frame on this page.",
        &[],
        "is-app",
        &body,
    )
}

/// The page that asks for a name and a password, and shows what a visitor
/// may open without signing in.
pub fn login(site: &str, message: Option<&str>, next: &str, public: &PublicContent) -> String {
    let mut body = String::from(
        "<main id=\"top\">\n<div class=\"wrap\">\n<div class=\"split\">\n<div class=\"split__main\" data-enter>\n<h1>Sign in</h1>\n<p class=\"lead\">Sign in to open the applications this server runs.</p>\n",
    );
    let refused = message.is_some();
    body.push_str("<form class=\"form\" method=\"post\" action=\"/login\">\n");
    body.push_str(&format!(
        "<input type=\"hidden\" name=\"next\" value=\"{}\">\n",
        escape(next)
    ));
    if let Some(message) = message {
        body.push_str(&format!(
            "<p class=\"form__error\" id=\"signin-error\" role=\"alert\">{}</p>\n",
            escape(message)
        ));
    }
    let described = if refused {
        " aria-invalid=\"true\" aria-describedby=\"signin-error\""
    } else {
        ""
    };
    body.push_str(&format!(
        "<label class=\"field\" for=\"name\"><span class=\"field__label\">Name</span><input class=\"field__input\" id=\"name\" name=\"name\" type=\"text\" autocomplete=\"username\"{described}></label>\n"
    ));
    body.push_str(&format!(
        "<label class=\"field\" for=\"password\"><span class=\"field__label\">Password</span><input class=\"field__input\" id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\"{described}></label>\n"
    ));
    body.push_str(
        "<button class=\"btn btn--primary\" type=\"submit\">Sign in</button>\n</form>\n</div>\n",
    );

    let open = public.apps.is_empty() && public.files.is_empty();
    if open {
        body.push_str(&format!(
            "<div class=\"split__side\">\n<p class=\"wordmark\">{}</p>\n</div>\n",
            escape(site)
        ));
    } else {
        body.push_str(
            "<div class=\"split__side\">\n<h2>Open without signing in</h2>\n<ul class=\"rows\">\n",
        );
        for app in &public.apps {
            body.push_str(&format!(
                "<li><a class=\"row-link\" href=\"/app/{}\"><span class=\"draw\">{}</span><span class=\"label\">application</span></a></li>\n",
                escape(&app.id),
                escape(app.display_name.as_deref().unwrap_or(&app.id))
            ));
        }
        for entry in &public.files {
            body.push_str(&format!(
                "<li><a class=\"row-link\" href=\"{}\"><span class=\"draw mono\">{}{}</span><span class=\"label\">{}</span></a></li>\n",
                escape(&file_url("/public/", entry)),
                escape(&entry.name),
                if entry.directory { "/" } else { "" },
                if entry.directory { "folder" } else { "file" },
            ));
        }
        body.push_str("</ul>\n</div>\n");
    }
    body.push_str("</div>\n</div>\n</main>\n");
    page(
        site,
        "Sign in",
        "Sign in to open the applications this server runs.",
        &[],
        "is-centred",
        &body,
    )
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
pub fn directory(site: &str, path: &Path, prefix: &str, entries: &[Entry]) -> String {
    // The root of what is served is named for what it is, not for the folder
    // it sits in on disk; a directory below it keeps its own name.
    let top = prefix.trim_matches('/').split('/').count() <= 1;
    let name = if top {
        "Public files".to_string()
    } else {
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "/".to_string())
    };
    let folders = entries.iter().filter(|entry| entry.directory).count();
    let files = entries.len() - folders;
    let mut body = format!(
        "<main id=\"top\">\n<div class=\"wrap\">\n<div class=\"page-head\">\n<h1>{}</h1>\n<p class=\"meta\">{}, {}</p>\n</div>\n",
        escape(&name),
        count(files, "file", "files"),
        count(folders, "folder", "folders"),
    );
    if entries.is_empty() {
        body.push_str("<p class=\"muted\">Nothing here.</p>\n");
    } else {
        body.push_str("<ul class=\"rows\">\n");
        for entry in entries {
            body.push_str(&format!(
                "<li><a class=\"row-link\" href=\"{}\"><span class=\"draw mono\">{}{}</span><span class=\"label\">{}</span></a></li>\n",
                escape(&file_url(prefix, entry)),
                escape(&entry.name),
                if entry.directory { "/" } else { "" },
                if entry.directory { "folder" } else { "file" },
            ));
        }
        body.push_str("</ul>\n");
    }
    body.push_str("</div>\n</main>\n");
    page(
        site,
        &name,
        "The files of this directory.",
        &[("Sign in", "/login")],
        "",
        &body,
    )
}

/// One cell of a table, with the name of its column for a narrow screen.
fn cell(label: &str, content: &str) -> String {
    if label.is_empty() {
        format!("<td>{content}</td>")
    } else {
        format!("<td data-label=\"{}\">{}</td>", escape(label), content)
    }
}

/// The page an administrator sees: every application, every instance, the
/// containers that serve several users, and what just happened.
pub fn admin(
    site: &str,
    user: &User,
    specs: &[ProxySpec],
    instances: &[Proxy],
    shared: &[SharedContainer],
    unknown: &[String],
    events: &[Event],
) -> String {
    let mut body = format!(
        "<main id=\"top\">\n<div class=\"wrap\">\n<div class=\"page-head\">\n<h1>Administration</h1>\n<p class=\"meta\">Signed in as {} · {}, {}</p>\n</div>\n",
        escape(&user.name),
        count(specs.len(), "application", "applications"),
        count(instances.len(), "instance", "instances"),
    );

    body.push_str("<div class=\"block\">\n<h2>Applications</h2>\n<table class=\"table\">\n<thead>\n<tr><th scope=\"col\">Id</th><th scope=\"col\">Name</th><th scope=\"col\">Image</th><th scope=\"col\">Slots</th><th scope=\"col\">Instances</th></tr>\n</thead>\n<tbody>\n");
    for spec in specs {
        let running = instances
            .iter()
            .filter(|proxy| proxy.spec_id == spec.id)
            .count();
        body.push_str(&format!(
            "<tr>{}{}{}{}{}</tr>\n",
            cell("Id", &escape(&spec.id)),
            cell("Name", &escape(spec.display_name.as_deref().unwrap_or("-"))),
            cell("Image", &escape(&spec.container_image)),
            cell("Slots", &spec.slots.unwrap_or(1).to_string()),
            cell("Instances", &running.to_string()),
        ));
    }
    body.push_str("</tbody>\n</table>\n</div>\n");

    body.push_str("<div class=\"block\">\n<h2>Instances</h2>\n");
    if instances.is_empty() {
        body.push_str("<p class=\"muted\">None are running.</p>\n");
    } else {
        body.push_str("<table class=\"table\">\n<thead>\n<tr><th scope=\"col\">Id</th><th scope=\"col\">Application</th><th scope=\"col\">User</th><th scope=\"col\">Name</th><th scope=\"col\">Status</th><th scope=\"col\">Shared</th><th scope=\"col\"><span class=\"label\">Action</span></th></tr>\n</thead>\n<tbody>\n");
        for proxy in instances {
            let id = escape(&proxy.id);
            let stop = format!(
                "<form class=\"inline\" method=\"post\" action=\"/admin/instances/{id}/stop\"><button class=\"btn btn--secondary\" type=\"submit\">Stop instance</button></form>"
            );
            body.push_str(&format!(
                "<tr>{}{}{}{}{}{}{}</tr>\n",
                cell(
                    "Id",
                    &format!("<a class=\"link\" href=\"/app_i/{id}\">{id}</a>")
                ),
                cell("Application", &escape(&proxy.spec_id)),
                cell(
                    "User",
                    &if proxy.user_id.is_empty() {
                        "everybody".to_string()
                    } else {
                        escape(&proxy.user_id)
                    },
                ),
                cell("Name", &escape(&proxy.instance)),
                cell("Status", &status_chip(proxy)),
                cell("Shared", &escape(&admin::describe(proxy, shared))),
                cell("", &stop),
            ));
        }
        body.push_str("</tbody>\n</table>\n");
    }
    body.push_str("</div>\n");

    let pair_start = body.len();
    body.push_str("<div class=\"block\">\n<h2>Shared containers</h2>\n");
    if shared.is_empty() {
        body.push_str("<p class=\"muted\">None exist.</p>\n");
    } else {
        body.push_str("<table class=\"table\">\n<thead>\n<tr><th scope=\"col\">Id</th><th scope=\"col\">Application</th><th scope=\"col\">Status</th><th scope=\"col\">Slots in use</th><th scope=\"col\">Slots free</th></tr>\n</thead>\n<tbody>\n");
        for container in shared {
            body.push_str(&format!(
                "<tr>{}{}{}{}{}</tr>\n",
                cell("Id", &escape(&container.id)),
                cell("Application", &escape(&container.spec_id)),
                cell(
                    "Status",
                    &escape(&format!("{:?}", container.status).to_lowercase()),
                ),
                cell(
                    "Slots in use",
                    &container.claimed_slots().count().to_string()
                ),
                cell("Slots free", &container.free_slots().count().to_string()),
            ));
        }
        body.push_str("</tbody>\n</table>\n");
    }
    body.push_str("</div>\n");

    body.push_str("<div class=\"block\">\n<h2>Containers of removed definitions</h2>\n");
    if unknown.is_empty() {
        body.push_str("<p class=\"muted\">None exist.</p>\n");
    } else {
        body.push_str(
            "<p class=\"muted\">A previous run started these, and the configuration no longer defines their application. They still run, and nothing else touches them.</p>\n<table class=\"table\">\n<thead>\n<tr><th scope=\"col\">Id</th><th scope=\"col\"><span class=\"label\">Action</span></th></tr>\n</thead>\n<tbody>\n",
        );
        for id in unknown {
            let id = escape(id);
            let stop = format!(
                "<form class=\"inline\" method=\"post\" action=\"/admin/unknown/{id}/stop\"><button class=\"btn btn--secondary\" type=\"submit\">Stop container</button></form>"
            );
            body.push_str(&format!(
                "<tr>{}{}</tr>\n",
                cell("Id", &id),
                cell("", &stop)
            ));
        }
        body.push_str("</tbody>\n</table>\n");
    }
    body.push_str("</div>\n");

    // Two lists that hold nothing stand side by side: nothing else is on
    // their line, and stacked they leave a hole in the page.
    if shared.is_empty() && unknown.is_empty() {
        body.insert_str(body.len(), "</div>\n");
        body.insert_str(pair_start, "<div class=\"pair\">\n");
    }

    body.push_str("<div class=\"block\">\n<h2>Recent events</h2>\n");
    if events.is_empty() {
        body.push_str("<p class=\"muted\">Nothing has happened yet.</p>\n");
    } else {
        body.push_str("<ul class=\"rows rows--mono\">\n");
        for event in events.iter().rev().take(50) {
            let text = serde_json::to_string(event).unwrap_or_else(|_| format!("{event:?}"));
            body.push_str(&format!("<li><code>{}</code></li>\n", escape(&text)));
        }
        body.push_str("</ul>\n");
    }
    body.push_str("</div>\n</div>\n</main>\n");
    page(
        site,
        "Administration",
        "Every application, instance and container on this server.",
        &[("Sign out", "/logout")],
        "",
        &body,
    )
}

/// The page shown when something is wrong.
pub fn error(site: &str, title: &str, message: &str) -> String {
    let body = format!(
        "<main id=\"top\">\n<div class=\"wrap\">\n<div class=\"page-head\">\n<h1>{}</h1>\n</div>\n<p class=\"lead\">{}</p>\n<p><a class=\"link\" href=\"/\">Back to the applications</a></p>\n</div>\n</main>\n",
        escape(title),
        escape(message)
    );
    page(site, title, message, &[], "is-centred", &body)
}
