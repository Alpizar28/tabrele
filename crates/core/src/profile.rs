use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::TabReleError;

/// Persistent, human-friendly identifier for a browser profile (e.g. `work`, `personal`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProfileAlias(String);

impl ProfileAlias {
    /// Creates a validated `ProfileAlias` (lowercase ASCII alphanumeric, `-`, `_`, 1..=48 chars).
    pub fn new(raw: impl Into<String>) -> Result<Self, TabReleError> {
        let alias = raw.into().trim().to_ascii_lowercase();
        if alias.is_empty() || alias.len() > 48 {
            return Err(TabReleError::InvalidProfileAlias {
                alias,
                reason: "must be between 1 and 48 characters".to_string(),
            });
        }
        if !alias
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(TabReleError::InvalidProfileAlias {
                alias,
                reason: "only lowercase ASCII letters, digits, '-' and '_' are allowed".to_string(),
            });
        }
        Ok(Self(alias))
    }

    /// Returns the canonical alias string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ProfileAlias {
    type Error = TabReleError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<ProfileAlias> for String {
    fn from(value: ProfileAlias) -> Self {
        value.0
    }
}

impl fmt::Display for ProfileAlias {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Security posture enforced for agent operations targeting a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ProfilePolicy {
    /// Agents may navigate and interact within configured limits.
    #[default]
    Allow,
    /// Agents may open/read pages but cannot click, fill, type, upload, or mutate state.
    ReadOnly,
    /// Sensitive actions require explicit user confirmation/handoff.
    Confirm,
    /// Profile is completely off-limits to AI agents.
    Deny,
}

/// Live connection state of a profile via its underlying browser adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionState {
    Connected,
    Reconnecting,
    #[default]
    Disconnected,
}

/// Declarative specification of a browser profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSpec {
    pub alias: ProfileAlias,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Optional upstream adapter identifier (e.g. `chrome-work` in `anomalyco/browse`).
    #[serde(default)]
    pub adapter_browser_id: Option<String>,
    #[serde(default)]
    pub policy: ProfilePolicy,
    /// Marks this profile as the preferred default when no domain rule or explicit alias applies.
    #[serde(default)]
    pub preferred: bool,
}

/// Runtime state of a registered profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub spec: ProfileSpec,
    pub connection: ConnectionState,
    pub last_seen_epoch_secs: Option<u64>,
}

/// Ranked candidate produced by natural-language profile resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileMatch {
    pub alias: ProfileAlias,
    pub display_name: String,
    pub score: u32,
    pub connection: ConnectionState,
    pub policy: ProfilePolicy,
    pub matched_terms: Vec<String>,
}

/// Registry managing multi-profile state, preferred fallback/restore, and natural-language lookup.
#[derive(Debug, Default, Clone)]
pub struct ProfileRegistry {
    profiles: BTreeMap<ProfileAlias, ProfileRecord>,
    preferred_default: Option<ProfileAlias>,
    allow_offline_fallback: bool,
}

impl ProfileRegistry {
    /// Creates an empty `ProfileRegistry`.
    pub fn new(allow_offline_fallback: bool) -> Self {
        Self {
            profiles: BTreeMap::new(),
            preferred_default: None,
            allow_offline_fallback,
        }
    }

    /// Registers or updates a profile specification.
    pub fn register(&mut self, spec: ProfileSpec) {
        if spec.preferred {
            self.preferred_default = Some(spec.alias.clone());
        }
        let alias = spec.alias.clone();
        let existing_conn = self
            .profiles
            .get(&alias)
            .map(|r| (r.connection, r.last_seen_epoch_secs))
            .unwrap_or((ConnectionState::Disconnected, None));
        self.profiles.insert(
            alias,
            ProfileRecord {
                spec,
                connection: existing_conn.0,
                last_seen_epoch_secs: existing_conn.1,
            },
        );
    }

    /// Updates the connection state of a profile (supporting automatic preferred restore).
    pub fn set_connection(
        &mut self,
        alias: &ProfileAlias,
        state: ConnectionState,
        epoch_secs: Option<u64>,
    ) -> Result<(), TabReleError> {
        let record = self
            .profiles
            .get_mut(alias)
            .ok_or_else(|| TabReleError::ProfileNotFound(alias.to_string()))?;
        record.connection = state;
        if let Some(ts) = epoch_secs {
            record.last_seen_epoch_secs = Some(ts);
        }
        Ok(())
    }

    /// Returns a profile record by alias.
    pub fn get(&self, alias: &ProfileAlias) -> Option<&ProfileRecord> {
        self.profiles.get(alias)
    }

    /// Returns all registered profiles in deterministic alias order.
    pub fn list(&self) -> Vec<&ProfileRecord> {
        self.profiles.values().collect()
    }

    /// Returns the configured preferred default profile alias, if any.
    pub fn preferred_default(&self) -> Option<&ProfileAlias> {
        self.preferred_default.as_ref()
    }

