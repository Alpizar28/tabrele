# ADR-0001: Control-Plane + BrowserAdapter Architecture Over `anomalyco/browse`

- **Status:** Accepted
- **Date:** 2026-12-13
- **Deciders:** TabRele Maintainers

## Context

TabRele requires local-first orchestration of real authenticated Chrome profiles, intelligent tab reuse, strict per-agent/global tab quotas, natural-language profile resolution, domain routing, automatic reconnection with preferred-default restoration, and cross-agent isolation.

During M0 research, we evaluated [anomalyco/browse](https://github.com/anomalyco/browse) (MIT, pinned reference `v0.4.0`, commit `196ff200874e29f9b571d7ccef8b7d2e37bea760`). Browse already provides a mature Rust relay, a Chrome Web Store MV3 extension, ECDH pairing, stealth CDP (isolated worlds, no `Runtime.enable`/`Console.enable`), accessibility snapshots, human-like input, and human-in-the-loop handoff cards.

However, upstream Browse:
1. Explicitly states it **does not accept pull requests** (*"We don't take pull requests"* in `README.md`).
2. Explicitly omits caller identity (*"No caller identity is needed... the MCP proxy is a dumb pipe"* in `rust/PLAN.md`), preventing agent isolation and per-agent quotas.
3. Lacks persistent profile aliases, natural-language profile matching, domain-to-profile routing (open issue `#478`), preferred-profile restoration on reconnect (open issue `#555`), operator-enforced profile security policies, and a `systemd --user` persistent SQLite control plane.

## Decision

We will build **TabRele** as an **independent Rust Control Plane (`tabreled` + `tabrele-core` + `tabrele-mcp` + `tabrele`)** that talks to a pluggable `BrowserAdapter` trait, starting with **`BrowseAdapter`** wrapping a pinned `anomalyco/browse v0.4.0` relay over its local authenticated HTTP API.

We reject:
- **Rewriting CDP/extension from scratch in v0.1**: needlessly duplicates stealth CDP, snapshots, and Chrome Web Store distribution.
- **Maintaining a hard fork of `anomalyco/browse`**: incurs heavy rebase churn against a rapid upstream cadence (560+ PRs in ~7 weeks).
- **Upstream PRs**: blocked by upstream policy.

## Consequences

- **Positive:** Immediate focus on TabRele's core orchestration differentiators (profiles, routing, leases, quotas, security policies) with clean unit/integration testability via `MockAdapter`.
- **Positive:** Decoupled `BrowserAdapter` boundary lets TabRele adopt a guarded CDP bridge (`#495`), direct CDP, or WebDriver BiDi in M6 without rewriting `tabrele-core`, `tabrele-mcp`, or `tabrele`.
- **Trade-off:** TabRele `v0.1` relies on a pinned `anomalyco/browse` binary/extension for live browser driving; mitigated by SHA-512 verification and `BrowseAdapter` contract tests.
