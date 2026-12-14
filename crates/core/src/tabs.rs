use std::collections::{BTreeMap, HashMap};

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
    /// Tab explicitly lent by the user; agents may interact, never close it.
    UserLent,
    /// Tab opened and leased by a specific AI agent and session.
    Agent {
        agent_id: String,
        #[serde(default)]
        session_id: Option<String>,
    },
}

/// Current lifecycle state of a managed tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabState {
    Active,
    Idle,
    WaitingHandoff { reason: String },
}

/// Policy when an agent or global tab limit is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum LimitPolicy {
    /// Recycle the least-recently-used idle, non-dirty, non-pinned tab owned by the requesting agent.
    #[default]
    ReuseOrRecycle,
    /// Strictly reject opening new tabs until an existing tab is released.
    Reject,
}

/// Configurable grouping strategy for agent tabs in Chromium.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum TabGrouping {
    None,
    Shared,
    #[default]
    PerAgent,
    PerSession,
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
    pub form_dirty: bool,
    pub pending_operation: bool,
    pub group_label: Option<String>,
    pub lease_expires_epoch_secs: Option<u64>,
    pub last_used_epoch_secs: u64,
}

/// Resource limits controlling agent tab consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabQuotaConfig {
    #[serde(default = "default_max_per_agent")]
    pub max_tabs_per_agent: usize,
    #[serde(default = "default_max_per_session")]
    pub max_tabs_per_session: usize,
    #[serde(default = "default_max_per_profile")]
    pub max_tabs_per_profile: usize,
    #[serde(default = "default_max_global")]
    pub max_tabs_global: usize,
    #[serde(default = "default_idle_ttl")]
    pub idle_ttl_secs: u64,
    #[serde(default = "default_lease_ttl")]
    pub lease_ttl_secs: u64,
    #[serde(default = "default_true")]
    pub reuse_enabled: bool,
    #[serde(default = "default_true")]
    pub open_in_background: bool,
    #[serde(default = "default_true")]
    pub protect_personal_tabs: bool,
    #[serde(default)]
    pub limit_policy: LimitPolicy,
    #[serde(default)]
    pub tab_grouping: TabGrouping,
}

fn default_max_per_agent() -> usize {
    3
}
fn default_max_per_session() -> usize {
    3
}
fn default_max_per_profile() -> usize {
    6
}
fn default_max_global() -> usize {
    10
}
fn default_idle_ttl() -> u64 {
    900 // 15 minutes
}
fn default_lease_ttl() -> u64 {
    1800 // 30 minutes
}
fn default_true() -> bool {
    true
}

impl Default for TabQuotaConfig {
    fn default() -> Self {
        Self {
            max_tabs_per_agent: default_max_per_agent(),
            max_tabs_per_session: default_max_per_session(),
            max_tabs_per_profile: default_max_per_profile(),
            max_tabs_global: default_max_global(),
            idle_ttl_secs: default_idle_ttl(),
            lease_ttl_secs: default_lease_ttl(),
            reuse_enabled: true,
            open_in_background: true,
            protect_personal_tabs: true,
            limit_policy: LimitPolicy::ReuseOrRecycle,
            tab_grouping: TabGrouping::PerAgent,
        }
    }
}

