# Deployment

Three ways to run the server, and what was checked here.

## The image

`Dockerfile` builds one image with two commands: `appproxyd`, which serves
the applications, and `appproxy-operator`, which deploys servers from
AppProxy resources. The engine is a git dependency on a private repository, so a
build needs a token; pass it as a secret, so that it stays out of the image:

`sh
docker build --secret id=github_token,env=GITHUB_TOKEN -t appproxy:0.1.0 .
`

Not checked here: no container runtime runs in the sandbox this was written in.
The file is plain and small, but it has not been built.

## The Helm chart

`deploy/helm/appproxy` deploys one server: a Deployment, a Service, a Secret
that holds the configuration file, and the Role the server needs to start
application pods.

`sh
helm install apps ./deploy/helm/appproxy \
  --set image.repository=ghcr.io/trueopenseat/appproxy \
  --set image.tag=0.1.0 \
  --set 'config.proxy.specs[0].id=demo' \
  --set 'config.proxy.specs[0].container-image=openanalytics/shiny-proxy-demo' \
  --set 'config.proxy.specs[0].container-port=3838'
`

Checked here: `helm lint` passes, `helm template` renders with the default
values and with users, a persistent store, an ingress and more than one replica,
and the configuration file the chart writes is read by `appproxyd check`. The
chart refuses `users` and `oidc` together, which the server refuses as well.
Not checked here: applying the rendered manifests to a cluster.

## The operator

`deploy/crd/appproxy-crd.yaml` defines the AppProxy resource. One resource is
one server: the operator creates its ConfigMap, Deployment and Service, keeps
them what the resource says, and writes back how many replicas are ready. The
configuration of a resource is read by the server's own parser before anything is
created, so a mistake is reported on the resource instead of by a pod that will
not start. The objects carry an owner reference, so the cluster removes them with
the resource.

`sh
kubectl apply -f deploy/crd/appproxy-crd.yaml
kubectl apply -f deploy/operator/operator.yaml
kubectl apply -f deploy/operator/example.yaml
`

Checked here: nine tests run the reconciler against an API server that runs in
the test, which keeps the objects it is given. Not checked here: a real cluster,
and the TLS of one, which is compiled but never exercised.
