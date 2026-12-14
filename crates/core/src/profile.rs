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
    /// Mutating actions require explicit user confirmation/handoff.
    Confirm,
    /// Profile is completely off-limits to AI agents.
    Deny,
}

impl ProfilePolicy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::ReadOnly => "read-only",
            Self::Confirm => "confirm",
            Self::Deny => "deny",
        }
    }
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

/// Exponential backoff + jitter parameters for automatic reconnection.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BackoffPolicy {
    pub base_ms: u64,
    pub max_ms: u64,
    pub jitter_ratio: f64,
}

impl Default for BackoffPolicy {
    fn default() -> Self {
        Self {
            base_ms: 500,
            max_ms: 30_000,
            jitter_ratio: 0.25,
        }
    }
}

impl BackoffPolicy {
    /// Computes the next backoff delay in milliseconds using `jitter_unit` in `[0.0, 1.0]`.
    pub fn next_delay_ms(&self, attempt: u32, jitter_unit: f64) -> u64 {
        let exp = attempt.min(16);
        let raw = self.base_ms.saturating_mul(1u64 << exp).min(self.max_ms);
        let clamped_unit = jitter_unit.clamp(0.0, 1.0);
        let spread = (raw as f64) * self.jitter_ratio.clamp(0.0, 0.5);
        let offset = (clamped_unit * 2.0 - 1.0) * spread;
        ((raw as f64) + offset).max(50.0).round() as u64
    }
}

/// Declarative specification of a browser profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSpec {
    /// Stable immutable identifier; defaults to alias when omitted in TOML.
    #[serde(default)]
    pub id: String,
    pub alias: ProfileAlias,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Upstream adapter browser identifier (e.g. `chrome-work` in `anomalyco/browse`).
    #[serde(default)]
    pub adapter_browser_id: Option<String>,
    #[serde(default)]
    pub policy: ProfilePolicy,
    /// Marks this profile as the preferred default when no domain rule or explicit alias applies.
    #[serde(default)]
    pub preferred: bool,
}

impl ProfileSpec {
    /// Returns the stable internal ID (falls back to alias if `id` is empty).
    pub fn stable_id(&self) -> &str {
        if self.id.is_empty() {
            self.alias.as_str()
        } else {
            &self.id
        }
    }
}

/// Runtime state of a registered profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub spec: ProfileSpec,
    pub connection: ConnectionState,
    pub last_seen_epoch_secs: Option<u64>,
    pub revoked: bool,
    pub heartbeat_missed: u32,
    pub reconnect_attempts: u32,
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

/// Deterministic outcome of natural-language profile resolution including ambiguity detection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum ProfileResolutionOutcome {
    Matched(ProfileMatch),
    Ambiguous {
        query: String,
        candidates: Vec<ProfileMatch>,
    },
    NotFound {
        query: String,
    },
}

/// Registry managing multi-profile state, preferred fallback/restore, and deterministic lookup.
#[derive(Debug, Default, Clone)]
pub struct ProfileRegistry {
    profiles: BTreeMap<ProfileAlias, ProfileRecord>,
    preferred_default: Option<ProfileAlias>,
    allow_offline_fallback: bool,
}

impl ProfileRegistry {
    pub fn new(allow_offline_fallback: bool) -> Self {
        Self {
            profiles: BTreeMap::new(),
            preferred_default: None,
            allow_offline_fallback,
        }
    }

    pub fn allow_offline_fallback(&self) -> bool {
        self.allow_offline_fallback
    }

