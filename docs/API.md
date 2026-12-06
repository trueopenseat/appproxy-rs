# The appproxyd API

Version 1. Every endpoint is under `/api/v1`, answers JSON unless it says
otherwise, and is meant to be called from a browser on the same origin as the
server: a frontend served by appproxyd itself, or any page of the built-in
interface.

The server answers with this document at `GET /api/v1/docs`, and with the list
of its endpoints at `GET /api/v1`.

## Who may call what

| Needs | How the request proves it |
| --- | --- |
| nobody | nothing: a visitor who is not signed in may call it |
| user | the session cookie `appproxy_session`, or a Basic `Authorization` header with the name and the password |
| admin | the same, with a user whose configuration says `admin: true` |

A session cookie is `HttpOnly`, `SameSite=Lax`, and `Secure` when
`server.secure-cookies` is true. Because it is `SameSite=Lax`, a page on
another site cannot make a browser send it with a POST, which is what keeps
the state-changing endpoints from being called by somebody else.

A visitor who is not signed in may also call the endpoints that need a user
for public applications: an application with `public: true` opens without
signing in, and its instances appear in `/api/v1/instances`. A visitor may not
pause, resume or stop anything.

## Signing in

### `GET /api/v1/login` — nobody

How this server signs a user in.

    {"method": "password", "url": "/api/v1/login"}
    {"method": "oidc", "url": "https://login.example.com/authorize?..."}
    {"method": "none"}

`none` means the server has neither users nor a provider: every request is
already the user `anonymous`, and there is nothing to sign in to.

### `POST /api/v1/login` — nobody

Sign in with a name and a password. The body is JSON, or a form
(`name=...&password=...`).

    {"name": "alice", "password": "secret"}

`200` sets the session cookie and answers with the user:

    {"id": "alice", "name": "alice", "groups": ["analysts"], "admin": true}

`401` when the name and the password do not match:

    {"error": "That name and password do not match."}

`409` when the server signs in with a provider: it answers with the address to
send the browser to.

    {"error": "this server signs in with a provider", "url": "https://..."}

### `POST /api/v1/logout` — nobody

Ends the session and clears the cookie.

    {"signed_out": true}

### `GET /api/v1/me` — user

Who is signed in. `401` when nobody is.

    {"id": "alice", "name": "alice", "groups": ["analysts"], "admin": true}

## What a visitor may open

### `GET /api/v1/public` — nobody

The applications and the files that open without signing in. This is what the
sign-in page shows beside the form.

    {
      "title": "Applications",
      "apps": [
        {"id": "status-board", "display_name": "Status board", "url": "/app/status-board"}
      ],
      "files": [
        {"name": "handbook.pdf", "directory": false, "url": "/public/handbook.pdf"},
        {"name": "reports", "directory": true, "url": "/public/reports/"}
      ]
    }

Files are those of `server.public-dir`; they are served at `/public/...`
without signing in, and a directory is listed when it has no `index.html`.

## Applications

### `GET /api/v1/apps` — user

The applications the user may use, with how many instances of each they may
open right now.

    [
      {
        "id": "shiny-demo",
        "display_name": "Shiny demo",
        "mode": "per-user",
        "replicas": 1,
        "load_balancing": "sticky",
        "public": false,
        "slots": 1,
        "instances": 1,
        "url": "/app/shiny-demo"
      },
      {
        "id": "status-board",
        "display_name": "Status board",
        "mode": "pool",
        "replicas": 3,
        "load_balancing": "round-robin",
        "public": true,
        "slots": 1,
        "instances": 3,
        "url": "/app/status-board"
      }
    ]

`mode` is `per-user` (one container per user), `single` (one container for
everybody) or `pool` (several containers for everybody). `load_balancing`
says which container of a pool serves a request: `sticky` (the one that has
been running longest), `round-robin` (the next in turn) or
`least-connections` (the one with the fewest open connections).

### `POST /api/v1/apps/{id}/start` — user

The instance that serves this user for this application: the one that is
already running, or a new one. For a pool, the container is chosen by the
strategy of the definition.

`200` with the instance:

    {
      "id": "p-3",
      "spec_id": "status-board",
      "user_id": "",
      "instance": "single",
      "status": "up",
      "connections": 0,
      "url": "/app_i/p-3",
      "proxy_url": "/app_proxy/p-3/"
    }

`404` when there is no such application, `403` when the user may not use it,
`409` when it cannot be started, with the reason in `error`.

## Instances

### `GET /api/v1/instances` — user

Every instance the user may open: their own, and the containers of the
applications that serve everybody and that they may use. An administrator
sees every instance of the server here as well.

`status` is one of `new`, `up`, `stopping`, `pausing`, `paused`, `resuming`,
`stopped`. `connections` counts the requests being forwarded into the
instance and the WebSocket tunnels that are open.

### `GET /api/v1/instances/{id}` — user

One of them. `404` when there is no such instance, `403` when it is not the
user's to open.

### `POST /api/v1/instances/{id}/pause` — user
### `POST /api/v1/instances/{id}/resume` — user
### `POST /api/v1/instances/{id}/stop` — user

`200` with `{"paused": true}`, `{"resumed": true}` or `{"stopped": true}`.
`409` with the reason when the instance cannot be paused: an instance in a
container that serves several users cannot be, and neither can one of a
runtime without pause. Stopping an instance that serves everybody is for an
administrator.

## Administration

Every one of these needs an administrator; anybody else gets `403`, and a
visitor who is not signed in gets `401`.

| Endpoint | What it answers |
| --- | --- |
| `GET /api/v1/admin/apps` | every application, with the instances and shared containers of each |
| `GET /api/v1/admin/instances` | every instance, as the engine knows it |
| `GET /api/v1/admin/shared` | the containers that serve several users, and their slots |
| `GET /api/v1/admin/events` | the last events of the engine |
| `GET /api/v1/admin/unknown` | the containers a previous run left behind whose definition is gone |
| `POST /api/v1/admin/unknown/{id}/stop` | stop one of them: `404` when there is no such container, `409` when the runtime refuses |
| `POST /api/v1/admin/instances/{id}/stop` | stop any instance |
| `POST /api/v1/admin/instances/{id}/pause`, `.../resume` | pause or start again any instance |

## What a frontend gets from the server

A frontend is a directory of static files. Set `server.frontend` to it:

    server:
      frontend: /srv/hub-ui

appproxyd serves it at `/ui/...` without asking for a user, and `/` goes to
`/ui/`. A path that names no file and has no extension is answered with
`index.html`, so a frontend that routes in the browser works. The built-in
interface stays at `/classic` (the list of applications) and `/admin`.

The pages an application is shown in are the server's own: `/app_i/{id}`
waits for the container and shows it in a frame, and `/app_proxy/{id}/...` is
what is forwarded into it. A frontend may either frame `/app_i/{id}` or
forward `/app_proxy/{id}/...` itself.

## The older endpoints

`/api/apps`, `/api/instances`, `/api/instances/{id}`, `/api/shared`,
`/api/events`, `/api/unknown` and the `stop`, `pause` and `resume` routes
under them are the first version of the API. They still work, they need an
administrator, and they answer with the engine's own objects. New frontends
should use `/api/v1`.

## Errors

Every error is one JSON object with an `error` that says what is wrong:

    {"error": "sign in first"}

| Status | When |
| --- | --- |
| `401` | the endpoint needs a user and nobody is signed in |
| `403` | the user may not do this |
| `404` | no such endpoint, application or instance |
| `409` | the instance cannot be started, paused, resumed or stopped; the reason is in `error` |
