//! Signing in through an OpenID Connect provider: the authorization code flow
//! with PKCE, and an id_token that is checked against the provider's keys.

use crate::auth::User;
use crate::config::OidcSection;
use crate::http::HttpClient;
use crate::login::{BoxFuture, LoginFlow, Outcome, encode, parse_query};
use crate::session::random_token;
use crate::state::PublicContent;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64URL;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

/// How long a sign-in that started here may take to come back.
const PENDING_TTL: Duration = Duration::from_secs(300);
/// How long the provider's keys are used before they are read again.
const KEYS_TTL: Duration = Duration::from_secs(60);

/// What the provider says about itself.
#[derive(Debug, Clone, Deserialize)]
struct Provider {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
}

/// A sign-in that started here and has not come back yet.
struct Pending {
    nonce: String,
    verifier: String,
    next: String,
    expires: Instant,
}

#[derive(Debug, Clone, Deserialize)]
struct Jwk {
    kty: String,
    #[serde(default)]
    kid: Option<String>,
    #[serde(default)]
    alg: Option<String>,
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    e: Option<String>,
}

#[derive(Deserialize)]
struct KeySet {
    keys: Vec<Jwk>,
}

#[derive(Deserialize)]
struct TokenResponse {
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

/// Signing in through the provider the configuration names.
pub struct OidcLogin {
    section: OidcSection,
    http: HttpClient,
    provider: OnceCell<Provider>,
    keys: Mutex<Option<(Instant, Vec<Jwk>)>>,
    pending: Mutex<HashMap<String, Pending>>,
}

impl OidcLogin {
    pub fn new(section: OidcSection) -> Self {
        Self {
            section,
            http: HttpClient::new(),
            provider: OnceCell::new(),
            keys: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
        }
    }

    fn redirect_uri(&self) -> String {
        self.section.redirect_uri.clone().unwrap_or_default()
    }

    /// Read the provider's discovery document, once.
    async fn provider(&self) -> Result<&Provider, String> {
        self.provider
            .get_or_try_init(|| async {
                let url = format!(
                    "{}/.well-known/openid-configuration",
                    self.section.issuer.trim_end_matches('/')
                );
                let (status, body) = self.http.get(&url).await?;
                if !status.is_success() {
                    return Err(format!("the provider answered {status} for {url}"));
                }
                serde_json::from_str::<Provider>(&body).map_err(|error| {
                    format!("the provider's discovery document is not usable: {error}")
                })
            })
            .await
    }

    /// The key that signed a token, from the provider's key set.
    async fn decoding_key(&self, kid: Option<&str>, alg: Algorithm) -> Result<DecodingKey, String> {
        let cached = {
            let guard = self.lock_keys();
            match guard.as_ref() {
                Some((fetched, keys)) if fetched.elapsed() < KEYS_TTL => Some(keys.clone()),
                _ => None,
            }
        };
        let keys = match cached {
            Some(keys) => keys,
            None => {
                let provider = self.provider().await?;
                let (status, body) = self.http.get(&provider.jwks_uri).await?;
                if !status.is_success() {
                    return Err(format!("the provider answered {status} for its keys"));
                }
                let set: KeySet = serde_json::from_str(&body)
                    .map_err(|error| format!("the provider's keys are not usable: {error}"))?;
                *self.lock_keys() = Some((Instant::now(), set.keys.clone()));
                set.keys
            }
        };
        let name = algorithm_name(alg);
        let key = keys
            .iter()
            .find(|key| {
                key.kty == "RSA"
                    && key.kid.as_deref() == kid
                    && key.alg.as_deref().is_none_or(|alg| alg == name)
            })
            .ok_or_else(|| "the provider has no key for this token".to_string())?;
        let modulus = key
            .n
            .as_deref()
            .ok_or_else(|| "a key of the provider has no modulus".to_string())?;
        let exponent = key
            .e
            .as_deref()
            .ok_or_else(|| "a key of the provider has no exponent".to_string())?;
        DecodingKey::from_rsa_components(modulus, exponent).map_err(|error| error.to_string())
    }

