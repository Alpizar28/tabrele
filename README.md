<p align="center">
  <img src="assets/banner.svg" alt="TabRele — Your browser. Your profiles. Your agents." width="100%" />
</p>

<p align="center">
  <img src="assets/logo.svg" alt="TabRele logo" width="64" />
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

<p align="center">
  <img src="assets/demo.gif" alt="TabRele synthetic multi-agent orchestration demo" width="88%" />
</p>

---

## The Problem

AI coding agents increasingly need authenticated browser access across multiple work, staging, and personal Chrome profiles—not fresh headless Chromium windows that lose logins every session. Yet raw browser bridges expose large tool schemas (`53.8 KB`+), allow concurrent agents to collide over the same browser surface, silently fall back across profiles, accumulate dozens of duplicate tabs, and force users to manage internal browser IDs, tokens, and ports by hand.

TabRele gives AI agents ([OpenCode](https://opencode.ai), Codex, Claude Code, Cursor, and any MCP client) a local Rust control plane (`tabreled`, `tabrele-mcp`, `tabrele`) that routes natural-language or domain requests to the exact Chrome profile you authorized, isolates concurrent sessions, enforces tab quotas from the daemon, protects personal and active-form tabs, and cuts tool calls in half—building cleanly atop [`anomalyco/browse`](https://github.com/anomalyco/browse) without reimplementing low-level CDP/extension automation.

---

## Why TabRele?

| Dimension | Playwright MCP | Direct `anomalyco/browse` | **TabRele** |
|---|---|---|---|
| **Real authenticated Chrome profiles** | Ephemeral headless Chromium | Yes (single relay) | **Yes — named multi-profile routing + strict no-silent-switch** |
| **Daemon-enforced tab quotas** | None | Idle timer only | **Yes (`3/agent`, `3/session`, `6/profile`, `10/global`)** |
| **Multi-agent / session isolation** | Separate browser instances | Shared relay surface | **Yes (`(agent_id, session_id)` lease isolation)** |
| **Personal & active-form safety** | Not applicable (isolated) | Lent-tab guard | **Personal tabs invisible + `form_dirty` guard + SPA reset** |
| **Compound 1-call open/act+inspect** | No (`2` calls/page) | No (`2` calls/page) | **Yes (`inspect=true` -> `3` MCP calls vs `6`)** |
| **MCP schema footprint (`tools/list`)** | `25` tools (`22,924 B` / `5,581` `o200k` tok) | `26` tools (`53,827 B`) | **`12` tools (`9,185 B` / `2,567` `o200k` tok)** |
| **Setup & recovery UX** | Per-config flags/ports | Manual browser IDs/ports | **Interactive `tabrele setup`, `doctor`, auto-link, orphan pruning** |

---

## Quickstart

Install TabRele (from the verified release candidate tarball or from source) and wire your local Chrome profiles in one pass:

```bash
# Option A: Install verified Linux x86_64 release candidate binaries + global Agent Skill
curl -fsSLO https://raw.githubusercontent.com/Alpizar28/tabrele/v0.1.0-rc.1/scripts/install.sh
bash install.sh --release v0.1.0-rc.1 --install-skills

# Option B: Build from source
git clone https://github.com/Alpizar28/tabrele.git && cd tabrele
./scripts/install.sh --from-source --install-skills
```

Make sure pinned upstream `anomalyco/browse v0.4.0` is installed at `~/.local/bin/browse` (instructions in [docs/installation.md](docs/installation.md)), then run:

```bash
tabrele doctor
tabrele setup
```

Test everything locally anytime with zero browser risk using the synthetic demo:

```bash
./scripts/demo-synthetic.sh
```

Update safely (`./scripts/update.sh`) or uninstall cleanly (`./scripts/uninstall.sh`). See [docs/quickstart.md](docs/quickstart.md) and [docs/installation.md](docs/installation.md).

---

## Features & Capability Status (`v0.1.0-rc.1`)

| Capability | Status | Details |
|---|---|---|
| **M1:** Live `BrowseAdapter` + `BrowseRelaySupervisor` | **Implemented** | Authenticated local HTTP (`127.0.0.1:19989`), isolated TabRele XDG relay sandbox, automatic startup/shutdown, cancel-safe HTTP drops with post-cancel reconciliation barrier, backoff+jitter reconnection, preferred-profile auto-restore, and strict no-silent-switch. |
| **M1:** Persistent Profile Registry & Deterministic Routing | **Implemented** | Stable profile IDs, customizable aliases (`add`/`rename`/`remove`/`revoke`), domain-to-profile routing, diacritic-aware NL resolution with ambiguity detection, and safe 1:1 browser auto-linking. |
| **M2:** Tab Manager, Leases, Orphan Pruning & Quotas | **Implemented** | Daemon-enforced limits (`3/agent`, `3/session`, `6/profile`, `10/global`, `900s` idle TTL), RAII `PendingOpGuard` conflict barrier across timeouts, active-form `form_dirty` + SPA reset, 2-tick debounced stale lease pruning, CLI-restricted orphan tab cleanup, and strict `UserPersonal`/`UserLent` safety. |
| **M3:** Compact 12-Tool MCP Server (`tabrele-mcp`) | **Implemented** | `rmcp` stdio server with 12 strict-schema tools (`9,185 B`), compound `inspect=true` on `tabrele_open` and `tabrele_act`, structured error hints, optional explicit `force` close, and 3-strike retry-loop guard. |
| **M3:** Full CLI, Interactive Setup, Updater & Installers | **Implemented** | `tabrele` CLI (`init`, `setup` with Chrome `Local State` discovery & recovery menu, `status`, `doctor`, `profiles`, `tabs`, `sessions`, `service`, `logs`, `completions`, opt-in `mcp-configure` for OpenCode/Codex/Claude Code/Cursor) + `scripts/install.sh`, `scripts/update.sh`, `scripts/uninstall.sh`. |
| **M4:** Local IPC Security, Policies & Auditing | **Implemented** | `0600` Unix socket + Linux `SO_PEERCRED` UID check + `0600` Bearer token, `http(s)`-only URLs, `allow`/`read-only`/`confirm`/`deny` policies, rate limiting, rotating redacted logs, untrusted web content wrappers, and ADR-0004 relay isolation. |
| **Live Dual-Profile Real Chrome Stress & Benchmarks** | **Verified (2 profiles)** | Verified across 2 real Chrome profiles (`108` concurrent ops, `83.3%` reuse, `0` failures, `645 ms` daemon restart recovery) + real `tiktoken` (`o200k_base` / `cl100k_base`) benchmarks ([benchmarks/RESULTS.md](benchmarks/RESULTS.md)). |
| **Quad-Profile Live Chrome GUI Validation** | **Pending Remaining Pairing** | Interactive GUI extension pairing verified on 2/4 profiles (`MockAdapter` 4-profile stress verified); final 2 live Chrome profiles await one-shot `tabrele setup --pair-only --open-store`. |
| **M5:** Public GitHub Release Artifacts (`v0.1.0-rc.1`) | **Release Candidate** | Automated Linux `x86_64` tarball + `SHA256SUMS` workflow ready (`.github/workflows/release.yml`); `v0.1.0` stable awaits final multi-profile field soak. |

---

## Compatibility

| Platform / Client | Support Status (`v0.1.0-rc.1`) | Notes |
|---|---|---|
| **Ubuntu / Linux `x86_64`** | **Primary supported target** | Verified on Ubuntu 24.04 with `systemd --user` and Google Chrome desktop. |
| **Google Chrome / Chromium + `anomalyco/browse v0.4.0`** | **Supported** | Pinned upstream relay commit `196ff200874e`; note Ubuntu's `/usr/bin/browse` (`xdg-open`) is ignored cleanly. |
| **OpenCode / Codex / Claude Code / Cursor** | **Supported** | Automatic `tabrele setup mcp` with timestamped `.bak` backups + global `SKILL.md` installation. |
| **macOS / Windows** | **Planned (M6 — Issue #13)** | Core crate compiles generically, while IPC peer-cred & `systemd --user` automation currently target Linux. |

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
- CLI & MCP References: [docs/cli-reference.md](docs/cli-reference.md) • [docs/mcp-reference.md](docs/mcp-reference.md)

---

## Transparent Benchmarks

Measured directly on Ubuntu 24.04 `x86_64` (`rustc 1.100.1`) with **`tiktoken` (`o200k_base` & `cl100k_base`)** over exact JSON-RPC wire frames on the identical 3-page loopback HTTP fixture ([benchmarks/RESULTS.md](benchmarks/RESULTS.md)):

| Comparison (3-Page Navigate + Inspect) | MCP / HTTP Calls | Tabs Created / Reused | `o200k_base` Tokens (`schema + task = total`) | `cl100k_base` Tokens |
|---|---|---|---|---|
| **Playwright MCP (headless isolated)** | `6` | `1` context / `2` reuses | `5,581 + 1,142 = 6,723` | `6,683` |
| **Browse v0.4.0 Direct (real Chrome HTTP)** | `6` | `1` / `2` reuses | `— + 771` *(raw HTTP, no MCP schema)* | `767` *(raw HTTP)* |
| **TabRele Standard (`open` + `inspect` x3)** | `6` | `1` / `2` reuses | `2,567 + 1,388 = 3,955` | `3,942` |
| **TabRele Compound (`open(inspect=true)` x3)** | **`3` (`-50%`)** | **`1` / `2` reuses** | **`2,567 + 1,049 = 3,616` (`-46.2%`)** | **`3,609` (`-46.0%`)** |

- **Live dual-profile Chrome stress (3 concurrent sessions):** `108` ops in `3,986 ms` (**`83.3%` tab reuse**, **`100.0%` success**, `p50=97.21 ms` / `p95=283.43 ms`).
- **Daemon footprint:** `~8.9 MiB` `tabreled` + `~12.0 MiB` `browse serve` + `~2.2–6.9 MiB` `tabrele-mcp` worker (vs `+945 MiB` RSS peak delta when Playwright spawns a fresh headless Chromium tree).
- **Microbenchmarks (Criterion):** `3.03 µs` domain routing (`50` rules), `59.89 µs` tab acquire (`200` tabs).

---

## Known Limitations (`v0.1.0-rc.1`)

- **Upstream dependency:** Live Chrome mode requires `anomalyco/browse v0.4.0` installed locally (`~/.local/bin/browse`) and the Browse Chrome Web Store extension installed once per Chrome profile.
- **Same-origin / single-user trust model:** Per [ADR-0004](docs/adr/0004-relay-isolation-and-ipc-security.md), TabRele isolates its relay inside `0700` XDG directories, but any process running under the *same OS user* can bypass TabRele if it reads the relay token directly.
- **Live Chrome profile validation scope:** `2` paired real Chrome profiles ran the live 108-op stress test; `4`-profile concurrent stress is currently verified via `MockAdapter` and awaits pairing the remaining `2` real desktop profiles.
- **Linux first:** macOS and Windows service/IPC wrappers are tracked under Issue [#13](https://github.com/Alpizar28/tabrele/issues/13) for M6.

---

## Roadmap, Contributing & License

- **Roadmap:** `M0`–`M4` complete, `M5` at Release Candidate `v0.1.0-rc.1`, `M6` multi-OS & community expansion ([ROADMAP.md](ROADMAP.md) & [CHANGELOG.md](CHANGELOG.md)).
- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md) (disclosure guidelines).
- **License & Attribution:** [MIT](LICENSE). Upstream attribution in [NOTICE](NOTICE) acknowledging [`anomalyco/browse`](https://github.com/anomalyco/browse) (MIT License).