    /// Registers or updates a profile specification, preserving live connection state if existing.
    pub fn register(&mut self, mut spec: ProfileSpec) {
        if spec.id.is_empty() {
            spec.id = spec.alias.as_str().to_string();
        }
        if spec.preferred {
            for existing in self.profiles.values_mut() {
                if existing.spec.alias != spec.alias {
                    existing.spec.preferred = false;
                }
            }
            self.preferred_default = Some(spec.alias.clone());
        }
        let alias = spec.alias.clone();
        let prev = self.profiles.get(&alias).cloned();
        self.profiles.insert(
            alias,
            ProfileRecord {
                spec,
                connection: prev
                    .as_ref()
                    .map(|p| p.connection)
                    .unwrap_or(ConnectionState::Disconnected),
                last_seen_epoch_secs: prev.as_ref().and_then(|p| p.last_seen_epoch_secs),
                revoked: prev.as_ref().is_some_and(|p| p.revoked),
                heartbeat_missed: prev.as_ref().map(|p| p.heartbeat_missed).unwrap_or(0),
                reconnect_attempts: prev.as_ref().map(|p| p.reconnect_attempts).unwrap_or(0),
            },
        );
    }

    /// Renames a profile alias while keeping its stable `id` and runtime connection state.
    pub fn rename_alias(
        &mut self,
        old_alias: &ProfileAlias,
        new_alias: ProfileAlias,
    ) -> Result<ProfileRecord, TabReleError> {
        if self.profiles.contains_key(&new_alias) {
            return Err(TabReleError::ProfileAlreadyExists(new_alias.to_string()));
        }
        let mut record = self
            .profiles
            .remove(old_alias)
            .ok_or_else(|| TabReleError::ProfileNotFound(old_alias.to_string()))?;
        record.spec.alias = new_alias.clone();
        if self.preferred_default.as_ref() == Some(old_alias) {
            self.preferred_default = Some(new_alias.clone());
        }
        self.profiles.insert(new_alias, record.clone());
        Ok(record)
    }

    /// Removes a profile from the registry.
    pub fn remove(&mut self, alias: &ProfileAlias) -> Result<ProfileRecord, TabReleError> {
        let removed = self
            .profiles
            .remove(alias)
            .ok_or_else(|| TabReleError::ProfileNotFound(alias.to_string()))?;
        if self.preferred_default.as_ref() == Some(alias) {
            self.preferred_default = None;
        }
        Ok(removed)
    }

    /// Revokes or unrevokes a profile's agent authorization.
    pub fn set_revoked(&mut self, alias: &ProfileAlias, revoked: bool) -> Result<(), TabReleError> {
        let record = self
            .profiles
            .get_mut(alias)
            .ok_or_else(|| TabReleError::ProfileNotFound(alias.to_string()))?;
        record.revoked = revoked;
        if revoked {
            record.connection = ConnectionState::Disconnected;
        }
        Ok(())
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
        if record.revoked && state == ConnectionState::Connected {
            return Err(TabReleError::ProfileRevoked(alias.to_string()));
        }
        record.connection = state;
        match state {
            ConnectionState::Connected => {
                record.heartbeat_missed = 0;
                record.reconnect_attempts = 0;
            }
            ConnectionState::Reconnecting => {
                record.reconnect_attempts = record.reconnect_attempts.saturating_add(1);
            }
            ConnectionState::Disconnected => {}
        }
        if let Some(ts) = epoch_secs {
            record.last_seen_epoch_secs = Some(ts);
        }
        Ok(())
    }

    /// Records a missed heartbeat and marks the profile `Disconnected` once threshold is reached.
    pub fn record_missed_heartbeat(
        &mut self,
        alias: &ProfileAlias,
        threshold: u32,
    ) -> Result<ConnectionState, TabReleError> {
        let record = self
            .profiles
            .get_mut(alias)
            .ok_or_else(|| TabReleError::ProfileNotFound(alias.to_string()))?;
        record.heartbeat_missed = record.heartbeat_missed.saturating_add(1);
        if record.heartbeat_missed >= threshold {
            record.connection = ConnectionState::Disconnected;
        } else if record.connection == ConnectionState::Connected {
            record.connection = ConnectionState::Reconnecting;
        }
        Ok(record.connection)
    }

    pub fn get(&self, alias: &ProfileAlias) -> Option<&ProfileRecord> {
        self.profiles.get(alias)
    }

    pub fn list(&self) -> Vec<&ProfileRecord> {
        self.profiles.values().collect()
    }

