# TabRele Roadmap

**Slogan:** *Your browser. Your profiles. Your agents.*

## M0 — Research, Validation & Architecture (Completed)
- [x] Verify local toolchain and initialize `Alpizar28/tabrele`.
- [x] Audit and validate `anomalyco/browse v0.4.0` in an isolated sandbox.
- [x] Author ADRs (`0001`–`0003`), architecture overview, and STRIDE threat model.
- [x] Scaffold modular Rust workspace (`core`, `browser-adapters`, `daemon`, `mcp`, `cli`).

## M1 — Profile Registry & Persistent Connections (Implemented on `feat/full-implementation`)
- [x] Live `BrowseAdapter` HTTP + Bearer token transport and `BrowseRelaySupervisor` in isolated XDG sandbox.
- [x] Persistent SQLite profile registry, stable IDs, customizable aliases (`add`/`rename`/`remove`/`revoke`).
- [x] Heartbeats, backoff+jitter reconnection, preferred-profile auto-restore, and strict no-silent-switch.
- [x] Unix domain socket IPC (`0600` + `SO_PEERCRED` + Bearer auth) and `systemd --user` integration.

## M2 — Tab Management, Quotas & Concurrency (Implemented on `feat/full-implementation`)
- [x] Daemon-enforced quotas (`3/agent`, `3/session`, `6/profile`, `10/global`, `900s` idle TTL).
- [x] Priority reuse, duplicate detection, active-form (`form_dirty`) protection, abandoned lease recovery.
- [x] Concurrent agent isolation and strict `UserPersonal`/`UserLent` tab protection.

## M3 — CLI, MCP, Skills & Agent Integration (Implemented on `feat/full-implementation`)
- [x] Compact 12-tool `tabrele-mcp` (`rmcp 3.13`) with loop guard and structured error hints.
- [x] Full `tabrele` CLI (`init`, interactive `setup` with Chrome `Local State` discovery/auto-link, `status`, `doctor`, `profiles`, `tabs`, `sessions`, `service`, `logs`, `completions`, `mcp-configure` with `.bak` backup).
- [x] Idempotent `scripts/install.sh`, safe `scripts/uninstall.sh`, reproducible `scripts/demo-synthetic.sh`, updated `skills/tabrele/SKILL.md`, and client examples.
- [x] Global OpenCode v2.5.1 integration (`✓ tabrele connected`), `systemd --user` live verification, and multi-session concurrency verified against `tabreled`.
- [ ] Interactive GUI verification with real dual/quad-profile Chrome extension pairing across OpenCode, Codex, Claude Code, and Cursor.

## M4 — Security, Stability & Benchmarks (Implemented on `feat/full-implementation`)
- [x] Per-profile security policies (`allow`, `read-only`, `confirm`, `deny`), URL validation, rate limiting, and redacted rotating logs/audits.
- [x] Untrusted web-content boundary markers and ADR-0004 anti-bypass isolation.
- [x] Reproducible Criterion microbenchmarks and live process comparison (`benchmarks/RESULTS.md`).

## M5 — v0.1.0 Public Release (Next)
- [ ] Complete live multi-profile Chrome GUI extension validation with user profiles.
- [ ] Publish `v0.1.0` release binaries with `SHA256SUMS` via `.github/workflows/release.yml`.
- [ ] Record terminal demos and execute community launch checklist.

## M6 — Multi-Platform Expansion & Community
- [ ] Evaluate macOS (`launchd`) and Windows support.
- [ ] Evaluate additional backend adapters (guarded CDP bridge, direct CDP, Firefox WebDriver BiDi).
