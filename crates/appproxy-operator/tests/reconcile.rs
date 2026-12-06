//! The operator against an API server that runs in this test: it keeps the
//! objects it is given and answers the requests the operator makes.

use appproxy_operator::{KubeClient, reconcile_all};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;

const CONFIG: &str = "proxy:\n  backend: kubernetes\n  specs:\n    - id: demo\n      container-image: image\n      container-port: 3838\n";

#[derive(Default)]
struct Cluster {
    /// The objects, by plural and name.
    objects: HashMap<String, Value>,
    /// Every request, as method and path.
    requests: Vec<(String, String)>,
    /// What a Deployment reports about itself.
    ready_replicas: i64,
}

impl Cluster {
    fn object(&self, plural: &str, name: &str) -> Option<&Value> {
        self.objects.get(&format!("{plural}/{name}"))
    }

    fn writes(&self) -> Vec<(String, String)> {
        self.requests
            .iter()
            .filter(|(method, _)| method != "GET")
            .cloned()
            .collect()
    }
}

fn answer(status: StatusCode, body: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(http::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .expect("a response")
}

/// The plural, the name and the subresource of a path, when it is one the
/// operator uses.
fn route(segments: &[&str]) -> Option<(String, Option<String>, Option<String>)> {
    let (plural, name, rest) = match segments {
        ["api", "v1", "namespaces", _, plural] => (*plural, None, None),
        ["api", "v1", "namespaces", _, plural, name] => (*plural, Some(*name), None),
        ["apis", "apps", "v1", "namespaces", _, plural] => (*plural, None, None),
        ["apis", "apps", "v1", "namespaces", _, plural, name] => (*plural, Some(*name), None),
        ["apis", group, version, "namespaces", _, plural]
            if *group == "appproxy.trueopenseat.io" && *version == "v1alpha1" =>
        {
            (*plural, None, None)
        }
        ["apis", group, version, "namespaces", _, plural, name]
            if *group == "appproxy.trueopenseat.io" && *version == "v1alpha1" =>
        {
            (*plural, Some(*name), None)
        }
        [
            "apis",
            group,
            version,
            "namespaces",
            _,
            plural,
            name,
            "status",
        ] if *group == "appproxy.trueopenseat.io" && *version == "v1alpha1" => {
            (*plural, Some(*name), Some("status".to_string()))
        }
        _ => return None,
    };
    Some((plural.to_string(), name.map(str::to_string), rest))
}

async fn handle(
    request: Request<Incoming>,
    cluster: Arc<Mutex<Cluster>>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let method = request.method().as_str().to_string();
    let path = request.uri().path().to_string();
    let body = match request.into_body().collect().await {
        Ok(collected) => String::from_utf8_lossy(&collected.to_bytes()).to_string(),
        Err(_) => String::new(),
    };
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let mut cluster = cluster.lock().expect("the cluster");
    cluster.requests.push((method.clone(), path.clone()));

    let Some((plural, name, subresource)) = route(&segments) else {
        return Ok(answer(
            StatusCode::NOT_FOUND,
            json!({"kind": "Status", "code": 404, "message": "no such path"}),
        ));
    };

    let response = match (method.as_str(), name.as_deref(), subresource.as_deref()) {
        ("GET", None, _) => {
            let prefix = format!("{plural}/");
            let items: Vec<Value> = cluster
                .objects
                .iter()
                .filter(|(key, _)| key.starts_with(&prefix))
                .map(|(_, object)| object.clone())
                .collect();
            answer(StatusCode::OK, json!({ "items": items }))
        }
        ("GET", Some(name), _) => match cluster.object(&plural, name) {
            Some(object) => answer(StatusCode::OK, object.clone()),
            None => answer(
                StatusCode::NOT_FOUND,
                json!({"kind": "Status", "code": 404, "message": "not found"}),
            ),
        },
        ("POST", None, _) => {
            let mut object: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let name = object["metadata"]["name"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            object["metadata"]["resourceVersion"] = json!("1");
            object["metadata"]["uid"] = json!(format!("uid-{name}"));
            if plural == "deployments" {
                object["status"] = json!({ "readyReplicas": cluster.ready_replicas });
            }
            cluster
                .objects
                .insert(format!("{plural}/{name}"), object.clone());
            answer(StatusCode::CREATED, object)
        }
        ("PUT", Some(name), _) => {
            let mut object: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let version = cluster
                .object(&plural, name)
                .and_then(|existing| existing["metadata"]["resourceVersion"].as_str())
                .and_then(|version| version.parse::<u64>().ok())
                .unwrap_or(1);
            object["metadata"]["resourceVersion"] = json!((version + 1).to_string());
            if plural == "deployments" {
                object["status"] = json!({ "readyReplicas": cluster.ready_replicas });
            }
            cluster
                .objects
                .insert(format!("{plural}/{name}"), object.clone());
            answer(StatusCode::OK, object)
        }
        ("PATCH", Some(name), Some("status")) => {
            let patch: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let Some(object) = cluster.objects.get_mut(&format!("{plural}/{name}")) else {
                return Ok(answer(
                    StatusCode::NOT_FOUND,
                    json!({"kind": "Status", "code": 404}),
                ));
            };
            object["status"] = patch["status"].clone();
            answer(StatusCode::OK, object.clone())
        }
        _ => answer(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({"kind": "Status", "code": 405}),
        ),
    };
    Ok(response)
}

async fn start(ready_replicas: i64) -> (SocketAddr, Arc<Mutex<Cluster>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("an address");
    let cluster = Arc::new(Mutex::new(Cluster {
        ready_replicas,
        ..Cluster::default()
    }));
    let shared = cluster.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let cluster = shared.clone();
            tokio::spawn(async move {
                let io = TokioIo::new(stream);
                let service = service_fn(move |request| handle(request, cluster.clone()));
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(io, service)
                    .await;
            });
        }
    });
    (addr, cluster)
}

