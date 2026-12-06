# appproxyd

appproxyd reads a static list of app definitions — the proxy.specs section of a
ShinyProxy-style application.yml — reports what a server built on containerproxy
would apply, and serves the applications it lists.

## Inputs

-   A subcommand: check or serve. check also takes --json, which changes
    what it prints.
-   --config <path>, default application.yml, relative to the working directory.
-   The file: YAML with a proxy section and an optional server section.
    Recognised keys, in kebab-case:
    -   proxy.specs[]: id, display-name, container-image, max-instances,
        heartbeat-timeout, max-lifetime, container-port, container-env,
        container-labels, volumes, network, command, slots, pre-initialise,
        access, access-groups, mode, replicas, load-balancing, public
    -   proxy: heartbeat-rate, heartbeat-timeout, container-wait-time,
        default-max-instances, default-proxy-max-lifetime, title, backend,
        store, store-path, users, oidc, session-timeout
    -   proxy.users[]: name, password, password-sha256, groups, admin
    -   proxy.oidc: issuer, client-id, client-secret, redirect-uri,
        username-claim, groups-claim, admin-claim, admin-value
    -   proxy.docker: host, published-host, network
    -   proxy.kubernetes: base-url, namespace, service-domain, token-file,
        ca-file, image-pull-policy, service-account
    -   server: port, bind-address, secure-cookies, metrics-public,
        frame-ancestors, public-dir, frontend
-   An id may only hold letters, digits, dots, dashes and underscores.
-   server.frame-ancestors is the value of a Content-Security-Policy
    frame-ancestors directive, sent with every answer of this server except
    what it forwards into an application. It may not hold a semicolon or a
    line break. Without it no header is sent, and any page may frame this
    server.
-   Keys that are not listed are ignored, so a file written for a fuller
    server still loads. Each of them is reported on standard error, by check
    and by serve alike, as `warning: unknown key <path>`, where the path is
    for example `proxy.specs[0].containerimage`. A file that is refused has
    no warnings: there is nothing to warn about in a file that is not used.

## Outputs

check prints to standard output, one line each:

    config: <path as given>
    settings: heartbeat-rate=<ms>ms heartbeat-timeout=<ms>ms cleanup-interval=<ms>ms idle-cleanup=<on|off> container-wait-time=<ms>ms default-max-instances=<n> default-proxy-max-lifetime=<n>min|unlimited
    specs: <n>
    spec <id>: image=<image> max-instances=<n> heartbeat-timeout=<ms>ms max-lifetime=<n>min|unlimited display-name=<name|->[ container-port=<n>][ slots=<n>][ pre-initialise=<n>][ env=<n>][ volumes=<n>][ network=<name>][ command=<words>][ access=<names>][ access-groups=<names>][ mode=single|pool][ replicas=<n>][ load-balancing=<sticky|round-robin|least-connections>][ public]
    backend: docker|kubernetes
    store: memory|sqlite
    listen: <bind-address>:<port>
    ok

Values are the ones the server would apply: a definition that leaves a limit unset
shows the setting's value. What a definition sets beyond the basics is appended to
its line, so a definition that sets nothing extra prints as it always has. Exit
codes: 0 when the file is usable, 1 when it is not, 2 for a usage error.

With --json, check prints the same report as one JSON object instead of lines
of text, and exits as it does without it. The object holds `config`,
`settings` (heartbeat_rate, heartbeat_timeout, cleanup_interval, idle_cleanup,
container_wait_time, default_max_instances, default_proxy_max_lifetime),
`specs` (one object per definition: id, image, max_instances,
heartbeat_timeout, max_lifetime, display_name, container_port, slots,
pre_initialise, env, volumes, network, command, access, access_groups,
mode, which is `single` for a definition that serves everybody from one
container and `pool` for one that serves everybody from several, and left
out for one container per user; replicas and load_balancing, which are left
out unless the definition is a pool; and public, which is left out unless the
definition is public),
`backend`, `store` and `listen`. Names are the kebab-case keys of the file
written with underscores; durations are milliseconds, and max_lifetime is
minutes, or null when it is unlimited. Warnings stay on standard error.

