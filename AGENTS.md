# AGENTS.md — TabRele Engineering Guide

This document provides repository conventions and engineering constraints for AI coding agents and human contributors working on **TabRele**.

## Project Structure

- `crates/core` (`tabrele-core`): Pure domain logic (`profile`, `routing`, `tabs`, `config`, `adapter`, `error`). No network I/O or subprocess side effects.
- `crates/browser-adapters` (`tabrele-browser-adapters`): `BrowserAdapter` implementations (`MockAdapter` for deterministic tests, `BrowseAdapter` pinning `anomalyco/browse v0.4.0`).
- `crates/daemon` (`tabreled`): Persistent local control-plane daemon with bundled SQLite (`rusqlite`).
- `crates/mcp` (`tabrele-mcp`): MCP server built on `rmcp` (`3.13`). Stdout is strictly reserved for JSON-RPC frames; all logs go to stderr.
- `crates/cli` (`tabrele`): User-facing CLI built on `clap`.
- `docs/architecture`, `docs/adr`, `docs/security`: Architecture specs, ADRs, and STRIDE threat model.
- `skills/tabrele`: Portable Agent Skill instructions.
- `examples/`: Synthetic configs, `systemd --user` service, and sample MCP client configs.

*(Note: `extension/` is intentionally omitted until an ADR establishes a requirement unmet by `anomalyco/browse` — see `docs/adr/0002-defer-custom-browser-extension.md`.)*

## Required Verification Commands

Before every commit or PR:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Non-Negotiable Rules

1. **English only** in code, comments, docs, commits, and issues.
2. **Conventional Commits** (`feat:`, `fix:`, `docs:`, `test:`, `chore:`, `ci:`, `refactor:`).
3. **Never touch user Chrome configs or personal tabs** in code, tests, or scripts.
4. **Never commit personal paths, real usernames, cookies, auth tokens, or private projects.** Use synthetic data (`*.example.com`) only.
5. **Honest documentation:** Never document unimplemented features as working in `README.md`.
