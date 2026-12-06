//! A small client for the parts of the Kubernetes API the operator uses.

use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::{ClientConfig, RootCertStore};
use serde_json::Value;
use std::path::{Path, PathBuf};

type Connector = HttpsConnector<HttpConnector>;

/// The API server, and the token that opens it.
#[derive(Clone)]
pub struct KubeClient {
    http: Client<Connector, Full<Bytes>>,
    base: String,
    token: Option<String>,
    token_file: Option<PathBuf>,
}

fn tls_config(ca_file: Option<&Path>) -> Result<ClientConfig, String> {
    let mut roots = RootCertStore::empty();
    match ca_file {
        Some(path) => {
            let file = std::fs::File::open(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            let mut reader = std::io::BufReader::new(file);
            for certificate in rustls_pemfile::certs(&mut reader) {
                let certificate = certificate.map_err(|error| {
                    format!("{} is not a certificate file: {error}", path.display())
                })?;
                roots.add(certificate).map_err(|error| {
                    format!("{} is not a certificate file: {error}", path.display())
                })?;
            }
        }
        None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
    }
    // The only crypto provider this crate enables is ring, so the default
    // builder cannot be ambiguous.
    Ok(ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth())
}

impl KubeClient {
    pub fn new(
        base_url: &str,
        token: Option<String>,
        token_file: Option<PathBuf>,
        ca_file: Option<&Path>,
    ) -> Result<Self, String> {
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls_config(ca_file)?)
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Ok(Self {
            http: Client::builder(TokioExecutor::new()).build(connector),
            base: base_url.trim_end_matches('/').to_string(),
            token,
            token_file,
        })
    }

    /// The settings a pod of a cluster gets: the API server from the
    /// environment, and the token and certificate the kubelet mounts into it.
    pub fn in_cluster() -> Option<Self> {
        let host = std::env::var("KUBERNETES_SERVICE_HOST").ok()?;
        let port = std::env::var("KUBERNETES_SERVICE_PORT").ok()?;
        let directory = Path::new("/var/run/secrets/kubernetes.io/serviceaccount");
        Self::new(
            &format!("https://{host}:{port}"),
            None,
            Some(directory.join("token")),
            Some(&directory.join("ca.crt")),
        )
        .ok()
    }

    /// The namespace of the pod the operator runs in.
    pub fn namespace_of_pod() -> Option<String> {
        std::fs::read_to_string("/var/run/secrets/kubernetes.io/serviceaccount/namespace")
            .ok()
            .map(|namespace| namespace.trim().to_string())
            .filter(|namespace| !namespace.is_empty())
    }

    /// The bearer token of this request: a projected token is replaced while
    /// the pod runs, so it is read again every time.
    fn bearer(&self) -> Option<String> {
        let value = match (&self.token, &self.token_file) {
            (Some(token), _) => token.clone(),
            (None, Some(path)) => std::fs::read_to_string(path).ok()?,
            (None, None) => return None,
        };
        let value = value.trim().to_string();
        (!value.is_empty()).then_some(value)
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<String>,
        content_type: &str,
    ) -> Result<(StatusCode, String), String> {
        let uri: http::Uri = format!("{}{path}", self.base)
            .parse()
            .map_err(|_| format!("{path} is not a path of the API server"))?;
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(http::header::ACCEPT, "application/json");
        if body.is_some() {
            builder = builder.header(http::header::CONTENT_TYPE, content_type);
        }
        if let Some(token) = self.bearer() {
            builder = builder.header(http::header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = builder
            .body(Full::new(Bytes::from(body.unwrap_or_default())))
            .map_err(|error| error.to_string())?;
        let response = self
            .http
            .request(request)
            .await
            .map_err(|error| format!("the API server is unreachable: {error}"))?;
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .map_err(|error| error.to_string())?
            .to_bytes();
        Ok((status, String::from_utf8_lossy(&bytes).to_string()))
    }

    fn parse(status: StatusCode, body: String, what: &str) -> Result<Value, String> {
        if !status.is_success() {
            return Err(format!(
                "the API server answered {status} for {what}: {body}"
            ));
        }
        serde_json::from_str(&body).map_err(|error| format!("{what} is not JSON: {error}"))
    }

    /// One object, or None when there is none.
    pub async fn get(&self, path: &str) -> Result<Option<Value>, String> {
        let (status, body) = self.send(Method::GET, path, None, "").await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        Self::parse(status, body, path).map(Some)
    }

    /// The items of a list.
    pub async fn list(&self, path: &str) -> Result<Vec<Value>, String> {
        let value = self
            .get(path)
            .await?
            .ok_or_else(|| format!("the API server has no {path}"))?;
        Ok(value["items"].as_array().cloned().unwrap_or_default())
    }

    pub async fn create(&self, path: &str, object: &Value) -> Result<Value, String> {
        let (status, body) = self
            .send(
                Method::POST,
                path,
                Some(object.to_string()),
                "application/json",
            )
            .await?;
        Self::parse(status, body, path)
    }

    pub async fn replace(&self, path: &str, object: &Value) -> Result<Value, String> {
        let (status, body) = self
            .send(
                Method::PUT,
                path,
                Some(object.to_string()),
                "application/json",
            )
            .await?;
        Self::parse(status, body, path)
    }

    /// A merge patch, which changes the fields it names and leaves the rest.
    pub async fn patch(&self, path: &str, patch: &Value) -> Result<Value, String> {
        let (status, body) = self
            .send(
                Method::PATCH,
                path,
                Some(patch.to_string()),
                "application/merge-patch+json",
            )
            .await?;
        Self::parse(status, body, path)
    }
}
