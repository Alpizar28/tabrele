# TabRele Security Threat Model

## Scope & Trust Boundaries

TabRele orchestrates real, authenticated browser profiles on a developer's local workstation on behalf of AI agents. Because those profiles hold live sessions, TabRele enforces strict trust boundaries:

1. **Untrusted Web Content:** Any page visited by an agent may attempt prompt injection, UI spoofing, or malicious WebMCP tool definitions.
2. **Multi-Agent Contention:** Multiple local AI agents (`opencode`, `codex`, `claude-code`, etc.) may connect concurrently with different tasks and privilege levels.
3. **Local Workstation Threats & Relay Bypass:** Other local processes—or an agent attempting to bypass TabRele's quotas/policies by talking directly to `anomalyco/browse`—must be constrained within our OS user boundary.

## STRIDE Threat Analysis & Mitigations

| Threat | Category | Mitigation Implemented in TabRele |
|---|---|---|
| Rogue local process calling `tabreled` | Spoofing / Elevation | **Linux:** `tabreled` binds to a `0600` Unix domain socket inside a `0700` dir, validates peer UID via `SO_PEERCRED`, and requires a 32-byte random Bearer token (`0600`) checked in constant time. **Windows:** `tabreled` binds a local-only Named Pipe (`\\.\pipe\tabrele-<hash>`) with `first_pipe_instance(true)`, `reject_remote_clients(true)`, and an explicit protected owner-only kernel SDDL DACL (`D:P(A;;GA;;;<SID>)`), rejects remote/non-TabRele pipe paths on the client, restricts `daemon-token`, `tabreled.sock`, `state.db`, logs, and Task Scheduler XML with owner-only NTFS ACLs (`icacls /inheritance:r`), and requires the same 32-byte Bearer token in constant time. `TabReleConfig::validate()` rejects non-loopback `bind_host`. |
| Windows service / process hijacking & PID reuse | Elevation / Tampering | Windows system helpers (`whoami.exe`, `icacls.exe`, `schtasks.exe`, `reg.exe`, `tasklist.exe`, `taskkill.exe`) are resolved strictly from `%SystemRoot%\System32` (no PATH/CWD hijacking). Background persistence uses a per-user Task Scheduler task with `<LogonType>InteractiveToken</LogonType>` and `<RunLevel>LeastPrivilege</RunLevel>` (never elevates). `tabrele service stop` uses authenticated IPC `daemon.shutdown` first and verifies both PID and exact `tabreled.exe` image name before fallback termination. |
| Agent bypassing TabRele via direct `anomalyco/browse` relay | Elevation of Privilege | `BrowseRelaySupervisor` runs `browse serve` inside an isolated TabRele-owned XDG root (`0700` on Unix / owner-only NTFS ACL on Windows) on dedicated port `19989` (separate from global `19988`). `tabrele-mcp` exposes zero raw `eval`, CDP pass-through, or token-disclosure tools, and `tabrele doctor` warns if a competing raw `browse` MCP entry exists. |
| Agent closing or reading user's personal tabs | Tampering / Info Disclosure | `TabOwner::UserPersonal` tabs are hidden from `tabs.list`, excluded from reuse/cleanup, and rejected with `PERSONAL_TAB_PROTECTED`. `UserLent` tabs can be released back to the user without closing. `protect_personal_tabs = false` is rejected at config load time. |
| Agent accessing sensitive profiles (banking, root) | Elevation of Privilege | Per-profile `ProfilePolicy`: `deny` blocks access; `read-only` blocks navigation/mutations; `confirm` blocks mutating actions with `CONFIRMATION_REQUIRED` until human approval; `revoked` profiles stay disconnected. |
| Cross-agent tab hijacking | Information Disclosure | `TabPool` and `tabreled` scope tab reuse, use, and close strictly to matching `agent_id`. Cross-agent operations return `TAB_NOT_OWNED_BY_AGENT`. |
| Runaway agent opening excessive tabs / spamming IPC | Denial of Service | Daemon enforces `max_tabs_per_agent` (3), `max_tabs_per_session` (3), `max_tabs_per_profile` (6), `max_tabs_global` (10), per-agent sliding-window rate limiting (`rate_limit_per_min`), request size caps (`256 KiB`), response size caps, and `tabrele-mcp` retry-loop guards. |
| Web-page prompt injection | Tampering / Confusion | `tabs.inspect` strips ASCII control characters, bounds payload size, and wraps output in `[UNTRUSTED_WEB_CONTENT_START]...[UNTRUSTED_WEB_CONTENT_END]`. |
| Unsafe URL schemes (`file://`, `chrome://`, `javascript:`) | Tampering / Info Disclosure | `validate_navigation_url` permits only `http://` and `https://` with valid hostnames. |
| Credential / cookie leakage in logs & repo | Information Disclosure | `redact_sensitive` redacts `Bearer`, `Authorization`, `Cookie`, `Set-Cookie`, `password=`, `token=`, `api_key=`, `gho_`, `ghp_`, `sk-` across SQLite `audit_events` and rotating `tabreled.log`. |

## Trust Boundary Limitation (Single OS User)

Processes executing under the **same OS user UID/SID** share OS filesystem and user-session permissions by design on both Linux and Windows. Therefore, TabRele prevents accidental or tool-level bypasses by MCP-connected agents and blocks other local users or remote SMB clients from reaching IPC/state, while full OS-level isolation against arbitrary shell execution requires running untrusted agents under a separate OS user or container.
