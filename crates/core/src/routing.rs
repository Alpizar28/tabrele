use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::TabReleError;
use crate::profile::ProfileAlias;

/// Declarative rule mapping a hostname or wildcard pattern to a browser profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainRule {
    /// Exact host (`mail.example.com`) or wildcard suffix (`*.example.com`).
    pub pattern: String,
    pub profile: ProfileAlias,
}

/// Resolution output explaining why a particular profile was chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteDecision {
    pub profile: ProfileAlias,
    pub reason: RouteReason,
}

/// Source of a routing decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RouteReason {
    ExplicitProfile,
    DomainRule { pattern: String },
    PreferredDefault,
}

/// Deterministic domain-to-profile router with load-time conflict detection.
#[derive(Debug, Default, Clone)]
pub struct DomainRouter {
    rules: BTreeMap<String, ProfileAlias>,
}

impl DomainRouter {
    /// Builds a `DomainRouter` and fails immediately if two rules assign the same pattern
    /// to different profiles.
    pub fn new(rules: Vec<DomainRule>) -> Result<Self, TabReleError> {
        let mut map: BTreeMap<String, ProfileAlias> = BTreeMap::new();
        for rule in rules {
            let pattern = normalize_pattern(&rule.pattern)?;
            if let Some(existing) = map.get(&pattern)
                && existing != &rule.profile
            {
                return Err(TabReleError::DomainRuleConflict {
                    pattern,
                    existing: existing.to_string(),
                    incoming: rule.profile.to_string(),
                });
            }
            map.insert(pattern, rule.profile);
        }
        Ok(Self { rules: map })
    }

    /// Resolves a URL or hostname using precedence:
    /// 1. Explicit profile override
    /// 2. Most specific matching domain rule (exact host before wildcard, longest suffix first)
    /// 3. Default profile fallback
    pub fn resolve(
        &self,
        url_or_host: &str,
        explicit_profile: Option<&ProfileAlias>,
        default_profile: Option<&ProfileAlias>,
    ) -> Result<RouteDecision, TabReleError> {
        if let Some(profile) = explicit_profile {
            return Ok(RouteDecision {
                profile: profile.clone(),
                reason: RouteReason::ExplicitProfile,
            });
        }

        let host = extract_host(url_or_host);
        if let Some(profile) = self.rules.get(&host) {
            return Ok(RouteDecision {
                profile: profile.clone(),
                reason: RouteReason::DomainRule { pattern: host },
            });
        }

        let mut best_wildcard: Option<(&str, &ProfileAlias)> = None;
        for (pattern, profile) in &self.rules {
            if let Some(suffix) = pattern.strip_prefix("*.")
                && (host == suffix || host.ends_with(&format!(".{suffix}")))
            {
                let replace = match best_wildcard {
                    None => true,
                    Some((prev, _)) => pattern.len() > prev.len(),
                };
                if replace {
                    best_wildcard = Some((pattern.as_str(), profile));
                }
            }
        }

        if let Some((pattern, profile)) = best_wildcard {
            return Ok(RouteDecision {
                profile: profile.clone(),
                reason: RouteReason::DomainRule {
                    pattern: pattern.to_string(),
                },
            });
        }

        if let Some(default) = default_profile {
            return Ok(RouteDecision {
                profile: default.clone(),
                reason: RouteReason::PreferredDefault,
            });
        }

        Err(TabReleError::ProfileNotFound(
            "no matching domain rule or default profile".to_string(),
        ))
    }

    /// Lists all normalized rules.
    pub fn rules(&self) -> Vec<DomainRule> {
        self.rules
            .iter()
            .map(|(pattern, profile)| DomainRule {
                pattern: pattern.clone(),
                profile: profile.clone(),
            })
            .collect()
    }
}

fn normalize_pattern(raw: &str) -> Result<String, TabReleError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains(' ') {
        return Err(TabReleError::ConfigInvalid(format!(
            "invalid domain routing pattern '{raw}'"
        )));
    }
    Ok(trimmed)
}

/// Extracts the lowercased hostname from a URL or bare host[:port].
pub fn extract_host(url_or_host: &str) -> String {
    let s = url_or_host.trim();
    let without_scheme = s.split_once("://").map(|(_, rest)| rest).unwrap_or(s);
    let authority = without_scheme.split('/').next().unwrap_or(without_scheme);
    let host_port = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = host_port.split(':').next().unwrap_or(host_port);
    host.trim_end_matches('.').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_conflicting_domain_rules() {
        let work = ProfileAlias::new("work").unwrap();
        let personal = ProfileAlias::new("personal").unwrap();
        let err = DomainRouter::new(vec![
            DomainRule {
                pattern: "*.example.com".to_string(),
                profile: work,
            },
            DomainRule {
                pattern: "*.EXAMPLE.COM".to_string(),
                profile: personal,
            },
        ])
        .unwrap_err();

        assert!(matches!(err, TabReleError::DomainRuleConflict { .. }));
    }

    #[test]
    fn exact_and_longest_wildcard_precedence() {
        let work = ProfileAlias::new("work").unwrap();
        let research = ProfileAlias::new("research").unwrap();
        let default = ProfileAlias::new("personal").unwrap();

        let router = DomainRouter::new(vec![
            DomainRule {
                pattern: "*.example.com".to_string(),
                profile: work.clone(),
            },
            DomainRule {
                pattern: "docs.example.com".to_string(),
                profile: research.clone(),
            },
        ])
        .unwrap();

        let d1 = router
            .resolve("https://docs.example.com/guide", None, Some(&default))
            .unwrap();
        assert_eq!(d1.profile, research);

        let d2 = router
            .resolve("https://mail.example.com/inbox", None, Some(&default))
            .unwrap();
        assert_eq!(d2.profile, work);

        let d3 = router
            .resolve("https://other.org", Some(&research), Some(&default))
            .unwrap();
        assert_eq!(d3.profile, research);
        assert_eq!(d3.reason, RouteReason::ExplicitProfile);
    }
}
