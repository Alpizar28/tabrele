use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::TabReleError;
use crate::profile::ConnectionState;
use crate::tabs::TabOwner;

/// Health snapshot reported by a `BrowserAdapter` implementation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterHealth {
    pub adapter_name: String,
    pub reachable: bool,
    pub upstream_version: Option<String>,
    pub detail: String,
}

/// Raw browser profile discovered by an adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterProfile {
    pub browser_id: String,
    pub display_name: String,
    pub connection: ConnectionState,
}

/// Raw browser tab reported by an adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterTab {
    pub tab_id: String,
    pub browser_id: String,
    pub url: String,
    pub title: String,
    pub owner: TabOwner,
}

/// Request to open a new background tab on a specific adapter profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenTabRequest {
    pub browser_id: String,
    pub url: String,
    pub background: bool,
    pub group_label: Option<String>,
}

/// Pluggable boundary decoupling TabRele's orchestration control plane from any browser driver.
#[async_trait]
pub trait BrowserAdapter: Send + Sync {
    /// Human-readable adapter identifier (e.g. `browse`, `mock`).
    fn name(&self) -> &'static str;

    /// Checks whether the underlying browser relay/driver is healthy and reachable.
    async fn health(&self) -> Result<AdapterHealth, TabReleError>;

    /// Lists connected or known browser profiles exposed by the adapter.
    async fn list_profiles(&self) -> Result<Vec<AdapterProfile>, TabReleError>;

    /// Lists currently open tabs known to the adapter.
    async fn list_tabs(&self) -> Result<Vec<AdapterTab>, TabReleError>;

    /// Opens a new background tab inside the specified browser profile.
    async fn open_tab(&self, req: OpenTabRequest) -> Result<AdapterTab, TabReleError>;

    /// Closes an adapter-managed tab by its native ID.
    async fn close_tab(&self, tab_id: &str) -> Result<(), TabReleError>;
}
