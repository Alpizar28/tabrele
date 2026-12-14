# TabRele Roadmap

**Slogan:** *Your browser. Your profiles. Your agents.*

TabRele is built iteratively across seven public milestones (`M0`–`M6`). Capabilities are documented honestly in `README.md` as they graduate from **Planned** to **Experimental** to **Implemented**.

## M0 — Research, Validation & Architecture (Current)
- [x] Verify local toolchain and create public `Alpizar28/tabrele` repository.
- [x] Audit and experimentally validate `anomalyco/browse` (`v0.4.0`) in an isolated sandbox.
- [x] Author ADRs (`0001`–`0003`), system architecture, and STRIDE threat model.
- [x] Scaffold modular Rust workspace (`core`, `browser-adapters`, `daemon`, `mcp`, `cli`) with CI and unit/integration tests.

## M1 — Profile Registry & Persistent Connections
- [ ] Implement live `BrowseAdapter` HTTP + Bearer token transport and child relay supervision.
- [ ] Persist profile registry, alias mappings, and connection health in SQLite (`tabreled`).
- [ ] Automatic reconnection and preferred-profile restoration after disconnects/sleep.
- [ ] Local authenticated IPC (`tabreled` Unix socket / loopback HTTP + Bearer token) and `systemd --user` unit installation.

## M2 — Tab Management, Quotas & Concurrency
- [ ] Enforce per-agent and global tab quotas with safe LRU eviction against live browser adapters.
- [ ] Execute intelligent same-agent tab reuse, domain routing, and natural-language profile selection end-to-end via `tabreled`.
- [ ] Concurrent multi-agent lease isolation and background tab-group coordination.
- [ ] Guaranteed personal-tab protection (`UserPersonal` never touched, `UserLent` never closed).

## M3 — CLI, MCP, Skills & Agent Integration
- [ ] Expose full TabRele orchestration tools in `tabrele-mcp` via `rmcp`.
- [ ] Expand `tabrele` CLI (`up`, `status`, `profiles`, `tabs`, `routes`, `doctor --fix`, agent auto-registration).
- [ ] Validate integrations across OpenCode, Codex, Claude Code, and Cursor with Agent Skills.

## M4 — Security, Stability & Benchmarks
- [ ] Enforce per-profile security policies (`allow`, `read-only`, `confirm`, `deny`) and structured audit logging.
- [ ] Implement prompt-injection guardrails for page content and WebMCP annotations.
- [ ] Build reproducible Criterion microbenchmarks and N-tab concurrency/reconnection E2E benchmarks.

## M5 — v0.1.0 Public Release
- [ ] Cross-compile Linux binaries via GitHub Releases with SHA-256 checksums and Sigstore/verifiable install script.
- [ ] Publish installation walkthroughs, visual demos, and technical benchmarks.
- [ ] Prepare crates.io publication for `tabrele-core` / `tabrele` and public community launch.

## M6 — Multi-Platform Expansion & Community
- [ ] Evaluate macOS (`launchd`) and Windows support.
- [ ] Evaluate additional backend adapters (guarded CDP bridge, direct CDP, Firefox WebDriver BiDi).
- [ ] Community contributor onboarding and adapter SDK stabilization.
