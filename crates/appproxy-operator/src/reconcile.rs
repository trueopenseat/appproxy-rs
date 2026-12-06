//! Making what the AppProxy resources describe true.

use crate::api::{self, AppProxy, AppProxyStatus};
use crate::client::KubeClient;
use serde_json::Value;

/// What one pass did to one object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Created,
    Updated,
    Unchanged,
}

/// What one pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The objects that were made, as "Kind name".
    pub created: Vec<String>,
    /// The objects that were changed.
    pub updated: Vec<String>,
    /// The objects that already said what they should.
    pub unchanged: Vec<String>,
    /// The resources that could not be made true, and why.
    pub failed: Vec<(String, String)>,
}

impl Report {
    /// Whether the pass changed nothing and refused nothing.
    pub fn is_quiet(&self) -> bool {
        self.created.is_empty() && self.updated.is_empty() && self.failed.is_empty()
    }
}

/// The path of the AppProxy resources of a namespace, or of one of them.
pub fn cr_path(namespace: &str, name: Option<&str>) -> String {
    let base = format!(
        "/apis/{}/{}/namespaces/{namespace}/{}",
        api::GROUP,
        api::VERSION,
        api::PLURAL
    );
    match name {
        Some(name) => format!("{base}/{name}"),
        None => base,
    }
}

fn core_path(namespace: &str, plural: &str, name: Option<&str>) -> String {
    let base = format!("/api/v1/namespaces/{namespace}/{plural}");
    match name {
        Some(name) => format!("{base}/{name}"),
        None => base,
    }
}

fn apps_path(namespace: &str, plural: &str, name: Option<&str>) -> String {
    let base = format!("/apis/apps/v1/namespaces/{namespace}/{plural}");
    match name {
        Some(name) => format!("{base}/{name}"),
        None => base,
    }
}

/// One pass over the AppProxy resources of a namespace.
pub async fn reconcile_all(client: &KubeClient, namespace: &str) -> Result<Report, String> {
    let items = client.list(&cr_path(namespace, None)).await?;
    let mut report = Report::default();
    for item in items {
        let name = item["metadata"]["name"]
            .as_str()
            .unwrap_or("(without a name)")
            .to_string();
        match reconcile_one(client, namespace, &item).await {
            Ok(changes) => {
                for (what, change) in changes {
                    match change {
                        Change::Created => report.created.push(what),
                        Change::Updated => report.updated.push(what),
                        Change::Unchanged => report.unchanged.push(what),
                    }
                }
            }
            Err(error) => report.failed.push((name, error)),
        }
    }
    Ok(report)
}

/// Make one resource true: its ConfigMap, its Deployment and its Service, and
/// then say on the resource what the Deployment reports.
async fn reconcile_one(
    client: &KubeClient,
    namespace: &str,
    item: &Value,
) -> Result<Vec<(String, Change)>, String> {
    let cr: AppProxy = serde_json::from_value(item.clone())
        .map_err(|error| format!("the resource is not an AppProxy: {error}"))?;
    let name = cr.metadata.name.clone();
    let generation = cr.metadata.generation.unwrap_or(0);

    if let Err(error) = cr.spec.validate() {
        // The reason goes onto the resource, where whoever wrote it looks.
        write_status(
            client,
            namespace,
            &cr,
            AppProxyStatus::refused(generation, "InvalidSpec", &error),
        )
        .await?;
        return Err(error);
    }

    let mut changes = Vec::new();
    let wanted = [
        (
            "ConfigMap",
            core_path(namespace, "configmaps", None),
            api::config_map(&cr, namespace),
        ),
        (
            "Deployment",
            apps_path(namespace, "deployments", None),
            api::deployment(&cr, namespace),
        ),
        (
            "Service",
            core_path(namespace, "services", None),
            api::service(&cr, namespace),
        ),
    ];
    for (kind, collection, desired) in wanted {
        let object_name = desired["metadata"]["name"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let change = ensure(client, &collection, &object_name, desired).await?;
        changes.push((format!("{kind} {object_name}"), change));
    }

    let ready = client
        .get(&apps_path(namespace, "deployments", Some(&name)))
        .await?
        .and_then(|deployment| deployment["status"]["readyReplicas"].as_i64())
        .unwrap_or(0) as i32;
    let message = format!("{ready} of {} replicas are ready", cr.spec.replicas);
    write_status(
        client,
        namespace,
        &cr,
        AppProxyStatus::ready(generation, ready, message),
    )
    .await?;
    Ok(changes)
}

/// Create what is missing, replace what differs, leave alone what is right.
async fn ensure(
    client: &KubeClient,
    collection: &str,
    name: &str,
    mut desired: Value,
) -> Result<Change, String> {
    let path = format!("{collection}/{name}");
    match client.get(&path).await? {
        None => {
            client.create(collection, &desired).await?;
            Ok(Change::Created)
        }
        Some(existing) => {
            if same(&existing, &desired) {
                return Ok(Change::Unchanged);
            }
            // A replace has to carry the version of what it replaces.
            desired["metadata"]["resourceVersion"] =
                existing["metadata"]["resourceVersion"].clone();
            client.replace(&path, &desired).await?;
            Ok(Change::Updated)
        }
    }
}

/// Whether what exists already says what the operator wants. Only the parts
/// the operator writes are compared: the API server adds the rest, and a
/// ConfigMap has neither a spec nor a Deployment data.
fn same(existing: &Value, desired: &Value) -> bool {
    existing["metadata"]["labels"] == desired["metadata"]["labels"]
        && existing["metadata"]["ownerReferences"] == desired["metadata"]["ownerReferences"]
        && existing["spec"] == desired["spec"]
        && existing["data"] == desired["data"]
}

/// Write the status of a resource, when it is not what the resource already
/// says.
async fn write_status(
    client: &KubeClient,
    namespace: &str,
    cr: &AppProxy,
    status: AppProxyStatus,
) -> Result<(), String> {
    if cr.status.as_ref() == Some(&status) {
        return Ok(());
    }
    let path = format!("{}/status", cr_path(namespace, Some(&cr.metadata.name)));
    client
        .patch(&path, &serde_json::json!({ "status": status }))
        .await?;
    Ok(())
}
