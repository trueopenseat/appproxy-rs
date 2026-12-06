//! The configuration file `appproxyd` reads, and what it makes of it.
//!
//! The keys are the ones of a ShinyProxy `application.yml`: `proxy.specs`
//! and the settings around it, in kebab-case. Keys this version does not know
//! are ignored, so a configuration written for a fuller server still loads.

use containerproxy::dispatcher::OnePerUser;
use containerproxy::heartbeat::HeartbeatConfig;
use containerproxy::model::ProxySpec;
use serde::Deserialize;
use std::collections::HashSet;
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
    /// One setting of the `proxy` section is out of range.
    BadSetting(&'static str),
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

/// The whole file. Only the `proxy` section is read.
#[derive(Debug, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub proxy: ProxySection,
}

/// The `proxy` section: the app definitions and the settings around them.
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
    /// `-1` is unlimited.
    #[serde(default = "default_max_lifetime")]
    pub default_proxy_max_lifetime: i64,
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
        }
    }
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
    /// In minutes. `-1` is unlimited.
    #[serde(default)]
    pub max_lifetime: Option<i64>,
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

impl Config {
    /// Read a configuration file's text and refuse it when it is not usable.
    pub fn from_yaml(text: &str) -> Result<Self, ConfigError> {
        let config: Self =
            serde_yaml::from_str(text).map_err(|error| ConfigError::Invalid(error.to_string()))?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), ConfigError> {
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

        let mut seen = HashSet::new();
        for (index, spec) in proxy.specs.iter().enumerate() {
            let Some(id) = trimmed(&spec.id) else {
                return Err(ConfigError::NoId(index + 1));
            };
            if !seen.insert(id.to_string()) {
                return Err(ConfigError::DuplicateId(id.to_string()));
            }
            if trimmed(&spec.container_image).is_none() {
                return Err(ConfigError::NoImage(id.to_string()));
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

    /// The dispatch rule of the engine: one instance per user, per app.
    pub fn dispatcher(&self) -> OnePerUser {
        OnePerUser {
            default_max_instances: u32::try_from(self.proxy.default_max_instances).unwrap_or(1),
            max_total_instances: None,
        }
    }

    /// The app definitions in the engine's words.
    ///
    /// `max-lifetime` is resolved here, because the engine reads "no limit"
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
                }
            })
            .collect()
    }

    /// What `appproxyd check` prints: one line per setting group and per app,
    /// with the values the server would apply, then `ok`.
    pub fn report(&self, path: &str) -> String {
        let proxy = &self.proxy;
        let heartbeat = self.heartbeat();
        let dispatcher = self.dispatcher();
        let specs = self.to_engine();
        let mut lines = vec![
            format!("config: {path}"),
            format!(
                "settings: heartbeat-rate={}ms heartbeat-timeout={}ms cleanup-interval={}ms idle-cleanup={} container-wait-time={}ms default-max-instances={} default-proxy-max-lifetime={}",
                proxy.heartbeat_rate,
                proxy.heartbeat_timeout,
                heartbeat.cleanup_interval().as_millis(),
                if heartbeat.idle_cleanup_enabled() {
                    "on"
                } else {
                    "off"
                },
                proxy.container_wait_time,
                dispatcher.default_max_instances,
                lifetime_text(proxy.default_proxy_max_lifetime),
            ),
            format!("specs: {}", specs.len()),
        ];
        for spec in &specs {
            let max_instances = spec
                .max_instances
                .unwrap_or(dispatcher.default_max_instances);
            let timeout = spec.heartbeat_timeout.unwrap_or(heartbeat.timeout);
            let lifetime = match spec.max_lifetime {
                Some(duration) => format!("{}min", duration.as_secs() / 60),
                None => "unlimited".to_string(),
            };
            lines.push(format!(
                "spec {}: image={} max-instances={max_instances} heartbeat-timeout={}ms max-lifetime={lifetime} display-name={}",
                spec.id,
                spec.container_image,
                timeout.as_millis(),
                spec.display_name.as_deref().unwrap_or("-"),
            ));
        }
        lines.push("ok".to_string());
        let mut report = lines.join("\n");
        report.push('\n');
        report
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
}
