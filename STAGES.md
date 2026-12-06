# Stages

The server grows in stages, on top of the engine's.

| Stage | Adds | Verified by |
| --- | --- | --- |
| A1 | Configuration: the `proxy` section of a ShinyProxy-style `application.yml`, and `appproxyd check` | the cases in `crates/appproxy/spec/cases` |
| A2 | Serving: `/app`, `/app_i`, `/app_proxy`, `/heartbeat`, the status long poll, the wrapper page | tests with the engine's in-process backend |
| A3 | Sign-in: users from the configuration, then OpenID Connect; sessions; per-app access rules | 10 tests for the form and the session, 4 against a test provider |
| A4 | Administration: the API and pages to list apps and instances, stop instances, read events | 7 tests of the page, the API, the events and the metrics |
| A5 | Sharing: slots, pre-initialisation, pause and resume | 5 tests with the in-process backend |
| A6 | Deployment: container image, Helm chart, the Kubernetes operator | `helm lint` and `helm template`, the chart's configuration read by `appproxyd check`, 9 operator tests against a fake API server; no cluster and no image build here |

## Status

| Stage | State |
| --- | --- |
| A1 | Done: twelve cases pass, none approved |
| A2 | Done: the routes, the wrapper page, the status long poll; 10 tests against the in-process backend |
| A3 | Done: password sign-in with sessions, OpenID Connect with PKCE and a checked id_token, `/login`, `/logout` |
| A4 | Done: `/admin`, `/api/apps`, `/api/instances`, `/api/shared`, `/api/events`, `/metrics` |
| A5 | Done: slots handed out and given back, containers started ahead and kept warm, `/pause` and `/resume` |
| A6 | Done: `Dockerfile`, the chart in `deploy/helm/appproxy`, the CRD and the operator in `crates/appproxy-operator` and `deploy` |
