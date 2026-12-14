use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::TabReleError;
use crate::profile::{ProfileAlias, ProfileSpec};
use crate::routing::{DomainRouter, DomainRule};
use crate::tabs::TabQuotaConfig;

/// Root declarative configuration loaded from `tabrele.toml`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TabReleConfig {
    #[serde(default)]
    pub daemon: DaemonConfig,
    #[serde(default)]
    pub quotas: TabQuotaConfig,
    #[serde(default)]
    pub upstream: UpstreamConfig,
    #[serde(default)]
    pub profiles: Vec<ProfileSpec>,
    #[serde(default)]
    pub routing: Vec<DomainRule>,
}

/// Local daemon control-plane and security settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonConfig {
    #[serde(default = "default_bind_host")]
    pub bind_host: String,
    #[serde(default = "default_daemon_port")]
    pub port: u16,
    #[serde(default)]
    pub socket_path: Option<String>,
    #[serde(default)]
    pub token_path: Option<String>,
    /// Never silently switch to another profile when a requested profile is offline (false by default).
    #[serde(default)]
    pub allow_offline_fallback: bool,
    #[serde(default = "default_rate_limit_per_min")]
    pub rate_limit_per_min: u32,
    #[serde(default = "default_request_timeout_secs")]
    pub request_timeout_secs: u64,
    #[serde(default = "default_max_response_bytes")]
    pub max_response_bytes: usize,
    #[serde(default = "default_log_max_bytes")]
    pub log_max_bytes: u64,
    #[serde(default = "default_log_max_files")]
    pub log_max_files: usize,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            bind_host: default_bind_host(),
            port: default_daemon_port(),
            socket_path: None,
            token_path: None,
            allow_offline_fallback: false,
            rate_limit_per_min: default_rate_limit_per_min(),
            request_timeout_secs: default_request_timeout_secs(),
            max_response_bytes: default_max_response_bytes(),
            log_max_bytes: default_log_max_bytes(),
            log_max_files: default_log_max_files(),
        }
    }
}

/// Upstream adapter settings (pinned to `anomalyco/browse` by default).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpstreamConfig {
    #[serde(default = "default_adapter_kind")]
    pub adapter: String,
    /// Dedicated port for TabRele-supervised `browse serve` (19989 avoids user global relay bypass).
    #[serde(default = "default_browse_port")]
    pub browse_relay_port: u16,
    #[serde(default)]
    pub browse_binary_path: Option<String>,
    #[serde(default = "default_true")]
    pub auto_start_relay: bool,
}

impl Default for UpstreamConfig {
    fn default() -> Self {
        Self {
            adapter: default_adapter_kind(),
            browse_relay_port: default_browse_port(),
            browse_binary_path: None,
            auto_start_relay: true,
        }
    }
}

fn default_bind_host() -> String {
    "127.0.0.1".to_string()
}
fn default_daemon_port() -> u16 {
    19880
}
fn default_browse_port() -> u16 {
    19989
}
fn default_adapter_kind() -> String {
    "browse".to_string()
}
fn default_rate_limit_per_min() -> u32 {
    120
}
fn default_request_timeout_secs() -> u64 {
    30
}
fn default_max_response_bytes() -> usize {
    262_144
}
fn default_log_max_bytes() -> u64 {
    5 * 1024 * 1024
}
fn default_log_max_files() -> usize {
    5
}
fn default_true() -> bool {
    true
}

