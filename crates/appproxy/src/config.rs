//! The configuration file appproxyd reads, and what it makes of it.
//!
//! The keys are the ones of a ShinyProxy application.yml: proxy.specs and the
//! settings around it, in kebab-case, plus a server section of our own. Keys
//! this version does not know are ignored, so a configuration written for a
//! fuller server still loads, and they are reported as warnings.

use containerproxy::dispatcher::OnePerUser;
use containerproxy::heartbeat::HeartbeatConfig;
use containerproxy::model::{LoadBalancing, ProxySpec};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::time::Duration;

/// Why a configuration file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The file could not be read.
    Unreadable(String),
    /// The file is not the YAML this server reads.
    Invalid(String),
    /// Two app definitions share an id.
    DuplicateId(String),
    /// The app definition at this position (from 1) has no id.
    NoId(usize),
    /// The app definition has no image to start.
    NoImage(String),
    /// One value of an app definition is out of range.
    BadSpec { id: String, what: &'static str },
    /// One setting of the proxy section is out of range.
    BadSetting(&'static str),
    /// One user of the configuration cannot sign in.
    BadUser { name: String, what: &'static str },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(path) => write!(f, "cannot read {path}"),
            Self::Invalid(detail) => write!(f, "invalid configuration: {detail}"),
            Self::DuplicateId(id) => write!(f, "duplicate spec id: {id}"),
            Self::NoId(position) => write!(f, "spec {position} has no id"),
            Self::NoImage(id) => write!(f, "spec {id} has no container-image"),
            Self::BadSpec { id, what } => write!(f, "spec {id}: {what}"),
            Self::BadSetting(what) => write!(f, "{what}"),
            Self::BadUser { name, what } => write!(f, "user {name}: {what}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// The most instances one user may have of one app.
const MAX_INSTANCES_LIMIT: i64 = u32::MAX as i64;

fn default_heartbeat_rate() -> i64 {
    10_000
}

fn default_heartbeat_timeout() -> i64 {
    60_000
}

fn default_container_wait_time() -> i64 {
    20_000
}

fn default_max_instances() -> i64 {
    1
}

fn default_max_lifetime() -> i64 {
    -1
}

fn default_port() -> u16 {
    8080
}

fn default_bind_address() -> String {
    "0.0.0.0".to_string()
}

fn default_session_timeout() -> i64 {
    480
}

/// The whole file.
#[derive(Debug, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub server: ServerSection,
    #[serde(default)]
    pub proxy: ProxySection,
}

/// Where the server listens.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ServerSection {
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_bind_address")]
    pub bind_address: String,
    /// Whether the session cookie is only sent over HTTPS.
    #[serde(default)]
    pub secure_cookies: bool,
    /// Whether /metrics may be read without signing in. It shows counts, and
    /// no names.
    #[serde(default)]
    pub metrics_public: bool,
    /// Who may put the pages of this server in a frame, as the value of a
    /// Content-Security-Policy frame-ancestors directive. Without it no
    /// header is sent, and any page may frame this server.
    #[serde(default)]
    pub frame_ancestors: Option<String>,
    /// The directory of files that are served without signing in, at /public.
    #[serde(default)]
    pub public_dir: Option<String>,
    /// The directory of a frontend somebody brings. It is served at /ui, and
    /// / goes there.
    #[serde(default)]
    pub frontend: Option<String>,
}

impl Default for ServerSection {
    fn default() -> Self {
        Self {
            port: default_port(),
            bind_address: default_bind_address(),
            secure_cookies: false,
            metrics_public: false,
            frame_ancestors: None,
            public_dir: None,
            frontend: None,
        }
    }
}

/// Which container runtime starts the applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    #[default]
    Docker,
    Kubernetes,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Kubernetes => "kubernetes",
        }
    }
}

/// How many containers a definition starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// One container per user, released when nobody uses it any more.
    #[default]
    PerUser,
    /// One container for everybody, started with the server and never
    /// released.
    Single,
    /// Several containers for everybody, started with the server and never
    /// released: a request is served by one of them, the way the definition
    /// says.
    Pool,
}

/// Where the server keeps what it knows between restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Store {
    #[default]
    Memory,
    Sqlite,
}

impl Store {
    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Sqlite => "sqlite",
        }
    }
}

/// The proxy section: the app definitions and the settings around them.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ProxySection {
    #[serde(default)]
    pub specs: Vec<Spec>,
    /// How often a WebSocket is pinged, in milliseconds.
    #[serde(default = "default_heartbeat_rate")]
    pub heartbeat_rate: i64,
    /// How long an instance may go without a heartbeat, in milliseconds. Zero
    /// turns idle cleanup off.
    #[serde(default = "default_heartbeat_timeout")]
    pub heartbeat_timeout: i64,
    /// How long a starting container is given to answer, in milliseconds.
    #[serde(default = "default_container_wait_time")]
    pub container_wait_time: i64,
    /// Instances one user may have of one app, when the app does not say.
    #[serde(default = "default_max_instances")]
    pub default_max_instances: i64,
    /// How long an instance may live, in minutes, when the app does not say.
    /// -1 is unlimited.
    #[serde(default = "default_max_lifetime")]
    pub default_proxy_max_lifetime: i64,
    /// The title of the page that lists the applications.
    #[serde(default)]
    pub title: Option<String>,
    /// The container runtime.
    #[serde(default)]
    pub backend: Backend,
    /// The Docker settings.
    #[serde(default)]
    pub docker: DockerSection,
    /// The Kubernetes settings.
    #[serde(default)]
    pub kubernetes: KubernetesSection,
    /// Where the server keeps its state.
    #[serde(default)]
    pub store: Store,
    /// The file of the SQLite store.
    #[serde(default)]
    pub store_path: Option<String>,
    /// The users who may sign in, when the server does not use OpenID Connect.
    #[serde(default)]
    pub users: Vec<UserSpec>,
    /// The OpenID Connect provider, when the server uses one.
    #[serde(default)]
    pub oidc: Option<OidcSection>,
    /// How long a session lasts without being used, in minutes.
    #[serde(default = "default_session_timeout")]
    pub session_timeout: i64,
}

impl Default for ProxySection {
    fn default() -> Self {
        Self {
            specs: Vec::new(),
            heartbeat_rate: default_heartbeat_rate(),
            heartbeat_timeout: default_heartbeat_timeout(),
            container_wait_time: default_container_wait_time(),
            default_max_instances: default_max_instances(),
            default_proxy_max_lifetime: default_max_lifetime(),
            title: None,
            backend: Backend::default(),
            docker: DockerSection::default(),
            kubernetes: KubernetesSection::default(),
            store: Store::default(),
            store_path: None,
            users: Vec::new(),
            oidc: None,
            session_timeout: default_session_timeout(),
        }
    }
}

