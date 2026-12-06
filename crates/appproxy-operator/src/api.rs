//! What an AppProxy resource says, and the objects it stands for.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The group, the version and the kind of the resource the operator watches.
pub const GROUP: &str = "appproxy.trueopenseat.io";
pub const VERSION: &str = "v1alpha1";
pub const KIND: &str = "AppProxy";
pub const PLURAL: &str = "appproxies";
pub const API_VERSION: &str = "appproxy.trueopenseat.io/v1alpha1";

/// The label that ties the objects of one server together.
pub const INSTANCE: &str = "app.kubernetes.io/instance";

/// One AppProxy resource.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AppProxy {
    pub metadata: ObjectMeta,
    pub spec: AppProxySpec,
    #[serde(default)]
    pub status: Option<AppProxyStatus>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ObjectMeta {
    pub name: String,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub uid: Option<String>,
    #[serde(default)]
    pub generation: Option<i64>,
    #[serde(default)]
    pub resource_version: Option<String>,
}

/// What one server should be.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppProxySpec {
    /// The image that holds appproxyd.
    pub image: String,
    /// How many servers. One: sessions live in the memory of a server.
    pub replicas: i32,
    /// The port the server listens on.
    pub port: i32,
    /// ClusterIP, NodePort or LoadBalancer.
    pub service_type: String,
    /// The configuration file of the server, as text.
    pub config: String,
    /// Secrets whose keys become environment variables of the server.
    pub env_from_secrets: Vec<String>,
    /// The service account the server runs as. It needs the rights to start
    /// the applications: one pod and one service per instance.
    pub service_account_name: Option<String>,
    pub image_pull_policy: Option<String>,
}

impl Default for AppProxySpec {
    fn default() -> Self {
        Self {
            image: String::new(),
            replicas: 1,
            port: 8080,
            service_type: "ClusterIP".to_string(),
            config: String::new(),
            env_from_secrets: Vec::new(),
            service_account_name: None,
            image_pull_policy: None,
        }
    }
}

impl AppProxySpec {
    /// What the spec must satisfy before anything is created for it.
    pub fn validate(&self) -> Result<(), String> {
        if self.image.trim().is_empty() {
            return Err("spec.image is needed".to_string());
        }
        if self.config.trim().is_empty() {
            return Err("spec.config is needed".to_string());
        }
        if !(1..=65_535).contains(&self.port) {
            return Err("spec.port must be between 1 and 65535".to_string());
        }
        if self.replicas != 1 {
            return Err(
                "spec.replicas must be 1: sessions live in the memory of one server and the store has no lease"
                    .to_string(),
            );
        }
        if !matches!(
            self.service_type.as_str(),
            "ClusterIP" | "NodePort" | "LoadBalancer"
        ) {
            return Err("spec.serviceType must be ClusterIP, NodePort or LoadBalancer".to_string());
        }
        // The configuration is checked by the server's own reader, so that a
        // mistake is reported here instead of by a pod that will not start.
        appproxy::Config::from_yaml(&self.config).map_err(|error| error.to_string())?;
        Ok(())
    }
}

/// What the operator found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppProxyStatus {
    pub observed_generation: i64,
    pub ready_replicas: i32,
    pub conditions: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Condition {
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    pub reason: String,
    pub message: String,
}

impl AppProxyStatus {
    /// The status of a server whose objects are in place.
    pub fn ready(generation: i64, ready: i32, message: String) -> Self {
        Self {
            observed_generation: generation,
            ready_replicas: ready,
            conditions: vec![Condition {
                kind: "Ready".to_string(),
                status: if ready > 0 { "True" } else { "False" }.to_string(),
                reason: if ready > 0 {
                    "DeploymentReady".to_string()
                } else {
                    "DeploymentNotReady".to_string()
                },
                message,
            }],
        }
    }

    /// The status of a resource the operator will not act on.
    pub fn refused(generation: i64, reason: &str, message: &str) -> Self {
        Self {
            observed_generation: generation,
            ready_replicas: 0,
            conditions: vec![Condition {
                kind: "Ready".to_string(),
                status: "False".to_string(),
                reason: reason.to_string(),
                message: message.to_string(),
            }],
        }
    }
}

