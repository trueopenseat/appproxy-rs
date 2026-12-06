# appproxyd

`appproxyd` reads a static list of app definitions — the `proxy.specs` section of a
ShinyProxy-style `application.yml` — and reports what a server built on
`containerproxy` would apply. An operator runs it to see whether a configuration file
is usable before starting anything.

## Inputs

-   A subcommand: `check` or `serve`.
-   `--config <path>`, default `application.yml`, relative to the working directory.
-   The file: YAML with a `proxy` section. Recognised keys, in kebab-case:
    -   `proxy.specs[]`: `id`, `display-name`, `container-image`, `max-instances`,
        `heartbeat-timeout`, `max-lifetime`
    -   `proxy`: `heartbeat-rate`, `heartbeat-timeout`, `container-wait-time`,
        `default-max-instances`, `default-proxy-max-lifetime`
-   Keys that are not listed are ignored.

## Outputs

`check` prints to standard output, one line each:

```text
config: <path as given>
settings: heartbeat-rate=<ms>ms heartbeat-timeout=<ms>ms cleanup-interval=<ms>ms idle-cleanup=<on|off> container-wait-time=<ms>ms default-max-instances=<n> default-proxy-max-lifetime=<n>min|unlimited
specs: <n>
spec <id>: image=<image> max-instances=<n> heartbeat-timeout=<ms>ms max-lifetime=<n>min|unlimited display-name=<name|->
ok
```

Values are the ones the server would apply: a definition that leaves a limit unset
shows the setting's value. Exit codes: 0 when the file is usable, 1 when it is not,
2 for a usage error, 3 for `serve`.

## Errors

One line on standard error, `error: <what>`, nothing on standard output, exit code 1:

-   `cannot read <path>` — the file is missing or unreadable.
-   `invalid configuration: <detail>` — the file is not the YAML this reads.
-   `duplicate spec id: <id>`
-   `spec <position> has no id` — the position counts from 1.
-   `spec <id> has no container-image`
-   `spec <id>: <what>` — one value of a definition is out of range.
-   `<what>` — one setting of the `proxy` section is out of range.

`serve` prints `error: serve is not implemented in this version` and exits 3.

## Out of scope

Starting containers, proxying traffic, authentication, the web interface, and every key
of `application.yml` that is not listed under Inputs. Expressions in configuration
values (SpEL in ShinyProxy) are not evaluated.

## Open questions

-   [ ] Should unknown keys be reported as warnings instead of ignored silently?
-   [ ] Should `check` offer `--json` for machine use?
-   [ ] Is `serde_yaml` the YAML library to keep? It is deprecated upstream.
-   [ ] Should spec ids be restricted to a URL-safe character set?
-   [ ] Should `serve` exist as a stub in this version, or wait until it does something?