    /// The address the browser is sent to in order to sign in.
    async fn authorize(&self, next: &str) -> Result<String, String> {
        let provider = self.provider().await?;
        let state = random_token();
        let nonce = random_token();
        let verifier = random_token();
        let challenge = BASE64URL.encode(Sha256::digest(verifier.as_bytes()));
        {
            let now = Instant::now();
            let mut pending = self.lock_pending();
            pending.retain(|_, entry| entry.expires > now);
            pending.insert(
                state.clone(),
                Pending {
                    nonce: nonce.clone(),
                    verifier,
                    next: next.to_string(),
                    expires: now + PENDING_TTL,
                },
            );
        }
        let redirect = self.redirect_uri();
        let query = [
            "response_type=code".to_string(),
            format!("client_id={}", encode(&self.section.client_id)),
            format!("redirect_uri={}", encode(&redirect)),
            format!("scope={}", encode("openid profile email")),
            format!("state={}", encode(&state)),
            format!("nonce={}", encode(&nonce)),
            format!("code_challenge={}", encode(&challenge)),
            "code_challenge_method=S256".to_string(),
        ]
        .join("&");
        let separator = if provider.authorization_endpoint.contains('?') {
            '&'
        } else {
            '?'
        };
        Ok(format!(
            "{}{separator}{query}",
            provider.authorization_endpoint
        ))
    }

    /// Exchange the code for a token, check the token, and say who signed in.
    async fn finish(&self, query: &str) -> Result<(User, String), String> {
        let fields = parse_query(query);
        if let Some(error) = fields.get("error") {
            let detail = fields
                .get("error_description")
                .map(|text| format!(": {text}"))
                .unwrap_or_default();
            return Err(format!(
                "the provider refused the sign-in ({error}{detail})"
            ));
        }
        let state = fields
            .get("state")
            .ok_or_else(|| "the provider sent no state".to_string())?;
        let code = fields
            .get("code")
            .ok_or_else(|| "the provider sent no code".to_string())?;
        let pending = self.take_pending(state).ok_or_else(|| {
            "this sign-in is not one that started here, or it took too long".to_string()
        })?;

        let provider = self.provider().await?;
        let redirect = self.redirect_uri();
        let form = [
            "grant_type=authorization_code".to_string(),
            format!("code={}", encode(code)),
            format!("redirect_uri={}", encode(&redirect)),
            format!("code_verifier={}", encode(&pending.verifier)),
            format!("client_id={}", encode(&self.section.client_id)),
        ]
        .join("&");
        let secret = self.section.client_secret.trim();
        let basic = (!secret.is_empty()).then_some((self.section.client_id.as_str(), secret));
        let (status, body) = self
            .http
            .post_form(&provider.token_endpoint, &form, basic)
            .await?;
        if !status.is_success() {
            return Err(format!(
                "the provider answered {status} when the code was exchanged"
            ));
        }
        let tokens: TokenResponse = serde_json::from_str(&body)
            .map_err(|error| format!("the provider's token answer is not usable: {error}"))?;
        if let Some(error) = tokens.error {
            let detail = tokens
                .error_description
                .map(|text| format!(": {text}"))
                .unwrap_or_default();
            return Err(format!(
                "the provider refused the sign-in ({error}{detail})"
            ));
        }
        let id_token = tokens
            .id_token
            .ok_or_else(|| "the provider sent no id_token".to_string())?;
        let claims = self.verify(&id_token, &pending.nonce).await?;
        let user = self.user_from(&claims)?;
        Ok((user, pending.next))
    }

