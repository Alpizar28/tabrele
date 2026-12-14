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

/// Local daemon control-plane settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonConfig {
    #[serde(default = "default_bind_host")]
    pub bind_host: String,
    #[serde(default = "default_daemon_port")]
    pub port: u16,
    #[serde(default = "default_true")]
    pub allow_offline_fallback: bool,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            bind_host: default_bind_host(),
            port: default_daemon_port(),
            allow_offline_fallback: true,
        }
    }
}

/// Upstream adapter settings (pinned to `anomalyco/browse` by default).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpstreamConfig {
    #[serde(default = "default_adapter_kind")]
    pub adapter: String,
    #[serde(default = "default_browse_port")]
    pub browse_relay_port: u16,
    #[serde(default)]
    pub browse_binary_path: Option<String>,
}

impl Default for UpstreamConfig {
    fn default() -> Self {
        Self {
            adapter: default_adapter_kind(),
            browse_relay_port: default_browse_port(),
            browse_binary_path: None,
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
    19988
}

fn default_adapter_kind() -> String {
    "browse".to_string()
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

    /// Validates profile uniqueness, preferred-default uniqueness, quotas, and routing integrity.
    pub fn validate(&self) -> Result<(), TabReleError> {
        if self.quotas.max_tabs_per_agent == 0 || self.quotas.max_tabs_global == 0 {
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
max_tabs_per_agent = 4
max_tabs_global = 12
idle_ttl_secs = 600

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
