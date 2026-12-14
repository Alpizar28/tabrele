# ADR-0003: Local Storage (Bundled SQLite + TOML), IPC, and Service Lifecycle

- **Status:** Accepted
- **Date:** 2026-12-13
- **Deciders:** TabRele Maintainers

## Context

`tabreled` needs durable local state for profile metadata, connection health, tab leases, and security audit logs, plus human-editable declarative configuration (`tabrele.toml`) and a persistent Linux background lifecycle.

## Decision

1. **Declarative Configuration (`toml`):** Users configure profile aliases, tags, policies, routing rules, and quota defaults in `tabrele.toml`, validated strictly on load (`TabReleConfig::validate()`).
2. **Embedded State (`rusqlite` with `bundled` feature):** SQLite runs in WAL mode with foreign keys enabled. Compiling with `bundled` eliminates runtime dependency on system `libsqlite3-dev` headers on fresh Ubuntu setups while keeping the database inspectable with standard tools.
3. **Loopback-Only IPC:** `tabreled` rejects non-loopback `bind_host` configurations (`127.0.0.1` / `::1` only) and will expose Unix domain socket / loopback Bearer-token-authenticated HTTP endpoints in M1.
4. **Linux `systemd --user` Service:** `tabreled` runs cleanly under `systemd --user` with `SIGINT`/`SIGTERM` graceful shutdown and no root privileges.

## Consequences

- **Positive:** Zero external database setup, single-command `cargo build`, and strict local-only attack surface.
- **Trade-off:** Compiling `libsqlite3-sys` (`bundled`) adds ~5–10 seconds to clean builds, which is acceptable and cached in CI.