fn app_proxy(name: &str, config: &str) -> Value {
    json!({
        "apiVersion": "appproxy.trueopenseat.io/v1alpha1",
        "kind": "AppProxy",
        "metadata": {
            "name": name,
            "namespace": "apps",
            "uid": format!("uid-{name}"),
            "generation": 1,
        },
        "spec": {
            "image": "ghcr.io/trueopenseat/appproxy:0.1.0",
            "replicas": 1,
            "port": 8080,
            "serviceType": "ClusterIP",
            "config": config,
        },
    })
}

async fn cluster_with(
    objects: Vec<Value>,
    ready_replicas: i64,
) -> (KubeClient, Arc<Mutex<Cluster>>) {
    let (addr, cluster) = start(ready_replicas).await;
    {
        let mut guard = cluster.lock().expect("the cluster");
        for object in objects {
            let name = object["metadata"]["name"]
                .as_str()
                .expect("a name")
                .to_string();
            guard.objects.insert(format!("appproxies/{name}"), object);
        }
    }
    let client = KubeClient::new(&format!("http://{addr}"), None, None, None).expect("a client");
    (client, cluster)
}

#[tokio::test]
async fn an_appproxy_becomes_a_configmap_a_deployment_and_a_service() {
    let (client, cluster) = cluster_with(vec![app_proxy("demo", CONFIG)], 1).await;

    let report = reconcile_all(&client, "apps").await.expect("a pass");
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(
        report.created,
        vec![
            "ConfigMap demo-config".to_string(),
            "Deployment demo".to_string(),
            "Service demo".to_string(),
        ]
    );

    let guard = cluster.lock().expect("the cluster");
    let config_map = guard
        .object("configmaps", "demo-config")
        .expect("a ConfigMap");
    assert_eq!(config_map["data"]["application.yml"], json!(CONFIG));
    // The objects belong to the resource, so the cluster removes them with it.
    assert_eq!(
        config_map["metadata"]["ownerReferences"][0]["kind"],
        json!("AppProxy")
    );
    assert_eq!(
        config_map["metadata"]["ownerReferences"][0]["uid"],
        json!("uid-demo")
    );

    let deployment = guard.object("deployments", "demo").expect("a Deployment");
    assert_eq!(deployment["spec"]["replicas"], json!(1));
    let container = &deployment["spec"]["template"]["spec"]["containers"][0];
    assert_eq!(
        container["image"],
        json!("ghcr.io/trueopenseat/appproxy:0.1.0")
    );
    assert_eq!(
        container["args"],
        json!(["serve", "--config", "/etc/appproxy/application.yml"])
    );
    assert_eq!(container["ports"][0]["containerPort"], json!(8080));
    assert_eq!(
        deployment["spec"]["template"]["spec"]["volumes"][0]["configMap"]["name"],
        json!("demo-config")
    );
    assert_eq!(
        deployment["spec"]["selector"]["matchLabels"]["app.kubernetes.io/instance"],
        json!("demo")
    );

    let service = guard.object("services", "demo").expect("a Service");
    assert_eq!(service["spec"]["type"], json!("ClusterIP"));
    assert_eq!(service["spec"]["ports"][0]["targetPort"], json!("http"));
    assert_eq!(
        service["spec"]["selector"]["app.kubernetes.io/instance"],
        json!("demo")
    );

    // What the Deployment says about itself is on the resource.
    let cr = guard.object("appproxies", "demo").expect("the resource");
    assert_eq!(cr["status"]["readyReplicas"], json!(1));
    assert_eq!(cr["status"]["observedGeneration"], json!(1));
    assert_eq!(cr["status"]["conditions"][0]["type"], json!("Ready"));
    assert_eq!(cr["status"]["conditions"][0]["status"], json!("True"));
}

