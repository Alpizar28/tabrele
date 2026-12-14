use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Structured error payload returned over IPC and MCP for deterministic agent recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredError {
    pub error_code: String,
    pub message: String,
    pub retryable: bool,
    pub hint: String,
}

/// Domain and orchestration errors returned by `tabrele-core`.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TabReleError {
    #[error("profile '{0}' not found")]
    ProfileNotFound(String),

    #[error("invalid profile alias '{alias}': {reason}")]
    InvalidProfileAlias { alias: String, reason: String },

    #[error("profile '{0}' already exists")]
    ProfileAlreadyExists(String),

    #[error("profile '{0}' is currently offline")]
    ProfileOffline(String),

    #[error("profile '{0}' is revoked")]
    ProfileRevoked(String),

    #[error("profile '{0}' is denied by security policy")]
    ProfileDenied(String),

    #[error("ambiguous profile query '{query}'; candidates: {candidates:?}")]
    ProfileAmbiguous {
        query: String,
        candidates: Vec<String>,
    },

    #[error("conflicting routing rule for pattern '{pattern}': '{existing}' vs '{incoming}'")]
    DomainRuleConflict {
        pattern: String,
        existing: String,
        incoming: String,
    },

    #[error("policy '{policy}' on profile '{profile}' blocks action '{action}'")]
    PolicyBlocked {
        profile: String,
        action: String,
        policy: String,
    },

    #[error("profile '{profile}' requires human confirmation for '{action}': {reason}")]
    ConfirmationRequired {
        profile: String,
        action: String,
        reason: String,
    },

    #[error("URL '{url}' rejected: {reason}")]
    UrlRejected { url: String, reason: String },

    #[error("{scope} tab quota exceeded (limit: {limit})")]
    TabQuotaExceeded { scope: String, limit: usize },

    #[error("tab '{tab_id}' is protected (user-owned) and cannot be closed by an agent")]
    PersonalTabProtected { tab_id: String },

    #[error(
        "tab '{tab_id}' has unsaved form changes or pending work and is protected from auto-cleanup"
    )]
    TabDirtyProtected { tab_id: String },

    #[error("tab '{tab_id}' is busy with an active operation")]
    TabBusy { tab_id: String },

    #[error("tab '{tab_id}' is owned by '{owner}' and isolated from agent '{requester}'")]
    TabNotOwnedByAgent {
        tab_id: String,
        owner: String,
        requester: String,
    },

    #[error("tab '{0}' not found")]
    TabNotFound(String),

    #[error("session '{0}' not found")]
    SessionNotFound(String),

    #[error("rate limit exceeded for '{actor}'; retry after {retry_after_secs}s")]
    RateLimited {
        actor: String,
        retry_after_secs: u64,
    },

    #[error("unauthorized local IPC request: {0}")]
    Unauthorized(String),

    #[error("payload exceeds maximum size of {max_bytes} bytes")]
    PayloadTooLarge { max_bytes: usize },

    #[error("invalid configuration: {0}")]
    ConfigInvalid(String),

    #[error("adapter error: {0}")]
    AdapterError(String),
}

