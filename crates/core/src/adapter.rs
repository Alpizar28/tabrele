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
    #[serde(default)]
    pub read_only: bool,
}

/// Compact accessibility/page snapshot returned by `BrowserAdapter::snapshot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSnapshot {
    pub tab_id: String,
    pub url: String,
    pub title: String,
    pub outline: String,
}

/// Typed browser action executed inside an authorized tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum BrowserAction {
    Click {
        target: String,
    },
    Fill {
        target: String,
        value: String,
    },
    Type {
        target: String,
        text: String,
    },
    Press {
        key: String,
    },
    Select {
        target: String,
        value: String,
    },
    Hover {
        target: String,
    },
    Scroll {
        direction: String,
        amount: Option<i32>,
    },
    WaitFor {
        text: Option<String>,
        timeout_ms: Option<u64>,
    },
}

impl BrowserAction {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Click { .. } => "click",
            Self::Fill { .. } => "fill",
            Self::Type { .. } => "type",
            Self::Press { .. } => "press",
            Self::Select { .. } => "select",
            Self::Hover { .. } => "hover",
            Self::Scroll { .. } => "scroll",
            Self::WaitFor { .. } => "wait-for",
        }
    }

    /// Returns true if the action modifies page state or enters data.
    pub fn is_mutating(&self) -> bool {
        !matches!(self, Self::Scroll { .. } | Self::WaitFor { .. })
    }

    /// Returns true if the action populates form inputs (so the tab may become dirty).
    pub fn marks_form_dirty(&self) -> bool {
        matches!(
            self,
            Self::Fill { .. } | Self::Type { .. } | Self::Select { .. }
        )
    }
}

/// Result of executing a `BrowserAction`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionResult {
    pub tab_id: String,
    pub action: String,
    pub detail: String,
}

/// Screenshot capture metadata/payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenshotResult {
    pub tab_id: String,
    pub mime_type: String,
    pub path_or_summary: String,
    pub byte_len: usize,
}

/// Result of requesting human intervention on a tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffResult {
    pub tab_id: String,
    pub status: String,
    pub message: String,
}

/// Pluggable boundary decoupling TabRele's orchestration control plane from any browser driver.
#[async_trait]
pub trait BrowserAdapter: Send + Sync {
    fn name(&self) -> &'static str;

    async fn health(&self) -> Result<AdapterHealth, TabReleError>;

    async fn list_profiles(&self) -> Result<Vec<AdapterProfile>, TabReleError>;

    async fn list_tabs(&self) -> Result<Vec<AdapterTab>, TabReleError>;

    async fn open_tab(&self, req: OpenTabRequest) -> Result<AdapterTab, TabReleError>;

    async fn close_tab(&self, tab_id: &str) -> Result<(), TabReleError>;

    async fn release_lent_tab(&self, tab_id: &str) -> Result<(), TabReleError>;

    async fn navigate(&self, tab_id: &str, url: &str) -> Result<AdapterTab, TabReleError>;

    async fn snapshot(&self, tab_id: &str, max_items: usize) -> Result<PageSnapshot, TabReleError>;

    async fn act(&self, tab_id: &str, action: BrowserAction) -> Result<ActionResult, TabReleError>;

    async fn screenshot(
        &self,
        tab_id: &str,
        full_page: bool,
    ) -> Result<ScreenshotResult, TabReleError>;

    async fn handoff(&self, tab_id: &str, reason: &str) -> Result<HandoffResult, TabReleError>;
}
