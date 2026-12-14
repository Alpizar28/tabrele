# Changelog

All notable changes to TabRele will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [0.1.0-rc.1] - Unreleased Release Candidate

### Added & Fixed (Hardening & Release Candidate)

- **Daemon Stability & Hardening (`tabreled`):**
  - Added `PendingOpGuard` RAII cancellation barrier that keeps `pending_operation = true` until a post-cancellation `list_tabs` reconciliation probe confirms adapter settlement, `form_dirty` reset on successful `navigate` and failed form actions, and 2-tick debounced stale ghost lease pruning + orphan agent tab tracking/cleanup (`tabrele tabs cleanup --orphans`, CLI-admin restricted with fresh pre-cleanup sync).
  - Enforced owner-agent matching on `sessions.stop` (preventing cross-agent `session_id` closes even with `force=true`), verified underlying `BrowseAdapter` HTTP socket drop upon request timeout (`browse_adapter_cancels_underlying_http_request_on_timeout`), and added a 100-op concurrent 4-profile stress/orphan/lease test.
- **Efficiency, 4-Client MCP & Release Tooling (`tabrele-cli`, `tabrele-mcp`, `scripts/`):**
  - Added optional compound `inspect=true` (`max_items`) on `tabrele_open` and `tabrele_act` without adding extra tools, cutting the 3-page navigation+inspection benchmark from 6/9 MCP calls to **3 MCP calls** (`-50%`).
  - Extended `tabrele mcp-configure` and `tabrele doctor` for all 4 major MCP clients (`opencode`, `codex`, `claude`, `cursor`) with timestamped `.bak` backups and read-only orphan daemon/relay process detection.
  - Added `--release <TAG>` (SHA-256 verified), bundled `SKILL.md` extraction in tarballs, and `--install-skills` to `scripts/install.sh` plus safe idempotent updater `scripts/update.sh`, animated synthetic demo `assets/demo.gif`, and pre-release support in `.github/workflows/release.yml`.
- **Live `BrowseAdapter` Compatibility & 4-Profile Verification:**
  - Distinguished snapshot refs (`e12`, `a3`, `f1a3`) from CSS selectors (`#q`, `button`) in `BrowseAdapter::act` (`ref` vs `selector`) and added tracked `url`/`title` fallback in `tabrele_inspect` when upstream `snapshot` omits page metadata.
  - Executed 100-navigation (`200` MCP call) live stress across 4 paired real Chrome profiles simultaneously (`92.0%` tab reuse, `0` failures, `164.61 ms` `p50`, `657.2 ms` daemon restart recovery across `4/4` profiles) and recorded `tiktoken` (`o200k_base` / `cl100k_base`) apples-to-apples real-page benchmarks in `benchmarks/RESULTS.md`.

### Added (M1–M4 Implementation Sprint)

- **M1 (`tabrele-browser-adapters`, `tabrele-core`, `tabreled`):**
  - Implemented live `BrowseAdapter` HTTP transport (`GET /version`, `POST /tools/call`, `POST /shutdown`) and `BrowseRelaySupervisor` launching pinned `anomalyco/browse v0.4.0` inside an isolated XDG sandbox on port `19989`.
  - Added stable profile IDs, alias `add`/`rename`/`remove`/`revoke`, backoff+jitter reconnection, heartbeats, deterministic NL ambiguity detection, and strict no-silent-switch enforcement.
  - Added Unix domain socket IPC server (`0600` socket + `0600` Bearer token + Linux `SO_PEERCRED` peer UID verification) and SQLite WAL persistence across restarts.
- **M2 (`tabrele-core`, `tabreled`):**
  - Updated default quotas to `3/agent`, `3/session`, `6/profile`, `10/global`, `900s` idle TTL, `1800s` lease TTL, background open, and mandatory personal tab protection.
  - Added duplicate tab detection, active-form (`form_dirty`) protection, mutual exclusion (`pending_operation`), abandoned lease recovery, and background reaper tasks.
- **M3 (`tabrele-mcp`, `tabrele-cli`, `scripts/`, `skills/`):**
  - Implemented 12-tool compact `tabrele-mcp` server via `rmcp 3.13` with structured error hints, natural-language profile selection in `tabrele_open`, and 3-strike retry-loop guard.
  - Implemented full `tabrele` CLI (`init`, `setup`, `status`, `doctor`, `pair`, `profiles` incl. `discover`/`link`, `tabs`, `sessions`, `config`, `service`, `logs`, `completions`, opt-in `mcp-configure` with `.bak` backup and OpenCode v2.5.1 array-command format).
  - Added diacritic-aware NL profile matching, strict per-session isolation for concurrent sessions sharing an `agent_id`, proactive relay startup, and `UserLent` tab reconciliation.
  - Verified live `systemd --user` persistence, global OpenCode `✓ tabrele connected`, and 3-way comparable benchmarks (Playwright MCP vs Browse v0.4.0 vs TabRele) in `benchmarks/RESULTS.md`.
  - Upgraded `tabrele setup` into an interactive wizard with Chrome `Local State` discovery, extension installation detection, checkbox selection, `--pair-only` / `--open-store` flags, safe 1:1 auto-linking, guided pairing recovery menu, and global Agent Skill installation.
  - Added strictly unambiguous 1:1 auto-linking during `sync_adapter_state`, `duplicate_tabs` and `daemon_rss_kb` telemetry in `status`/`diagnostics`, and `systemd --user` unrelated-failure reporting + `codex` detection in `tabrele doctor`.
  - Updated `skills/tabrele/SKILL.md` and `tabrele_profiles`/`tabrele_resolve`/`tabrele_open` MCP descriptions so agents prefer TabRele over Playwright for real Chrome profiles.
  - Added cancel-safe RAII `PendingOpGuard` clearing `pending_operation` on request timeouts, cleared `form_dirty` on successful `navigate` and failed form actions, and added optional `--force`/`force` close on `sessions.stop` / `tabs.release`.
  - Added reproducible synthetic demo (`scripts/demo-synthetic.sh`), `docs/quickstart.md`, `scripts/install.sh`, `scripts/uninstall.sh`, `scripts/test-install-uninstall.sh`, `scripts/e2e-browse-real.sh`, and documentation (`docs/installation.md`, `docs/cli-reference.md`, `docs/mcp-reference.md`).
- **M4 (`tabrele-core`, `tabreled`, `benchmarks/`):**
  - Implemented `http(s)` URL validation, sensitive data redaction in SQLite audits and rotating logs, per-agent rate limiting, response/request size caps, untrusted web content wrappers, and ADR-0004 relay isolation.
  - Added Criterion microbenchmarks and `benchmarks/run-benchmarks.sh` with measured results in `benchmarks/RESULTS.md`.

### Added (M0 — Research, Validation & Architecture)

- Validated upstream `anomalyco/browse v0.4.0`, scaffolded modular Rust workspace, ADRs `0001`–`0003`, STRIDE threat model, visual SVG assets, and GitHub Actions CI.
