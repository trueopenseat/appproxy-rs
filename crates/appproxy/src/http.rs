//! A small HTTP client for the calls the server makes to other services, such
//! as an OpenID Connect provider.

use bytes::Bytes;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use rustls::{ClientConfig, RootCertStore};

type Connector = HttpsConnector<HttpConnector>;

/// A client that speaks HTTPS with the certificates of the public web, and
/// plain HTTP for a provider that is reached without TLS.
#[derive(Clone)]
pub struct HttpClient {
    http: Client<Connector, Full<Bytes>>,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    pub fn new() -> Self {
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        // The only crypto provider this crate enables is ring, so the default
        // builder cannot be ambiguous.
        let tls = ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Self {
            http: Client::builder(TokioExecutor::new()).build(connector),
        }
    }

    pub async fn get(&self, url: &str) -> Result<(StatusCode, String), String> {
        self.send(Method::GET, url, None, None).await
    }

    /// Post a form, with the client credentials in a Basic header when there
    /// are any.
    pub async fn post_form(
        &self,
        url: &str,
        form: &str,
        basic: Option<(&str, &str)>,
    ) -> Result<(StatusCode, String), String> {
        self.send(Method::POST, url, Some(form.to_string()), basic)
            .await
    }

    async fn send(
        &self,
        method: Method,
        url: &str,
        form: Option<String>,
        basic: Option<(&str, &str)>,
    ) -> Result<(StatusCode, String), String> {
        let uri: http::Uri = url
            .parse()
            .map_err(|_| format!("{url} is not a URL this server can call"))?;
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header(http::header::ACCEPT, "application/json");
        if form.is_some() {
            builder = builder.header(
                http::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            );
        }
        if let Some((user, password)) = basic {
            use base64::Engine as _;
            let encoded =
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
            builder = builder.header(http::header::AUTHORIZATION, format!("Basic {encoded}"));
        }
        let request = builder
            .body(Full::new(Bytes::from(form.unwrap_or_default())))
            .map_err(|error| error.to_string())?;
        let response = self
            .http
            .request(request)
            .await
            .map_err(|error| format!("{url} is unreachable: {error}"))?;
        let status = response.status();
        let bytes = response
            .into_body()
            .collect()
            .await
            .map_err(|error| error.to_string())?
            .to_bytes();
        Ok((status, String::from_utf8_lossy(&bytes).to_string()))
    }
}