#[tokio::test]
async fn a_second_pass_changes_nothing() {
    let (client, cluster) = cluster_with(vec![app_proxy("demo", CONFIG)], 1).await;
    reconcile_all(&client, "apps").await.expect("a pass");
    {
        let mut guard = cluster.lock().expect("the cluster");
        guard.requests.clear();
    }

    let report = reconcile_all(&client, "apps").await.expect("a pass");
    assert!(report.created.is_empty(), "{:?}", report.created);
    assert!(report.updated.is_empty(), "{:?}", report.updated);
    assert_eq!(report.unchanged.len(), 3);
    assert!(report.failed.is_empty());
    assert!(report.is_quiet());

    // Nothing was written: not even the status, which already said the same.
    let guard = cluster.lock().expect("the cluster");
    assert!(guard.writes().is_empty(), "{:?}", guard.writes());
}

#[tokio::test]
async fn a_changed_resource_is_updated() {
    let (client, cluster) = cluster_with(vec![app_proxy("demo", CONFIG)], 1).await;
    reconcile_all(&client, "apps").await.expect("a pass");

    // Somebody edits the resource: another image and another configuration.
    {
        let mut guard = cluster.lock().expect("the cluster");
        let cr = guard
            .objects
            .get_mut("appproxies/demo")
            .expect("the resource");
        cr["spec"]["image"] = json!("ghcr.io/trueopenseat/appproxy:0.2.0");
        cr["spec"]["config"] = json!("proxy:\n  specs: []\n");
        cr["metadata"]["generation"] = json!(2);
    }

    let report = reconcile_all(&client, "apps").await.expect("a pass");
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(
        report.updated,
        vec![
            "ConfigMap demo-config".to_string(),
            "Deployment demo".to_string(),
        ]
    );
    assert_eq!(report.unchanged, vec!["Service demo".to_string()]);

    let guard = cluster.lock().expect("the cluster");
    let deployment = guard.object("deployments", "demo").expect("a Deployment");
    assert_eq!(
        deployment["spec"]["template"]["spec"]["containers"][0]["image"],
        json!("ghcr.io/trueopenseat/appproxy:0.2.0")
    );
    // A replace kept the version of what it replaced, and the server bumped it.
    assert_eq!(deployment["metadata"]["resourceVersion"], json!("2"));
    let cr = guard.object("appproxies", "demo").expect("the resource");
    assert_eq!(cr["status"]["observedGeneration"], json!(2));
}

#[tokio::test]
async fn an_invalid_configuration_is_refused_and_nothing_is_created() {
    // A definition without an image is not one the server can start.
    let broken = "proxy:\n  specs:\n    - id: demo\n";
    let (client, cluster) = cluster_with(vec![app_proxy("demo", broken)], 1).await;

    let report = reconcile_all(&client, "apps").await.expect("a pass");
    assert!(report.created.is_empty(), "{:?}", report.created);
    assert_eq!(report.failed.len(), 1);
    assert_eq!(report.failed[0].0, "demo");
    assert!(
        report.failed[0].1.contains("container-image"),
        "{}",
        report.failed[0].1
    );

    let guard = cluster.lock().expect("the cluster");
    assert!(guard.object("configmaps", "demo-config").is_none());
    assert!(guard.object("deployments", "demo").is_none());
    // The reason is on the resource itself.
    let cr = guard.object("appproxies", "demo").expect("the resource");
    assert_eq!(cr["status"]["conditions"][0]["status"], json!("False"));
    assert_eq!(
        cr["status"]["conditions"][0]["reason"],
        json!("InvalidSpec")
    );
}