fn labels(name: &str) -> Value {
    json!({
        "app.kubernetes.io/name": "appproxy",
        INSTANCE: name,
        "app.kubernetes.io/managed-by": "appproxy-operator",
    })
}

fn owner_reference(cr: &AppProxy) -> Value {
    json!({
        "apiVersion": API_VERSION,
        "kind": KIND,
        "name": cr.metadata.name,
        "uid": cr.metadata.uid.clone().unwrap_or_default(),
        "controller": true,
        "blockOwnerDeletion": true,
    })
}

fn metadata(cr: &AppProxy, namespace: &str, name: &str) -> Value {
    json!({
        "name": name,
        "namespace": namespace,
        "labels": labels(&cr.metadata.name),
        "ownerReferences": [owner_reference(cr)],
    })
}

/// The name of the ConfigMap of a server.
pub fn config_map_name(cr: &AppProxy) -> String {
    format!("{}-config", cr.metadata.name)
}

/// The configuration file of a server.
pub fn config_map(cr: &AppProxy, namespace: &str) -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "ConfigMap",
        "metadata": metadata(cr, namespace, &config_map_name(cr)),
        "data": { "application.yml": cr.spec.config },
    })
}

/// The server itself.
pub fn deployment(cr: &AppProxy, namespace: &str) -> Value {
    let name = cr.metadata.name.clone();
    let selector = json!({
        "app.kubernetes.io/name": "appproxy",
        INSTANCE: name,
    });
    let mut container = json!({
        "name": "appproxy",
        "image": cr.spec.image,
        "args": ["serve", "--config", "/etc/appproxy/application.yml"],
        "ports": [{ "name": "http", "containerPort": cr.spec.port, "protocol": "TCP" }],
        "livenessProbe": {
            "httpGet": { "path": "/health", "port": "http" },
            "initialDelaySeconds": 5,
            "periodSeconds": 10,
        },
        "readinessProbe": {
            "httpGet": { "path": "/health", "port": "http" },
            "initialDelaySeconds": 2,
            "periodSeconds": 5,
        },
        "securityContext": {
            "allowPrivilegeEscalation": false,
            "readOnlyRootFilesystem": true,
            "capabilities": { "drop": ["ALL"] },
        },
        "volumeMounts": [{ "name": "config", "mountPath": "/etc/appproxy", "readOnly": true }],
    });
    if let Some(policy) = &cr.spec.image_pull_policy {
        container["imagePullPolicy"] = json!(policy);
    }
    if !cr.spec.env_from_secrets.is_empty() {
        container["envFrom"] = json!(
            cr.spec
                .env_from_secrets
                .iter()
                .map(|secret| json!({ "secretRef": { "name": secret } }))
                .collect::<Vec<Value>>()
        );
    }
    let mut pod = json!({
        "securityContext": { "runAsNonRoot": true, "runAsUser": 10001, "fsGroup": 10001 },
        "containers": [container],
        "volumes": [{
            "name": "config",
            "configMap": { "name": config_map_name(cr) },
        }],
    });
    if let Some(account) = &cr.spec.service_account_name {
        pod["serviceAccountName"] = json!(account);
    }
    json!({
        "apiVersion": "apps/v1",
        "kind": "Deployment",
        "metadata": metadata(cr, namespace, &name),
        "spec": {
            "replicas": cr.spec.replicas,
            "selector": { "matchLabels": selector },
            "template": {
                "metadata": { "labels": labels(&name) },
                "spec": pod,
            },
        },
    })
}

/// What stands in front of the server.
pub fn service(cr: &AppProxy, namespace: &str) -> Value {
    let name = cr.metadata.name.clone();
    json!({
        "apiVersion": "v1",
        "kind": "Service",
        "metadata": metadata(cr, namespace, &name),
        "spec": {
            "type": cr.spec.service_type,
            "selector": {
                "app.kubernetes.io/name": "appproxy",
                INSTANCE: name,
            },
            "ports": [{
                "name": "http",
                "port": 80,
                "targetPort": "http",
                "protocol": "TCP",
            }],
        },
    })
}
