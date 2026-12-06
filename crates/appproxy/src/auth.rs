//! Who is making a request, and what they may use.

use crate::config::{AccessRule, UserSpec};
use crate::session::{self, Sessions};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use hyper::Request;
use hyper::body::Incoming;
use sha2::{Digest, Sha256};
use std::sync::Arc;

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
    /// A visitor who is not signed in. They may open what is public, and
    /// nothing that belongs to a user, whatever name they are given.
    pub guest: bool,
}

impl User {
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            groups: Vec::new(),
            admin: false,
            guest: false,
        }
    }

    /// A visitor who is not signed in.
    pub fn guest() -> Self {
        let mut user = Self::new("anonymous");
        user.guest = true;
        user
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

/// The users of the configuration file.
pub struct Accounts {
    accounts: Vec<Account>,
    sessions: Arc<Sessions>,
}

struct Account {
    user: User,
    secret: Secret,
}

enum Secret {
    Plain(String),
    /// The SHA-256 of the password, as hex.
    Sha256(String),
}

impl Secret {
    fn matches(&self, password: &str) -> bool {
        match self {
            Self::Plain(expected) => same(expected.as_bytes(), password.as_bytes()),
            Self::Sha256(expected) => {
                let digest = Sha256::digest(password.as_bytes());
                let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
                same(expected.to_ascii_lowercase().as_bytes(), hex.as_bytes())
            }
        }
    }
}

/// Compare two secrets without telling a reader how much of them matched.
fn same(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0_u8;
    for (a, b) in left.iter().zip(right.iter()) {
        difference |= a ^ b;
    }
    difference == 0
}

impl Accounts {
    pub fn new(specs: &[UserSpec], sessions: Arc<Sessions>) -> Self {
        let accounts = specs
            .iter()
            .filter(|spec| !spec.name.trim().is_empty())
            .map(|spec| Account {
                user: User {
                    id: spec.name.trim().to_string(),
                    name: spec.name.trim().to_string(),
                    groups: spec.groups.clone(),
                    admin: spec.admin,
                    guest: false,
                },
                secret: match (&spec.password, &spec.password_sha256) {
                    (Some(password), _) => Secret::Plain(password.clone()),
                    (None, Some(digest)) => Secret::Sha256(digest.clone()),
                    (None, None) => Secret::Plain(String::new()),
                },
            })
            .collect();
        Self { accounts, sessions }
    }

    /// The user, when the name and the password are right.
    pub fn check(&self, name: &str, password: &str) -> Option<User> {
        self.accounts
            .iter()
            .find(|account| account.user.id == name && account.secret.matches(password))
            .map(|account| account.user.clone())
    }

    pub fn sessions(&self) -> &Arc<Sessions> {
        &self.sessions
    }

    pub fn len(&self) -> usize {
        self.accounts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }
}

impl Auth for Accounts {
    fn identify(&self, request: &Request<Incoming>) -> Option<User> {
        if let Some(token) = session::token_from(request)
            && let Some(user) = self.sessions.get(&token)
        {
            return Some(user);
        }
        // A client that cannot hold a cookie may send the name and the password
        // with every request.
        let header = request
            .headers()
            .get(http::header::AUTHORIZATION)?
            .to_str()
            .ok()?;
        let encoded = header.strip_prefix("Basic ")?;
        let decoded = BASE64.decode(encoded.trim()).ok()?;
        let text = String::from_utf8(decoded).ok()?;
        let (name, password) = text.split_once(':')?;
        self.check(name, password)
    }
}

/// A server whose users come from somewhere else: only a session says who you
/// are.
pub struct SessionAuth {
    pub sessions: Arc<Sessions>,
}

impl Auth for SessionAuth {
    fn identify(&self, request: &Request<Incoming>) -> Option<User> {
        let token = session::token_from(request)?;
        self.sessions.get(&token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn accounts() -> Accounts {
        Accounts::new(
            &[
                UserSpec {
                    name: "alice".to_string(),
                    password: Some("secret".to_string()),
                    groups: vec!["analysts".to_string()],
                    admin: true,
                    ..UserSpec::default()
                },
                UserSpec {
                    name: "bob".to_string(),
                    password_sha256: Some(
                        "2bb80d537b1da3e38bd30361aa855686bde0eacd7162fef6a25fe97bf527a25b"
                            .to_string(),
                    ),
                    ..UserSpec::default()
                },
            ],
            Arc::new(Sessions::new(Duration::from_secs(60))),
        )
    }

    #[test]
    fn a_name_and_a_password_are_checked() {
        let accounts = accounts();
        let alice = accounts.check("alice", "secret").expect("alice");
        assert!(alice.admin);
        assert_eq!(alice.groups, vec!["analysts".to_string()]);
        assert_eq!(accounts.check("alice", "wrong"), None);
        assert_eq!(accounts.check("nobody", "secret"), None);
    }

    #[test]
    fn a_password_may_be_kept_as_its_digest() {
        let accounts = accounts();
        // The digest above is the SHA-256 of "secret".
        assert!(accounts.check("bob", "secret").is_some());
        assert_eq!(accounts.check("bob", "other"), None);
    }
}
