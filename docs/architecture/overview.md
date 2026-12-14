# TabRele Architecture Overview

**TabRele** is a local-first browser orchestration control plane written in Rust. It sits between AI coding/assistant agents (OpenCode, Codex, Claude Code, Cursor, or any MCP client) and local browser drivers (`anomalyco/browse` via `BrowseAdapter`, or deterministic `MockAdapter`).

## Component Topology

```mermaid
flowchart TB
    subgraph Agents["AI Agents & Local CLI"]
        MCP_CLIENT["MCP Clients (OpenCode / Codex / Claude Code / Cursor)"]
        DEV_CLI["Developer Terminal"]
    end

    subgraph TabRele["TabRele Control Plane"]
        MCP["tabrele-mcp (rmcp 3.13 stdio, 12 compact tools, loop guard)"]
        CLI["tabrele (clap CLI, setup, service, completions)"]
        UDS["Unix Domain Socket (0600 + SO_PEERCRED + Bearer Token)"]
        DAEMON["tabreled (systemd --user, rate limiter, heartbeat & lease reaper)"]
        CORE["tabrele-core\nProfileRegistry • DomainRouter • TabPool • Security • Config"]
        ADAPTERS["tabrele-browser-adapters\nBrowserAdapter • BrowseAdapter + RelaySupervisor • MockAdapter"]
        DB[("SQLite (bundled, WAL)\nprofiles • domain_rules • sessions • tab_leases • audit_events")]
        LOGS["Rotating Redacted Logs (tabreled.log)"]
    end

    subgraph Upstream["Isolated Supervised Browser Backend"]
        RELAY["anomalyco/browse v0.4.0 Relay\n(TabRele-isolated XDG root, dedicated port 19989)"]
        EXT["Chromium MV3 Extension\n(Multi-Profile Real Chrome Sessions)"]
    end

    MCP_CLIENT --> MCP --> UDS
    DEV_CLI --> CLI --> UDS
    UDS --> DAEMON
    DAEMON --> CORE
    DAEMON --> DB
    DAEMON --> LOGS
    DAEMON --> ADAPTERS
    ADAPTERS --> RELAY --> EXT
```

## Crate Responsibilities

| Crate | Binary / Library | Owns |
|---|---|---|
| `crates/core` | `tabrele-core` (lib) | `ProfileRegistry` (stable IDs, aliases, deterministic/ambiguity NL matching, no-silent-switch, backoff+jitter, preferred restore), `DomainRouter`, `TabPool` (quotas `3/3/6/10`, `900s` idle TTL, duplicate detection, dirty-form/busy/personal protection, abandoned lease recovery), `security` (URL validation, redaction, untrusted content wrapping, constant-time compare), `ipc` (`DaemonClient` + XDG paths), `TabReleConfig`, and `BrowserAdapter` trait. |
| `crates/browser-adapters` | `tabrele-browser-adapters` (lib) | `BrowseAdapter` (live `reqwest` HTTP transport + `BrowseRelaySupervisor` in isolated XDG sandbox) and `MockAdapter` for deterministic tests/benchmarks. |
| `crates/daemon` | `tabreled` (bin + lib) | Persistent local control-plane service (`OrchestrationEngine`, `StateStore` SQLite WAL, `RotatingFileWriter`, Unix socket server with `0600` + `SO_PEERCRED` + Bearer auth, heartbeat & idle/lease reaper tasks). |
| `crates/mcp` | `tabrele-mcp` (bin) | 12-tool compact MCP server powered by `rmcp 3.13` with structured error hints and 3-strike retry-loop guard. |
| `crates/cli` | `tabrele` (bin) | Full operator CLI (`init`, `setup`, `status`, `doctor`, `profiles`, `tabs`, `sessions`, `config`, `service`, `logs`, `completions`, `mcp-configure` with `.bak` backup). |

## Key Design Invariants

1. **No silent profile switching:** Requesting an offline profile returns `PROFILE_OFFLINE`; TabRele never silently opens tabs in a different account.
2. **Daemon-enforced limits:** All quotas, rate limits, URL checks, and policies are enforced in `tabreled`, independent of AI model compliance.
3. **Personal & dirty-form protection:** `UserPersonal` tabs are invisible to agents and never closed; `UserLent` tabs are returned without closing; `form_dirty` tabs are shielded from auto-cleanup.