/// The Docker settings.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct DockerSection {
    /// For example unix:///var/run/docker.sock or tcp://127.0.0.1:2375. The
    /// environment variable DOCKER_HOST is read when this is not set.
    #[serde(default)]
    pub host: Option<String>,
    /// The host the proxy connects to for published ports.
    #[serde(default)]
    pub published_host: Option<String>,
    /// The network for containers that do not name one.
    #[serde(default)]
    pub network: Option<String>,
}

/// The Kubernetes settings. What is not set is read from the pod the server
/// runs in.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct KubernetesSection {
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub namespace: Option<String>,
    #[serde(default)]
    pub service_domain: Option<String>,
    #[serde(default)]
    pub token_file: Option<String>,
    #[serde(default)]
    pub ca_file: Option<String>,
    #[serde(default)]
    pub image_pull_policy: Option<String>,
    #[serde(default)]
    pub service_account: Option<String>,
}

/// One user of the configuration.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct UserSpec {
    pub name: String,
    /// The password, as plain text. Only for a server that is not on the
    /// public internet.
    #[serde(default)]
    pub password: Option<String>,
    /// The SHA-256 of the password, as 64 hexadecimal characters, for a
    /// configuration that should not hold the password itself.
    #[serde(default)]
    pub password_sha256: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub admin: bool,
}

/// The OpenID Connect provider.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct OidcSection {
    /// The issuer, for example https://login.example.com.
    pub issuer: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    /// Where the provider sends the browser back to.
    #[serde(default)]
    pub redirect_uri: Option<String>,
    /// The claim that carries the user name.
    #[serde(default)]
    pub username_claim: Option<String>,
    /// The claim that carries the groups.
    #[serde(default)]
    pub groups_claim: Option<String>,
    /// The claim that says whether the user administers the server.
    #[serde(default)]
    pub admin_claim: Option<String>,
    /// The value of the admin claim that makes a user an administrator.
    #[serde(default)]
    pub admin_value: Option<String>,
}

/// One app definition.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Spec {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub container_image: Option<String>,
    #[serde(default)]
    pub max_instances: Option<i64>,
    #[serde(default)]
    pub heartbeat_timeout: Option<i64>,
    /// In minutes. -1 is unlimited.
    #[serde(default)]
    pub max_lifetime: Option<i64>,
    /// The port the application listens on inside the container.
    #[serde(default)]
    pub container_port: Option<i64>,
    /// Environment variables for the container.
    #[serde(default)]
    pub container_env: BTreeMap<String, String>,
    /// Labels for the container.
    #[serde(default)]
    pub container_labels: BTreeMap<String, String>,
    /// Volumes, as source:target[:mode].
    #[serde(default)]
    pub volumes: Vec<String>,
    /// The network to attach the container to.
    #[serde(default)]
    pub network: Option<String>,
    /// The command to run instead of the image's own.
    #[serde(default)]
    pub command: Option<Vec<String>>,
    /// How many users one container of this app serves.
    #[serde(default)]
    pub slots: Option<i64>,
    /// How many containers of this app to keep started ahead of time.
    #[serde(default)]
    pub pre_initialise: Option<i64>,
    /// The users who may use this app. Empty means everybody.
    #[serde(default)]
    pub access: Vec<String>,
    /// The groups whose members may use this app. Empty means everybody.
    #[serde(default)]
    pub access_groups: Vec<String>,
    /// How many containers this app starts. A single definition serves
    /// everybody from one container, a pool from several.
    #[serde(default)]
    pub mode: Mode,
    /// How many containers a pool keeps running. Needed by mode pool, and
    /// refused without it.
    #[serde(default)]
    pub replicas: Option<i64>,
    /// Which container of a pool serves a request. Only for mode pool; the
    /// default is round-robin.
    #[serde(default)]
    pub load_balancing: Option<LoadBalancing>,
    /// Whether the application opens without signing in. Only a definition
    /// whose containers serve everybody may be public, and it may not
    /// restrict who may use it.
    #[serde(default)]
    pub public: bool,
}

/// Who may use one app.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessRule {
    pub spec_id: String,
    pub users: Vec<String>,
    pub groups: Vec<String>,
}

impl AccessRule {
    /// Whether the rule names anybody at all.
    pub fn is_open(&self) -> bool {
        self.users.is_empty() && self.groups.is_empty()
    }

    pub fn allows(&self, user: &str, groups: &[String]) -> bool {
        self.is_open()
            || self.users.iter().any(|allowed| allowed == user)
            || self
                .groups
                .iter()
                .any(|allowed| groups.iter().any(|group| group == allowed))
    }
}

/// Which container of a pool serves a request, when the definition does not
/// say: the next one in turn. A definition that is not a pool has one
/// container, so the choice never comes up.
fn effective_load_balancing(spec: &Spec) -> LoadBalancing {
    spec.load_balancing.unwrap_or(match spec.mode {
        Mode::Pool => LoadBalancing::RoundRobin,
        Mode::Single | Mode::PerUser => LoadBalancing::Sticky,
    })
}

/// The name of a strategy, as the file spells it.
fn load_balancing_name(how: LoadBalancing) -> &'static str {
    match how {
        LoadBalancing::Sticky => "sticky",
        LoadBalancing::RoundRobin => "round-robin",
        LoadBalancing::LeastConnections => "least-connections",
    }
}

/// What a definition whose containers serve everybody sets that has no
/// meaning for it. The settings are checked in this order, so that a file
/// with several of them is refused for the first.
fn always_on_clash(spec: &Spec) -> Option<&'static str> {
    if spec.mode == Mode::PerUser {
        return None;
    }
    let messages: [&'static str; 5] = if spec.mode == Mode::Pool {
        [
            "mode pool does not take slots",
            "mode pool does not take pre-initialise",
            "mode pool does not take max-instances",
            "mode pool does not take heartbeat-timeout",
            "mode pool does not take max-lifetime",
        ]
    } else {
        [
            "mode single does not take slots",
            "mode single does not take pre-initialise",
            "mode single does not take max-instances",
            "mode single does not take heartbeat-timeout",
            "mode single does not take max-lifetime",
        ]
    };
    let set = [
        spec.slots.is_some(),
        spec.pre_initialise.is_some(),
        spec.max_instances.is_some(),
        spec.heartbeat_timeout.is_some(),
        spec.max_lifetime.is_some(),
    ];
    set.iter()
        .position(|present| *present)
        .map(|index| messages[index])
}

fn trimmed(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn milliseconds(value: i64) -> Duration {
    Duration::from_millis(u64::try_from(value).unwrap_or(0))
}

fn lifetime_text(minutes: i64) -> String {
    if minutes < 0 {
        "unlimited".to_string()
    } else {
        format!("{minutes}min")
    }
}

/// What a configuration says, in a shape a script reads as easily as a person.
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    /// The file, as it was named on the command line.
    pub config: String,
    pub settings: SettingsSummary,
    pub specs: Vec<SpecSummary>,
    pub backend: &'static str,
    pub store: &'static str,
    pub listen: String,
}

