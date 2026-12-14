# ADR-0004: Relay Isolation, Unix Socket IPC, and Anti-Bypass Controls

- **Status:** Accepted
- **Date:** 2026-12-13
- **Deciders:** TabRele Maintainers

## Context

TabRele enforces per-profile authorization (`allow`, `read-only`, `confirm`, `deny`), strict per-agent/session/profile/global tab quotas, and cross-agent isolation in `tabreled`. If an AI agent or local process can call the upstream `anomalyco/browse` HTTP relay directly on its default port (`127.0.0.1:19988`) using the shared `~/.local/share/browse/relay-token`, it could bypass TabRele's quotas, policies, and audit log.

## Decision

1. **Isolated Relay Sandbox & Dedicated Port:** `BrowseRelaySupervisor` runs `anomalyco/browse` inside a TabRele-owned XDG directory (`$XDG_DATA_HOME/tabrele/browse-relay`, `0700` permissions) on dedicated port `19989` (configurable via `upstream.browse_relay_port`), separate from any user-global `~/.local/share/browse` state.
2. **Unix Domain Socket + `SO_PEERCRED` + Bearer Token IPC:** `tabreled` communicates with `tabrele` and `tabrele-mcp` over a `0600` Unix domain socket (`$XDG_RUNTIME_DIR/tabrele/tabreled.sock`), verifies Linux peer UID via `SO_PEERCRED`, and enforces constant-time Bearer token comparison (`0600` token at `$XDG_DATA_HOME/tabrele/daemon-token`).
3. **Diagnostic Bypass Detection:** `tabrele doctor` inspects known OpenCode configs for competing raw `browse` MCP entries and warns the operator to disable raw `browse` MCP access when enforcing TabRele policies.
4. **No Raw Bypass Tools in `tabrele-mcp`:** `tabrele-mcp` exposes 12 typed, policy-checked tools and intentionally omits arbitrary `eval`, raw CDP pass-through, or direct `relay-token` disclosure.

## Consequences

- **Positive:** Prevents accidental or prompt-injected agent bypasses through `tabrele-mcp` or default global `browse` ports while keeping `BrowseAdapter` fully local-first.
- **Limitation:** Processes running under the same OS user account inherently share filesystem read access to user-owned files unless separated at the OS user/container level; see [threat-model.md](../security/threat-model.md).
