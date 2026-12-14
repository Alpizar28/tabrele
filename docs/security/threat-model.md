# TabRele Security Threat Model

## Scope & Trust Boundaries

TabRele orchestrates real, authenticated browser profiles on a developer's local workstation on behalf of AI agents. Because those profiles hold live sessions, TabRele assumes:

1. **Untrusted Web Content:** Any page visited by an agent may attempt prompt injection, UI spoofing, or malicious WebMCP tool definitions.
2. **Multi-Agent Contention:** Multiple local AI agents (`opencode`, `codex`, `claude-code`, etc.) may connect concurrently with different tasks and privilege levels.
3. **Local Workstation Threats:** Other local processes running under or near the user account may probe loopback ports.

## STRIDE Threat Analysis & Mitigations

| Threat | Category | Mitigation in TabRele |
|---|---|---|
| Rogue local process calling `tabreled` | Spoofing / Elevation | `TabReleConfig::validate()` rejects non-loopback `bind_host` (`127.0.0.1` / `::1` only). M1 IPC adds filesystem-mode `0600` Unix socket + Bearer token auth and rejects cross-site browser requests (`Sec-Fetch-Site`). |
| Agent closing or reading user's personal tabs | Tampering / Info Disclosure | `TabOwner::UserPersonal` tabs are excluded from agent reuse, quota eviction, and close operations (`TabReleError::PersonalTabProtected`). `UserLent` tabs can be released, never closed by agents. |
| Agent accessing sensitive profiles (banking, root) | Elevation of Privilege | Per-profile `ProfilePolicy`: `Deny` blocks resolution & access; `ReadOnly` forbids mutating actions; `Confirm` requires interactive human approval. |
| Cross-agent tab hijacking | Information Disclosure | `TabPool` scopes tab reuse and closure strictly to matching `agent_id`. Cross-agent close returns `TabNotOwnedByAgent`. |
| Runaway agent opening hundreds of tabs | Denial of Service | Strict `max_tabs_per_agent` and `max_tabs_global` quotas with bounded LRU eviction of only that agent's idle non-pinned tabs. |
| Web-page prompt injection / malicious WebMCP | Tampering / Confusion | Page text, DOM snapshots, and WebMCP metadata are treated as **untrusted data**, never system instructions (`skills/tabrele/SKILL.md`). Sensitive actions (login, 2FA, payments, file uploads, policy changes) require explicit human handoff or `confirm` policy. |
| Credential / cookie leakage in logs & repo | Information Disclosure | Structured `tracing` omits cookie values, auth headers, and page secrets; synthetic examples only (`*.example.com`); CI/pre-commit scans prevent credential or personal-path commits. |

## Non-Negotiable Operational Rules

- **Never** dump or export browser cookie databases or local storage secrets.
- **Never** modify existing Chrome user profile directories silently.
- **Never** auto-solve CAPTCHAs or bypass anti-bot challenges; pause for human handoff.
