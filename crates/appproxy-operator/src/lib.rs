//! The operator that turns AppProxy resources into running appproxy servers.
//!
//! One AppProxy resource is one server: a ConfigMap that holds its
//! configuration file, a Deployment that runs it, and a Service in front of it.
//! The operator reads the resources of its namespace again and again, makes
//! what they describe true, and writes back what it found.
//!
//! It talks to the API server itself instead of through a client library, so
//! that every request it makes can be checked against a fake API server in the
//! tests. What the tests cannot check is a real cluster: none runs here. The
//! TLS settings of a cluster are therefore compiled but not exercised.

pub mod api;
pub mod client;
pub mod reconcile;

pub use api::{AppProxy, AppProxySpec, AppProxyStatus};
pub use client::KubeClient;
pub use reconcile::{Change, Report, reconcile_all};
