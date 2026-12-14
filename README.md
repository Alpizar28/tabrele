<p align="center">
  <img src="assets/banner.svg" alt="TabRele — Your browser. Your profiles. Your agents." width="100%" />
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-14B8A6.svg" alt="MIT License"></a>
  <a href="https://github.com/Alpizar28/tabrele/actions/workflows/ci.yml"><img src="https://github.com/Alpizar28/tabrele/actions/workflows/ci.yml/badge.svg" alt="CI Status"></a>
  <img src="https://img.shields.io/badge/rust-1.89%2B-F8FAFC?labelColor=111317" alt="Rust 1.89+">
  <img src="https://img.shields.io/badge/status-M1--M4%20Pre--Release-2DD4BF?labelColor=111317" alt="Status: Pre-Release">
</p>

# TabRele

**Your browser. Your profiles. Your agents.**

Open-source browser orchestration for AI agents. Persistent multi-profile connections, intelligent tab reuse, automatic reconnection, and resource management. Built with Rust and MCP. Local-first by design.

TabRele gives AI coding and assistant agents ([OpenCode](https://opencode.ai), Codex, Claude Code, Cursor, and any MCP client) a local Rust control plane (`tabreled`, `tabrele-mcp`, `tabrele`) that routes tasks to the right real Chrome profile, isolates concurrent agents, enforces tab quotas from the daemon, and protects your personal tabs—without reimplementing low-level CDP/extension automation already solved by [`anomalyco/browse`](https://github.com/anomalyco/browse).

---

## Capability Status Matrix

TabRele is actively preparing toward `v0.1.0` (M5). Capabilities are documented strictly by verified implementation state:

| Capability | Status | Details |
|---|---|---|
| **M1:** Live `BrowseAdapter` + `BrowseRelaySupervisor` | **Implemented** | Authenticated local HTTP transport (`127.0.0.1:19989`), isolated TabRele XDG relay sandbox, automatic relay startup/shutdown, backoff+jitter reconnection, heartbeats, preferred-profile auto-restore, and strict no-silent-switch. |
| **M1:** Persistent Profile Registry & Deterministic Routing | **Implemented** | Stable profile IDs, customizable aliases (`add`/`rename`/`remove`/`revoke`), domain-to-profile routing with conflict detection, NL resolution with ambiguity detection. |
| **M2:** Tab Manager, Leases & Quotas | **Implemented** | Daemon-enforced limits (`3/agent`, `3/session`, `6/profile`, `10/global`, `900s` idle TTL), same-agent tab reuse, duplicate detection, active-form (`form_dirty`) protection, abandoned lease recovery, and strict `UserPersonal`/`UserLent` safety. |
| **M3:** Compact 12-Tool MCP Server (`tabrele-mcp`) | **Implemented** | `rmcp 3.13` stdio server with 12 strict-schema tools (`7.2 KB` schema vs `53.8 KB` upstream OpenCode surface), structured error hints, and 3-strike retry-loop guard. |
| **M3:** Full CLI, Interactive Setup, Service & Installers | **Implemented** | `tabrele` CLI (`init`, interactive `setup` with Chrome `Local State` discovery, checkbox selection, extension store launch, safe auto-linking & recovery, `status`, `doctor`, `profiles`, `tabs`, `sessions`, `config`, `service`, `logs`, `completions`, opt-in `mcp-configure` with `.bak` backup) + `scripts/install.sh` & `scripts/uninstall.sh`. |
| **M4:** Local IPC Security, Policies & Auditing | **Implemented** | `0600` Unix domain socket + Linux `SO_PEERCRED` peer UID check + `0600` Bearer token, `http(s)`-only URL validation, `allow`/`read-only`/`confirm`/`deny` policies, rate limiting, rotating redacted logs, untrusted web content delimiters. |
| **M4:** Reproducible Benchmarks | **Implemented** | Criterion microbenchmarks (`3.03 µs` routing, `59.89 µs` 200-tab acquire) and live process comparison ([benchmarks/RESULTS.md](benchmarks/RESULTS.md)). |
| **Live Dual-Profile Chrome GUI Extension E2E** | **Pending Manual Pairing** | Live Chrome extension pairing across multiple real profiles requires interactive GUI approval in Chrome (not automated silently to preserve existing user profiles). |
| **M5:** Signed/Checksums `v0.1.0` Release Artifacts | **Planned (M5)** | Release workflow ready (`.github/workflows/release.yml`); `v0.1.0` tag not yet published. |

---

## Architecture

```mermaid
flowchart LR
    Agents["OpenCode / Codex / Claude Code / Cursor"] --> MCP["tabrele-mcp (12 compact tools, rmcp)"]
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
- CLI & MCP references: [docs/quickstart.md](docs/quickstart.md) • [docs/cli-reference.md](docs/cli-reference.md) • [docs/mcp-reference.md](docs/mcp-reference.md) • [docs/installation.md](docs/installation.md)

---

## Quickstart

```bash
git clone https://github.com/Alpizar28/tabrele.git
cd tabrele
./scripts/install.sh --from-source

# Run synthetic end-to-end demo (safe temp sandbox)
./scripts/demo-synthetic.sh

# Inspect environment & run interactive profile/extension wizard
tabrele doctor
tabrele setup
```

See [docs/quickstart.md](docs/quickstart.md) and [docs/installation.md](docs/installation.md) for guided Chrome extension pairing, `systemd --user` setup, OpenCode/Codex opt-in configuration, and safe uninstallation.

---

## Measured Performance Highlights

From [benchmarks/RESULTS.md](benchmarks/RESULTS.md) (Ubuntu x86_64, `rustc 1.100.1`):
- **MCP context footprint:** `tabrele-mcp` exposes 12 tools in `7,254 bytes` vs `20,331 bytes` (Playwright MCP) and `53,827 bytes` (direct `browse` OpenCode surface); a complete 6-call open/inspect/act/release/reuse/end session uses `3,984 bytes` total (`~996` tokens).
- **Memory footprint:** `23,724 KiB` (~23.2 MiB) combined RSS (`tabreled` + `browse serve` + `tabrele-mcp`) vs `151,940 KiB` (~148.4 MiB) for Playwright MCP Node process alone.
- **Tab reuse (simulated `MockAdapter`):** `80.0%` tab reuse (`2` open tabs across `10` repetitive requests to 2 origins).
- **Orchestration overhead (Criterion):** `3.03 µs` domain routing (`50` rules), `59.89 µs` tab acquire (`200` tabs).

---

## Contributing, License & Attribution

- Roadmap: [ROADMAP.md](ROADMAP.md)
- Contributing guide: [CONTRIBUTING.md](CONTRIBUTING.md)
- Security policy: [SECURITY.md](SECURITY.md)
- License: [MIT](LICENSE)
- Upstream attribution: [NOTICE](NOTICE) (acknowledging [`anomalyco/browse`](https://github.com/anomalyco/browse), MIT License).