serve reads the same file, takes up again what a previous run left behind, and
listens on the address the file names. It answers:

-   GET /health — 200, without a user.
-   GET / — the applications the user may use; the frontend, when one is
    configured.
-   GET /classic — the applications the user may use, when a frontend is the
    front page.
-   GET /public/<path> — the files of server.public-dir, without a user. A
    directory that has no index.html is listed. Nothing outside the directory
    is served.
-   GET /ui/<path> — the frontend of server.frontend, without a user; / goes
    to /ui/ when it is set. A path that names no file and has no extension is
    answered with index.html, so that a frontend may route in the browser.
-   GET /api/v1, /api/v1/docs, /api/v1/health, /api/v1/public, /api/v1/login,
    /api/v1/me, /api/v1/apps, /api/v1/instances and the routes under them —
    the JSON API, described in docs/API.md, which the server also answers at
    /api/v1/docs. POST /api/v1/login and POST /api/v1/logout sign a user in
    and out.
-   GET /app/<spec-id> — starts the user's instance, or goes to the one that is
    already running, and redirects to /app_i/<instance-id>.
-   GET /app_i/<instance-id> — the page that waits for the container and then
    shows the application in a frame.
-   ANY /app_proxy/<instance-id>/<path> — forwarded into the container, HTTP and
    WebSocket alike.
-   GET /heartbeat/<instance-id> — records that the instance is in use.
-   GET /status/<instance-id> — waits until the instance is no longer starting,
    then answers {"status":"up"} or another status.
-   GET /login — the page that asks for a name and a password, or a redirect to
    the OpenID Connect provider when the server uses one.
-   POST /login — checks name and password; on success sets the session cookie
    and redirects to the page that was asked for.
-   GET /login/oidc — starts signing in with the provider.
-   GET /login/oidc/callback — what the provider sends the browser back to: the
    code is exchanged, the id_token is checked, and the session starts.
-   GET /logout — ends the session and clears the cookie.
-   POST /pause/<instance-id> and POST /resume/<instance-id> — pause an
    instance and start it again; its owner or an administrator. An instance in
    a container that serves several users cannot be paused, and neither can one
    of a runtime without pause: 409, with the reason.
-   GET /admin — the applications, the instances, the shared containers and the
    last events; an administrator only.
-   POST /admin/instances/<instance-id>/stop — the stop button of that page.
-   GET /api/apps, /api/instances, /api/instances/<instance-id>, /api/shared,
    /api/events — the same in JSON; an administrator only.
-   DELETE /api/instances/<instance-id> and POST
    /api/instances/<instance-id>/stop — stop an instance; an administrator only.
-   GET /api/unknown — the containers a previous run left behind whose
    definition is not in the file any more; an administrator only.
-   DELETE /api/unknown/<id> and POST /api/unknown/<id>/stop — stop one of
    them; an administrator only. 404 when there is no such container, 409 when
    the runtime refuses.
-   POST /admin/unknown/<id>/stop — the stop button of the administration page.
-   GET /metrics — the Prometheus text of the engine's gauges and counters; an
    administrator only, unless server.metrics-public is true. The counters
    include what crashed: an instance whose container is gone although nobody
    stopped it is released and counted as crashed, and a container that serves
    several users as shared-crashed. A runtime that cannot be reached is not a
    crash, and nothing is released.

An instance belongs to the user who started it; another user gets 404. The
containers of a definition with mode single or pool belong to nobody, and are
open to everybody who may use the application, and to a visitor who is not
signed in when the definition is public. With
neither users nor an OpenID Connect provider configured, every request is the
user anonymous and the server says so when it starts.

Every container is started with SHINYPROXY_AUTH_STATUS, which is enabled when
the file lists users or a provider and disabled when it does not. A definition
that sets that variable in container-env keeps its own value.

A container whose definition is not in the file any more is left alone when the
server recovers, and reported: the engine no longer knows what it is. It keeps
running until an administrator stops it from /admin or /api/unknown, and serve
says how many there are when it starts.