impl TabReleConfig {
    /// Parses a `TabReleConfig` from TOML text and runs strict domain validation.
    pub fn from_toml_str(input: &str) -> Result<Self, TabReleError> {
        let cfg: Self =
            toml::from_str(input).map_err(|err| TabReleError::ConfigInvalid(err.to_string()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Serializes configuration as formatted TOML.
    pub fn to_toml_pretty(&self) -> Result<String, TabReleError> {
        toml::to_string_pretty(self).map_err(|err| TabReleError::ConfigInvalid(err.to_string()))
    }

    /// Validates profile uniqueness, preferred-default uniqueness, quotas, personal tab safety, and routing integrity.
    pub fn validate(&self) -> Result<(), TabReleError> {
        if !self.quotas.protect_personal_tabs {
            return Err(TabReleError::ConfigInvalid(
                "quotas.protect_personal_tabs is mandatory and cannot be disabled".to_string(),
            ));
        }
        if self.quotas.max_tabs_per_agent == 0
            || self.quotas.max_tabs_per_session == 0
            || self.quotas.max_tabs_per_profile == 0
            || self.quotas.max_tabs_global == 0
        {
            return Err(TabReleError::ConfigInvalid(
                "tab quotas must be >= 1".to_string(),
            ));
        }
        if self.quotas.max_tabs_per_agent > self.quotas.max_tabs_global {
            return Err(TabReleError::ConfigInvalid(
                "max_tabs_per_agent cannot exceed max_tabs_global".to_string(),
            ));
        }
        if self.daemon.bind_host != "127.0.0.1" && self.daemon.bind_host != "::1" {
            return Err(TabReleError::ConfigInvalid(
                "daemon.bind_host must stay on loopback (127.0.0.1 or ::1) for local-first security"
                    .to_string(),
            ));
        }
        if self.daemon.rate_limit_per_min == 0 || self.daemon.max_response_bytes < 1024 {
            return Err(TabReleError::ConfigInvalid(
                "daemon rate_limit_per_min >= 1 and max_response_bytes >= 1024 required"
                    .to_string(),
            ));
        }

        let mut aliases: BTreeSet<ProfileAlias> = BTreeSet::new();
        let mut preferred_count = 0usize;
        for profile in &self.profiles {
            if !aliases.insert(profile.alias.clone()) {
                return Err(TabReleError::ConfigInvalid(format!(
                    "duplicate profile alias '{}'",
                    profile.alias
                )));
            }
            if profile.preferred {
                preferred_count += 1;
            }
        }
        if preferred_count > 1 {
            return Err(TabReleError::ConfigInvalid(
                "at most one profile may be marked preferred = true".to_string(),
            ));
        }

        for rule in &self.routing {
            if !aliases.contains(&rule.profile) {
                return Err(TabReleError::ConfigInvalid(format!(
                    "routing rule '{}' references undeclared profile '{}'",
                    rule.pattern, rule.profile
                )));
            }
        }

        DomainRouter::new(self.routing.clone())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_validates_synthetic_toml() {
        let toml = r#"
[daemon]
bind_host = "127.0.0.1"
port = 19880

[quotas]
max_tabs_per_agent = 3
max_tabs_global = 10
idle_ttl_secs = 900

[[profiles]]
alias = "work"
display_name = "Work Browser"
description = "Corporate email and issue tracker"
tags = ["email", "issues"]
policy = "allow"
preferred = true

[[routing]]
pattern = "*.corp.example.com"
profile = "work"
"#;
        let cfg = TabReleConfig::from_toml_str(toml).unwrap();
        assert_eq!(cfg.profiles.len(), 1);
        assert_eq!(cfg.routing.len(), 1);
        assert!(!cfg.daemon.allow_offline_fallback);
    }

    #[test]
    fn rejects_disabling_personal_tab_protection() {
        let toml = r#"
[quotas]
protect_personal_tabs = false
"#;
        let err = TabReleConfig::from_toml_str(toml).unwrap_err();
        assert!(matches!(err, TabReleError::ConfigInvalid(_)));
    }

    #[test]
    fn rejects_non_loopback_bind_host() {
        let toml = r#"
[daemon]
bind_host = "0.0.0.0"
"#;
        let err = TabReleConfig::from_toml_str(toml).unwrap_err();
        assert!(matches!(err, TabReleError::ConfigInvalid(_)));
    }
}