    /// Resolves the active default profile.
    ///
    /// Unlike raw connection-order selection, if the preferred default reconnects after a
    /// temporary outage, it is immediately restored as the active default.
    pub fn resolve_default(&self) -> Result<&ProfileRecord, TabReleError> {
        if let Some(pref) = &self.preferred_default
            && let Some(record) = self.profiles.get(pref)
        {
            if record.spec.policy == ProfilePolicy::Deny {
                return Err(TabReleError::ProfileDenied(pref.to_string()));
            }
            if record.connection == ConnectionState::Connected {
                return Ok(record);
            }
            if !self.allow_offline_fallback {
                return Err(TabReleError::ProfileOffline(pref.to_string()));
            }
        }

        self.profiles
            .values()
            .find(|r| {
                r.connection == ConnectionState::Connected && r.spec.policy != ProfilePolicy::Deny
            })
            .ok_or_else(|| TabReleError::ProfileOffline("default".to_string()))
    }

    /// Resolves a natural-language query (e.g. `"my work email profile"`) to ranked profiles.
    pub fn resolve_natural_language(&self, query: &str) -> Vec<ProfileMatch> {
        let tokens = tokenize(query);
        if tokens.is_empty() {
            return Vec::new();
        }

        let normalized_query = query.trim().to_ascii_lowercase();
        let mut matches = Vec::new();

        for record in self.profiles.values() {
            if record.spec.policy == ProfilePolicy::Deny {
                continue;
            }
            let mut score: u32 = 0;
            let mut matched_terms = BTreeSet::new();

            if record.spec.alias.as_str() == normalized_query {
                score += 100;
                matched_terms.insert(record.spec.alias.as_str().to_string());
            }

            let alias_tokens = tokenize(record.spec.alias.as_str());
            let name_tokens = tokenize(&record.spec.display_name);
            let tag_tokens: BTreeSet<String> =
                record.spec.tags.iter().flat_map(|t| tokenize(t)).collect();
            let desc_tokens = tokenize(&record.spec.description);

            for token in &tokens {
                if alias_tokens.contains(token) {
                    score += 40;
                    matched_terms.insert(token.clone());
                } else if tag_tokens.contains(token) {
                    score += 30;
                    matched_terms.insert(token.clone());
                } else if name_tokens.contains(token) {
                    score += 20;
                    matched_terms.insert(token.clone());
                } else if desc_tokens.contains(token) {
                    score += 10;
                    matched_terms.insert(token.clone());
                }
            }

            if score > 0 {
                if record.connection == ConnectionState::Connected {
                    score += 5;
                }
                if record.spec.preferred {
                    score += 2;
                }
                matches.push(ProfileMatch {
                    alias: record.spec.alias.clone(),
                    display_name: record.spec.display_name.clone(),
                    score,
                    connection: record.connection,
                    policy: record.spec.policy,
                    matched_terms: matched_terms.into_iter().collect(),
                });
            }
        }

        matches.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.alias.cmp(&b.alias)));
        matches
    }
}

fn tokenize(input: &str) -> BTreeSet<String> {
    input
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 2)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec(alias: &str, tags: &[&str], desc: &str, preferred: bool) -> ProfileSpec {
        ProfileSpec {
            alias: ProfileAlias::new(alias).unwrap(),
            display_name: format!("{alias} Chrome"),
            description: desc.to_string(),
            tags: tags.iter().map(|s| (*s).to_string()).collect(),
            adapter_browser_id: Some(format!("chrome-{alias}")),
            policy: ProfilePolicy::Allow,
            preferred,
        }
    }

    #[test]
    fn alias_validation_rejects_bad_characters() {
        assert!(ProfileAlias::new("work-main_1").is_ok());
        assert!(ProfileAlias::new("").is_err());
        assert!(ProfileAlias::new("bad alias!").is_err());
    }

    #[test]
    fn preferred_profile_restores_automatically_after_reconnect() {
        let mut reg = ProfileRegistry::new(true);
        let work = ProfileAlias::new("work").unwrap();
        let research = ProfileAlias::new("research").unwrap();

        reg.register(sample_spec("work", &["email"], "Corporate account", true));
        reg.register(sample_spec(
            "research",
            &["docs"],
            "Research browsing",
            false,
        ));

        reg.set_connection(&work, ConnectionState::Connected, Some(100))
            .unwrap();
        reg.set_connection(&research, ConnectionState::Connected, Some(100))
            .unwrap();
        assert_eq!(reg.resolve_default().unwrap().spec.alias, work);

        // Preferred goes offline -> falls back to research.
        reg.set_connection(&work, ConnectionState::Disconnected, Some(200))
            .unwrap();
        assert_eq!(reg.resolve_default().unwrap().spec.alias, research);

        // Preferred reconnects -> automatically restored regardless of connection order.
        reg.set_connection(&work, ConnectionState::Connected, Some(300))
            .unwrap();
        assert_eq!(reg.resolve_default().unwrap().spec.alias, work);
    }

    #[test]
    fn natural_language_resolution_skips_denied_profiles() {
        let mut reg = ProfileRegistry::new(true);
        reg.register(sample_spec(
            "work",
            &["email", "calendar", "jira"],
            "Work workspace",
            false,
        ));
        let mut personal = sample_spec("personal", &["banking", "email"], "Private banking", false);
        personal.policy = ProfilePolicy::Deny;
        reg.register(personal);

        let matches = reg.resolve_natural_language("open work email");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].alias.as_str(), "work");
    }
}