When users or a provider are configured, a request without a session is sent to
/login with the page it asked for; the routes an application calls (app_proxy,
heartbeat, status), the API and /metrics are refused with 401 instead.

A definition with slots greater than 1 serves several users from one
container: a user who asks for the app is given a free slot, each slot answers
on its own port, and the container stays while anybody holds a slot or while
pre-initialise wants it kept warm. A definition with pre-initialise starts that
many containers when the server starts. Giving a slot back frees it for the next
user; when the last slot of a container that is not kept warm is given back, the
container is stopped.

A definition with mode single serves everybody from one container: the container
is started when the server starts, every user who may use the application is
sent to it, a second container is never started, and it is never released for
being idle or for living too long. When its container is gone it is started
again; when an administrator stops it, the next user who asks for the
application starts it again. Pausing it pauses it for everybody. Such a
definition may not set slots, pre-initialise, max-instances, heartbeat-timeout
or max-lifetime; a file that does is refused.

A definition with mode pool serves everybody from several containers: the
containers are started when the server starts, and never released for being
idle or for living too long. A request for the application is served by one
of them, chosen the way load-balancing says: sticky hands out the container
that has been running longest, round-robin the next one in turn, and
least-connections the one with the fewest open connections, which are the
requests being forwarded into it and the WebSocket tunnels that are open. The
choice is made once per request for the application, so that a user stays with
the container they were given. A pool needs replicas of at least 2, and takes
nothing that counts containers, as mode single does. replicas and
load-balancing need mode pool; a file that sets either without it is refused.

A definition with public: true opens without signing in: /app/<spec-id>,
/app_i/<instance-id>, /app_proxy/<instance-id>/<path>, /heartbeat/<instance-id>
and /status/<instance-id> answer a visitor who has no session, and so do the
API routes for that application. A visitor may not pause or stop what serves
everybody. Only a definition whose containers serve everybody may be public,
so that a visitor can never start a container, and it may not set access or
access-groups. The sign-in page lists the public applications and the files of
server.public-dir beside the form.

server.frontend names a directory of static files that is served at /ui
without a user; / goes to /ui/, and the built-in list of applications stays at
/classic. server.public-dir names a directory of files that is served at
/public without a user. serve refuses to start when a directory that is named
is not there.

An administrator is a user whose configuration says admin: true, or whose
id_token carries the claim the configuration names. Anybody else gets 403 from
the administration page, the API and /metrics. A session is a cookie that
lasts session-timeout minutes without being used. A client that cannot hold a
cookie may send the name and the password in a Basic Authorization header.

With a provider, the server uses the authorization code flow with PKCE: it
reads the provider's discovery document, sends the browser to the authorization
endpoint with a state, a nonce and a code challenge, exchanges the code at the
token endpoint with the client credentials, and accepts an id_token only when
its signature is one of the provider's RSA keys, its issuer and audience are
the ones configured, it has not expired, and its nonce is the one this sign-in
sent. The user name, the groups and the administrator flag come from the claims
the configuration names.

## Errors

One line on standard error, error: <what>, nothing on standard output, exit code 1:

-   cannot read <path> — the file is missing or unreadable.
-   invalid configuration: <detail> — the file is not the YAML this reads.
-   duplicate spec id: <id>
-   spec <position> has no id — the position counts from 1.
-   spec <id> has no container-image
-   spec <id>: <what> — one value of a definition is out of range, for
    example an id that holds a character outside letters, digits, dots,
    dashes and underscores.
-   <what> — one setting of the proxy or server section is out of range.
-   user <name>: <what> — a user of the file cannot sign in.

## Out of scope

Expressions in configuration values (SpEL in ShinyProxy) are not evaluated. The
stop button of the administration page is a plain form: it relies on the session
cookie being SameSite=Lax, and has no token of its own. Sessions are kept in the
memory of one server: a restart signs everybody out, and several servers behind
one address do not share sessions. The deployment artefacts live outside this
specification, in `deploy/README.md`.

## Open questions

None. The YAML library is serde_yaml_ng, the maintained fork of the
deprecated serde_yaml, with the same API.
