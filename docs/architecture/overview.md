# TabRele Architecture Overview

**TabRele** is a local-first browser orchestration control plane written in Rust. It sits between AI coding/assistant agents (OpenCode, Codex, Claude Code, Cursor, or any MCP client) and local browser drivers (`anomalyco/browse` via `BrowseAdapter`, or future direct CDP/BiDi adapters).

## Component Topology

```mermaid
flowchart TB
    subgraph Agents["AI Agents & Local CLI"]
        MCP_CLIENT["MCP Clients (OpenCode / Codex / Claude Code / Cursor)"]
        DEV_CLI["Developer Terminal"]
    end

    subgraph TabRele["TabRele Workspace"]
        MCP["tabrele-mcp (rmcp stdio)"]
        CLI["tabrele (clap CLI)"]
        DAEMON["tabreled (systemd --user)"]
        CORE["tabrele-core\nProfileRegistry • DomainRouter • TabPool • Policy • Config"]
        ADAPTERS["tabrele-browser-adapters\nBrowserAdapter Trait • BrowseAdapter • MockAdapter"]
        DB[("SQLite (bundled, WAL)\nprofiles • domain_rules • tab_leases • audit_events")]
        TOML["tabrele.toml"]
    end

    subgraph Upstream["Pinned Browser Backend"]
        RELAY["anomalyco/browse v0.4.0 Relay\n(127.0.0.1:19988 + Bearer relay-token)"]
        EXT["Chromium MV3 Extension\n(Multi-Profile Real Chrome Sessions)"]
    end

    MCP_CLIENT --> MCP
    DEV_CLI --> CLI
    MCP --> DAEMON
    CLI --> DAEMON
    DAEMON --> CORE
    CORE --> DB
    CORE --> TOML
    DAEMON --> ADAPTERS
    ADAPTERS --> RELAY
    RELAY --> EXT
```

## Crate Responsibilities

| Crate | Binary / Library | Owns |
|---|---|---|
| `crates/core` | `tabrele-core` (lib) | `ProfileRegistry` (aliases, NL resolution, preferred auto-restore), `DomainRouter` (exact + wildcard routing, conflict detection), `TabPool` (quotas, same-agent tab reuse, cross-agent isolation, `UserPersonal`/`UserLent` protection), `TabReleConfig`, and `BrowserAdapter` trait. |
| `crates/browser-adapters` | `tabrele-browser-adapters` (lib) | `MockAdapter` for deterministic integration/concurrency tests and `BrowseAdapter` pinning `anomalyco/browse` `v0.4.0`. |
| `crates/daemon` | `tabreled` (bin) | Persistent local control-plane service (`systemd --user`), bundled SQLite state repository, config validation (`--check-config`), and graceful shutdown. |
| `crates/mcp` | `tabrele-mcp` (bin) | Model Context Protocol server (`rmcp 3.13`) over stdio (stderr-only logging so JSON-RPC frames on stdout remain clean). |
| `crates/cli` | `tabrele` (bin) | Operator CLI (`doctor`, `config validate`, `profiles list`, `profiles resolve`) and future daemon lifecycle commands. |

## Key Design Invariants

1. **Control-plane separation:** All multi-profile routing, quota enforcement, and agent isolation live in `tabrele-core` and are verified independently of real browsers using `MockAdapter`.
2. **No personal tab interference:** `TabOwner::UserPersonal` tabs are invisible to agent reuse and rejected on close/evict; `TabOwner::UserLent` tabs can be released back to the user, never closed by an agent.
3. **Loopback-only surface:** `tabreled` rejects non-loopback bind addresses (`127.0.0.1` / `::1` only).