/// Result of acquiring a tab slot from the pool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquireOutcome {
    /// Reused an existing compatible idle tab owned by the same agent/session (or lent by user).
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
    pub fn new(quotas: TabQuotaConfig) -> Self {
        Self {
            quotas,
            tabs: BTreeMap::new(),
        }
    }

    pub fn quotas(&self) -> TabQuotaConfig {
        self.quotas
    }

    pub fn upsert(&mut self, tab: ManagedTab) {
        self.tabs.insert(tab.id.clone(), tab);
    }

    pub fn get(&self, tab_id: &str) -> Option<&ManagedTab> {
        self.tabs.get(tab_id)
    }

    pub fn get_mut(&mut self, tab_id: &str) -> Option<&mut ManagedTab> {
        self.tabs.get_mut(tab_id)
    }

    pub fn remove(&mut self, tab_id: &str) -> Option<ManagedTab> {
        self.tabs.remove(tab_id)
    }

    /// Returns all tracked tabs (internal daemon view).
    pub fn list(&self) -> Vec<&ManagedTab> {
        self.tabs.values().collect()
    }

    /// Returns only tabs visible/authorized to `(agent_id, session_id)` (`Agent` owned by that
    /// agent/session + `UserLent`). `UserPersonal` and other concurrent sessions' tabs are hidden.
    pub fn list_for_agent(&self, agent_id: &str, session_id: Option<&str>) -> Vec<&ManagedTab> {
        self.tabs
            .values()
            .filter(|t| match &t.owner {
                TabOwner::UserPersonal => false,
                TabOwner::UserLent => true,
                TabOwner::Agent {
                    agent_id: owner,
                    session_id: sid,
                } => {
                    owner == agent_id
                        && match (session_id, sid.as_deref()) {
                            (Some(req_sid), Some(tab_sid)) => req_sid == tab_sid,
                            _ => true,
                        }
                }
            })
            .collect()
    }

    pub fn agent_tab_count(&self) -> usize {
        self.tabs
            .values()
            .filter(|t| matches!(t.owner, TabOwner::Agent { .. }))
            .count()
    }

    pub fn tabs_for_agent(&self, agent_id: &str) -> usize {
        self.tabs
            .values()
            .filter(|t| {
                matches!(&t.owner, TabOwner::Agent { agent_id: owner, .. } if owner == agent_id)
            })
            .count()
    }

    pub fn tabs_for_session(&self, session_id: &str) -> usize {
        self.tabs
            .values()
            .filter(|t| {
                matches!(
                    &t.owner,
                    TabOwner::Agent {
                        session_id: Some(sid),
                        ..
                    } if sid == session_id
                )
            })
            .count()
    }

    pub fn tabs_for_profile(&self, profile: &ProfileAlias) -> usize {
        self.tabs
            .values()
            .filter(|t| matches!(t.owner, TabOwner::Agent { .. }) && t.profile == *profile)
            .count()
    }

    /// Detects duplicate open agent tabs pointing to the same `(profile, normalized_url)`.
    pub fn find_duplicates(&self) -> Vec<(String, Vec<String>)> {
        let mut by_key: HashMap<(String, String), Vec<String>> = HashMap::new();
        for tab in self.tabs.values() {
            if matches!(tab.owner, TabOwner::Agent { .. }) {
                let norm = normalize_url_key(&tab.url);
                by_key
                    .entry((tab.profile.as_str().to_string(), norm))
                    .or_default()
                    .push(tab.id.clone());
            }
        }
        by_key
            .into_iter()
            .filter(|(_, ids)| ids.len() > 1)
            .map(|((profile, url), ids)| (format!("{profile}:{url}"), ids))
            .collect()
    }

    /// Computes the tab group label for a new tab according to `TabGrouping`.
    pub fn group_label_for(&self, agent_id: &str, session_id: Option<&str>) -> Option<String> {
        match self.quotas.tab_grouping {
            TabGrouping::None => None,
            TabGrouping::Shared => Some("TabRele".to_string()),
            TabGrouping::PerAgent => Some(format!("tabrele:{agent_id}")),
            TabGrouping::PerSession => {
                let sid = session_id.unwrap_or("default");
                Some(format!("tabrele:{agent_id}:{sid}"))
            }
        }
    }

    /// Acquires or reuses a tab slot for `(agent_id, session_id, profile, url)`.
    pub fn plan_acquire(
        &mut self,
        agent_id: &str,
        session_id: Option<&str>,
        profile: &ProfileAlias,
        url: &str,
        now_epoch_secs: u64,
    ) -> Result<AcquireOutcome, TabReleError> {
        let origin = extract_host(url);
        let url_key = normalize_url_key(url);

        if self.quotas.reuse_enabled {
            // Priority 1: exact same URL idle tab owned by this agent (or same session).
            // Priority 2: same `(profile, origin)` idle non-dirty tab owned by this agent.
            let candidate = self
                .tabs
                .values()
                .filter(|t| {
                    t.profile == *profile
                        && t.state == TabState::Idle
                        && !t.pending_operation
                        && !t.form_dirty
                        && matches!(
                            &t.owner,
                            TabOwner::Agent { agent_id: owner, session_id: sid }
                            if owner == agent_id && (session_id.is_none() || sid.as_deref() == session_id || sid.is_none())
                        )
                        && (normalize_url_key(&t.url) == url_key || t.origin == origin)
                })
                .max_by_key(|t| {
                    let exact_bonus = if normalize_url_key(&t.url) == url_key {
                        u64::MAX / 2
                    } else {
                        0
                    };
                    exact_bonus.saturating_add(t.last_used_epoch_secs)
                })
                .map(|t| t.id.clone());

            if let Some(reusable_id) = candidate {
                if let Some(tab) = self.tabs.get_mut(&reusable_id) {
                    tab.state = TabState::Active;
                    tab.last_used_epoch_secs = now_epoch_secs;
                    tab.lease_expires_epoch_secs =
                        Some(now_epoch_secs.saturating_add(self.quotas.lease_ttl_secs));
                }
                return Ok(AcquireOutcome::Reused {
                    tab_id: reusable_id,
                });
            }
        }

        let mut evicted = Vec::new();
        let can_recycle = self.quotas.limit_policy == LimitPolicy::ReuseOrRecycle;

        if self.tabs_for_agent(agent_id) >= self.quotas.max_tabs_per_agent {
            if can_recycle && let Some(victim) = self.find_evictable_for_agent(agent_id) {
                self.tabs.remove(&victim);
                evicted.push(victim);
            } else {
                return Err(TabReleError::TabQuotaExceeded {
                    scope: format!("agent '{agent_id}'"),
                    limit: self.quotas.max_tabs_per_agent,
                });
            }
        }

        if let Some(sid) = session_id
            && self.tabs_for_session(sid) >= self.quotas.max_tabs_per_session
        {
            if can_recycle && let Some(victim) = self.find_evictable_for_session(sid) {
                self.tabs.remove(&victim);
                evicted.push(victim);
            } else {
                return Err(TabReleError::TabQuotaExceeded {
                    scope: format!("session '{sid}'"),
                    limit: self.quotas.max_tabs_per_session,
                });
            }
        }

        if self.tabs_for_profile(profile) >= self.quotas.max_tabs_per_profile {
            if can_recycle && let Some(victim) = self.find_evictable_for_profile(profile) {
                self.tabs.remove(&victim);
                evicted.push(victim);
            } else {
                return Err(TabReleError::TabQuotaExceeded {
                    scope: format!("profile '{profile}'"),
                    limit: self.quotas.max_tabs_per_profile,
                });
            }
        }

        if self.agent_tab_count() >= self.quotas.max_tabs_global {
            if can_recycle && let Some(victim) = self.find_evictable_global() {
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

    /// Validates whether `(requester_agent_id, requester_session_id)` may control/mutate `tab_id`.
    pub fn authorize_use(
        &self,
        requester_agent_id: &str,
        requester_session_id: Option<&str>,
        tab_id: &str,
    ) -> Result<(), TabReleError> {
        let tab = self
            .tabs
            .get(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;

        match &tab.owner {
            TabOwner::UserPersonal => Err(TabReleError::PersonalTabProtected {
                tab_id: tab_id.to_string(),
            }),
            TabOwner::UserLent => {
                if tab.pending_operation {
                    Err(TabReleError::TabBusy {
                        tab_id: tab_id.to_string(),
                    })
                } else {
                    Ok(())
                }
            }
            TabOwner::Agent {
                agent_id,
                session_id,
            } => {
                if agent_id != requester_agent_id {
                    return Err(TabReleError::TabNotOwnedByAgent {
                        tab_id: tab_id.to_string(),
                        owner: agent_id.clone(),
                        requester: requester_agent_id.to_string(),
                    });
                }
                if let (Some(req_sid), Some(tab_sid)) =
                    (requester_session_id, session_id.as_deref())
                    && req_sid != tab_sid
                {
                    return Err(TabReleError::TabNotOwnedByAgent {
                        tab_id: tab_id.to_string(),
                        owner: format!("{agent_id}:{tab_sid}"),
                        requester: format!("{requester_agent_id}:{req_sid}"),
                    });
                }
                if tab.pending_operation {
                    Err(TabReleError::TabBusy {
                        tab_id: tab_id.to_string(),
                    })
                } else {
                    Ok(())
                }
            }
        }
    }

    /// Validates whether `(requester_agent_id, requester_session_id)` is allowed to close `tab_id`.
    /// Never allows closing `UserPersonal` or `UserLent` tabs or another agent/session's tabs.
    pub fn authorize_close(
        &self,
        requester_agent_id: &str,
        requester_session_id: Option<&str>,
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
            TabOwner::Agent {
                agent_id,
                session_id,
            } => {
                if agent_id != requester_agent_id {
                    return Err(TabReleError::TabNotOwnedByAgent {
                        tab_id: tab_id.to_string(),
                        owner: agent_id.clone(),
                        requester: requester_agent_id.to_string(),
                    });
                }
                if let (Some(req_sid), Some(tab_sid)) =
                    (requester_session_id, session_id.as_deref())
                    && req_sid != tab_sid
                {
                    return Err(TabReleError::TabNotOwnedByAgent {
                        tab_id: tab_id.to_string(),
                        owner: format!("{agent_id}:{tab_sid}"),
                        requester: format!("{requester_agent_id}:{req_sid}"),
                    });
                }
                if tab.pending_operation {
                    return Err(TabReleError::TabBusy {
                        tab_id: tab_id.to_string(),
                    });
                }
                Ok(())
            }
        }
    }

    /// Marks an agent tab idle (releasing active lock) and refreshes its lease timestamp.
    pub fn mark_idle(&mut self, tab_id: &str, now_epoch_secs: u64, form_dirty: Option<bool>) {
        if let Some(tab) = self.tabs.get_mut(tab_id) {
            tab.pending_operation = false;
            if !matches!(tab.state, TabState::WaitingHandoff { .. }) {
                tab.state = TabState::Idle;
            }
            if let Some(dirty) = form_dirty {
                tab.form_dirty = dirty;
            }
            tab.last_used_epoch_secs = now_epoch_secs;
            tab.lease_expires_epoch_secs =
                Some(now_epoch_secs.saturating_add(self.quotas.lease_ttl_secs));
        }
    }

    /// Identifies idle, non-pinned, non-dirty, non-busy agent tabs older than `idle_ttl_secs`.
    pub fn collect_expired_idle_tabs(&self, now_epoch_secs: u64) -> Vec<String> {
        if self.quotas.idle_ttl_secs == 0 {
            return Vec::new();
        }
        self.tabs
            .values()
            .filter(|t| {
                is_safe_reclaimable(t)
                    && now_epoch_secs.saturating_sub(t.last_used_epoch_secs)
                        >= self.quotas.idle_ttl_secs
            })
            .map(|t| t.id.clone())
            .collect()
    }

    /// Identifies abandoned agent tab leases whose `lease_expires_epoch_secs` has passed.
    pub fn collect_abandoned_leases(&self, now_epoch_secs: u64) -> Vec<String> {
        self.tabs
            .values()
            .filter(|t| {
                is_safe_reclaimable(t)
                    && t.lease_expires_epoch_secs
                        .is_some_and(|exp| now_epoch_secs >= exp)
            })
            .map(|t| t.id.clone())
            .collect()
    }

    fn find_evictable_for_agent(&self, agent_id: &str) -> Option<String> {
        self.tabs
            .values()
            .filter(|t| {
                is_safe_reclaimable(t)
                    && matches!(&t.owner, TabOwner::Agent { agent_id: owner, .. } if owner == agent_id)
            })
            .min_by_key(|t| t.last_used_epoch_secs)
            .map(|t| t.id.clone())
    }

    fn find_evictable_for_session(&self, session_id: &str) -> Option<String> {
        self.tabs
            .values()
            .filter(|t| {
                is_safe_reclaimable(t)
                    && matches!(&t.owner, TabOwner::Agent { session_id: Some(sid), .. } if sid == session_id)
            })
            .min_by_key(|t| t.last_used_epoch_secs)
            .map(|t| t.id.clone())
    }

    fn find_evictable_for_profile(&self, profile: &ProfileAlias) -> Option<String> {
        self.tabs
            .values()
            .filter(|t| is_safe_reclaimable(t) && t.profile == *profile)
            .min_by_key(|t| t.last_used_epoch_secs)
            .map(|t| t.id.clone())
    }

    fn find_evictable_global(&self) -> Option<String> {
        self.tabs
            .values()
            .filter(|t| is_safe_reclaimable(t))
            .min_by_key(|t| t.last_used_epoch_secs)
            .map(|t| t.id.clone())
    }
}

fn is_safe_reclaimable(t: &ManagedTab) -> bool {
    matches!(t.owner, TabOwner::Agent { .. })
        && t.state == TabState::Idle
        && !t.pinned_keep_open
        && !t.form_dirty
        && !t.pending_operation
}

fn normalize_url_key(url: &str) -> String {
    url.trim().trim_end_matches('/').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent_tab(
        id: &str,
        agent: &str,
        session: Option<&str>,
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
                session_id: session.map(str::to_string),
            },
            state,
            pinned_keep_open: false,
            form_dirty: false,
            pending_operation: false,
            group_label: None,
            lease_expires_epoch_secs: Some(ts + 1800),
            last_used_epoch_secs: ts,
        }
    }

    #[test]
    fn default_quotas_match_spec() {
        let q = TabQuotaConfig::default();
        assert_eq!(q.max_tabs_per_agent, 3);
        assert_eq!(q.max_tabs_global, 10);
        assert_eq!(q.idle_ttl_secs, 900);
        assert!(q.reuse_enabled);
        assert!(q.protect_personal_tabs);
        assert!(q.open_in_background);
    }

    #[test]
    fn reuses_same_agent_idle_tab_and_isolates_other_agents() {
        let mut pool = TabPool::new(TabQuotaConfig::default());
        let work = ProfileAlias::new("work").unwrap();

        pool.upsert(agent_tab(
            "t1",
            "agent-a",
            Some("s1"),
            "work",
            "docs.example.com",
            TabState::Idle,
            10,
        ));

        let b_res = pool
            .plan_acquire(
                "agent-b",
                Some("s2"),
                &work,
                "https://docs.example.com/start",
                20,
            )
            .unwrap();
        assert!(matches!(b_res, AcquireOutcome::OpenNew { .. }));

        let a_res = pool
            .plan_acquire(
                "agent-a",
                Some("s1"),
                &work,
                "https://docs.example.com/other",
                30,
            )
            .unwrap();
        assert_eq!(
            a_res,
            AcquireOutcome::Reused {
                tab_id: "t1".to_string()
            }
        );
    }

    #[test]
    fn protects_personal_tabs_and_dirty_forms_from_cleanup() {
        let mut pool = TabPool::new(TabQuotaConfig {
            max_tabs_per_agent: 1,
            max_tabs_per_session: 1,
            max_tabs_per_profile: 2,
            max_tabs_global: 2,
            idle_ttl_secs: 60,
            ..Default::default()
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
            form_dirty: false,
            pending_operation: false,
            group_label: None,
            lease_expires_epoch_secs: None,
            last_used_epoch_secs: 1,
        });

        assert!(matches!(
            pool.authorize_close("agent-a", Some("s1"), "user-1"),
            Err(TabReleError::PersonalTabProtected { .. })
        ));
        assert!(pool.list_for_agent("agent-a", Some("s1")).is_empty());

        let mut dirty = agent_tab(
            "dirty-1",
            "agent-a",
            Some("s1"),
            "personal",
            "form.example.com",
            TabState::Idle,
            10,
        );
        dirty.form_dirty = true;
        pool.upsert(dirty);

        // Cannot evict dirty form tab when quota hit, nor reap on idle.
        let err = pool
            .plan_acquire(
                "agent-a",
                Some("s1"),
                &personal_prof,
                "https://docs.example.com",
                500,
            )
            .unwrap_err();
        assert!(matches!(err, TabReleError::TabQuotaExceeded { .. }));
        assert!(pool.collect_expired_idle_tabs(500).is_empty());
    }

    #[test]
    fn detects_duplicate_tabs_and_reclaims_abandoned_leases() {
        let mut pool = TabPool::new(TabQuotaConfig::default());
        pool.upsert(agent_tab(
            "t1",
            "a1",
            Some("s1"),
            "work",
            "docs.example.com",
            TabState::Idle,
            10,
        ));
        pool.upsert(agent_tab(
            "t2",
            "a2",
            Some("s2"),
            "work",
            "docs.example.com",
            TabState::Idle,
            15,
        ));

        let dups = pool.find_duplicates();
        assert_eq!(dups.len(), 1);
        assert_eq!(dups[0].1.len(), 2);

        let abandoned = pool.collect_abandoned_leases(2000);
        assert_eq!(abandoned.len(), 2);
    }

    #[test]
    fn isolates_concurrent_sessions_sharing_same_agent_id() {
        let mut pool = TabPool::new(TabQuotaConfig::default());
        pool.upsert(agent_tab(
            "t-s1",
            "opencode",
            Some("sess-1"),
            "work",
            "github.com",
            TabState::Idle,
            10,
        ));
        pool.upsert(agent_tab(
            "t-s2",
            "opencode",
            Some("sess-2"),
            "work",
            "github.com",
            TabState::Idle,
            11,
        ));

        assert_eq!(pool.list_for_agent("opencode", Some("sess-1")).len(), 1);
        assert!(
            pool.authorize_use("opencode", Some("sess-1"), "t-s1")
                .is_ok()
        );
        assert!(matches!(
            pool.authorize_use("opencode", Some("sess-1"), "t-s2"),
            Err(TabReleError::TabNotOwnedByAgent { .. })
        ));
        assert!(matches!(
            pool.authorize_close("opencode", Some("sess-1"), "t-s2"),
            Err(TabReleError::TabNotOwnedByAgent { .. })
        ));
    }
}
