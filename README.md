<p align="center">
  <img src="assets/banner.svg" alt="TabRele — Your browser. Your profiles. Your agents." width="100%" />
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-14B8A6.svg" alt="MIT License"></a>
  <a href="https://github.com/Alpizar28/tabrele/actions/workflows/ci.yml"><img src="https://github.com/Alpizar28/tabrele/actions/workflows/ci.yml/badge.svg" alt="CI Status"></a>
  <img src="https://img.shields.io/badge/rust-1.89%2B-F8FAFC?labelColor=111317" alt="Rust 1.89+">
  <img src="https://img.shields.io/badge/release-v0.1.0--rc.1%20Candidate-2DD4BF?labelColor=111317" alt="v0.1.0-rc.1 Candidate">
</p>

# TabRele

**Your browser. Your profiles. Your agents.**

Open-source browser orchestration for AI agents. Persistent multi-profile connections, intelligent tab reuse, automatic reconnection, and resource management. Built with Rust and MCP. Local-first by design.

TabRele gives AI coding and assistant agents ([OpenCode](https://opencode.ai), Codex, Claude Code, Cursor, and any MCP client) a local Rust control plane (`tabreled`, `tabrele-mcp`, `tabrele`) that routes tasks to the right real Chrome profile, isolates concurrent agents, enforces tab quotas from the daemon, and protects your personal tabs—without reimplementing low-level CDP/extension automation already solved by [`anomalyco/browse`](https://github.com/anomalyco/browse).

<p align="center">
  <img src="assets/demo.gif" alt="TabRele synthetic multi-agent orchestration demo" width="88%" />
</p>

---

## Why TabRele?

| Dimension | Playwright MCP | Direct `anomalyco/browse` | **TabRele** |
|---|---|---|---|
| **Real authenticated Chrome profiles** | Ephemeral headless Chromium | Yes (single relay) | **Yes — named multi-profile routing + strict no-silent-switch** |
| **Daemon-enforced tab quotas** | None | Idle timer only | **Yes (`3/agent`, `3/session`, `6/profile`, `10/global`)** |
| **Multi-agent / session isolation** | Separate browser instances | Shared relay surface | **Yes (`(agent_id, session_id)` lease isolation)** |
| **Personal & active-form safety** | Not applicable (isolated) | Lent-tab guard | **Personal tabs invisible + `form_dirty` guard + SPA reset** |
| **MCP schema footprint** | `25` tools (`20.3 KB`) | `26` tools (`53.8 KB`) | **`12` compact tools (`7.2 KB`)** |
| **Setup & recovery UX** | Per-config flags/ports | Manual browser IDs/ports | **Interactive `tabrele setup`, `doctor`, auto-link, orphan pruning** |

---

## Capability Status Matrix (`v0.1.0-rc.1`)

| Capability | Status | Details |
|---|---|---|
| **M1:** Live `BrowseAdapter` + `BrowseRelaySupervisor` | **Implemented** | Authenticated local HTTP (`127.0.0.1:19989`), isolated TabRele XDG relay sandbox, automatic startup/shutdown, cancel-safe HTTP drops, backoff+jitter reconnection, preferred-profile auto-restore, and strict no-silent-switch. |
| **M1:** Persistent Profile Registry & Deterministic Routing | **Implemented** | Stable profile IDs, customizable aliases (`add`/`rename`/`remove`/`revoke`), domain-to-profile routing, diacritic-aware NL resolution with ambiguity detection, and safe 1:1 browser auto-linking. |
| **M2:** Tab Manager, Leases, Orphan Pruning & Quotas | **Implemented** | Daemon-enforced limits (`3/agent`, `3/session`, `6/profile`, `10/global`, `900s` idle TTL), cancel-safe RAII `PendingOpGuard`, active-form `form_dirty` + SPA reset, stale/orphan tab pruning, and strict `UserPersonal`/`UserLent` safety. |
| **M3:** Compact 12-Tool MCP Server (`tabrele-mcp`) | **Implemented** | `rmcp 3.13` stdio server with 12 strict-schema tools (`7.2 KB` schema vs `53.8 KB` upstream OpenCode surface), structured error hints, optional explicit `force` close, and 3-strike retry-loop guard. |
| **M3:** Full CLI, Interactive Setup, Updater & Installers | **Implemented** | `tabrele` CLI (`init`, `setup` with Chrome `Local State` discovery & recovery menu, `status`, `doctor`, `profiles`, `tabs`, `sessions`, `service`, `logs`, `completions`, opt-in `mcp-configure` for OpenCode/Codex/Claude Code/Cursor) + `scripts/install.sh`, `scripts/update.sh`, `scripts/uninstall.sh`. |
| **M4:** Local IPC Security, Policies & Auditing | **Implemented** | `0600` Unix socket + Linux `SO_PEERCRED` UID check + `0600` Bearer token, `http(s)`-only URLs, `allow`/`read-only`/`confirm`/`deny` policies, rate limiting, rotating redacted logs, untrusted web content wrappers, and ADR-0004 relay isolation. |
| **Live Dual-Profile Real Chrome Stress & Benchmarks** | **Verified (2 profiles)** | Verified across 2 real Chrome profiles (`108` concurrent ops, `83.3%` reuse, `0` failures, `645 ms` daemon restart recovery) + 4-profile `MockAdapter` 100-op stress suite ([benchmarks/RESULTS.md](benchmarks/RESULTS.md)). |
| **Quad-Profile Live Chrome GUI Validation** | **Pending Remaining Pairing** | Interactive GUI extension pairing verified on 2/4 profiles; remaining 2 profiles await one-shot `tabrele setup --pair-only --open-store`. |
| **M5:** Public GitHub Release Artifacts (`v0.1.0`) | **Release Candidate (`v0.1.0-rc.1`)** | Automated tarball + `SHA256SUMS` workflow ready (`.github/workflows/release.yml`); public release awaits user sign-off. |

---

## Architecture

```mermaid
flowchart LR
    Agents["OpenCode • Codex • Claude Code • Cursor"] --> MCP["tabrele-mcp (12 compact tools, rmcp)"]
    User["Developer CLI (tabrele)"] --> UDS["Unix Socket (0600 + SO_PEERCRED + Bearer)"]
    MCP --> UDS
    UDS --> Daemon["tabreled (systemd --user)"]
    Daemon --> Core["tabrele-core\nProfiles • Routing • Leases & Quotas • Security"]
    Core --> SQLite[("SQLite WAL (bundled)")]
    Daemon --> Adapter["BrowserAdapter Trait"]
    Adapter --> Browse["BrowseAdapter (isolated anomalyco/browse v0.4.0)"]
    Adapter --> Mock["MockAdapter (E2E & benchmarks)"]
```

- Architecture: [docs/architecture/overview.md](docs/architecture/overview.md)
- Upstream validation: [docs/architecture/upstream-browse-validation.md](docs/architecture/upstream-browse-validation.md)
- ADRs: [0001](docs/adr/0001-control-plane-adapter-over-browse.md), [0002](docs/adr/0002-defer-custom-browser-extension.md), [0003](docs/adr/0003-local-storage-ipc-and-auth.md), [0004](docs/adr/0004-relay-isolation-and-ipc-security.md)
- Threat model: [docs/security/threat-model.md](docs/security/threat-model.md)
- Quickstart & References: [docs/quickstart.md](docs/quickstart.md) • [docs/installation.md](docs/installation.md) • [docs/cli-reference.md](docs/cli-reference.md) • [docs/mcp-reference.md](docs/mcp-reference.md)

---

## Quickstart (One-Command Local Install)

```bash
git clone https://github.com/Alpizar28/tabrele.git && cd tabrele && ./scripts/install.sh --from-source --install-skills

# Inspect readiness & run interactive profile/extension/MCP wizard
tabrele doctor
tabrele setup

# Run self-contained synthetic demo anytime
./scripts/demo-synthetic.sh
```

Update safely without overwriting config or sessions (`./scripts/update.sh`), or uninstall cleanly (`./scripts/uninstall.sh`). See [docs/installation.md](docs/installation.md) for verified `--release <TAG>` tarball installation and `systemd --user` details.

---

## Measured Performance Highlights

From [benchmarks/RESULTS.md](benchmarks/RESULTS.md) (Ubuntu 24.04 x86_64, `rustc 1.100.1`, local HTTP fixture):
- **Apples-to-apples 5-step real-page task (real Chrome profile vs headless Playwright):** `1` tab created + **`2` reused** (`13,666` total MCP wire bytes / `~3,417` tokens incl. schema) vs Playwright MCP (`24,883 bytes` / `~6,221` tokens, `-45.1%` total tokens, `-64.1%` init schema bytes).
- **Live dual-profile Chrome stress (3 concurrent sessions):** `108` ops in `3,986 ms` (**`83.3%` tab reuse**, **`100.0%` success**, `p50=97.21 ms` / `p95=283.43 ms`).
- **Daemon footprint (`tabreled` + `browse serve` + `tabrele-mcp`):** `~9.0 MiB` daemon + `~12.0 MiB` relay + `~2.2–6.9 MiB` per active MCP worker (vs `~105 MiB`+ Playwright Node worker).
- **Control-plane microbenchmarks (Criterion):** `3.03 µs` domain routing (`50` rules), `59.89 µs` tab acquire (`200` tabs).

---

## Contributing, License & Attribution

- Roadmap: [ROADMAP.md](ROADMAP.md)
- Changelog: [CHANGELOG.md](CHANGELOG.md)
- Contributing guide: [CONTRIBUTING.md](CONTRIBUTING.md)
- Security policy: [SECURITY.md](SECURITY.md)
- License: [MIT](LICENSE)
- Upstream attribution: [NOTICE](NOTICE) (acknowledging [`anomalyco/browse`](https://github.com/anomalyco/browse), MIT License).
