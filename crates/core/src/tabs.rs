use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::TabReleError;
use crate::profile::ProfileAlias;
use crate::routing::extract_host;

/// Ownership model that guarantees strict personal-tab safety and multi-agent isolation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TabOwner {
    /// Tab opened directly by the user; agents cannot read, reuse, or close it.
    UserPersonal,
    /// Tab explicitly lent by the user; agents may interact, but cannot close it.
    UserLent,
    /// Tab opened and leased by a specific AI agent identity.
    Agent { agent_id: String },
}

/// Current lifecycle state of a managed tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabState {
    Active,
    Idle,
    WaitingHandoff { reason: String },
}

/// Representation of a browser tab tracked by `TabPool`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManagedTab {
    pub id: String,
    pub profile: ProfileAlias,
    pub url: String,
    pub origin: String,
    pub title: String,
    pub owner: TabOwner,
    pub state: TabState,
    pub pinned_keep_open: bool,
    pub last_used_epoch_secs: u64,
}

/// Resource limits controlling agent tab consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabQuotaConfig {
    pub max_tabs_per_agent: usize,
    pub max_tabs_global: usize,
    pub idle_ttl_secs: u64,
}

impl Default for TabQuotaConfig {
    fn default() -> Self {
        Self {
            max_tabs_per_agent: 6,
            max_tabs_global: 20,
            idle_ttl_secs: 600,
        }
    }
}

/// Result of acquiring a tab slot from the pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquireOutcome {
    /// Reused an existing compatible idle tab owned by the same agent.
    Reused { tab_id: String },
    /// Need to open a fresh tab via `BrowserAdapter` (may optionally evict idle agent tabs first).
    OpenNew { evicted_tab_ids: Vec<String> },
}

/// Stateful tab pool enforcing reuse, concurrent agent isolation, quotas, and personal-tab safety.
#[derive(Debug, Clone)]
pub struct TabPool {
    quotas: TabQuotaConfig,
    tabs: BTreeMap<String, ManagedTab>,
}

impl TabPool {
    /// Creates a new `TabPool` with the given quota configuration.
    pub fn new(quotas: TabQuotaConfig) -> Self {
        Self {
            quotas,
            tabs: BTreeMap::new(),
        }
    }

    /// Inserts or updates a tab snapshot synced from a `BrowserAdapter`.
    pub fn upsert(&mut self, tab: ManagedTab) {
        self.tabs.insert(tab.id.clone(), tab);
    }

    /// Removes a tab ID after confirmed closure.
    pub fn remove(&mut self, tab_id: &str) -> Option<ManagedTab> {
        self.tabs.remove(tab_id)
    }

    /// Returns all tracked tabs.
    pub fn list(&self) -> Vec<&ManagedTab> {
        self.tabs.values().collect()
    }

    /// Counts only agent-owned tabs (user personal tabs never count toward or get evicted by quotas).
    pub fn agent_tab_count(&self) -> usize {
        self.tabs
            .values()
            .filter(|t| matches!(t.owner, TabOwner::Agent { .. }))
            .count()
    }

    /// Counts tabs leased to a specific agent.
    pub fn tabs_for_agent(&self, agent_id: &str) -> usize {
        self.tabs
            .values()
            .filter(
                |t| matches!(&t.owner, TabOwner::Agent { agent_id: owner } if owner == agent_id),
            )
            .count()
    }

    /// Plans acquiring a tab for `agent_id` on `profile` and `url`:
    /// 1. Reuses an idle tab owned by the SAME `agent_id` in the SAME `profile` and origin.
    /// 2. If at per-agent or global limit, attempts safe LRU eviction of idle, non-pinned tabs
    ///    owned by `agent_id` (and never touches `UserPersonal`, `UserLent`, or other agents).
    pub fn plan_acquire(
        &mut self,
        agent_id: &str,
        profile: &ProfileAlias,
        url: &str,
        now_epoch_secs: u64,
    ) -> Result<AcquireOutcome, TabReleError> {
        let origin = extract_host(url);

        if let Some(reusable_id) = self
            .tabs
            .values()
            .filter(|t| {
                t.profile == *profile
                    && t.origin == origin
                    && t.state == TabState::Idle
                    && matches!(&t.owner, TabOwner::Agent { agent_id: owner } if owner == agent_id)
            })
            .max_by_key(|t| t.last_used_epoch_secs)
            .map(|t| t.id.clone())
        {
            if let Some(tab) = self.tabs.get_mut(&reusable_id) {
                tab.state = TabState::Active;
                tab.last_used_epoch_secs = now_epoch_secs;
            }
            return Ok(AcquireOutcome::Reused {
                tab_id: reusable_id,
            });
        }

        let mut evicted = Vec::new();

        if self.tabs_for_agent(agent_id) >= self.quotas.max_tabs_per_agent {
            if let Some(victim) = self.find_evictable_for_agent(agent_id) {
                self.tabs.remove(&victim);
                evicted.push(victim);
            } else {
                return Err(TabReleError::TabQuotaExceeded {
                    scope: format!("agent '{agent_id}'"),
                    limit: self.quotas.max_tabs_per_agent,
                });
            }
        }

        if self.agent_tab_count() >= self.quotas.max_tabs_global {
            if let Some(victim) = self.find_evictable_global() {
                self.tabs.remove(&victim);
                evicted.push(victim);
            } else {
                return Err(TabReleError::TabQuotaExceeded {
                    scope: "global".to_string(),
                    limit: self.quotas.max_tabs_global,
                });
            }
        }

        Ok(AcquireOutcome::OpenNew {
            evicted_tab_ids: evicted,
        })
    }

