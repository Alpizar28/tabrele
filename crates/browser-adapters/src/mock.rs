use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use tabrele_core::{
    AdapterHealth, AdapterProfile, AdapterTab, BrowserAdapter, ConnectionState, OpenTabRequest,
    TabOwner, TabReleError,
};
use tokio::sync::RwLock;

#[derive(Default)]
struct MockState {
    reachable: bool,
    profiles: BTreeMap<String, AdapterProfile>,
    tabs: BTreeMap<String, AdapterTab>,
    next_id: u64,
}

/// Deterministic in-memory `BrowserAdapter` for integration tests and benchmarks.
#[derive(Clone)]
pub struct MockAdapter {
    state: Arc<RwLock<MockState>>,
}

impl Default for MockAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl MockAdapter {
    /// Creates a reachable `MockAdapter` with empty initial state.
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(MockState {
                reachable: true,
                profiles: BTreeMap::new(),
                tabs: BTreeMap::new(),
                next_id: 1,
            })),
        }
    }

    /// Registers or updates a simulated browser profile.
    pub async fn upsert_profile(&self, profile: AdapterProfile) {
        let mut st = self.state.write().await;
        st.profiles.insert(profile.browser_id.clone(), profile);
    }

    /// Inserts a pre-existing tab (e.g. a user's personal tab) into the simulated browser.
    pub async fn seed_tab(&self, tab: AdapterTab) {
        let mut st = self.state.write().await;
        st.tabs.insert(tab.tab_id.clone(), tab);
    }

    /// Simulates a browser profile disconnecting or reconnecting.
    pub async fn set_profile_connection(
        &self,
        browser_id: &str,
        connection: ConnectionState,
    ) -> Result<(), TabReleError> {
        let mut st = self.state.write().await;
        let profile = st
            .profiles
            .get_mut(browser_id)
            .ok_or_else(|| TabReleError::ProfileNotFound(browser_id.to_string()))?;
        profile.connection = connection;
        Ok(())
    }
}

#[async_trait]
impl BrowserAdapter for MockAdapter {
    fn name(&self) -> &'static str {
        "mock"
    }

    async fn health(&self) -> Result<AdapterHealth, TabReleError> {
        let st = self.state.read().await;
        Ok(AdapterHealth {
            adapter_name: "mock".to_string(),
            reachable: st.reachable,
            upstream_version: Some("mock-0.1".to_string()),
            detail: format!("{} simulated profile(s)", st.profiles.len()),
        })
    }

    async fn list_profiles(&self) -> Result<Vec<AdapterProfile>, TabReleError> {
        let st = self.state.read().await;
        Ok(st.profiles.values().cloned().collect())
    }

    async fn list_tabs(&self) -> Result<Vec<AdapterTab>, TabReleError> {
        let st = self.state.read().await;
        Ok(st.tabs.values().cloned().collect())
    }

    async fn open_tab(&self, req: OpenTabRequest) -> Result<AdapterTab, TabReleError> {
        let mut st = self.state.write().await;
        let profile = st
            .profiles
            .get(&req.browser_id)
            .ok_or_else(|| TabReleError::ProfileNotFound(req.browser_id.clone()))?;
        if profile.connection != ConnectionState::Connected {
            return Err(TabReleError::ProfileOffline(req.browser_id));
        }
        let id = format!("mock-tab-{}", st.next_id);
        st.next_id += 1;
        let tab = AdapterTab {
            tab_id: id.clone(),
            browser_id: req.browser_id,
            url: req.url,
            title: "Synthetic Page".to_string(),
            owner: TabOwner::Agent {
                agent_id: "adapter-managed".to_string(),
            },
        };
        st.tabs.insert(id, tab.clone());
        Ok(tab)
    }

    async fn close_tab(&self, tab_id: &str) -> Result<(), TabReleError> {
        let mut st = self.state.write().await;
        let tab = st
            .tabs
            .get(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
        if matches!(tab.owner, TabOwner::UserPersonal | TabOwner::UserLent) {
            return Err(TabReleError::PersonalTabProtected {
                tab_id: tab_id.to_string(),
            });
        }
        st.tabs.remove(tab_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_adapter_protects_personal_tabs() {
        let adapter = MockAdapter::new();
        adapter
            .upsert_profile(AdapterProfile {
                browser_id: "chrome-personal".to_string(),
                display_name: "Personal".to_string(),
                connection: ConnectionState::Connected,
            })
            .await;
        adapter
            .seed_tab(AdapterTab {
                tab_id: "personal-1".to_string(),
                browser_id: "chrome-personal".to_string(),
                url: "https://example.com".to_string(),
                title: "My Personal Tab".to_string(),
                owner: TabOwner::UserPersonal,
            })
            .await;

        let err = adapter.close_tab("personal-1").await.unwrap_err();
        assert!(matches!(err, TabReleError::PersonalTabProtected { .. }));
    }
}