#[tokio::test]
async fn more_than_one_replica_is_refused() {
    let mut cr = app_proxy("demo", CONFIG);
    cr["spec"]["replicas"] = json!(3);
    let (client, cluster) = cluster_with(vec![cr], 1).await;

    let report = reconcile_all(&client, "apps").await.expect("a pass");
    assert_eq!(report.failed.len(), 1);
    assert!(
        report.failed[0].1.contains("replicas"),
        "{}",
        report.failed[0].1
    );
    let guard = cluster.lock().expect("the cluster");
    assert!(guard.object("deployments", "demo").is_none());
}

#[tokio::test]
async fn the_status_says_when_the_server_is_not_ready_yet() {
    let (client, cluster) = cluster_with(vec![app_proxy("demo", CONFIG)], 0).await;
    reconcile_all(&client, "apps").await.expect("a pass");

    let guard = cluster.lock().expect("the cluster");
    let cr = guard.object("appproxies", "demo").expect("the resource");
    assert_eq!(cr["status"]["readyReplicas"], json!(0));
    assert_eq!(cr["status"]["conditions"][0]["status"], json!("False"));
    assert_eq!(
        cr["status"]["conditions"][0]["reason"],
        json!("DeploymentNotReady")
    );
}

#[tokio::test]
async fn two_resources_are_two_servers() {
    let (client, cluster) = cluster_with(
        vec![app_proxy("first", CONFIG), app_proxy("second", CONFIG)],
        1,
    )
    .await;

    let report = reconcile_all(&client, "apps").await.expect("a pass");
    assert_eq!(report.created.len(), 6, "{:?}", report.created);
    let guard = cluster.lock().expect("the cluster");
    assert!(guard.object("deployments", "first").is_some());
    assert!(guard.object("deployments", "second").is_some());
    // Each server has its own configuration.
    assert!(guard.object("configmaps", "first-config").is_some());
    assert!(guard.object("configmaps", "second-config").is_some());
    let first = guard.object("services", "first").expect("a Service");
    assert_eq!(
        first["spec"]["selector"]["app.kubernetes.io/instance"],
        json!("first")
    );
}

#[tokio::test]
async fn the_server_runs_as_the_account_the_resource_names() {
    let mut cr = app_proxy("demo", CONFIG);
    cr["spec"]["serviceAccountName"] = json!("appproxy-server");
    cr["spec"]["envFromSecrets"] = json!(["appproxy-oidc"]);
    let (client, cluster) = cluster_with(vec![cr], 1).await;

    reconcile_all(&client, "apps").await.expect("a pass");
    let guard = cluster.lock().expect("the cluster");
    let deployment = guard.object("deployments", "demo").expect("a Deployment");
    let pod = &deployment["spec"]["template"]["spec"];
    assert_eq!(pod["serviceAccountName"], json!("appproxy-server"));
    assert_eq!(
        pod["containers"][0]["envFrom"],
        json!([{ "secretRef": { "name": "appproxy-oidc" } }])
    );
}

#[tokio::test]
async fn a_resource_that_was_removed_leaves_nothing_for_the_operator_to_do() {
    // The objects carry an owner reference, so the cluster removes them with
    // the resource; the operator itself has nothing to delete.
    let (client, cluster) = cluster_with(vec![app_proxy("demo", CONFIG)], 1).await;
    reconcile_all(&client, "apps").await.expect("a pass");
    {
        let mut guard = cluster.lock().expect("the cluster");
        guard.objects.remove("appproxies/demo");
        guard.requests.clear();
    }

    let report = reconcile_all(&client, "apps").await.expect("a pass");
    assert!(report.is_quiet(), "{report:?}");
    let guard = cluster.lock().expect("the cluster");
    assert!(guard.writes().is_empty(), "{:?}", guard.writes());
    // What is left is what the cluster would have collected.
    assert!(guard.object("deployments", "demo").is_some());
}