/// The settings of the proxy section, as the server would apply them.
#[derive(Debug, Clone, Serialize)]
pub struct SettingsSummary {
    pub heartbeat_rate: i64,
    pub heartbeat_timeout: i64,
    /// In milliseconds.
    pub cleanup_interval: i64,
    pub idle_cleanup: bool,
    pub container_wait_time: i64,
    pub default_max_instances: i64,
    /// In minutes. -1 is unlimited.
    pub default_proxy_max_lifetime: i64,
}

/// One app definition, with the limits the server would apply.
#[derive(Debug, Clone, Serialize)]
pub struct SpecSummary {
    pub id: String,
    pub image: String,
    pub max_instances: u32,
    /// In milliseconds.
    pub heartbeat_timeout: i64,
    /// In minutes. None is unlimited.
    pub max_lifetime: Option<i64>,
    pub display_name: Option<String>,
    pub container_port: Option<u16>,
    pub slots: Option<u32>,
    pub pre_initialise: Option<u32>,
    /// How many environment variables the container gets.
    pub env: usize,
    /// How many volumes the container gets.
    pub volumes: usize,
    pub network: Option<String>,
    pub command: Option<Vec<String>>,
    pub access: Vec<String>,
    pub access_groups: Vec<String>,
    /// `single` for a definition that serves everybody from one container
    /// and `pool` for one that serves everybody from several. Left out for
    /// one container per user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<&'static str>,
    /// How many containers a pool keeps running. Left out unless the
    /// definition is a pool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replicas: Option<u32>,
    /// Which container of a pool serves a request: `sticky`,
    /// `round-robin` or `least-connections`. Left out unless the
    /// definition is a pool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_balancing: Option<&'static str>,
    /// Whether the application opens without signing in. Left out when it
    /// does not.
    #[serde(skip_serializing_if = "is_false")]
    pub public: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Summary {
    /// The lines \`appproxyd check\` prints.
    pub fn to_text(&self) -> String {
        let settings = &self.settings;
        let mut lines = vec![
            format!("config: {}", self.config),
            format!(
                "settings: heartbeat-rate={}ms heartbeat-timeout={}ms cleanup-interval={}ms idle-cleanup={} container-wait-time={}ms default-max-instances={} default-proxy-max-lifetime={}",
                settings.heartbeat_rate,
                settings.heartbeat_timeout,
                settings.cleanup_interval,
                if settings.idle_cleanup { "on" } else { "off" },
                settings.container_wait_time,
                settings.default_max_instances,
                lifetime_text(settings.default_proxy_max_lifetime),
            ),
            format!("specs: {}", self.specs.len()),
        ];
        for spec in &self.specs {
            let lifetime = match spec.max_lifetime {
                Some(minutes) => format!("{minutes}min"),
                None => "unlimited".to_string(),
            };
            let mut line = format!(
                "spec {}: image={} max-instances={} heartbeat-timeout={}ms max-lifetime={lifetime} display-name={}",
                spec.id,
                spec.image,
                spec.max_instances,
                spec.heartbeat_timeout,
                spec.display_name.as_deref().unwrap_or("-"),
            );
            // What the definition sets beyond the basics is appended, so that a
            // definition that sets nothing extra prints as it always has.
            if let Some(port) = spec.container_port {
                line.push_str(&format!(" container-port={port}"));
            }
            if let Some(slots) = spec.slots {
                line.push_str(&format!(" slots={slots}"));
            }
            if let Some(pre_initialise) = spec.pre_initialise {
                line.push_str(&format!(" pre-initialise={pre_initialise}"));
            }
            if spec.env > 0 {
                line.push_str(&format!(" env={}", spec.env));
            }
            if spec.volumes > 0 {
                line.push_str(&format!(" volumes={}", spec.volumes));
            }
            if let Some(network) = &spec.network {
                line.push_str(&format!(" network={network}"));
            }
            if let Some(command) = &spec.command {
                line.push_str(&format!(" command={}", command.join(" ")));
            }
            if !spec.access.is_empty() {
                line.push_str(&format!(" access={}", spec.access.join(",")));
            }
            if !spec.access_groups.is_empty() {
                line.push_str(&format!(" access-groups={}", spec.access_groups.join(",")));
            }
            if let Some(mode) = spec.mode {
                line.push_str(&format!(" mode={mode}"));
            }
            if let Some(replicas) = spec.replicas {
                line.push_str(&format!(" replicas={replicas}"));
            }
            if let Some(how) = spec.load_balancing {
                line.push_str(&format!(" load-balancing={how}"));
            }
            if spec.public {
                line.push_str(" public");
            }
            lines.push(line);
        }
        lines.push(format!("backend: {}", self.backend));
        lines.push(format!("store: {}", self.store));
        lines.push(format!("listen: {}", self.listen));
        lines.push("ok".to_string());
        let mut report = lines.join("\n");
        report.push('\n');
        report
    }

    /// The same, as JSON.
    pub fn to_json(&self) -> String {
        let mut json = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string());
        json.push('\n');
        json
    }
}

/// The keys each section reads. A key that is not here is reported, so that a
/// misspelling does not pass unnoticed. Add a key here when one is added to
/// the struct beside it.
const TOP_KEYS: &[&str] = &["server", "proxy"];
const SERVER_KEYS: &[&str] = &[
    "port",
    "bind-address",
    "secure-cookies",
    "metrics-public",
    "frame-ancestors",
    "public-dir",
    "frontend",
];
const PROXY_KEYS: &[&str] = &[
    "specs",
    "heartbeat-rate",
    "heartbeat-timeout",
    "container-wait-time",
    "default-max-instances",
    "default-proxy-max-lifetime",
    "title",
    "backend",
    "docker",
    "kubernetes",
    "store",
    "store-path",
    "users",
    "oidc",
    "session-timeout",
];
const DOCKER_KEYS: &[&str] = &["host", "published-host", "network"];
const KUBERNETES_KEYS: &[&str] = &[
    "base-url",
    "namespace",
    "service-domain",
    "token-file",
    "ca-file",
    "image-pull-policy",
    "service-account",
];
const USER_KEYS: &[&str] = &["name", "password", "password-sha256", "groups", "admin"];
const OIDC_KEYS: &[&str] = &[
    "issuer",
    "client-id",
    "client-secret",
    "redirect-uri",
    "username-claim",
    "groups-claim",
    "admin-claim",
    "admin-value",
];
const SPEC_KEYS: &[&str] = &[
    "id",
    "display-name",
    "container-image",
    "max-instances",
    "heartbeat-timeout",
    "max-lifetime",
    "container-port",
    "container-env",
    "container-labels",
    "volumes",
    "network",
    "command",
    "slots",
    "pre-initialise",
    "access",
    "access-groups",
    "mode",
    "replicas",
    "load-balancing",
    "public",
];