    pub fn preferred_default(&self) -> Option<&ProfileAlias> {
        self.preferred_default.as_ref()
    }

    /// Explicitly resolves a requested profile alias and **never** silently falls back to another
    /// profile when the requested one is offline, revoked, or denied.
    pub fn resolve_explicit(&self, alias: &ProfileAlias) -> Result<&ProfileRecord, TabReleError> {
        let record = self
            .profiles
            .get(alias)
            .ok_or_else(|| TabReleError::ProfileNotFound(alias.to_string()))?;
        if record.revoked {
            return Err(TabReleError::ProfileRevoked(alias.to_string()));
        }
        if record.spec.policy == ProfilePolicy::Deny {
            return Err(TabReleError::ProfileDenied(alias.to_string()));
        }
        if record.connection != ConnectionState::Connected {
            return Err(TabReleError::ProfileOffline(alias.to_string()));
        }
        Ok(record)
    }

    /// Resolves the active default profile.
    ///
    /// If `allow_offline_fallback` is false (default), an offline preferred profile fails fast
    /// rather than silently switching to another profile. When `allow_offline_fallback` is true,
    /// reconnecting the preferred profile automatically restores it as active default.
    pub fn resolve_default(&self) -> Result<&ProfileRecord, TabReleError> {
        if let Some(pref) = &self.preferred_default
            && let Some(record) = self.profiles.get(pref)
        {
            if record.revoked {
                return Err(TabReleError::ProfileRevoked(pref.to_string()));
            }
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
                !r.revoked
                    && r.connection == ConnectionState::Connected
                    && r.spec.policy != ProfilePolicy::Deny
            })
            .ok_or_else(|| TabReleError::ProfileOffline("default".to_string()))
    }

    /// Resolves a natural-language query to ranked profiles.
    pub fn resolve_natural_language(&self, query: &str) -> Vec<ProfileMatch> {
        let tokens = tokenize(query);
        if tokens.is_empty() {
            return Vec::new();
        }

        let normalized_query = fold_diacritics(query.trim()).to_ascii_lowercase();
        let mut matches = Vec::new();

        for record in self.profiles.values() {
            if record.revoked || record.spec.policy == ProfilePolicy::Deny {
                continue;
            }
            let mut score: u32 = 0;
            let mut matched_terms = BTreeSet::new();

            if record.spec.alias.as_str() == normalized_query {
                score += 100;
                matched_terms.insert(record.spec.alias.as_str().to_string());
            }

            let norm_display = fold_diacritics(&record.spec.display_name).to_ascii_lowercase();
            if !normalized_query.is_empty() && norm_display == normalized_query {
                score += 80;
                matched_terms.insert(normalized_query.clone());
            }
            for tag in &record.spec.tags {
                let norm_tag = fold_diacritics(tag.trim()).to_ascii_lowercase();
                if !normalized_query.is_empty() && norm_tag == normalized_query {
                    score += 70;
                    matched_terms.insert(norm_tag);
                }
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

    /// Resolves a query deterministically, flagging close ties as `Ambiguous` instead of guessing.
    pub fn resolve_deterministic(&self, query: &str) -> ProfileResolutionOutcome {
        let matches = self.resolve_natural_language(query);
        match matches.as_slice() {
            [] => ProfileResolutionOutcome::NotFound {
                query: query.to_string(),
            },
            [single] => ProfileResolutionOutcome::Matched(single.clone()),
            [first, second, ..] => {
                // If top two profiles tie closely on token overlap (excluding small connection/preferred boosts <= 7),
                // surface ambiguity rather than picking arbitrarily.
                if first.score.saturating_sub(second.score) <= 7
                    && first.matched_terms == second.matched_terms
                {
                    let first_score = first.score;
                    let tied: Vec<ProfileMatch> = matches
                        .iter()
                        .take_while(|m| first_score.saturating_sub(m.score) <= 7)
                        .cloned()
                        .collect();
                    ProfileResolutionOutcome::Ambiguous {
                        query: query.to_string(),
                        candidates: tied,
                    }
                } else {
                    ProfileResolutionOutcome::Matched(first.clone())
                }
            }
        }
    }
}

pub fn fold_diacritics(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' | 'Á' | 'À' | 'Ä' | 'Â' | 'Ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ö' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            'ç' | 'Ç' => 'c',
            other => other,
        })
        .collect()
}

