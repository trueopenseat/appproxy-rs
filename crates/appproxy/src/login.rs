//! How a user signs in: a form with a name and a password, or a trip to an
//! OpenID Connect provider.

use crate::auth::{Accounts, User};
use crate::pages;
use crate::state::PublicContent;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What came of trying to sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The user, and where the browser goes next.
    SignedIn(User, String),
    /// Why the sign-in was refused, in words for the user.
    Refused(String),
}

/// The ways a server lets somebody sign in.
pub trait LoginFlow: Send + Sync {
    /// How this flow signs a user in: `password` or `oidc`.
    fn kind(&self) -> &'static str;

    /// The page that asks for a name and a password, when there is one. It
    /// also shows what a visitor may open without signing in.
    fn page(&self, site: &str, next: &str, public: &PublicContent) -> Option<String>;

    /// Check what the sign-in form sent.
    fn submit<'a>(&'a self, form: &'a str) -> BoxFuture<'a, Outcome>;

    /// Where to send the browser to start signing in, when that is not the
    /// form on this server.
    fn begin<'a>(&'a self, next: &'a str) -> BoxFuture<'a, Result<Option<String>, String>>;

    /// Finish signing in with what the provider sent back.
    fn callback<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Outcome>;
}

/// A form with a name and a password, checked against the configuration.
pub struct PasswordLogin {
    accounts: Arc<Accounts>,
}

impl PasswordLogin {
    pub fn new(accounts: Arc<Accounts>) -> Self {
        Self { accounts }
    }
}

impl LoginFlow for PasswordLogin {
    fn kind(&self) -> &'static str {
        "password"
    }

    fn page(&self, site: &str, next: &str, public: &PublicContent) -> Option<String> {
        Some(pages::login(site, None, next, public))
    }

    fn submit<'a>(&'a self, form: &'a str) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            let fields = parse_form(form);
            let name = fields.get("name").map(String::as_str).unwrap_or_default();
            let password = fields
                .get("password")
                .map(String::as_str)
                .unwrap_or_default();
            let next = safe_next(fields.get("next").map(String::as_str));
            match self.accounts.check(name, password) {
                Some(user) => Outcome::SignedIn(user, next),
                None => Outcome::Refused("That name and password do not match.".to_string()),
            }
        })
    }

    fn begin<'a>(&'a self, _next: &'a str) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async { Ok(None) })
    }

    fn callback<'a>(&'a self, _query: &'a str) -> BoxFuture<'a, Outcome> {
        Box::pin(async { Outcome::Refused("There is nothing to come back to.".to_string()) })
    }
}

/// Read an application/x-www-form-urlencoded body.
pub fn parse_form(form: &str) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    for pair in form.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        fields.insert(decode(name), decode(value));
    }
    fields
}

/// Read a query string, which is the same shape as a form.
pub fn parse_query(query: &str) -> HashMap<String, String> {
    parse_form(query)
}

pub(crate) fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    Err(_) => {
                        out.push(bytes[index]);
                        index += 1;
                    }
                }
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Percent-encode text for a query string.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Where the browser goes after signing in. Only a path of this server: a
/// value that names another site is dropped.
pub fn safe_next(next: Option<&str>) -> String {
    match next {
        Some(value)
            if value.starts_with('/')
                && !value.starts_with("//")
                && !value.contains('\n')
                && !value.contains('\r') =>
        {
            value.to_string()
        }
        _ => "/".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_is_read_with_escapes() {
        let fields = parse_form("name=alice&password=a+b%20c%2B&empty=");
        assert_eq!(fields.get("name").map(String::as_str), Some("alice"));
        assert_eq!(fields.get("password").map(String::as_str), Some("a b c+"));
        assert_eq!(fields.get("empty").map(String::as_str), Some(""));
    }

    #[test]
    fn text_is_encoded_for_a_query_string() {
        assert_eq!(encode("/app/demo?x=1"), "%2Fapp%2Fdemo%3Fx%3D1");
        assert_eq!(encode("a-b_c.d~e"), "a-b_c.d~e");
    }

    #[test]
    fn only_a_path_of_this_server_is_a_next_page() {
        assert_eq!(safe_next(Some("/app/demo")), "/app/demo");
        assert_eq!(safe_next(Some("//example.com")), "/");
        assert_eq!(safe_next(Some("https://example.com")), "/");
        assert_eq!(safe_next(Some("/a\nb")), "/");
        assert_eq!(safe_next(None), "/");
    }
}