/// The keys of a configuration file that this version does not read, as paths
/// such as \`proxy.specs[0].containerimage\`.
pub fn unknown_keys(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(value) = serde_yaml_ng::from_str::<serde_yaml_ng::Value>(text) else {
        return out;
    };
    let Some(root) = value.as_mapping() else {
        return out;
    };
    report_unknown(root, "", TOP_KEYS, &mut out);
    if let Some(section) = field(root, "server") {
        report_unknown_section(section, "server", SERVER_KEYS, &mut out);
    }
    let Some(proxy) = field(root, "proxy").and_then(serde_yaml_ng::Value::as_mapping) else {
        return out;
    };
    report_unknown(proxy, "proxy", PROXY_KEYS, &mut out);
    for (name, known) in [
        ("docker", DOCKER_KEYS),
        ("kubernetes", KUBERNETES_KEYS),
        ("oidc", OIDC_KEYS),
    ] {
        if let Some(section) = field(proxy, name) {
            report_unknown_section(section, &format!("proxy.{name}"), known, &mut out);
        }
    }
    for (name, known) in [("specs", SPEC_KEYS), ("users", USER_KEYS)] {
        let items = field(proxy, name).and_then(serde_yaml_ng::Value::as_sequence);
        for (index, item) in items.into_iter().flatten().enumerate() {
            report_unknown_section(item, &format!("proxy.{name}[{index}]"), known, &mut out);
        }
    }
    out
}

fn field<'a>(mapping: &'a serde_yaml_ng::Mapping, name: &str) -> Option<&'a serde_yaml_ng::Value> {
    mapping.get(serde_yaml_ng::Value::String(name.to_string()))
}

fn report_unknown_section(
    value: &serde_yaml_ng::Value,
    path: &str,
    known: &[&str],
    out: &mut Vec<String>,
) {
    if let Some(mapping) = value.as_mapping() {
        report_unknown(mapping, path, known, out);
    }
}

fn report_unknown(
    mapping: &serde_yaml_ng::Mapping,
    path: &str,
    known: &[&str],
    out: &mut Vec<String>,
) {
    for key in mapping.keys() {
        let Some(name) = key.as_str() else { continue };
        if !known.contains(&name) {
            out.push(if path.is_empty() {
                name.to_string()
            } else {
                format!("{path}.{name}")
            });
        }
    }
}

impl Config {
    /// Read a configuration file's text and refuse it when it is not usable.
    pub fn from_yaml(text: &str) -> Result<Self, ConfigError> {
        Self::parse(text).map(|(config, _)| config)
    }

    /// Read a configuration file's text, and also say which keys of it this
    /// version does not read. A file that is refused has no warnings to
    /// report: there is nothing to warn about in a file that is not used.
    pub fn parse(text: &str) -> Result<(Self, Vec<String>), ConfigError> {
        let config: Self = serde_yaml_ng::from_str(text)
            .map_err(|error| ConfigError::Invalid(error.to_string()))?;
        config.validate()?;
        Ok((config, unknown_keys(text)))
    }

    fn validate(&self) -> Result<(), ConfigError> {
        // One directive only: a semicolon or a line break would let the value
        // carry a second one.
        if let Some(value) = &self.server.frame_ancestors
            && (value.contains(';') || value.contains('\n') || value.contains('\r'))
        {
            return Err(ConfigError::BadSetting(
                "frame-ancestors must not hold a semicolon or a line break",
            ));
        }
        let proxy = &self.proxy;
        if proxy.heartbeat_rate <= 0 {
            return Err(ConfigError::BadSetting(
                "heartbeat-rate must be greater than 0",
            ));
        }
        if proxy.heartbeat_timeout < 0 {
            return Err(ConfigError::BadSetting(
                "heartbeat-timeout must not be negative",
            ));
        }
        if proxy.container_wait_time < 0 {
            return Err(ConfigError::BadSetting(
                "container-wait-time must not be negative",
            ));
        }
        if proxy.default_max_instances < 1 {
            return Err(ConfigError::BadSetting(
                "default-max-instances must be at least 1",
            ));
        }
        if proxy.default_max_instances > MAX_INSTANCES_LIMIT {
            return Err(ConfigError::BadSetting(
                "default-max-instances must be at most 4294967295",
            ));
        }
        if proxy.default_proxy_max_lifetime < -1 {
            return Err(ConfigError::BadSetting(
                "default-proxy-max-lifetime must be -1 or more",
            ));
        }
        if proxy.store == Store::Sqlite && trimmed(&proxy.store_path).is_none() {
            return Err(ConfigError::BadSetting(
                "store-path is needed when store is sqlite",
            ));
        }
        if proxy.oidc.is_some() && !proxy.users.is_empty() {
            return Err(ConfigError::BadSetting("users and oidc cannot both be set"));
        }
        if proxy.session_timeout <= 0 {
            return Err(ConfigError::BadSetting(
                "session-timeout must be greater than 0",
            ));
        }
        if let Some(oidc) = &proxy.oidc {
            if oidc.issuer.trim().is_empty() {
                return Err(ConfigError::BadSetting("oidc needs an issuer"));
            }
            if oidc.client_id.trim().is_empty() {
                return Err(ConfigError::BadSetting("oidc needs a client-id"));
            }
            if trimmed(&oidc.redirect_uri).is_none() {
                return Err(ConfigError::BadSetting("oidc needs a redirect-uri"));
            }
        }

        let mut names = HashSet::new();
        for user in &proxy.users {
            let name = user.name.trim();
            if name.is_empty() {
                return Err(ConfigError::BadUser {
                    name: String::new(),
                    what: "a user needs a name",
                });
            }
            if !names.insert(name.to_string()) {
                return Err(ConfigError::BadUser {
                    name: name.to_string(),
                    what: "the name is used twice",
                });
            }
            match (&user.password, &user.password_sha256) {
                (Some(_), Some(_)) => {
                    return Err(ConfigError::BadUser {
                        name: name.to_string(),
                        what: "password and password-sha256 cannot both be set",
                    });
                }
                (None, None) => {
                    return Err(ConfigError::BadUser {
                        name: name.to_string(),
                        what: "a user needs password or password-sha256",
                    });
                }
                (None, Some(digest)) => {
                    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
                        return Err(ConfigError::BadUser {
                            name: name.to_string(),
                            what: "password-sha256 must be 64 hexadecimal characters",
                        });
                    }
                }
                (Some(_), None) => {}
            }
        }