    /// Check the signature, the issuer, the audience, the time and the nonce of
    /// an id_token, and give back its claims.
    async fn verify(&self, token: &str, nonce: &str) -> Result<Value, String> {
        let header =
            decode_header(token).map_err(|error| format!("the id_token is not a JWT: {error}"))?;
        let alg = header.alg;
        if !matches!(alg, Algorithm::RS256 | Algorithm::RS384 | Algorithm::RS512) {
            return Err(format!(
                "the id_token is signed with {alg:?}, which this server does not accept"
            ));
        }
        let provider = self.provider().await?;
        let key = self.decoding_key(header.kid.as_deref(), alg).await?;
        let mut validation = Validation::new(alg);
        validation.set_audience(&[self.section.client_id.as_str()]);
        validation.set_issuer(&[provider.issuer.as_str()]);
        validation.leeway = 60;
        let data = decode::<Value>(token, &key, &validation)
            .map_err(|error| format!("the id_token is not valid: {error}"))?;
        let claims = data.claims;
        match claims.get("nonce").and_then(Value::as_str) {
            Some(value) if value == nonce => Ok(claims),
            _ => Err("the id_token is not the one this sign-in asked for".to_string()),
        }
    }

    /// The user the claims describe.
    fn user_from(&self, claims: &Value) -> Result<User, String> {
        let username_claim = self
            .section
            .username_claim
            .as_deref()
            .unwrap_or("preferred_username");
        let id = claims
            .get(username_claim)
            .and_then(Value::as_str)
            .or_else(|| claims.get("sub").and_then(Value::as_str))
            .map(str::to_string)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| format!("the id_token carries no {username_claim} and no sub"))?;
        let name = claims
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| id.clone());
        let groups = match self
            .section
            .groups_claim
            .as_deref()
            .and_then(|claim| claims.get(claim))
        {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            Some(Value::String(one)) => vec![one.clone()],
            _ => Vec::new(),
        };
        let admin = match (
            self.section.admin_claim.as_deref(),
            self.section.admin_value.as_deref(),
        ) {
            (Some(claim), Some(expected)) => match claims.get(claim) {
                Some(Value::String(value)) => value == expected,
                Some(Value::Bool(value)) => expected.eq_ignore_ascii_case(&value.to_string()),
                Some(other) => other.to_string().trim_matches('"') == expected,
                None => false,
            },
            (Some(claim), None) => claims.get(claim).and_then(Value::as_bool).unwrap_or(false),
            _ => false,
        };
        Ok(User {
            id,
            name,
            groups,
            admin,
            guest: false,
        })
    }

    fn take_pending(&self, state: &str) -> Option<Pending> {
        let mut pending = self.lock_pending();
        match pending.remove(state) {
            Some(entry) if entry.expires > Instant::now() => Some(entry),
            _ => None,
        }
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pending>> {
        self.pending
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn lock_keys(&self) -> std::sync::MutexGuard<'_, Option<(Instant, Vec<Jwk>)>> {
        self.keys
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

fn algorithm_name(alg: Algorithm) -> &'static str {
    match alg {
        Algorithm::RS256 => "RS256",
        Algorithm::RS384 => "RS384",
        Algorithm::RS512 => "RS512",
        _ => "other",
    }
}

impl LoginFlow for OidcLogin {
    fn kind(&self) -> &'static str {
        "oidc"
    }

    fn page(&self, _site: &str, _next: &str, _public: &PublicContent) -> Option<String> {
        None
    }

    fn submit<'a>(&'a self, _form: &'a str) -> BoxFuture<'a, Outcome> {
        Box::pin(async {
            Outcome::Refused(
                "This server signs in through its OpenID Connect provider.".to_string(),
            )
        })
    }

    fn begin<'a>(&'a self, next: &'a str) -> BoxFuture<'a, Result<Option<String>, String>> {
        Box::pin(async move { self.authorize(next).await.map(Some) })
    }

    fn callback<'a>(&'a self, query: &'a str) -> BoxFuture<'a, Outcome> {
        Box::pin(async move {
            match self.finish(query).await {
                Ok((user, next)) => Outcome::SignedIn(user, next),
                Err(message) => Outcome::Refused(message),
            }
        })
    }
}
