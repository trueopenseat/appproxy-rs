# appproxy

Serves containerised data applications to signed-in users, one instance per
user. The chart deploys one server: a Deployment, a Service, a Secret that holds
the configuration file, and the Role the server needs to start application pods.

## Install

`sh
helm install apps ./deploy/helm/appproxy \
  --set image.repository=ghcr.io/trueopenseat/appproxy \
  --set image.tag=0.1.0
`

The image is built from the `Dockerfile` of the repository. It holds two
commands: `appproxyd`, which this chart runs, and `appproxy-operator`.

## Values

| Key | What it does |
| --- | --- |
| `image.repository`, `image.tag`, `image.pullPolicy` | The image. An empty tag means the version of the chart. |
| `replicaCount` | How many servers. Keep it at 1: sessions live in the memory of one server, and the store has no lease. |
| `config` | The configuration file, with the keys `appproxyd` reads. `config.proxy.specs` is the list of applications. |
| `users` | The users who may sign in, when no provider is used. Written into the Secret. |
| `oidc` | The OpenID Connect provider. Written into the Secret. `users` and `oidc` cannot both be set: a server signs in one way or the other, and the chart refuses the combination. |
| `existingSecret` | A Secret of your own with the key `application.yml`. The chart then creates none. |
| `persistence.enabled` | Keeps the state in SQLite on a volume, so a restart takes up the running instances again. |
| `rbac.create` | The Role that lets the server create the pods and services of the applications. Turn it off when the server does not start applications itself. |
| `ingress.*` | An Ingress in front of the service. Set `config.server.secure-cookies` to true when it is reached over HTTPS. |
| `extraVolumes`, `extraVolumeMounts` | For a backend that needs something mounted, such as a Docker socket. |

## What the server starts

With `config.proxy.backend: kubernetes` the server starts one pod and one
service per application instance, in its own namespace. With `slots` greater
than 1 an application serves several users from one pod, and `pre-initialise`
keeps pods started ahead of time.
