//! Who is making a request, and what they may use.

use crate::config::AccessRule;
use hyper::Request;
use hyper::body::Incoming;

/// Somebody using the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// The name instances belong to.
    pub id: String,
    /// The name to show.
    pub name: String,
    pub groups: Vec<String>,
    /// Whether the user may administer the server.
    pub admin: bool,
}

impl User {
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            groups: Vec::new(),
            admin: false,
        }
    }
}

/// How a request is turned into a user.
pub trait Auth: Send + Sync {
    /// Who is making this request, or None when they have to sign in first.
    fn identify(&self, request: &Request<Incoming>) -> Option<User>;

    /// Whether the user may use the app the rule belongs to.
    fn may_use(&self, user: &User, rule: &AccessRule) -> bool {
        rule.allows(&user.id, &user.groups)
    }
}

/// A server that does not ask who anybody is: every request is the same user.
///
/// This is what runs when neither users nor an OpenID Connect provider are
/// configured. It is for a laptop or a trusted network, and the server says so
/// when it starts.
pub struct Open;

impl Auth for Open {
    fn identify(&self, _request: &Request<Incoming>) -> Option<User> {
        Some(User::new("anonymous"))
    }
}
