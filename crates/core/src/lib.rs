pub mod adapter;
pub mod config;
pub mod error;
pub mod profile;
pub mod routing;
pub mod tabs;

pub use adapter::{AdapterHealth, AdapterProfile, AdapterTab, BrowserAdapter, OpenTabRequest};
pub use config::{DaemonConfig, TabReleConfig, UpstreamConfig};
pub use error::TabReleError;
pub use profile::{
    ConnectionState, ProfileAlias, ProfileMatch, ProfilePolicy, ProfileRecord, ProfileRegistry,
    ProfileSpec,
};
pub use routing::{DomainRouter, DomainRule, RouteDecision, RouteReason, extract_host};
pub use tabs::{AcquireOutcome, ManagedTab, TabOwner, TabPool, TabQuotaConfig, TabState};
