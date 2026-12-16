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
  <img src="https://img.shields.io/badge/release-v0.1.0--rc.2%20Prerelease-2DD4BF?labelColor=111317" alt="v0.1.0-rc.2 Prerelease">
</p>

# TabRele

**Your browser. Your profiles. Your agents.**

Open-source browser orchestration for AI agents. Persistent multi-profile connections, intelligent tab reuse, automatic reconnection, and resource management. Built with Rust and MCP. Local-first by design.

[Set up with your coding agent](#copy-into-your-coding-agent) · [Manual quickstart](#manual-quickstart) · [Project site](https://alpizar.dev/tabrele)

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

## Copy into your coding agent

Copy the block below into Codex, OpenCode, Claude Code, Cursor, or another local stdio MCP client running on the same desktop as Chrome. Your agent handles the terminal work and checks the result; you choose and pair the Chrome profiles.

```text
Set up TabRele on this machine and verify it in this coding client. Run the work yourself where you have local terminal access, and pause for the Chrome steps I need to approve.

1. Check the host OS, CPU, desktop Chrome/Chromium, and any existing TabRele installation. Use the official v0.1.0-rc.2 prerelease and its checksum-verifying installer: https://github.com/Alpizar28/tabrele/blob/v0.1.0-rc.2/docs/installation.md. On Linux x86_64, install the pinned Browse v0.4.0 relay as documented (Ubuntu's /usr/bin/browse is not the relay). On Windows x64 or ARM64, use install.ps1 with -InstallBrowse. Reuse a working install; preserve config and state. If the host is unsupported (including macOS), remote-only, or missing prerequisites you cannot install with user permissions, report the blocker. Do not use sudo or administrator privileges.

2. Run tabrele doctor, then guide me through tabrele setup --open-store in an interactive terminal (ask me to run it if your shell cannot interact). Pair only the Chrome profiles I select, using aliases and policies I approve. I will install or approve the Browse extension and complete its pairing in each selected profile. Let the wizard start the user service and link the profiles. Decline its optional MCP registrations; configure this client in the next step. Do not read cookies or credentials, automate extension approval, or change personal tabs.

3. Register the absolute path to tabrele-mcp (tabrele-mcp.exe on Windows) as a local stdio server named tabrele in this client only. Use the client's native MCP setup and preserve existing entries. For OpenCode v2, use opencode mcp add tabrele -- "<absolute path>" --agent-id opencode and check opencode mcp list. If editing OpenCode config directly, the local entry is mcp.servers.tabrele in v2 and mcp.tabrele in v1. For Codex, Claude Code, or Cursor, tabrele mcp-configure accepts --agent codex, --agent claude, or --agent cursor respectively; use the active config or the client's native command. For other clients, use their local stdio configuration. Reload the client's config if needed. If it requires a new session, ask me to reopen it and resume verification.

4. Run tabrele status and tabrele profiles list. In this client, call tabrele_connections, then call tabrele_open with url "https://www.alpizar.dev/tabrele", profile set to each approved connected alias whose policy permits navigation, and inspect=true. Check that the returned profile matches and the outline includes the "TabRele" page heading. Release only the test tabs with tabrele_release (close=true, no force). Report which profiles passed, which were skipped or blocked, and what remains. A binary check alone does not prove Chrome works.
```

## Manual quickstart

Install TabRele from precompiled release binaries (no Rust or C compiler required) or build from source, then wire your local Chrome profiles in one pass:

### Linux (`x86_64`)

```bash
# Option A: Install verified Linux x86_64 release candidate binaries + global Agent Skill
curl -fsSLO https://raw.githubusercontent.com/Alpizar28/tabrele/v0.1.0-rc.2/scripts/install.sh
bash install.sh --release v0.1.0-rc.2 --install-skills

# Option B: Build from source
git clone https://github.com/Alpizar28/tabrele.git && cd tabrele
./scripts/install.sh --from-source --install-skills
```

### Windows 11 (`ARM64` & `x64`)

```powershell
# Precompiled binaries + pinned anomalyco/browse v0.4.0 + Agent Skills (no Rust, C compiler, or npm required)
Invoke-WebRequest -UseBasicParsing https://raw.githubusercontent.com/Alpizar28/tabrele/v0.1.0-rc.2/scripts/install.ps1 -OutFile install.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Release v0.1.0-rc.2 -InstallBrowse -InstallSkills -AddToPath
```

On Linux, make sure pinned upstream `anomalyco/browse v0.4.0` is installed at `~/.local/bin/browse` (instructions in [docs/installation.md](docs/installation.md)). Then run:

```bash
tabrele doctor
tabrele setup
```

Test everything locally anytime with zero browser risk using the synthetic demo (Linux) or Windows sandbox check:

```bash
./scripts/demo-synthetic.sh
```

Update safely (`./scripts/update.sh` / `.\scripts\update.ps1`) or uninstall cleanly (`./scripts/uninstall.sh` / `.\scripts\uninstall.ps1`). See [docs/quickstart.md](docs/quickstart.md) and [docs/installation.md](docs/installation.md).

---

## Features & Capability Status (`v0.1.0-rc.2`)

| Capability | Status | Details |
|---|---|---|
| **M1:** Live `BrowseAdapter` + `BrowseRelaySupervisor` | **Implemented** | Authenticated local HTTP (`127.0.0.1:19989`), isolated TabRele relay sandbox (`0700` / user-only NTFS ACL), automatic startup/shutdown, cancel-safe HTTP drops with post-cancel reconciliation barrier, backoff+jitter reconnection, preferred-profile auto-restore, and strict no-silent-switch. |
| **M1:** Persistent Profile Registry & Deterministic Routing | **Implemented** | Stable profile IDs, customizable aliases (`add`/`rename`/`remove`/`revoke`), domain-to-profile routing, diacritic-aware NL resolution with ambiguity detection, and safe 1:1 browser auto-linking. |
| **M2:** Tab Manager, Leases, Orphan Pruning & Quotas | **Implemented** | Daemon-enforced limits (`3/agent`, `3/session`, `6/profile`, `10/global`, `900s` idle TTL), RAII `PendingOpGuard` conflict barrier across timeouts, active-form `form_dirty` + SPA reset, 2-tick debounced stale lease pruning, CLI-restricted orphan tab cleanup, and strict `UserPersonal`/`UserLent` safety. |
| **M3:** Compact 12-Tool MCP Server (`tabrele-mcp`) | **Implemented** | `rmcp` stdio server with 12 strict-schema tools (`9,185 B`), compound `inspect=true` on `tabrele_open` and `tabrele_act`, structured error hints, optional explicit `force` close, and 3-strike retry-loop guard. |
| **M3:** Full CLI, Interactive Setup, Updater & Installers | **Implemented** | `tabrele` CLI (`init`, `setup` with Chrome `Local State` discovery & recovery menu, `status`, `doctor`, `profiles`, `tabs`, `sessions`, `service`, `logs`, `completions` incl. PowerShell, opt-in `mcp-configure` for OpenCode/Codex/Claude Code/Cursor) + `scripts/install.sh`, `update.sh`, `uninstall.sh` (Linux) and `scripts/install.ps1`, `update.ps1`, `uninstall.ps1` (Windows). |
| **M4:** Local IPC Security, Policies & Auditing | **Implemented** | Linux: `0600` Unix socket + `SO_PEERCRED` UID check + `0600` Bearer token. Windows: local Named Pipes (`first_pipe_instance`, `reject_remote_clients`, owner-only SDDL DACL `D:P(A;;GA;;;<SID>)`) + user-only NTFS ACLs + Bearer token. `http(s)`-only URLs, `allow`/`read-only`/`confirm`/`deny` policies, rate limiting, rotating redacted logs, untrusted web content wrappers, and ADR-0004 relay isolation. |
| **Live Quad-Profile Real Chrome Stress & Benchmarks** | **Verified (Linux, 4 profiles)** | Verified on Ubuntu 24.04 across 4 simultaneous real Chrome profiles (`100` navigations / `200` MCP calls, `92.0%` reuse, `0` failures, `657.2 ms` daemon restart recovery) + real `tiktoken` (`o200k_base` / `cl100k_base`) benchmarks ([benchmarks/RESULTS.md](benchmarks/RESULTS.md)). |
| **M5/M6:** Multi-Platform Release Artifacts (`v0.1.0-rc.2`) | **In Preparation** | Linux `x86_64` (`.tar.gz`), Windows `x64` (`.zip`), and Windows `ARM64` (`.zip`) with unified `SHA256SUMS` via `.github/workflows/release.yml`; `v0.1.0` stable awaits broader multi-user soak. |

---

## Compatibility

| Platform / Client | Support Status (`v0.1.0-rc.2`) | Notes |
|---|---|---|
| **Ubuntu / Linux `x86_64`** | **Primary supported target** | Verified on Ubuntu 24.04 with `systemd --user`, Google Chrome desktop (4 paired profiles), and full CI. |
| **Windows 11 `ARM64`** | **Verified (Experimental RC.2)** | Verified end-to-end on physical Windows 11 ARM64 with real paired Google Chrome 159 + OpenCode v2.4.3 (live navigation, compound `inspect=true`, DOM click, tab reuse, concurrent multi-session isolation, `3/agent` quota recycling, cleanup, and `4.35 s` full daemon restart reconnect; `~8.8–12.6 MiB` RSS). Upstream `anomalyco/browse v0.4.0` (`browse.exe`) runs via Prism x64 emulation. |
| **Windows 10/11 `x64`** | **Verified in CI (Experimental RC.2)** | Native Windows `x64` clippy, 45 workspace tests, and installer sandbox verified on GitHub Actions `windows-latest` + Prism x64 runtime verification. |
| **Google Chrome / Chromium + `anomalyco/browse v0.4.0`** | **Supported** | Pinned upstream relay commit `196ff200874e`; Ubuntu's `/usr/bin/browse` (`xdg-open`) is ignored cleanly; Windows uses `@opencode/browse-windows-x64@0.4.0`. |
| **OpenCode / Codex / Claude Code / Cursor** | **Supported** | Use the client's local stdio setup. OpenCode v2 uses `mcp.servers.tabrele` (v1 uses `mcp.tabrele`). `tabrele mcp-configure` can register Codex, Claude Code, and Cursor with timestamped backups. |
| **macOS (`arm64` / `x64`)** | **Evaluated — Not yet supported (Issue #13)** | Core crates and Unix socket transport are portable (`@opencode/browse-darwin-*@0.4.0` exists), but `launchd` service management, `/Applications/Google Chrome.app` discovery, `LOCAL_PEERCRED` peer checks, and real macOS verification are still pending. |

---

## Architecture

```mermaid
flowchart LR
    Agents["OpenCode • Codex • Claude Code • Cursor"] --> MCP["tabrele-mcp (12 compact tools, rmcp)"]
    User["Developer CLI (tabrele)"] --> IPC["Local IPC (Linux UDS 0600+SO_PEERCRED / Windows Named Pipe SDDL DACL + Bearer)"]
    MCP --> IPC
    IPC --> Daemon["tabreled (systemd --user / Windows Task Scheduler)"]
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

- **Live quad-profile Chrome stress (4 concurrent sessions):** `100` navigations / `200` MCP calls in `9,076 ms` (**`92.0%` tab reuse**, **`100.0%` success**, `p50=164.61 ms` / `p95=391.22 ms`, **`657.2 ms`** daemon restart recovery across `4/4` profiles).
- **Daemon footprint:** `~8.0–9.2 MiB` `tabreled` + `~12.0 MiB` `browse serve` + `~2.2–6.9 MiB` `tabrele-mcp` worker (vs `+945 MiB` RSS peak delta when Playwright spawns a fresh headless Chromium tree).
- **Microbenchmarks (Criterion):** `3.03 µs` domain routing (`50` rules), `59.89 µs` tab acquire (`200` tabs).

---

## Known Limitations (`v0.1.0-rc.2`)

- **Upstream dependency:** Live Chrome mode requires `anomalyco/browse v0.4.0` installed locally (`~/.local/bin/browse` on Linux or `%LOCALAPPDATA%\tabrele\bin\browse.exe` on Windows, installed automatically via `install.ps1 -InstallBrowse`) and the Browse Chrome Web Store extension installed once per Chrome profile. On Windows ARM64, upstream `browse.exe` is an x64 binary running via Prism emulation.
- **Same-origin / single-user trust model:** Per [ADR-0004](docs/adr/0004-relay-isolation-and-ipc-security.md), TabRele isolates its relay inside `0700` XDG directories (Linux) or owner-only NTFS ACLs (Windows), but any process running under the *same OS user* can bypass TabRele if it reads the relay token directly.
- **Experimental RC scope:** Linux `x86_64` has completed 4-profile live Chrome stress & benchmarks; Windows `ARM64` has completed live paired Chrome + OpenCode E2E validation (`v0.1.0-rc.2` experimental prerelease, with physical Windows reboot & multi-profile Windows soak still in progress before `v0.1.0` stable); macOS remains evaluated-only under Issue [#13](https://github.com/Alpizar28/tabrele/issues/13) until verified on real macOS hardware.

---

## Roadmap, Contributing & License

- **Roadmap:** `M0`–`M4` complete, `M5` at Release Candidate `v0.1.0-rc.2` (Linux `x86_64` + Windows `x64`/`ARM64`), `M6` macOS & additional browser adapters ([ROADMAP.md](ROADMAP.md) & [CHANGELOG.md](CHANGELOG.md)).
- **Contributing:** See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md) (disclosure guidelines).
- **License & Attribution:** [MIT](LICENSE). Upstream attribution in [NOTICE](NOTICE) acknowledging [`anomalyco/browse`](https://github.com/anomalyco/browse) (MIT License).
