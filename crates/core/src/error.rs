use thiserror::Error;

/// Domain and orchestration errors returned by `tabrele-core`.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TabReleError {
    /// Requested profile alias does not exist in the registry.
    #[error("profile '{0}' not found")]
    ProfileNotFound(String),

    /// Profile alias failed validation rules.
    #[error("invalid profile alias '{alias}': {reason}")]
    InvalidProfileAlias { alias: String, reason: String },

    /// Profile exists but is currently disconnected and fallback is disabled or unavailable.
    #[error("profile '{0}' is currently offline")]
    ProfileOffline(String),

    /// Profile policy forbids automated agent access.
    #[error("profile '{0}' is denied by security policy")]
    ProfileDenied(String),

    /// Two or more routing rules conflict on the same domain pattern.
    #[error("conflicting routing rule for pattern '{pattern}': '{existing}' vs '{incoming}'")]
    DomainRuleConflict {
        pattern: String,
        existing: String,
        incoming: String,
    },

    /// Agent or global tab quota reached and no idle agent tab could be reclaimed.
    #[error("{scope} tab quota exceeded (limit: {limit})")]
    TabQuotaExceeded { scope: String, limit: usize },

    /// An agent attempted to close or mutate a user-owned personal or lent tab.
    #[error("tab '{tab_id}' is protected (user-owned) and cannot be closed by an agent")]
    PersonalTabProtected { tab_id: String },

    /// An agent attempted to control or close a tab leased to another agent.
    #[error("tab '{tab_id}' is owned by '{owner}' and isolated from agent '{requester}'")]
    TabNotOwnedByAgent {
        tab_id: String,
        owner: String,
        requester: String,
    },

    /// Requested tab ID was not found in the pool.
    #[error("tab '{0}' not found")]
    TabNotFound(String),

    /// Declarative configuration validation failed.
    #[error("invalid configuration: {0}")]
    ConfigInvalid(String),

    /// Browser adapter operation failed.
    #[error("adapter error: {0}")]
    AdapterError(String),
}
