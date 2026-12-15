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
- [x] Compact 12-tool `tabrele-mcp` (`rmcp`) with compound `inspect=true`, loop guard, and structured error hints.
- [x] Full `tabrele` CLI (`init`, interactive `setup` with Chrome `Local State` discovery/auto-link, `status`, `doctor`, `profiles`, `tabs`, `sessions`, `service`, `logs`, `completions`, `mcp-configure` with `.bak` backup across OpenCode, Codex, Claude Code, and Cursor).
- [x] Idempotent `scripts/install.sh` (`--release`, `--tarball`, `--from-source`, `--install-skills`), `scripts/update.sh`, `scripts/uninstall.sh`, reproducible `scripts/demo-synthetic.sh`, updated `skills/tabrele/SKILL.md`, and client examples.
- [x] Global OpenCode, Codex, Claude Code, and Cursor integration, `systemd --user` live verification, and multi-session concurrency verified against `tabreled`.
- [x] Real quad-profile Chrome stress (`100` live navigations / `200` MCP calls across 4 concurrent sessions, `92.0%` reuse, `0` failures, `657.2 ms` daemon restart recovery) and `tiktoken` (`o200k_base` / `cl100k_base`) apples-to-apples real-page benchmarks (`benchmarks/RESULTS.md`).
- [x] Interactive GUI pairing verified across 4 live Chrome profiles and MCP configuration verified across OpenCode, Codex, Claude Code, and Cursor.

## M4 — Security, Stability & Benchmarks (Implemented on `feat/full-implementation`)
- [x] Per-profile security policies (`allow`, `read-only`, `confirm`, `deny`), URL validation, rate limiting, and redacted rotating logs/audits.
- [x] Untrusted web-content boundary markers, ADR-0004 anti-bypass isolation, cancel-safe `PendingOpGuard`, underlying HTTP timeout cancellation test, stale lease pruning, and orphan tab/process detection.
- [x] Reproducible Criterion microbenchmarks, real-page benchmarks, and animated synthetic terminal demo (`assets/demo.gif`).

## M5 — v0.1.0 Public Release (`v0.1.0-rc.2` Experimental Prerelease)
- [x] Published `v0.1.0-rc.1` Linux `x86_64` prerelease with `SHA256SUMS`, one-command `install.sh` / `update.sh`, and automated release workflow.
- [x] Prepared `v0.1.0-rc.2` multi-platform release workflow (`Linux x64`, `Windows x64`, `Windows ARM64`), unified `SHA256SUMS`, zero-compiler `install.ps1` / `update.ps1` / `uninstall.ps1`, native Windows x64 + ARM64 CI, and live paired Chrome + OpenCode validation on Windows 11 ARM64.
- [ ] Complete post-reboot soak & multi-profile soak on Windows and publish `v0.1.0` stable after sign-off.

## M6 — Multi-Platform Expansion & Community
- [x] Native Windows 10/11 (`ARM64` & `x64`) control plane (Named Pipes with owner-only SDDL DACL, NTFS user ACLs, Task Scheduler `<LogonTrigger>`, `anomalyco/browse v0.4.0` supervision, PowerShell installers & completions) preserving full Linux compatibility.
- [ ] macOS support (`launchd`, `LOCAL_PEERCRED` peer UID verification, `/Applications/Google Chrome.app` lookup, real macOS hardware/CI verification — evaluated, not yet declared supported).
- [ ] Evaluate additional backend adapters (guarded CDP bridge, direct CDP, Firefox WebDriver BiDi).
