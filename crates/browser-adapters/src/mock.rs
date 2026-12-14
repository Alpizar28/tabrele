use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use tabrele_core::{
    ActionResult, AdapterHealth, AdapterProfile, AdapterTab, BrowserAction, BrowserAdapter,
    ConnectionState, HandoffResult, OpenTabRequest, PageSnapshot, ScreenshotResult, TabOwner,
    TabReleError,
};
use tokio::sync::RwLock;

#[derive(Default)]
struct MockState {
    reachable: bool,
    profiles: BTreeMap<String, AdapterProfile>,
    tabs: BTreeMap<String, AdapterTab>,
    next_id: u64,
    transient_failures_left: u32,
    delay_ms: u64,
}

/// Deterministic in-memory `BrowserAdapter` for integration tests, E2E daemon/MCP tests, and benchmarks.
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
                transient_failures_left: 0,
                delay_ms: 0,
            })),
        }
    }

    /// Creates a `MockAdapter` pre-seeded with 4 synthetic profiles (`work`, `research`, `staging`, `personal`)
    /// and a protected user personal tab for automated E2E testing.
    pub async fn with_default_synthetic_profiles() -> Self {
        let adapter = Self::new();
        for (id, name) in [
            ("chrome-work", "Work Chrome"),
            ("chrome-research", "Research Chrome"),
            ("chrome-staging", "Staging Chrome"),
            ("chrome-personal", "Personal Chrome"),
        ] {
            adapter
                .upsert_profile(AdapterProfile {
                    browser_id: id.to_string(),
                    display_name: name.to_string(),
                    connection: ConnectionState::Connected,
                })
                .await;
        }
        adapter
            .seed_tab(AdapterTab {
                tab_id: "user-personal-1".to_string(),
                browser_id: "chrome-personal".to_string(),
                url: "https://private.example.com/account".to_string(),
                title: "Personal Account".to_string(),
                owner: TabOwner::UserPersonal,
            })
            .await;
        adapter
    }

    pub async fn upsert_profile(&self, profile: AdapterProfile) {
        let mut st = self.state.write().await;
        st.profiles.insert(profile.browser_id.clone(), profile);
    }

    pub async fn seed_tab(&self, tab: AdapterTab) {
        let mut st = self.state.write().await;
        st.tabs.insert(tab.tab_id.clone(), tab);
    }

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

    pub async fn set_reachable(&self, reachable: bool) {
        let mut st = self.state.write().await;
        st.reachable = reachable;
    }

    pub async fn inject_transient_failures(&self, count: u32) {
        let mut st = self.state.write().await;
        st.transient_failures_left = count;
    }

    pub async fn set_delay_ms(&self, ms: u64) {
        let mut st = self.state.write().await;
        st.delay_ms = ms;
    }

    async fn check_transient(&self) -> Result<(), TabReleError> {
        let mut st = self.state.write().await;
        if !st.reachable {
            return Err(TabReleError::AdapterError(
                "mock adapter offline".to_string(),
            ));
        }
        if st.transient_failures_left > 0 {
            st.transient_failures_left -= 1;
            return Err(TabReleError::AdapterError(
                "simulated transient transport glitch".to_string(),
            ));
        }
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
        self.check_transient().await?;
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
            url: req.url.clone(),
            title: format!("Page at {}", req.url),
            owner: TabOwner::Agent {
                agent_id: "adapter-managed".to_string(),
                session_id: None,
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

    async fn release_lent_tab(&self, tab_id: &str) -> Result<(), TabReleError> {
        let mut st = self.state.write().await;
        let tab = st
            .tabs
            .get_mut(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
        tab.owner = TabOwner::UserPersonal;
        Ok(())
    }

    async fn navigate(&self, tab_id: &str, url: &str) -> Result<AdapterTab, TabReleError> {
        self.check_transient().await?;
        let mut st = self.state.write().await;
        let tab = st
            .tabs
            .get_mut(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
        if matches!(tab.owner, TabOwner::UserPersonal) {
            return Err(TabReleError::PersonalTabProtected {
                tab_id: tab_id.to_string(),
            });
        }
        tab.url = url.to_string();
        tab.title = format!("Page at {url}");
        Ok(tab.clone())
    }

    async fn snapshot(&self, tab_id: &str, max_items: usize) -> Result<PageSnapshot, TabReleError> {
        self.check_transient().await?;
        let st = self.state.read().await;
        let tab = st
            .tabs
            .get(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
        if matches!(tab.owner, TabOwner::UserPersonal) {
            return Err(TabReleError::PersonalTabProtected {
                tab_id: tab_id.to_string(),
            });
        }
        let outline = format!(
            "- document [url={}]:\n  - heading \"{}\" [ref=e1]\n  - textbox \"Search\" [ref=e2]\n  - button \"Continue\" [ref=e3] (max_items={max_items})",
            tab.url, tab.title
        );
        Ok(PageSnapshot {
            tab_id: tab.tab_id.clone(),
            url: tab.url.clone(),
            title: tab.title.clone(),
            outline,
        })
    }

    async fn act(&self, tab_id: &str, action: BrowserAction) -> Result<ActionResult, TabReleError> {
        let delay = {
            let st = self.state.read().await;
            st.delay_ms
        };
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        self.check_transient().await?;
        let st = self.state.read().await;
        let tab = st
            .tabs
            .get(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
        if matches!(tab.owner, TabOwner::UserPersonal) {
            return Err(TabReleError::PersonalTabProtected {
                tab_id: tab_id.to_string(),
            });
        }
        Ok(ActionResult {
            tab_id: tab_id.to_string(),
            action: action.kind_name().to_string(),
            detail: format!("executed {} on {}", action.kind_name(), tab.url),
        })
    }

    async fn screenshot(
        &self,
        tab_id: &str,
        full_page: bool,
    ) -> Result<ScreenshotResult, TabReleError> {
        self.check_transient().await?;
        let st = self.state.read().await;
        let tab = st
            .tabs
            .get(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
        if matches!(tab.owner, TabOwner::UserPersonal) {
            return Err(TabReleError::PersonalTabProtected {
                tab_id: tab_id.to_string(),
            });
        }
        Ok(ScreenshotResult {
            tab_id: tab_id.to_string(),
            mime_type: "image/png".to_string(),
            path_or_summary: format!("synthetic-screenshot(full_page={full_page})"),
            byte_len: 1024,
        })
    }

    async fn handoff(&self, tab_id: &str, reason: &str) -> Result<HandoffResult, TabReleError> {
        let st = self.state.read().await;
        let tab = st
            .tabs
            .get(tab_id)
            .ok_or_else(|| TabReleError::TabNotFound(tab_id.to_string()))?;
        if matches!(tab.owner, TabOwner::UserPersonal) {
            return Err(TabReleError::PersonalTabProtected {
                tab_id: tab_id.to_string(),
            });
        }
        Ok(HandoffResult {
            tab_id: tab_id.to_string(),
            status: "waiting-human".to_string(),
            message: reason.to_string(),
        })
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
