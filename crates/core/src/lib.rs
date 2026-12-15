pub mod adapter;
pub mod config;
pub mod error;
pub mod ipc;
pub mod profile;
pub mod routing;
pub mod security;
pub mod tabs;

pub use adapter::{
    ActionResult, AdapterHealth, AdapterProfile, AdapterTab, BrowserAction, BrowserAdapter,
    HandoffResult, OpenTabRequest, PageSnapshot, ScreenshotResult,
};
pub use config::{DaemonConfig, TabReleConfig, UpstreamConfig};
pub use error::{StructuredError, TabReleError};
pub use ipc::{
    DaemonClient, IpcRequest, IpcResponse, default_bin_dir, default_browse_xdg_root,
    default_config_path, default_log_dir, default_socket_path, default_state_db_path,
    default_token_path, is_ipc_endpoint_active, restrict_path_permissions, user_home_dir,
};
#[cfg(windows)]
pub use ipc::{
    current_user_sid, is_windows_process_alive, read_windows_pipe_name, system32_exe,
    windows_pipe_name_for_path,
};
pub use profile::{
    BackoffPolicy, ConnectionState, ProfileAlias, ProfileMatch, ProfilePolicy, ProfileRecord,
    ProfileRegistry, ProfileResolutionOutcome, ProfileSpec, fold_diacritics,
};
pub use routing::{DomainRouter, DomainRule, RouteDecision, RouteReason, extract_host};
pub use security::{
    constant_time_eq, redact_sensitive, validate_navigation_url, wrap_untrusted_web_content,
};
pub use tabs::{
    AcquireOutcome, LimitPolicy, ManagedTab, TabGrouping, TabOwner, TabPool, TabQuotaConfig,
    TabState,
};