impl TabReleError {
    /// Machine-readable error code for CLI JSON output and small-model MCP clients.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ProfileNotFound(_) => "PROFILE_NOT_FOUND",
            Self::InvalidProfileAlias { .. } => "INVALID_PROFILE_ALIAS",
            Self::ProfileAlreadyExists(_) => "PROFILE_ALREADY_EXISTS",
            Self::ProfileOffline(_) => "PROFILE_OFFLINE",
            Self::ProfileRevoked(_) => "PROFILE_REVOKED",
            Self::ProfileDenied(_) => "PROFILE_DENIED",
            Self::ProfileAmbiguous { .. } => "PROFILE_AMBIGUOUS",
            Self::DomainRuleConflict { .. } => "DOMAIN_RULE_CONFLICT",
            Self::PolicyBlocked { .. } => "POLICY_BLOCKED",
            Self::ConfirmationRequired { .. } => "CONFIRMATION_REQUIRED",
            Self::UrlRejected { .. } => "URL_REJECTED",
            Self::TabQuotaExceeded { .. } => "TAB_QUOTA_EXCEEDED",
            Self::PersonalTabProtected { .. } => "PERSONAL_TAB_PROTECTED",
            Self::TabDirtyProtected { .. } => "TAB_DIRTY_PROTECTED",
            Self::TabBusy { .. } => "TAB_BUSY",
            Self::TabNotOwnedByAgent { .. } => "TAB_NOT_OWNED_BY_AGENT",
            Self::TabNotFound(_) => "TAB_NOT_FOUND",
            Self::SessionNotFound(_) => "SESSION_NOT_FOUND",
            Self::RateLimited { .. } => "RATE_LIMITED",
            Self::Unauthorized(_) => "UNAUTHORIZED",
            Self::PayloadTooLarge { .. } => "PAYLOAD_TOO_LARGE",
            Self::ConfigInvalid(_) => "CONFIG_INVALID",
            Self::AdapterError(_) => "ADAPTER_ERROR",
        }
    }

    /// Whether retrying shortly without changing parameters makes sense.
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::ProfileOffline(_)
                | Self::TabBusy { .. }
                | Self::RateLimited { .. }
                | Self::AdapterError(_)
        )
    }

    /// Actionable recovery hint optimized for small AI models and CLI users.
    pub fn hint(&self) -> String {
        match self {
            Self::ProfileNotFound(_) => {
                "Call tabrele_profiles to list available profile aliases.".to_string()
            }
            Self::ProfileOffline(p) => format!(
                "Profile '{p}' is disconnected. Do not switch silently; call tabrele_connections or ask the user to connect '{p}'."
            ),
            Self::ProfileAmbiguous { candidates, .. } => format!(
                "Specify one exact alias explicitly from candidates: {}.",
                candidates.join(", ")
            ),
            Self::ProfileRevoked(p) => {
                format!("Profile '{p}' was revoked by the user. Choose another authorized profile.")
            }
            Self::ProfileDenied(p) => {
                format!("Profile '{p}' is set to policy=deny. Agents cannot access it.")
            }
            Self::PolicyBlocked { profile, policy, .. } => format!(
                "Profile '{profile}' enforces policy '{policy}'. Only read-only observation is permitted."
            ),
            Self::ConfirmationRequired { .. } => {
                "Call tabrele_handoff to request human approval before proceeding.".to_string()
            }
            Self::UrlRejected { .. } => {
                "Only http:// and https:// URLs are permitted.".to_string()
            }
            Self::TabQuotaExceeded { .. } => {
                "Release an unused tab with tabrele_release or end an idle session before opening a new tab."
                    .to_string()
            }
            Self::PersonalTabProtected { .. } => {
                "Never close user personal or lent tabs; call tabrele_release only on agent tabs."
                    .to_string()
            }
            Self::TabDirtyProtected { .. } => {
                "Tab has active form edits; leave it open or ask the user before closing."
                    .to_string()
            }
            Self::TabBusy { .. } => {
                "Another operation is running on this tab; wait briefly before retrying."
                    .to_string()
            }
            Self::TabNotOwnedByAgent { .. } => {
                "This tab belongs to another agent. Open or reuse your own tab.".to_string()
            }
            Self::TabNotFound(_) => {
                "Call tabrele_tabs to inspect currently valid tabs.".to_string()
            }
            Self::RateLimited { retry_after_secs, .. } => {
                format!("Wait {retry_after_secs}s before issuing more requests.")
            }
            _ => "Run `tabrele doctor` or check `tabrele_diagnostics`.".to_string(),
        }
    }

    /// Converts the domain error into a compact serializable envelope.
    pub fn to_structured(&self) -> StructuredError {
        StructuredError {
            error_code: self.code().to_string(),
            message: self.to_string(),
            retryable: self.retryable(),
            hint: self.hint(),
        }
    }
}