fn tokenize(input: &str) -> BTreeSet<String> {
    fold_diacritics(input)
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
            id: format!("id-{alias}"),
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
    fn explicit_offline_profile_never_switches_silently() {
        let mut reg = ProfileRegistry::new(true);
        let work = ProfileAlias::new("work").unwrap();
        let research = ProfileAlias::new("research").unwrap();

        reg.register(sample_spec("work", &["email"], "Corporate account", false));
        reg.register(sample_spec("research", &["docs"], "Research", true));
        reg.set_connection(&research, ConnectionState::Connected, Some(100))
            .unwrap();

        let err = reg.resolve_explicit(&work).unwrap_err();
        assert!(matches!(err, TabReleError::ProfileOffline(ref p) if p == "work"));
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

        reg.set_connection(&work, ConnectionState::Disconnected, Some(200))
            .unwrap();
        assert_eq!(reg.resolve_default().unwrap().spec.alias, research);

        reg.set_connection(&work, ConnectionState::Connected, Some(300))
            .unwrap();
        assert_eq!(reg.resolve_default().unwrap().spec.alias, work);
    }

    #[test]
    fn detects_ambiguity_across_matching_profiles() {
        let mut reg = ProfileRegistry::new(false);
        reg.register(sample_spec("corp-a", &["email"], "Client A email", false));
        reg.register(sample_spec("corp-b", &["email"], "Client B email", false));

        let outcome = reg.resolve_deterministic("email");
        assert!(matches!(
            outcome,
            ProfileResolutionOutcome::Ambiguous { candidates, .. } if candidates.len() == 2
        ));
    }

    #[test]
    fn backoff_respects_bounds_and_jitter() {
        let policy = BackoffPolicy {
            base_ms: 500,
            max_ms: 10_000,
            jitter_ratio: 0.2,
        };
        let d0_low = policy.next_delay_ms(0, 0.0);
        let d0_high = policy.next_delay_ms(0, 1.0);
        assert_eq!(d0_low, 400);
        assert_eq!(d0_high, 600);
        assert!(policy.next_delay_ms(10, 1.0) <= 12_000);
    }

    #[test]
    fn rename_preserves_stable_id_and_connection() {
        let mut reg = ProfileRegistry::new(false);
        let old = ProfileAlias::new("alpha").unwrap();
        let new = ProfileAlias::new("work-alpha").unwrap();
        reg.register(sample_spec("alpha", &["work"], "Alpha", true));
        reg.set_connection(&old, ConnectionState::Connected, Some(50))
            .unwrap();

        let renamed = reg.rename_alias(&old, new.clone()).unwrap();
        assert_eq!(renamed.spec.stable_id(), "id-alpha");
        assert_eq!(renamed.connection, ConnectionState::Connected);
        assert_eq!(reg.preferred_default(), Some(&new));
    }

    #[test]
    fn natural_language_handles_diacritics_and_multiword_tags() {
        let mut reg = ProfileRegistry::new(false);
        reg.register(sample_spec(
            "primary",
            &["monica perez", "github"],
            "Primary personal developer workspace",
            true,
        ));
        reg.register(sample_spec(
            "incubator",
            &["incubacion", "lab"],
            "Venture lab profile",
            false,
        ));

        let res = reg.resolve_deterministic("Mónica Pérez");
        assert!(matches!(
            res,
            ProfileResolutionOutcome::Matched(m) if m.alias.as_str() == "primary"
        ));

        let res2 = reg.resolve_deterministic("incubación");
        assert!(matches!(
            res2,
            ProfileResolutionOutcome::Matched(m) if m.alias.as_str() == "incubator"
        ));
    }
}
