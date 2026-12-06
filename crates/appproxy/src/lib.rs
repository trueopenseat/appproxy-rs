//! The server that serves containerised data applications to signed-in users.
//!
//! It reads a ShinyProxy-style configuration file, starts one instance of an
//! application per user through the containerproxy engine, and proxies HTTP and
//! WebSocket traffic into it.

pub mod admin;
pub mod api;
pub mod auth;
pub mod config;
pub mod files;
pub mod http;
pub mod login;
pub mod oidc;
pub mod pages;
pub mod server;
pub mod session;
pub mod state;

pub use config::{Config, ConfigError};
pub use server::{Server, serve};
pub use state::AppState;
