//! The sessions of a server that asks who you are.

use crate::auth::User;
use http::Request;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The cookie a session is kept in.
pub const COOKIE: &str = "appproxy_session";

struct Entry {
    user: User,
    expires: Instant,
}

/// Who is signed in, and until when.
pub struct Sessions {
    entries: Mutex<HashMap<String, Entry>>,
    ttl: Duration,
}

impl Sessions {
    pub fn new(ttl: Duration) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            ttl,
        }
    }

    /// How long a session lasts without being used.
    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    /// Sign a user in and give back the token that stands for them.
    pub fn create(&self, user: User) -> String {
        let token = random_token();
        let now = Instant::now();
        let expires = now + self.ttl;
        let mut entries = self.lock();
        // Sessions that ran out are dropped here, so a server that is never
        // signed out of does not grow without bound.
        entries.retain(|_, entry| entry.expires > now);
        entries.insert(token.clone(), Entry { user, expires });
        token
    }

    /// The user of a token that has not expired. A session that is used keeps
    /// its time to live.
    pub fn get(&self, token: &str) -> Option<User> {
        let mut entries = self.lock();
        let now = Instant::now();
        let expired = match entries.get_mut(token) {
            Some(entry) if entry.expires > now => {
                entry.expires = now + self.ttl;
                return Some(entry.user.clone());
            }
            Some(_) => true,
            None => false,
        };
        if expired {
            entries.remove(token);
        }
        None
    }

    pub fn remove(&self, token: &str) {
        self.lock().remove(token);
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.lock().is_empty()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

/// Thirty-two random bytes, as hex: enough that a token cannot be guessed.
pub(crate) fn random_token() -> String {
    use rand::RngCore as _;
    let mut bytes = [0_u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The session token of a request, when it carries one.
pub fn token_from<B>(request: &Request<B>) -> Option<String> {
    for header in request.headers().get_all(http::header::COOKIE) {
        let Ok(text) = header.to_str() else { continue };
        for pair in text.split(';') {
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            let value = value.trim();
            if name.trim() == COOKIE && !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// The Set-Cookie value that signs a session in.
pub fn cookie(token: &str, ttl: Duration, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
        ttl.as_secs()
    )
}

/// The Set-Cookie value that signs a session out.
pub fn cleared_cookie(secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_created_read_and_removed() {
        let sessions = Sessions::new(Duration::from_secs(60));
        let token = sessions.create(User::new("alice"));
        assert_eq!(sessions.get(&token), Some(User::new("alice")));
        assert_eq!(sessions.len(), 1);

        sessions.remove(&token);
        assert_eq!(sessions.get(&token), None);
        assert!(sessions.is_empty());
    }

    #[test]
    fn a_session_that_expired_is_gone() {
        let sessions = Sessions::new(Duration::from_millis(1));
        let token = sessions.create(User::new("alice"));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(sessions.get(&token), None);
        assert!(sessions.is_empty());
    }

    #[test]
    fn two_sessions_get_different_tokens() {
        let sessions = Sessions::new(Duration::from_secs(60));
        let first = sessions.create(User::new("alice"));
        let second = sessions.create(User::new("bob"));
        assert_ne!(first, second);
        assert_eq!(first.len(), 64);
    }

    #[test]
    fn a_token_is_read_from_the_cookies_of_a_request() {
        let request = Request::builder()
            .uri("/")
            .header(http::header::COOKIE, "other=1; appproxy_session=abc123")
            .body(())
            .expect("a request");
        assert_eq!(token_from(&request).as_deref(), Some("abc123"));

        let request = Request::builder()
            .uri("/")
            .header(http::header::COOKIE, "other=1")
            .body(())
            .expect("a request");
        assert_eq!(token_from(&request), None);

        // A pair that is not name=value does not stop the search.
        let request = Request::builder()
            .uri("/")
            .header(http::header::COOKIE, "broken; appproxy_session=abc123")
            .body(())
            .expect("a request");
        assert_eq!(token_from(&request).as_deref(), Some("abc123"));
    }

    #[test]
    fn a_cookie_is_httponly_and_may_be_secure() {
        let plain = cookie("token", Duration::from_secs(60), false);
        assert!(plain.contains("HttpOnly"), "{plain}");
        assert!(!plain.contains("Secure"), "{plain}");
        assert!(cookie("token", Duration::from_secs(60), true).contains("Secure"));
        assert!(cleared_cookie(false).contains("Max-Age=0"));
    }
}
