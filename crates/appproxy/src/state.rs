//! What the server keeps while it runs.

use crate::auth::{Accounts, Auth, Open, SessionAuth, User};
use crate::config::{AccessRule, Backend, Config, Store};
use crate::files;
use crate::login::{LoginFlow, PasswordLogin};
use crate::oidc::OidcLogin;
use crate::session::Sessions;
use containerproxy::backend::ContainerBackend;
use containerproxy::engine::{Engine, EngineConfig, Recovery};
use containerproxy::events::{EventSinks, Statistics};
use containerproxy::metrics::RecentEvents;
use containerproxy::model::{Proxy, ProxySpec};
use containerproxy::readiness::Readiness;
use containerproxy::store::{MemoryStore, StateStore};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One application that opens without signing in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicApp {
    pub id: String,
    pub display_name: Option<String>,
}

/// What a visitor who is not signed in may open: the applications that are
/// public, and the files of the public directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublicContent {
    pub apps: Vec<PublicApp>,
    pub files: Vec<files::Entry>,
}

/// The directory a setting names, when it exists and is a directory.
fn directory(configured: &Option<String>) -> Option<Arc<PathBuf>> {
    let path = trimmed(configured)?;
    let canonical = std::fs::canonicalize(path).ok()?;
    canonical.is_dir().then(|| Arc::new(canonical))
}

/// The directory a setting names, or why it cannot be used.
fn required_directory(
    name: &str,
    configured: &Option<String>,
) -> Result<Option<Arc<PathBuf>>, String> {
    let Some(path) = trimmed(configured) else {
        return Ok(None);
    };
    let canonical =
        std::fs::canonicalize(path).map_err(|error| format!("{name} {path}: {error}"))?;
    if !canonical.is_dir() {
        return Err(format!("{name} {path} is not a directory"));
    }
    Ok(Some(Arc::new(canonical)))
}

/// Everything a request handler needs.
#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub specs: Arc<Vec<ProxySpec>>,
    pub rules: Arc<Vec<AccessRule>>,
    pub engine: Engine,
    pub auth: Arc<dyn Auth>,
    /// Who is signed in.
    pub sessions: Arc<Sessions>,
    /// How a user signs in, when the server asks.
    pub login: Option<Arc<dyn LoginFlow>>,
    pub statistics: Arc<Statistics>,
    pub recent: Arc<RecentEvents>,
    /// Whether the server asks nobody who they are.
    pub open: bool,
    /// The containers a previous run left behind whose definition is not in
    /// the configuration any more.
    pub unknown: Arc<Mutex<Vec<String>>>,
    /// Whether the session cookie is only sent over HTTPS.
    pub secure_cookies: bool,
    /// The applications that open without signing in.
    pub public: Arc<HashSet<String>>,
    /// The directory of the files that are served without signing in, at
    /// /public.
    pub public_dir: Option<Arc<PathBuf>>,
    /// The directory of a frontend somebody brings, served at /ui.
    pub frontend: Option<Arc<PathBuf>>,
}

impl AppState {
    /// Build the state a configuration file describes: the backend, the store,
    /// the engine and the way requests are turned into users.
    pub fn from_config(config: Arc<Config>) -> Result<Self, String> {
        let backend = build_backend(&config)?;
        let store = build_store(&config)?;
        // A directory that is named but is not there is a mistake worth
        // stopping for: nothing would be served from it.
        required_directory("public-dir", &config.server.public_dir)?;
        required_directory("frontend", &config.server.frontend)?;
        Ok(Self::with_parts(config, backend, store))
    }

    /// Build the state from a configuration and a backend and a store that are
    /// already made. The way users sign in comes from the configuration.
    pub fn with_parts(
        config: Arc<Config>,
        backend: Arc<dyn ContainerBackend>,
        store: Arc<dyn StateStore>,
    ) -> Self {
        let sessions = Arc::new(Sessions::new(config.session_timeout()));
        let (auth, login) = build_sign_in(&config, sessions.clone());
        let open = config.proxy.users.is_empty() && config.proxy.oidc.is_none();
        let mut state = Self::new(config, backend, auth, store);
        state.sessions = sessions;
        state.login = login;
        state.open = open;
        state
    }

