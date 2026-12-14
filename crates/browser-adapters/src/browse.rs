use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tabrele_core::{
    AdapterHealth, AdapterProfile, AdapterTab, BrowserAdapter, OpenTabRequest, TabReleError,
};

/// Pinned upstream repository URL for `anomalyco/browse`.
pub const UPSTREAM_BROWSE_REPO: &str = "https://github.com/anomalyco/browse";

/// Pinned upstream release tag validated during M0.
pub const UPSTREAM_BROWSE_VERSION: &str = "0.4.0";

/// Pinned upstream commit SHA for `v0.4.0` for reproducible builds and audits.
pub const UPSTREAM_BROWSE_COMMIT: &str = "196ff200874e29f9b571d7ccef8b7d2e37bea760";

/// Configuration for connecting `BrowseAdapter` to a local `anomalyco/browse` relay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseAdapterConfig {
    pub relay_host: String,
    pub relay_port: u16,
    pub binary_path: Option<String>,
    pub token_path: Option<String>,
}

impl Default for BrowseAdapterConfig {
    fn default() -> Self {
        Self {
            relay_host: "127.0.0.1".to_string(),
            relay_port: 19988,
            binary_path: None,
            token_path: None,
        }
    }
}

/// Adapter bridging TabRele's control plane to a pinned `anomalyco/browse` local HTTP relay.
///
/// In M0, this struct pins the validated upstream contract (`v0.4.0`) and configuration types.
/// Live HTTP + Bearer `relay-token` transport and relay process supervision are scheduled for M1.
#[derive(Debug, Clone)]
pub struct BrowseAdapter {
    config: BrowseAdapterConfig,
}

impl BrowseAdapter {
    /// Creates a `BrowseAdapter` with the provided local relay configuration.
    pub fn new(config: BrowseAdapterConfig) -> Self {
        Self { config }
    }

    /// Returns the base local HTTP URL for the pinned `browse` relay.
    pub fn relay_base_url(&self) -> String {
        format!(
            "http://{}:{}",
            self.config.relay_host, self.config.relay_port
        )
    }

    /// Returns the adapter configuration.
    pub fn config(&self) -> &BrowseAdapterConfig {
        &self.config
    }
}

#[async_trait]
impl BrowserAdapter for BrowseAdapter {
    fn name(&self) -> &'static str {
        "browse"
    }

    async fn health(&self) -> Result<AdapterHealth, TabReleError> {
        Ok(AdapterHealth {
            adapter_name: "browse".to_string(),
            reachable: false,
            upstream_version: Some(UPSTREAM_BROWSE_VERSION.to_string()),
            detail: format!(
                "BrowseAdapter transport pending M1 (target: {}, pinned commit: {})",
                self.relay_base_url(),
                &UPSTREAM_BROWSE_COMMIT[..12]
            ),
        })
    }

    async fn list_profiles(&self) -> Result<Vec<AdapterProfile>, TabReleError> {
        Err(TabReleError::AdapterError(
            "BrowseAdapter live HTTP transport is scheduled for M1".to_string(),
        ))
    }

    async fn list_tabs(&self) -> Result<Vec<AdapterTab>, TabReleError> {
        Err(TabReleError::AdapterError(
            "BrowseAdapter live HTTP transport is scheduled for M1".to_string(),
        ))
    }

    async fn open_tab(&self, _req: OpenTabRequest) -> Result<AdapterTab, TabReleError> {
        Err(TabReleError::AdapterError(
            "BrowseAdapter live HTTP transport is scheduled for M1".to_string(),
        ))
    }

    async fn close_tab(&self, _tab_id: &str) -> Result<(), TabReleError> {
        Err(TabReleError::AdapterError(
            "BrowseAdapter live HTTP transport is scheduled for M1".to_string(),
        ))
    }
}
