# appproxyd

appproxyd reads a static list of app definitions — the proxy.specs section of a
ShinyProxy-style application.yml — reports what a server built on containerproxy
would apply, and serves the applications it lists.

## Inputs

-   A subcommand: check or serve.
-   --config <path>, default application.yml, relative to the working directory.
-   The file: YAML with a proxy section and an optional server section.
    Recognised keys, in kebab-case:
    -   proxy.specs[]: id, display-name, container-image, max-instances,
        heartbeat-timeout, max-lifetime, container-port, container-env,
        container-labels, volumes, network, command, slots, pre-initialise,
        access, access-groups
    -   proxy: heartbeat-rate, heartbeat-timeout, container-wait-time,
        default-max-instances, default-proxy-max-lifetime, title, backend,
        store, store-path, users, oidc
    -   proxy.docker: host, published-host, network
    -   proxy.kubernetes: base-url, namespace, service-domain, token-file,
        ca-file, image-pull-policy, service-account
    -   server: port, bind-address
-   Keys that are not listed are ignored.

## Outputs

check prints to standard output, one line each:

    config: <path as given>
    settings: heartbeat-rate=<ms>ms heartbeat-timeout=<ms>ms cleanup-interval=<ms>ms idle-cleanup=<on|off> container-wait-time=<ms>ms default-max-instances=<n> default-proxy-max-lifetime=<n>min|unlimited
    specs: <n>
    spec <id>: image=<image> max-instances=<n> heartbeat-timeout=<ms>ms max-lifetime=<n>min|unlimited display-name=<name|->[ container-port=<n>][ slots=<n>][ pre-initialise=<n>][ env=<n>][ volumes=<n>][ network=<name>][ command=<words>][ access=<names>][ access-groups=<names>]
    backend: docker|kubernetes
    store: memory|sqlite
    listen: <bind-address>:<port>
    ok

Values are the ones the server would apply: a definition that leaves a limit unset
shows the setting's value. What a definition sets beyond the basics is appended to
its line, so a definition that sets nothing extra prints as it always has. Exit
codes: 0 when the file is usable, 1 when it is not, 2 for a usage error.

serve reads the same file, takes up again what a previous run left behind, and
listens on the address the file names. It answers:

-   GET /health — 200, without a user.
-   GET / — the applications the user may use.
-   GET /app/<spec-id> — starts the user's instance, or goes to the one that is
    already running, and redirects to /app_i/<instance-id>.
-   GET /app_i/<instance-id> — the page that waits for the container and then
    shows the application in a frame.
-   ANY /app_proxy/<instance-id>/<path> — forwarded into the container, HTTP and
    WebSocket alike.
-   GET /heartbeat/<instance-id> — records that the instance is in use.
-   GET /status/<instance-id> — waits until the instance is no longer starting,
    then answers {"status":"up"} or another status.

An instance belongs to the user who started it; another user gets 404. With
neither users nor an OpenID Connect provider configured, every request is the
user anonymous and the server says so when it starts.

## Errors

One line on standard error, error: <what>, nothing on standard output, exit code 1:

-   cannot read <path> — the file is missing or unreadable.
-   invalid configuration: <detail> — the file is not the YAML this reads.
-   duplicate spec id: <id>
-   spec <position> has no id — the position counts from 1.
-   spec <id> has no container-image
-   spec <id>: <what> — one value of a definition is out of range.
-   <what> — one setting of the proxy section is out of range.

## Out of scope

Expressions in configuration values (SpEL in ShinyProxy) are not evaluated. Signing
in with users or with OpenID Connect, the administration pages and the deployment
artefacts are not implemented in this version; a configuration that sets users or
oidc is refused by serve.

## Open questions

-   [ ] Should unknown keys be reported as warnings instead of ignored silently?
-   [ ] Should check offer --json for machine use?
-   [ ] Is serde_yaml the YAML library to keep? It is deprecated upstream.
-   [ ] Should spec ids be restricted to a URL-safe character set?