    /// Build the state from parts that are already made.
    pub fn new(
        config: Arc<Config>,
        backend: Arc<dyn ContainerBackend>,
        auth: Arc<dyn Auth>,
        store: Arc<dyn StateStore>,
    ) -> Self {
        let statistics = Arc::new(Statistics::default());
        let recent = Arc::new(RecentEvents::new(500));
        let readiness = Readiness {
            budget: config.container_wait_time().max(Duration::from_millis(100)),
            ..Readiness::default()
        };
        let engine = Engine::new(
            backend,
            Arc::new(config.dispatcher()),
            EngineConfig {
                heartbeat: config.heartbeat(),
                readiness,
                ..EngineConfig::default()
            },
        )
        .with_store(store)
        .with_events(Arc::new(EventSinks::new(vec![
            statistics.clone(),
            recent.clone(),
        ])));
        let public: HashSet<String> = config
            .proxy
            .specs
            .iter()
            .filter(|spec| spec.public)
            .filter_map(|spec| trimmed(&spec.id).map(str::to_string))
            .collect();
        Self {
            public: Arc::new(public),
            public_dir: directory(&config.server.public_dir),
            frontend: directory(&config.server.frontend),
            specs: Arc::new(engine_specs(&config)),
            rules: Arc::new(config.access_rules()),
            sessions: Arc::new(Sessions::new(config.session_timeout())),
            secure_cookies: config.secure_cookies(),
            config,
            engine,
            auth,
            login: None,
            statistics,
            recent,
            open: false,
            unknown: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn with_open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn spec(&self, id: &str) -> Option<&ProxySpec> {
        self.specs.iter().find(|spec| spec.id == id)
    }

    pub fn rule(&self, id: &str) -> Option<&AccessRule> {
        self.rules.iter().find(|rule| rule.spec_id == id)
    }

    /// Whether the user may use the app.
    pub fn may_use(&self, user: &User, spec_id: &str) -> bool {
        match self.rule(spec_id) {
            Some(rule) => self.auth.may_use(user, rule),
            None => false,
        }
    }

    /// Whether the application opens without signing in.
    pub fn is_public(&self, spec_id: &str) -> bool {
        self.public.contains(spec_id)
    }

    /// How the application starts its containers: `per-user`, `single` or
    /// `pool`.
    pub fn mode_name(&self, spec_id: &str) -> &'static str {
        match self.spec(spec_id) {
            Some(spec) if !spec.single => "per-user",
            Some(spec) if spec.replicas.is_some() => "pool",
            _ => "single",
        }
    }

    /// Whether this user, or a visitor who is not signed in, may open the
    /// instance. An instance of a user belongs to that user; an instance of
    /// an application whose containers serve everybody is open to everybody
    /// who may use the application, and to any visitor when it is public.
    pub fn may_open(&self, user: Option<&User>, proxy: &Proxy) -> bool {
        let shared = self.engine.is_single(&proxy.id);
        match user {
            Some(user) => {
                user.admin
                    || (!user.guest && proxy.user_id == user.id)
                    || (shared
                        && (self.may_use(user, &proxy.spec_id) || self.is_public(&proxy.spec_id)))
            }
            None => shared && self.is_public(&proxy.spec_id),
        }
    }

    /// What a visitor who is not signed in may open.
    pub fn public_content(&self) -> PublicContent {
        let apps = self
            .specs
            .iter()
            .filter(|spec| self.is_public(&spec.id))
            .map(|spec| PublicApp {
                id: spec.id.clone(),
                display_name: spec.display_name.clone(),
            })
            .collect();
        let files = self
            .public_dir
            .as_ref()
            .map(|root| files::list(root))
            .unwrap_or_default();
        PublicContent { apps, files }
    }

    /// The apps the user may use.
    pub fn visible_specs(&self, user: &User) -> Vec<&ProxySpec> {
        self.specs
            .iter()
            .filter(|spec| self.may_use(user, &spec.id))
            .collect()
    }

    /// Take up again what a previous run of the server left behind.
    pub async fn recover(&self) -> Recovery {
        let report = self.engine.recover(&self.specs).await;
        self.set_unknown(report.unknown.clone());
        report
    }

    /// The containers a previous run left behind whose definition is not in
    /// the configuration any more. They are still running: the engine no
    /// longer knows what they are, so an administrator stops them.
    pub fn unknown(&self) -> Vec<String> {
        self.lock_unknown().clone()
    }

    /// Forget one, once it is stopped.
    pub fn forget_unknown(&self, id: &str) {
        self.lock_unknown().retain(|known| known != id);
    }

    fn set_unknown(&self, ids: Vec<String>) {
        *self.lock_unknown() = ids;
    }

    fn lock_unknown(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.unknown
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

/// The app definitions as the engine starts them: what the file says, plus
/// the one variable that tells an application whether this server asks its
/// users who they are. A definition that sets that variable itself keeps its
/// own value.
fn engine_specs(config: &Config) -> Vec<ProxySpec> {
    let status = if config.proxy.users.is_empty() && config.proxy.oidc.is_none() {
        "disabled"
    } else {
        "enabled"
    };
    config
        .to_engine()
        .into_iter()
        .map(|mut spec| {
            spec.env
                .entry("SHINYPROXY_AUTH_STATUS".to_string())
                .or_insert_with(|| status.to_string());
            spec
        })
        .collect()
}

fn trimmed(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// Who a request is, and how a user signs in, from the configuration: the
/// users of the file, an OpenID Connect provider, or nobody at all.
fn build_sign_in(
    config: &Config,
    sessions: Arc<Sessions>,
) -> (Arc<dyn Auth>, Option<Arc<dyn LoginFlow>>) {
    if !config.proxy.users.is_empty() {
        let accounts: Arc<Accounts> = Arc::new(Accounts::new(&config.proxy.users, sessions));
        let login: Arc<dyn LoginFlow> = Arc::new(PasswordLogin::new(accounts.clone()));
        return (accounts, Some(login));
    }
    if let Some(oidc) = &config.proxy.oidc {
        let login: Arc<dyn LoginFlow> = Arc::new(OidcLogin::new(oidc.clone()));
        return (Arc::new(SessionAuth { sessions }), Some(login));
    }
    (Arc::new(Open), None)
}

fn build_store(config: &Config) -> Result<Arc<dyn StateStore>, String> {
    match config.proxy.store {
        Store::Memory => Ok(Arc::new(MemoryStore::new())),
        Store::Sqlite => {
            #[cfg(feature = "sqlite")]
            {
                let path = trimmed(&config.proxy.store_path)
                    .ok_or_else(|| "store-path is needed when store is sqlite".to_string())?;
                let store = containerproxy_sqlite::SqliteStore::open(path)
                    .map_err(|error| error.to_string())?;
                Ok(Arc::new(store))
            }
            #[cfg(not(feature = "sqlite"))]
            {
                Err("this build has no sqlite store".to_string())
            }
        }
    }
}

fn build_backend(config: &Config) -> Result<Arc<dyn ContainerBackend>, String> {
    match config.proxy.backend {
        Backend::Docker => {
            #[cfg(feature = "docker")]
            {
                use containerproxy_docker::{DockerBackend, DockerConfig, DockerHost};
                let host = match trimmed(&config.proxy.docker.host) {
                    Some(value) => parse_docker_host(value)?,
                    None => DockerHost::from_env()
                        .unwrap_or_else(|| DockerHost::Unix("/var/run/docker.sock".into())),
                };
                let mut docker = DockerConfig {
                    host,
                    ..DockerConfig::default()
                };
                if let Some(published) = trimmed(&config.proxy.docker.published_host) {
                    docker.published_host = published.to_string();
                }
                if let Some(network) = trimmed(&config.proxy.docker.network) {
                    docker.network = Some(network.to_string());
                }
                Ok(Arc::new(DockerBackend::new(docker)))
            }
            #[cfg(not(feature = "docker"))]
            {
                Err("this build has no docker backend".to_string())
            }
        }
        Backend::Kubernetes => {
            #[cfg(feature = "kubernetes")]
            {
                use containerproxy_kubernetes::{KubernetesBackend, KubernetesConfig};
                let mut kubernetes = KubernetesConfig::in_cluster().unwrap_or_default();
                let settings = &config.proxy.kubernetes;
                if let Some(value) = trimmed(&settings.base_url) {
                    kubernetes.base_url = value.to_string();
                }
                if let Some(value) = trimmed(&settings.namespace) {
                    kubernetes.namespace = value.to_string();
                }
                if let Some(value) = trimmed(&settings.service_domain) {
                    kubernetes.service_domain = value.to_string();
                }
                if let Some(value) = trimmed(&settings.token_file) {
                    kubernetes.token_file = Some(value.into());
                }
                if let Some(value) = trimmed(&settings.ca_file) {
                    kubernetes.ca_file = Some(value.into());
                }
                if let Some(value) = trimmed(&settings.image_pull_policy) {
                    kubernetes.image_pull_policy = Some(value.to_string());
                }
                if let Some(value) = trimmed(&settings.service_account) {
                    kubernetes.service_account = Some(value.to_string());
                }
                let backend =
                    KubernetesBackend::new(kubernetes).map_err(|error| error.to_string())?;
                Ok(Arc::new(backend))
            }
            #[cfg(not(feature = "kubernetes"))]
            {
                Err("this build has no kubernetes backend".to_string())
            }
        }
    }
}

/// Read a Docker host the way DOCKER_HOST spells it.
#[cfg(feature = "docker")]
fn parse_docker_host(value: &str) -> Result<containerproxy_docker::DockerHost, String> {
    use containerproxy_docker::DockerHost;
    if let Some(path) = value.strip_prefix("unix://") {
        return Ok(DockerHost::Unix(path.into()));
    }
    if let Some(address) = value.strip_prefix("tcp://") {
        return Ok(DockerHost::Tcp(format!("http://{address}")));
    }
    Err(format!(
        "{value} is not a docker host: use unix:///path or tcp://host:port"
    ))
}