    /// Validates whether `requester_agent_id` is allowed to close `tab_id`.
    ///
    /// Never permits closing `UserPersonal` or `UserLent` tabs, or tabs belonging to another agent.
    pub fn authorize_close(
        &self,
        requester_agent_id: &str,
        tab_id: &str,
    ) -> Result<(), TabReleError> {
        let tab = self
            .tabs
            .get(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;

        match &tab.owner {
            TabOwner::UserPersonal | TabOwner::UserLent => {
                Err(TabReleError::PersonalTabProtected {
                    tab_id: tab_id.to_string(),
                })
            }
            TabOwner::Agent { agent_id } if agent_id != requester_agent_id => {
                Err(TabReleError::TabNotOwnedByAgent {
                    tab_id: tab_id.to_string(),
                    owner: agent_id.clone(),
                    requester: requester_agent_id.to_string(),
                })
            }
            TabOwner::Agent { .. } => Ok(()),
        }
    }

    /// Identifies idle, non-pinned agent tabs older than `idle_ttl_secs` for safe background cleanup.
    pub fn collect_expired_idle_tabs(&self, now_epoch_secs: u64) -> Vec<String> {
        if self.quotas.idle_ttl_secs == 0 {
            return Vec::new();
        }
        self.tabs
            .values()
            .filter(|t| {
                matches!(t.owner, TabOwner::Agent { .. })
                    && t.state == TabState::Idle
                    && !t.pinned_keep_open
                    && now_epoch_secs.saturating_sub(t.last_used_epoch_secs)
                        >= self.quotas.idle_ttl_secs
            })
            .map(|t| t.id.clone())
            .collect()
    }

    fn find_evictable_for_agent(&self, agent_id: &str) -> Option<String> {
        self.tabs
            .values()
            .filter(|t| {
                matches!(&t.owner, TabOwner::Agent { agent_id: owner } if owner == agent_id)
                    && t.state == TabState::Idle
                    && !t.pinned_keep_open
            })
            .min_by_key(|t| t.last_used_epoch_secs)
            .map(|t| t.id.clone())
    }

    fn find_evictable_global(&self) -> Option<String> {
        self.tabs
            .values()
            .filter(|t| {
                matches!(t.owner, TabOwner::Agent { .. })
                    && t.state == TabState::Idle
                    && !t.pinned_keep_open
            })
            .min_by_key(|t| t.last_used_epoch_secs)
            .map(|t| t.id.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_tab(
        id: &str,
        agent: &str,
        profile: &str,
        host: &str,
        state: TabState,
        ts: u64,
    ) -> ManagedTab {
        ManagedTab {
            id: id.to_string(),
            profile: ProfileAlias::new(profile).unwrap(),
            url: format!("https://{host}/"),
            origin: host.to_string(),
            title: "Synthetic".to_string(),
            owner: TabOwner::Agent {
                agent_id: agent.to_string(),
            },
            state,
            pinned_keep_open: false,
            last_used_epoch_secs: ts,
        }
    }

    #[test]
    fn reuses_same_agent_idle_tab_and_isolates_other_agents() {
        let mut pool = TabPool::new(TabQuotaConfig::default());
        let work = ProfileAlias::new("work").unwrap();

        pool.upsert(agent_tab(
            "t1",
            "agent-a",
            "work",
            "docs.example.com",
            TabState::Idle,
            10,
        ));

        // Agent B must NOT reuse Agent A's tab.
        let b_res = pool
            .plan_acquire("agent-b", &work, "https://docs.example.com/start", 20)
            .unwrap();
        assert!(matches!(b_res, AcquireOutcome::OpenNew { .. }));

        // Agent A reuses its own idle tab on matching profile + origin.
        let a_res = pool
            .plan_acquire("agent-a", &work, "https://docs.example.com/other", 30)
            .unwrap();
        assert_eq!(
            a_res,
            AcquireOutcome::Reused {
                tab_id: "t1".to_string()
            }
        );
    }

    #[test]
    fn enforces_quotas_and_never_touches_personal_tabs() {
        let mut pool = TabPool::new(TabQuotaConfig {
            max_tabs_per_agent: 1,
            max_tabs_global: 2,
            idle_ttl_secs: 60,
        });
        let personal_prof = ProfileAlias::new("personal").unwrap();

        pool.upsert(ManagedTab {
            id: "user-1".to_string(),
            profile: personal_prof.clone(),
            url: "https://bank.example.com".to_string(),
            origin: "bank.example.com".to_string(),
            title: "Personal Tab".to_string(),
            owner: TabOwner::UserPersonal,
            state: TabState::Idle,
            pinned_keep_open: false,
            last_used_epoch_secs: 1,
        });

        assert!(matches!(
            pool.authorize_close("agent-a", "user-1"),
            Err(TabReleError::PersonalTabProtected { .. })
        ));

        pool.upsert(agent_tab(
            "a1",
            "agent-a",
            "personal",
            "news.example.com",
            TabState::Active,
            10,
        ));
        let err = pool
            .plan_acquire("agent-a", &personal_prof, "https://docs.example.com", 20)
            .unwrap_err();
        assert!(matches!(err, TabReleError::TabQuotaExceeded { .. }));
        assert!(pool.collect_expired_idle_tabs(500).is_empty());
    }
}