        let mut seen = HashSet::new();
        for (index, spec) in proxy.specs.iter().enumerate() {
            let Some(id) = trimmed(&spec.id) else {
                return Err(ConfigError::NoId(index + 1));
            };
            if !id.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_')
            }) {
                return Err(ConfigError::BadSpec {
                    id: id.to_string(),
                    what: "id may only hold letters, digits, dots, dashes and underscores",
                });
            }
            if !seen.insert(id.to_string()) {
                return Err(ConfigError::DuplicateId(id.to_string()));
            }
            if trimmed(&spec.container_image).is_none() {
                return Err(ConfigError::NoImage(id.to_string()));
            }
            // A definition whose containers serve everybody is always on:
            // what counts containers and when they go has no meaning for it.
            // This is checked before the rules of those settings, so that the
            // message says what is really wrong.
            if let Some(what) = always_on_clash(spec) {
                return Err(ConfigError::BadSpec {
                    id: id.to_string(),
                    what,
                });
            }
            if spec.public {
                // A visitor who is not signed in must not be able to start
                // containers, and must not be able to reach one that belongs
                // to somebody: only containers that serve everybody are open
                // to them, and they have nobody to be restricted to.
                if spec.mode == Mode::PerUser {
                    return Err(ConfigError::BadSpec {
                        id: id.to_string(),
                        what: "public needs mode single or pool",
                    });
                }
                if !spec.access.is_empty() || !spec.access_groups.is_empty() {
                    return Err(ConfigError::BadSpec {
                        id: id.to_string(),
                        what: "public does not take access or access-groups",
                    });
                }
            }
            match spec.mode {
                Mode::Pool => match spec.replicas {
                    None => {
                        return Err(ConfigError::BadSpec {
                            id: id.to_string(),
                            what: "mode pool needs replicas of at least 2",
                        });
                    }
                    Some(replicas) if replicas < 2 => {
                        return Err(ConfigError::BadSpec {
                            id: id.to_string(),
                            what: "replicas must be at least 2",
                        });
                    }
                    Some(replicas) if replicas > MAX_INSTANCES_LIMIT => {
                        return Err(ConfigError::BadSpec {
                            id: id.to_string(),
                            what: "replicas must be at most 4294967295",
                        });
                    }
                    Some(_) => {}
                },
                Mode::Single | Mode::PerUser => {
                    if spec.replicas.is_some() {
                        return Err(ConfigError::BadSpec {
                            id: id.to_string(),
                            what: "replicas needs mode pool",
                        });
                    }
                    if spec.load_balancing.is_some() {
                        return Err(ConfigError::BadSpec {
                            id: id.to_string(),
                            what: "load-balancing needs mode pool",
                        });
                    }
                }
            }
            if let Some(max) = spec.max_instances {
                if max < 1 {
                    return Err(ConfigError::BadSpec {
                        id: id.to_string(),
                        what: "max-instances must be at least 1",
                    });
                }
                if max > MAX_INSTANCES_LIMIT {
                    return Err(ConfigError::BadSpec {
                        id: id.to_string(),
                        what: "max-instances must be at most 4294967295",
                    });
                }
            }
            if let Some(timeout) = spec.heartbeat_timeout
                && timeout < 0
            {
                return Err(ConfigError::BadSpec {
                    id: id.to_string(),
                    what: "heartbeat-timeout must not be negative",
                });
            }
            if let Some(lifetime) = spec.max_lifetime
                && lifetime < -1
            {
                return Err(ConfigError::BadSpec {
                    id: id.to_string(),
                    what: "max-lifetime must be -1 or more",
                });
            }
            if let Some(port) = spec.container_port
                && !(1..=65_535).contains(&port)
            {
                return Err(ConfigError::BadSpec {
                    id: id.to_string(),
                    what: "container-port must be between 1 and 65535",
                });
            }
            if let Some(slots) = spec.slots
                && slots < 1
            {
                return Err(ConfigError::BadSpec {
                    id: id.to_string(),
                    what: "slots must be at least 1",
                });
            }
            if let Some(pre_initialise) = spec.pre_initialise {
                if pre_initialise < 0 {
                    return Err(ConfigError::BadSpec {
                        id: id.to_string(),
                        what: "pre-initialise must not be negative",
                    });
                }
                if pre_initialise > 0 && spec.slots.unwrap_or(1) < 2 {
                    return Err(ConfigError::BadSpec {
                        id: id.to_string(),
                        what: "pre-initialise needs slots of at least 2",
                    });
                }
            }
        }
        Ok(())
    }

    /// The heartbeat rule of the engine, from the settings.
    pub fn heartbeat(&self) -> HeartbeatConfig {
        HeartbeatConfig::new(
            milliseconds(self.proxy.heartbeat_rate),
            milliseconds(self.proxy.heartbeat_timeout),
        )
    }

    /// How long a starting container is given to answer.
    pub fn container_wait_time(&self) -> Duration {
        milliseconds(self.proxy.container_wait_time)
    }

    /// The dispatch rule of the engine: one instance per user, per app.
    pub fn dispatcher(&self) -> OnePerUser {
        OnePerUser {
            default_max_instances: u32::try_from(self.proxy.default_max_instances).unwrap_or(1),
            max_total_instances: None,
        }
    }

    /// The title of the page that lists the applications.
    pub fn title(&self) -> &str {
        trimmed(&self.proxy.title).unwrap_or("Applications")
    }

    /// How long a session lasts without being used.
    pub fn session_timeout(&self) -> Duration {
        Duration::from_secs(u64::try_from(self.proxy.session_timeout).unwrap_or(0) * 60)
    }

    /// Whether the session cookie is only sent over HTTPS.
    pub fn secure_cookies(&self) -> bool {
        self.server.secure_cookies
    }

    /// Whether /metrics may be read without signing in.
    pub fn metrics_public(&self) -> bool {
        self.server.metrics_public
    }

    /// Who may put the pages of this server in a frame.
    pub fn frame_ancestors(&self) -> Option<&str> {
        trimmed(&self.server.frame_ancestors)
    }

    /// The address the server listens on.
    pub fn listen(&self) -> String {
        format!("{}:{}", self.server.bind_address, self.server.port)
    }

    /// The app definitions in the engine's words.
    ///
    /// max-lifetime is resolved here, because the engine reads "no limit"
    /// where the file may leave the setting to the server.
    pub fn to_engine(&self) -> Vec<ProxySpec> {
        self.proxy
            .specs
            .iter()
            .map(|spec| {
                let lifetime = spec
                    .max_lifetime
                    .unwrap_or(self.proxy.default_proxy_max_lifetime);
                ProxySpec {
                    id: trimmed(&spec.id).unwrap_or_default().to_string(),
                    display_name: trimmed(&spec.display_name).map(str::to_string),
                    container_image: trimmed(&spec.container_image)
                        .unwrap_or_default()
                        .to_string(),
                    max_instances: spec.max_instances.and_then(|max| u32::try_from(max).ok()),
                    heartbeat_timeout: spec.heartbeat_timeout.map(milliseconds),
                    max_lifetime: (lifetime >= 0)
                        .then(|| Duration::from_secs(u64::try_from(lifetime).unwrap_or(0) * 60)),
                    container_port: spec
                        .container_port
                        .and_then(|port| u16::try_from(port).ok()),
                    host_port: None,
                    env: spec.container_env.clone(),
                    labels: spec.container_labels.clone(),
                    volumes: spec.volumes.clone(),
                    network: trimmed(&spec.network).map(str::to_string),
                    command: spec.command.clone(),
                    slots: spec.slots.and_then(|slots| u32::try_from(slots).ok()),
                    pre_initialise: spec
                        .pre_initialise
                        .and_then(|count| u32::try_from(count).ok()),
                    single: spec.mode != Mode::PerUser,
                    replicas: spec.replicas.and_then(|count| u32::try_from(count).ok()),
                    load_balancing: effective_load_balancing(spec),
                }
            })
            .collect()
    }

    /// Who may use which app.
    pub fn access_rules(&self) -> Vec<AccessRule> {
        self.proxy
            .specs
            .iter()
            .map(|spec| AccessRule {
                spec_id: trimmed(&spec.id).unwrap_or_default().to_string(),
                users: spec.access.clone(),
                groups: spec.access_groups.clone(),
            })
            .collect()
    }

    /// What the configuration says, in a shape a script reads as easily as a
    /// person.
    pub fn summary(&self, path: &str) -> Summary {
        let proxy = &self.proxy;
        let heartbeat = self.heartbeat();
        let dispatcher = self.dispatcher();
        let specs = self
            .to_engine()
            .into_iter()
            .zip(self.proxy.specs.iter())
            .map(|(spec, definition)| SpecSummary {
                id: spec.id,
                image: spec.container_image,
                max_instances: spec
                    .max_instances
                    .unwrap_or(dispatcher.default_max_instances),
                heartbeat_timeout: spec
                    .heartbeat_timeout
                    .unwrap_or(heartbeat.timeout)
                    .as_millis() as i64,
                max_lifetime: spec
                    .max_lifetime
                    .map(|duration| (duration.as_secs() / 60) as i64),
                display_name: spec.display_name,
                container_port: spec.container_port,
                slots: spec.slots,
                pre_initialise: spec.pre_initialise,
                env: spec.env.len(),
                volumes: spec.volumes.len(),
                network: spec.network,
                command: spec.command,
                access: definition.access.clone(),
                access_groups: definition.access_groups.clone(),
                mode: match definition.mode {
                    Mode::PerUser => None,
                    Mode::Single => Some("single"),
                    Mode::Pool => Some("pool"),
                },
                replicas: definition
                    .replicas
                    .and_then(|count| u32::try_from(count).ok()),
                load_balancing: (definition.mode == Mode::Pool)
                    .then(|| load_balancing_name(effective_load_balancing(definition))),
                public: definition.public,
            })
            .collect();
        Summary {
            config: path.to_string(),
            settings: SettingsSummary {
                heartbeat_rate: proxy.heartbeat_rate,
                heartbeat_timeout: proxy.heartbeat_timeout,
                cleanup_interval: heartbeat.cleanup_interval().as_millis() as i64,
                idle_cleanup: heartbeat.idle_cleanup_enabled(),
                container_wait_time: proxy.container_wait_time,
                default_max_instances: i64::from(dispatcher.default_max_instances),
                default_proxy_max_lifetime: proxy.default_proxy_max_lifetime,
            },
            specs,
            backend: proxy.backend.name(),
            store: proxy.store.name(),
            listen: self.listen(),
        }
    }

    /// What appproxyd check prints: one line per setting group and per app,
    /// with the values the server would apply, then ok.
    pub fn report(&self, path: &str) -> String {
        self.summary(path).to_text()
    }

    /// The same, as JSON.
    pub fn report_json(&self, path: &str) -> String {
        self.summary(path).to_json()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = "
proxy:
  specs:
    - id: demo
      container-image: openanalytics/shiny-proxy-demo
";

    #[test]
    fn the_settings_default_to_the_engines_own_heartbeat() {
        let config = Config::from_yaml(MINIMAL).expect("valid");
        assert_eq!(config.heartbeat(), HeartbeatConfig::default());
        assert_eq!(config.dispatcher().default_max_instances, 1);
    }

    #[test]
    fn an_absent_lifetime_resolves_to_the_servers_setting() {
        let config = Config::from_yaml(
            "
proxy:
  default-proxy-max-lifetime: 120
  specs:
    - id: demo
      container-image: image
    - id: other
      container-image: image
      max-lifetime: -1
    - id: third
      container-image: image
      max-lifetime: 60
",
        )
        .expect("valid");
        let specs = config.to_engine();
        assert_eq!(specs[0].max_lifetime, Some(Duration::from_secs(120 * 60)));
        assert_eq!(specs[1].max_lifetime, None);
        assert_eq!(specs[2].max_lifetime, Some(Duration::from_secs(60 * 60)));
    }

    #[test]
    fn keys_this_version_does_not_know_are_ignored() {
        let config = Config::from_yaml(
            "
server:
  port: 8080
proxy:
  title: My apps
  specs:
    - id: demo
      container-image: image
      container-env:
        FOO: bar
",
        )
        .expect("valid");
        assert_eq!(config.proxy.specs.len(), 1);
        assert_eq!(
            config.to_engine()[0].env.get("FOO").map(String::as_str),
            Some("bar")
        );
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let error = Config::from_yaml(
            "
proxy:
  specs:
    - id: demo
      container-image: image
    - id: demo
      container-image: other
",
        )
        .expect_err("refused");
        assert_eq!(error, ConfigError::DuplicateId("demo".to_string()));
    }

    #[test]
    fn a_spec_without_an_image_is_refused() {
        let error = Config::from_yaml("proxy:\n  specs:\n    - id: demo\n").expect_err("refused");
        assert_eq!(error, ConfigError::NoImage("demo".to_string()));
    }

    #[test]
    fn a_spec_without_an_id_names_its_position() {
        let error = Config::from_yaml(
            "
proxy:
  specs:
    - id: demo
      container-image: image
    - container-image: image
",
        )
        .expect_err("refused");
        assert_eq!(error, ConfigError::NoId(2));
    }

    #[test]
    fn a_zero_timeout_turns_idle_cleanup_off() {
        let config = Config::from_yaml("proxy:\n  heartbeat-timeout: 0\n").expect("valid");
        assert!(!config.heartbeat().idle_cleanup_enabled());
        assert!(
            config
                .report("application.yml")
                .contains("idle-cleanup=off")
        );
    }

    #[test]
    fn a_display_name_keeps_its_non_ascii_text() {
        let config = Config::from_yaml(
            "
proxy:
  specs:
    - id: demo
      display-name: İstanbul demo
      container-image: image
",
        )
        .expect("valid");
        assert!(
            config
                .report("application.yml")
                .contains("display-name=İstanbul demo")
        );
    }

    #[test]
    fn container_settings_reach_the_engine() {
        let config = Config::from_yaml(
            "
proxy:
  specs:
    - id: demo
      container-image: image
      container-port: 3838
      container-env:
        FOO: bar
      volumes:
        - /data:/srv/data:ro
      network: apps
      command: [R, -e, 'shiny::runApp()']
      slots: 4
      pre-initialise: 2
",
        )
        .expect("valid");
        let spec = &config.to_engine()[0];
        assert_eq!(spec.container_port, Some(3838));
        assert_eq!(spec.volumes, vec!["/data:/srv/data:ro".to_string()]);
        assert_eq!(spec.network.as_deref(), Some("apps"));
        assert_eq!(spec.slots, Some(4));
        assert_eq!(spec.pre_initialise, Some(2));
        let report = config.report("application.yml");
        assert!(report.contains("container-port=3838"), "{report}");
        assert!(report.contains("slots=4 pre-initialise=2"), "{report}");
    }

    #[test]
    fn a_container_port_out_of_range_is_refused() {
        let error = Config::from_yaml(
            "proxy:\n  specs:\n    - id: demo\n      container-image: image\n      container-port: 70000\n",
        )
        .expect_err("refused");
        assert_eq!(
            error,
            ConfigError::BadSpec {
                id: "demo".to_string(),
                what: "container-port must be between 1 and 65535",
            }
        );
    }

    #[test]
    fn pre_initialise_without_slots_is_refused() {
        let error = Config::from_yaml(
            "proxy:\n  specs:\n    - id: demo\n      container-image: image\n      pre-initialise: 1\n",
        )
        .expect_err("refused");
        assert_eq!(
            error,
            ConfigError::BadSpec {
                id: "demo".to_string(),
                what: "pre-initialise needs slots of at least 2",
            }
        );
    }

    #[test]
    fn sqlite_without_a_path_is_refused() {
        let error = Config::from_yaml("proxy:\n  store: sqlite\n").expect_err("refused");
        assert_eq!(
            error,
            ConfigError::BadSetting("store-path is needed when store is sqlite")
        );
    }

    #[test]
    fn a_user_needs_a_name_and_a_password() {
        let error = Config::from_yaml(
            "proxy:\n  users:\n    - name: alice\n  specs:\n    - id: demo\n      container-image: image\n",
        )
        .expect_err("refused");
        assert_eq!(
            error,
            ConfigError::BadUser {
                name: "alice".to_string(),
                what: "a user needs password or password-sha256",
            }
        );

        let error =
            Config::from_yaml("proxy:\n  users:\n    - name: alice\n      password-sha256: nope\n")
                .expect_err("refused");
        assert_eq!(
            error,
            ConfigError::BadUser {
                name: "alice".to_string(),
                what: "password-sha256 must be 64 hexadecimal characters",
            }
        );
    }

    #[test]
    fn a_provider_needs_an_issuer_a_client_and_a_redirect() {
        let error = Config::from_yaml("proxy:\n  oidc:\n    issuer: https://login.example.com\n")
            .expect_err("refused");
        assert_eq!(error, ConfigError::BadSetting("oidc needs a client-id"));

        let error = Config::from_yaml(
            "proxy:\n  oidc:\n    issuer: https://login.example.com\n    client-id: app\n",
        )
        .expect_err("refused");
        assert_eq!(error, ConfigError::BadSetting("oidc needs a redirect-uri"));
    }

    #[test]
    fn the_session_settings_are_read() {
        let config =
            Config::from_yaml("server:\n  secure-cookies: true\nproxy:\n  session-timeout: 30\n")
                .expect("valid");
        assert_eq!(config.session_timeout(), Duration::from_secs(30 * 60));
        assert!(config.secure_cookies());

        let config = Config::from_yaml("proxy: {}\n").expect("valid");
        assert_eq!(config.session_timeout(), Duration::from_secs(480 * 60));
        assert!(!config.secure_cookies());
    }

    #[test]
    fn an_access_rule_names_who_may_use_an_app() {
        let config = Config::from_yaml(
            "
proxy:
  specs:
    - id: demo
      container-image: image
      access: [alice]
      access-groups: [analysts]
    - id: open
      container-image: image
",
        )
        .expect("valid");
        let rules = config.access_rules();
        assert!(rules[0].allows("alice", &[]));
        assert!(rules[0].allows("bob", &["analysts".to_string()]));
        assert!(!rules[0].allows("bob", &["others".to_string()]));
        assert!(rules[1].allows("bob", &[]));
    }

    const ALL_KEYS_WITH_USERS: &str = "
server:
  port: 9000
  bind-address: 127.0.0.1
  secure-cookies: true
  metrics-public: true
  frame-ancestors: https://example.com
proxy:
  heartbeat-rate: 5000
  heartbeat-timeout: 30000
  container-wait-time: 10000
  default-max-instances: 2
  default-proxy-max-lifetime: 60
  title: Apps
  backend: kubernetes
  store: sqlite
  store-path: /var/lib/appproxy.db
  session-timeout: 30
  docker:
    host: unix:///var/run/docker.sock
    published-host: 127.0.0.1
    network: apps
  kubernetes:
    base-url: https://kubernetes.default.svc
    namespace: apps
    service-domain: cluster.local
    token-file: /var/run/secrets/token
    ca-file: /var/run/secrets/ca.crt
    image-pull-policy: IfNotPresent
    service-account: appproxy
  users:
    - name: alice
      password: secret
      groups: [analysts]
      admin: true
  specs:
    - id: demo
      display-name: Demo
      container-image: image
      max-instances: 3
      heartbeat-timeout: 1000
      max-lifetime: 30
      container-port: 3838
      container-env:
        FOO: bar
      container-labels:
        team: data
      volumes: ['/data:/srv/data:ro']
      network: apps
      command: [R, -e, 'shiny::runApp()']
      slots: 4
      pre-initialise: 2
      access: [alice]
      access-groups: [analysts]
    - id: pool
      container-image: image
      mode: pool
      replicas: 3
      load-balancing: least-connections
      public: true
";

    const ALL_KEYS_WITH_OIDC: &str = "
proxy:
  oidc:
    issuer: https://login.example.com
    client-id: app
    client-secret: secret
    redirect-uri: https://apps.example.com/login/oidc/callback
    username-claim: preferred_username
    groups-claim: groups
    admin-claim: roles
    admin-value: admin
  specs:
    - id: demo
      container-image: image
";

    #[test]
    fn every_key_this_version_reads_is_accepted_without_a_warning() {
        for text in [ALL_KEYS_WITH_USERS, ALL_KEYS_WITH_OIDC] {
            let (config, unknown) = Config::parse(text).expect("valid");
            assert!(unknown.is_empty(), "{unknown:?}");
            assert_eq!(config.proxy.specs.len(), text.matches("- id:").count());
        }
    }

    #[test]
    fn keys_this_version_does_not_read_are_reported_with_their_path() {
        let (config, unknown) = Config::parse(
            "
server:
  port: 8080
  prot: 1
proxy:
  titel: Apps
  docker:
    hosts: unix:///var/run/docker.sock
  users:
    - name: alice
      password: secret
      group: [analysts]
  specs:
    - id: demo
      container-image: image
      containerimage: other
      max-instance: 2
",
        )
        .expect("valid");
        assert_eq!(
            unknown,
            vec![
                "server.prot".to_string(),
                "proxy.titel".to_string(),
                "proxy.docker.hosts".to_string(),
                "proxy.specs[0].containerimage".to_string(),
                "proxy.specs[0].max-instance".to_string(),
                "proxy.users[0].group".to_string(),
            ]
        );
        // The keys that are not read are still ignored.
        assert_eq!(config.proxy.specs[0].max_instances, None);
    }

    #[test]
    fn a_file_that_is_refused_has_no_warnings_to_report() {
        let error = Config::parse("proxy:\n  specs:\n    - id: demo\n").expect_err("refused");
        assert_eq!(error, ConfigError::NoImage("demo".to_string()));
    }

    #[test]
    fn an_id_may_only_hold_letters_digits_dots_dashes_and_underscores() {
        let (config, unknown) =
            Config::parse("proxy:\n  specs:\n    - id: my.app-1_x\n      container-image: image\n")
                .expect("valid");
        assert_eq!(config.proxy.specs[0].id.as_deref(), Some("my.app-1_x"));
        assert!(unknown.is_empty());

        for id in ["my app", "demo/1", "démo", "a+b"] {
            let error = Config::from_yaml(&format!(
                "proxy:\n  specs:\n    - id: '{id}'\n      container-image: image\n"
            ))
            .expect_err("refused");
            assert_eq!(
                error,
                ConfigError::BadSpec {
                    id: id.to_string(),
                    what: "id may only hold letters, digits, dots, dashes and underscores",
                }
            );
        }
    }

    #[test]
    fn the_report_is_the_same_as_text_and_as_json() {
        let config = Config::from_yaml(MINIMAL).expect("valid");
        let text = config.report("application.yml");
        assert_eq!(text, config.summary("application.yml").to_text());
        assert!(text.ends_with("ok\n"), "{text}");

        let json: serde_json::Value =
            serde_json::from_str(&config.report_json("application.yml")).expect("json");
        assert_eq!(json["config"], "application.yml");
        assert_eq!(json["backend"], "docker");
        assert_eq!(json["store"], "memory");
        assert_eq!(json["listen"], "0.0.0.0:8080");
        assert_eq!(json["settings"]["idle_cleanup"], true);
        assert_eq!(json["settings"]["default_max_instances"], 1);
        assert_eq!(json["settings"]["default_proxy_max_lifetime"], -1);
        assert_eq!(json["specs"][0]["id"], "demo");
        assert_eq!(json["specs"][0]["image"], "openanalytics/shiny-proxy-demo");
        assert_eq!(json["specs"][0]["max_instances"], 1);
        assert_eq!(json["specs"][0]["max_lifetime"], serde_json::Value::Null);
        assert_eq!(json["specs"][0]["env"], 0);
    }

    #[test]
    fn a_pool_keeps_several_containers_and_hands_them_out_in_turn() {
        let config = Config::from_yaml(
            "
proxy:
  specs:
    - id: board
      container-image: image
      mode: pool
      replicas: 3
",
        )
        .expect("valid");
        let spec = &config.to_engine()[0];
        assert!(spec.single, "the containers serve everybody");
        assert_eq!(spec.replicas, Some(3));
        assert_eq!(
            spec.load_balancing,
            LoadBalancing::RoundRobin,
            "a pool hands out the next container by default"
        );

        let report = config.report("application.yml");
        assert!(
            report.contains(" mode=pool replicas=3 load-balancing=round-robin"),
            "{report}"
        );
        let json = config.report_json("application.yml");
        assert!(json.contains("\"mode\": \"pool\""), "{json}");
        assert!(json.contains("\"replicas\": 3"), "{json}");
    }

    #[test]
    fn a_pool_may_choose_which_container_serves_a_request() {
        for (written, expected) in [
            ("sticky", LoadBalancing::Sticky),
            ("round-robin", LoadBalancing::RoundRobin),
            ("least-connections", LoadBalancing::LeastConnections),
        ] {
            let config = Config::from_yaml(&format!(
                "proxy:\n  specs:\n    - id: board\n      container-image: image\n      mode: pool\n      replicas: 2\n      load-balancing: {written}\n"
            ))
            .expect("valid");
            assert_eq!(config.to_engine()[0].load_balancing, expected);
            assert!(
                config
                    .report("application.yml")
                    .contains(&format!(" load-balancing={written}")),
                "{written}"
            );
        }
    }

    #[test]
    fn a_pool_needs_replicas_and_takes_nothing_that_counts_containers() {
        for (extra, message) in [
            ("", "mode pool needs replicas of at least 2"),
            ("      replicas: 1\n", "replicas must be at least 2"),
            (
                "      replicas: 2\n      slots: 2\n",
                "mode pool does not take slots",
            ),
            (
                "      replicas: 2\n      max-instances: 2\n",
                "mode pool does not take max-instances",
            ),
        ] {
            let text = format!(
                "proxy:\n  specs:\n    - id: board\n      container-image: image\n      mode: pool\n{extra}"
            );
            let error = Config::from_yaml(&text).expect_err("refused");
            assert!(
                error.to_string().contains(message),
                "{extra:?} is refused as {message}: {error}"
            );
        }
    }

    #[test]
    fn replicas_and_load_balancing_need_a_pool() {
        for (extra, message) in [
            ("      replicas: 2\n", "replicas needs mode pool"),
            (
                "      load-balancing: sticky\n",
                "load-balancing needs mode pool",
            ),
        ] {
            let text =
                format!("proxy:\n  specs:\n    - id: board\n      container-image: image\n{extra}");
            let error = Config::from_yaml(&text).expect_err("refused");
            assert!(
                error.to_string().contains(message),
                "{extra:?} is refused as {message}: {error}"
            );
        }
    }

    #[test]
    fn a_public_application_is_one_that_serves_everybody() {
        let config = Config::from_yaml(
            "proxy:\n  specs:\n    - id: board\n      container-image: image\n      mode: single\n      public: true\n",
        )
        .expect("valid");
        assert!(config.proxy.specs[0].public);
        assert!(
            config.report("application.yml").contains(" public"),
            "{:?}",
            config.report("application.yml")
        );
        assert!(
            config
                .report_json("application.yml")
                .contains("\"public\": true")
        );

        for (mode, extra, message) in [
            ("", "", "public needs mode single or pool"),
            (
                "      mode: single\n",
                "      access: [alice]\n",
                "public does not take access or access-groups",
            ),
        ] {
            let text = format!(
                "proxy:\n  specs:\n    - id: board\n      container-image: image\n      public: true\n{mode}{extra}"
            );
            let error = Config::from_yaml(&text).expect_err("refused");
            assert!(
                error.to_string().contains(message),
                "{extra:?} is refused as {message}: {error}"
            );
        }
    }

    #[test]
    fn frame_ancestors_is_one_directive_or_nothing() {
        let config =
            Config::from_yaml("server:\n  frame-ancestors: \"'self' https://example.com\"\n")
                .expect("valid");
        assert_eq!(config.frame_ancestors(), Some("'self' https://example.com"));

        let config = Config::from_yaml("server:\n  frame-ancestors: \"  \"\n").expect("valid");
        assert_eq!(config.frame_ancestors(), None, "blank sends no header");

        for value in ["'self'; script-src 'none'", "'self'\\nX: y"] {
            let error = Config::from_yaml(&format!("server:\n  frame-ancestors: \"{value}\"\n"))
                .expect_err("refused");
            assert_eq!(
                error,
                ConfigError::BadSetting(
                    "frame-ancestors must not hold a semicolon or a line break"
                )
            );
        }
    }
}
