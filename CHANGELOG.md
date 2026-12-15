# Changelog

All notable changes to TabRele will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [0.1.0-rc.2] - Experimental Multi-Platform Release Candidate

### Added (Native Windows ARM64 & x64 Support + Multi-Platform Release Tooling)

- **Live Windows 11 ARM64 + Real Chrome 159 + OpenCode v2.4.3 Verification:**
  - Verified end-to-end live pairing (`auto-link`), navigation + compound `inspect=true`, DOM action (`click`), idle tab reuse (`reused: true`), concurrent 2-session isolation (`TAB_NOT_OWNED_BY_AGENT`), `deny` profile policy (`PROFILE_DENIED`), `3/agent` distinct-origin tab quota recycling, clean session teardown (`agent_tabs_open: 0`, `orphan_adapter_tabs: 0`), and live `tabrele service restart` auto-reconnection (`4.35 s`, `~8.8–12.6 MiB` RSS).

- **Windows Native Control Plane & Hardened Local IPC (`tabrele-core`, `tabrele-daemon`):**
  - Implemented native Windows Named Pipe IPC (`\\.\pipe\tabrele-<hash>`) with `first_pipe_instance(true)`, `reject_remote_clients(true)`, explicit kernel-level owner-only SDDL DACL (`D:P(A;;GA;;;<SID>)`), client-side validation rejecting remote UNC or non-TabRele pipes, and `ERROR_PIPE_BUSY` backoff retries while preserving Linux Unix Domain Socket + `SO_PEERCRED` unchanged.
  - Added authenticated `daemon.shutdown` IPC command for clean cross-platform daemon + supervised relay shutdown without orphaned processes.
  - Implemented `restrict_path_permissions` applying `0700`/`0600` on Unix and owner-only NTFS ACLs (`icacls /inheritance:r`) on Windows across `daemon-token`, `tabreled.sock`, `state.db`, logs, `browse-relay`, and Task Scheduler XML, resolving all Windows system binaries strictly from `%SystemRoot%\System32`.
  - Added Windows default user paths (`%APPDATA%\tabrele\tabrele.toml`, `%LOCALAPPDATA%\tabrele\`, `%LOCALAPPDATA%\tabrele\bin`) while honoring explicit `XDG_*` overrides, plus Windows RSS telemetry (`daemon_rss_kb`).
- **Windows Service Lifecycle, Chrome Discovery & CLI (`tabrele-cli`, `tabrele-browser-adapters`):**
  - Implemented non-admin Windows Task Scheduler service management (`TabReleDaemon`, `<LogonTrigger>`, `<LogonType>InteractiveToken</LogonType>`, `<RunLevel>LeastPrivilege</RunLevel>`, `<RestartOnFailure>`, `ExecutionTimeLimit=PT0S`, `Hidden=true`) with PID+image (`tabreled.exe`) verification before fallback termination to prevent PID-reuse hazards.
  - Added read-only Windows Chrome/Chromium `Local State` profile discovery (`%LOCALAPPDATA%\Google\Chrome\User Data`), Chrome binary/version detection, silent (`CREATE_NO_WINDOW`) `browse.exe v0.4.0` relay supervision, Windows Codex TOML backslash escaping, `tasklist`-based orphan process detection in `tabrele doctor`, and PowerShell shell completions (`tabrele completions powershell`).
- **Zero-Compiler Windows Installers, Multi-Platform CI & Release Workflow (`scripts/`, `.github/workflows/`):**
  - Added `scripts/install.ps1` (`-Release <tag>`, `-Archive <zip> -Sha256 <hex>`, `-FromSource`, zero-npm SHA-256-verified `-InstallBrowse` for `browse.exe v0.4.0`, atomic `.old` replacement for locked executables, `-InstallSkills`, `-AddToPath`), `scripts/update.ps1`, `scripts/uninstall.ps1`, `scripts/package-release.ps1`, and sandbox lifecycle test `scripts/test-install-uninstall.ps1`.
  - Extended `.github/workflows/ci.yml` with native Windows `x64` (`windows-latest`) clippy/tests/installer sandbox and Windows `ARM64` cross-compilation while keeping all Linux `ubuntu-24.04` checks intact and tightening privacy/hygiene auditing for Windows paths and SIDs.
  - Extended `.github/workflows/release.yml` to build and verify `Linux x86_64` (`.tar.gz`), `Windows x64` (`.zip`), and `Windows ARM64` (`.zip`) archives with a unified verified `SHA256SUMS`.
  - Documented macOS portability evaluation (explicitly unverified / not yet declared supported pending `launchd`, `LOCAL_PEERCRED`, and real macOS validation).

## [0.1.0-rc.1] - Experimental Release Candidate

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
