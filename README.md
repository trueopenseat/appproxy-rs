# appproxy-rs

Serves containerised data applications to signed-in users, one instance per user,
from a static list of app definitions. It builds on
[containerproxy-rs](https://github.com/trueopenseat/containerproxy-rs), which
starts the containers and proxies traffic into them.

## Status

`appproxyd check` reads a ShinyProxy-style `application.yml` (`proxy.specs`)
and reports what a server would apply: the heartbeat rule, the limits, the
backend, the store, the address, and one line per app. With `--json` it prints
the same report as one JSON object. Keys this version does not read are ignored,
and each is reported as `warning: unknown key <path>` on standard error.

`appproxyd serve` starts the server: it takes up again what a previous run left
behind, lists the applications a user may use, starts one instance per user on
request, and proxies HTTP and WebSocket traffic into it. With neither `users` nor
`oidc` configured every request is the user `anonymous`, and the server says so
when it starts.

Signing in works two ways. `proxy.users` holds names with a password or the
SHA-256 of one, and a form at `/login` checks them. `proxy.oidc` names an OpenID
Connect provider, and the server runs the authorization code flow with PKCE,
accepting only an `id_token` that is signed by the provider's keys, for this
client, and not expired. Either way a session is a cookie, `/logout` ends it,
and the `access` and `access-groups` of an app decide who may use it.

An administrator gets `/admin` and a JSON API under `/api/v1`: every application,
every instance, the containers that serve several users, the last events, and
stopping an instance. `/metrics` serves the engine's Prometheus text, to an
administrator or, with `server.metrics-public`, to anybody.
`crates/appproxy/docs/API.md`
describes the API, and the server answers with it at `/api/v1/docs`.

A frontend of your own can be the front page: `server.frontend` names a
directory of static files, which is served at `/ui` without a user, and `/`
goes there. It signs in through `POST /api/v1/login`, lists what a user may use
with `GET /api/v1/apps`, and starts an application with
`POST /api/v1/apps/{id}/start`; the built-in pages stay at `/classic` and
`/admin`.

An app definition may serve several users from one container (`slots`), keep
containers started ahead of time (`pre-initialise`), and an instance of its own
may be paused and started again from its page.

A definition may also serve everybody from containers that are started with
the server and never released: `mode: single` starts one, and `mode: pool`
with `replicas: n` starts several, one of which serves each request —
`load-balancing` says which: `sticky`, `round-robin` (the default) or
`least-connections`, which counts the requests being forwarded and the
WebSocket tunnels that are open.

Content can be public. A definition with `public: true` opens without signing
in, and the files of `server.public-dir` are served at `/public` without
signing in; the sign-in page lists both. Only a definition whose containers
serve everybody may be public, so a visitor can never start a container.

The app is developed spec first with
[rust-anything](https://github.com/erkamyaman/rust-anything): `spec/SPEC.md`
says what it does and what it does not, `spec/cases/` holds one case per
behaviour, and `rust-anything spec check` builds the app and runs every case.
A new case is approved by the owner of the spec with `rust-anything spec
approve`; `spec check` answers "done" when every case is approved.

## Deployment

`Dockerfile` builds one image with `appproxyd` and `appproxy-operator`.
`deploy/helm/appproxy` is the Helm chart of the server, and
`deploy/crd` and `deploy/operator` are the CRD and the manifests of the operator,
which turns AppProxy resources into running servers. See `deploy/README.md` for
what was and was not checked.

## Layout

```text
crates/appproxy-operator
  src/main.rs      the command line
  src/api.rs       the AppProxy resource, and the objects it stands for
  src/client.rs    the small Kubernetes client
  src/reconcile.rs one pass over the resources of a namespace

crates/appproxy
  src/main.rs      the command line
  src/config.rs    the configuration file, and what it makes of it
  src/state.rs     the backend, the store, the engine and the way users are known
  src/server.rs    the routes: the pages, the proxy, the heartbeat, the status
  src/pages.rs     the HTML
  src/auth.rs      who is making a request, and what they may use
  src/session.rs   the sessions, and the cookie they live in
  src/login.rs     the sign-in form and the routes of a sign-in
  src/oidc.rs      signing in through an OpenID Connect provider
  src/http.rs      the small HTTP client the provider is called with
  src/admin.rs      the administration page, the first JSON API and the metrics
  src/api.rs        the JSON API under /api/v1
  src/files.rs      the files of a directory: the public files and a frontend
  spec/            SPEC.md, RULES.md and the cases
```

## Build and test

```sh
cargo test --workspace
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo fmt --all --check
rust-anything spec check crates/appproxy    # builds, runs every case, lints
```

The engine is a git dependency on a public repository, so a build needs
`CARGO_NET_GIT_FETCH_WITH_CLI=true` and no token. Once `containerproxy` is on
crates.io this becomes a version dependency.

## Hardening

Three behaviours came out of open ShinyProxy issues:

-   A container whose definition was removed from the file is left alone and
    reported; an administrator stops it from `/admin` or `/api/unknown`, and it is
    gone for good.
-   An instance whose container died is released and counted as `crashed` in
    `/metrics`. A runtime that cannot be reached is not a crash: nothing is
    released.
-   `server.frame-ancestors` sends a `Content-Security-Policy` header that says who
    may put the pages of this server in a frame, and every container is started
    with `SHINYPROXY_AUTH_STATUS`, which tells an application whether this server
    asks its users who they are.

## Relationship to ShinyProxy

This project aims to read the `proxy.specs` configuration of
[ShinyProxy](https://github.com/openanalytics/shinyproxy), which is Copyright
OpenAnalytics and licensed under the Apache License, Version 2.0. No code of
that project is included.

"ShinyProxy" is a product name of OpenAnalytics and "Shiny" is a trademark of
Posit Software, PBC. This project is not affiliated with, endorsed by, or a
product of either.

## Licence

Apache-2.0. See `LICENSE` and `NOTICE`.

## Publishing

Both crates are prepared for crates.io and nothing is published yet. The engine
dependency carries a version next to its git source, so the build keeps working
from git; once the engine crates are on crates.io, publish appproxy and then
appproxy-operator.
