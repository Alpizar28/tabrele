<p align="center">
  <img src="assets/banner.svg" alt="TabRele — Your browser. Your profiles. Your agents." width="100%" />
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-14B8A6.svg" alt="MIT License"></a>
  <a href="https://github.com/Alpizar28/tabrele/actions/workflows/ci.yml"><img src="https://github.com/Alpizar28/tabrele/actions/workflows/ci.yml/badge.svg" alt="CI Status"></a>
  <img src="https://img.shields.io/badge/rust-1.89%2B-F8FAFC?labelColor=111317" alt="Rust 1.89+">
  <img src="https://img.shields.io/badge/status-M0%20Architecture%20%26%20Core-2DD4BF?labelColor=111317" alt="Status: M0">
</p>

# TabRele

**Your browser. Your profiles. Your agents.**

Open-source browser orchestration for AI agents. Persistent multi-profile connections, intelligent tab reuse, automatic reconnection, and resource management. Built with Rust and MCP. Local-first by design.

TabRele gives AI coding and assistant agents ([OpenCode](https://opencode.ai), Codex, Claude Code, Cursor, and any MCP client) a local Rust control plane (`tabreled`, `tabrele-mcp`, `tabrele`) that routes tasks to the right real Chrome profile, isolates concurrent agents, enforces tab quotas, and protects your personal tabs—without reimplementing low-level browser automation already solved by [`anomalyco/browse`](https://github.com/anomalyco/browse).

---

## Current Project Status (Transparent Capability Matrix)

TabRele is currently in **Milestone M0 (Research, Validation & Core Domain Architecture)**. Features are listed accurately by current implementation state:

| Capability | Status | Details |
|---|---|---|
| Core domain engine (`tabrele-core`) | **Implemented (M0)** | Profile aliases, natural-language matching, preferred-profile auto-restore on reconnect, domain-to-profile routing with conflict detection, per-agent/global `TabPool` quotas, cross-agent isolation, and strict `UserPersonal`/`UserLent` tab protection. |
| Declarative config & validation (`tabrele.toml`) | **Implemented (M0)** | `tabrele config validate`, `tabreled --check-config`, loopback-only bind enforcement (`127.0.0.1` / `::1`). |
| Embedded SQLite persistence (`tabreled`) | **Implemented (M0)** | Bundled SQLite schema (`profiles`, `domain_rules`, `tab_leases`, `audit_events`) with WAL mode and graceful shutdown. |
| MCP server scaffold (`tabrele-mcp` via `rmcp`) | **Implemented (M0)** | Stdio MCP server exposing diagnostic tools (`tabrele_status`, `tabrele_list_profiles`, `tabrele_resolve_profile`). |
| Deterministic `MockAdapter` & integration tests | **Implemented (M0)** | Multi-profile orchestration, quota eviction, and personal-tab safety verified in CI. |
| Upstream `anomalyco/browse` `v0.4.0` validation | **Experimental (M0)** | Isolated sandbox script (`scripts/validate-upstream-browse.sh`) verifying `/version`, auth enforcement, client-aware tools, concurrency, and restart recovery. |
| Live `BrowseAdapter` HTTP transport & relay supervision | **Planned (M1)** | Live connection pooling, auto-reconnect supervisor, and `systemd --user` runtime management. |
| Live multi-agent tab lease execution & cleanup | **Planned (M2)** | Real browser tab opening, origin-scoped reuse, idle reaping, and background tab groups. |
| Full MCP browser orchestration toolset & agent installer | **Planned (M3)** | End-to-end tool execution and one-command MCP registration for OpenCode, Codex, Claude Code, and Cursor. |
| Per-profile policy enforcement, audit & Criterion benchmarks | **Planned (M4)** | Runtime `read-only`/`confirm`/`deny` guardrails, prompt-injection defenses, and reproducible N-tab benchmarks. |
| Pre-built binaries (`v0.1.0`) & verifiable installer | **Planned (M5)** | GitHub Releases archives with SHA-256 checksums. |

---

## Architecture

```mermaid
flowchart LR
    Agents["OpenCode / Codex / Claude Code / Cursor"] --> MCP["tabrele-mcp (rmcp)"]
    User["Developer CLI (tabrele)"] --> Daemon["tabreled (systemd --user)"]
    MCP --> Daemon
    Daemon --> Core["tabrele-core\nProfiles • NL Match • Domain Router\nTab Quotas • Agent Isolation • Policies"]
    Core --> SQLite[("SQLite (bundled)")]
    Daemon --> Adapter["BrowserAdapter Trait"]
    Adapter --> Browse["BrowseAdapter (pinned anomalyco/browse v0.4.0)"]
    Adapter --> Mock["MockAdapter (tests & benchmarks)"]
```

- See [docs/architecture/overview.md](docs/architecture/overview.md) for component boundaries.
- See [docs/architecture/upstream-browse-validation.md](docs/architecture/upstream-browse-validation.md) for the upstream audit and experimental evidence.
- See [docs/adr/0001-control-plane-adapter-over-browse.md](docs/adr/0001-control-plane-adapter-over-browse.md), [ADR-0002](docs/adr/0002-defer-custom-browser-extension.md), and [ADR-0003](docs/adr/0003-local-storage-ipc-and-auth.md).

---

## Quickstart (From Source — M0)

Requirements: Rust `1.89+` (`cargo`, `rustfmt`, `clippy`) and a C compiler (`gcc` / `cc` for bundled SQLite).

```bash
git clone https://github.com/Alpizar28/tabrele.git
cd tabrele

# Build and run all unit & integration tests
cargo test --workspace

# Inspect local environment readiness (Chrome, systemd --user, upstream browse)
cargo run -p tabrele-cli -- doctor

# Validate a synthetic multi-profile configuration
cargo run -p tabrele-cli -- config validate examples/tabrele.example.toml

# Test natural-language profile resolution and domain routing
cargo run -p tabrele-cli -- profiles resolve --config examples/tabrele.example.toml "work email"
cargo run -p tabrele-cli -- profiles resolve --config examples/tabrele.example.toml "https://docs.example.org/spec"

# Verify daemon config + SQLite schema initialization and MCP scaffold
cargo run -p tabrele-daemon -- --check-config examples/tabrele.example.toml
cargo run -p tabrele-mcp -- --check
```

To reproduce the isolated upstream `anomalyco/browse v0.4.0` relay validation without modifying any personal browser profile or config:

```bash
./scripts/validate-upstream-browse.sh
```

---

## Repository Layout

- `crates/core` (`tabrele-core`): Pure domain logic (profile registry, NL matching, domain routing, tab pool & quotas, config, `BrowserAdapter` trait).
- `crates/browser-adapters` (`tabrele-browser-adapters`): `MockAdapter` and pinned `BrowseAdapter` contract.
- `crates/daemon` (`tabreled`): Persistent control-plane daemon with bundled SQLite state repository.
- `crates/mcp` (`tabrele-mcp`): MCP server powered by `rmcp`.
- `crates/cli` (`tabrele`): User-facing CLI powered by `clap`.
- `skills/tabrele/`: Portable [Agent Skill](skills/tabrele/SKILL.md) for MCP-capable agents.
- `examples/`: Synthetic `tabrele.example.toml`, `systemd --user` service unit, and MCP client snippets.
- `docs/`: Architecture docs, ADRs, release strategy, and [STRIDE threat model](docs/security/threat-model.md).
- `benchmarks/`: Reproducible benchmark methodology and target SLOs.
- `scripts/`: Isolated upstream validation helper.

---

## Security & Privacy Design

- **Local-first & zero telemetry:** No cloud dependencies, no external analytics.
- **Personal tab protection:** `UserPersonal` tabs are never touched, reused, or closed by agents.
- **No credential extraction:** TabRele never exports or logs browser cookies or tokens.
- **Prompt-injection awareness:** Web content and page-supplied tool definitions are treated as untrusted inputs ([docs/security/threat-model.md](docs/security/threat-model.md)).

---

## Contributing, License & Attribution

- Roadmap: [ROADMAP.md](ROADMAP.md)
- Contributing guide: [CONTRIBUTING.md](CONTRIBUTING.md)
- Security policy: [SECURITY.md](SECURITY.md)
- License: [MIT](LICENSE)
- Upstream attributions: [NOTICE](NOTICE) (acknowledging [`anomalyco/browse`](https://github.com/anomalyco/browse), MIT License).
