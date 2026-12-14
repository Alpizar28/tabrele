# TabRele Benchmark Results

All numbers below were measured directly on this Linux workstation under documented, reproducible conditions. Microbenchmarks, simulated orchestration tests, live real-Chrome stress runs, and apples-to-apples real-page comparisons are separated explicitly.

## Test Environment

- **OS / Kernel:** Linux `7.0.0-44-generic x86_64` (Ubuntu 24.04)
- **CPU / RAM:** 8 logical cores / `13,704 MiB` total RAM
- **Rust Toolchain:** `rustc 1.100.1` (`--release` / `bench` profile, workspace `v0.1.0-rc.1`)
- **Pinned Upstream Relay:** `anomalyco/browse v0.4.0` (`@opencode/browse-linux-x64@0.4.0`)
- **Live Browser:** Google Chrome `159.0.8154.58`

---

## 1. Microbenchmarks (Criterion — `tabrele-core`)

Command: `cargo bench -p tabrele-core --bench orchestration_bench -- --noplot`

| Benchmark | Mean Estimate | Target SLO | Status |
|---|---|---|---|
| `domain_router_resolve_50_rules` | `3.0268 µs` | `< 1 ms` | Pass |
| `profile_nl_resolve_12_profiles` | `24.264 µs` | `< 1 ms` | Pass |
| `tab_pool_plan_acquire/10` | `3.2784 µs` | `< 1 ms` | Pass |
| `tab_pool_plan_acquire/50` | `15.069 µs` | `< 1 ms` | Pass |
| `tab_pool_plan_acquire/200` | `59.894 µs` | `< 1 ms` | Pass |
| `redact_sensitive` | `2.7921 µs` | — | Pass |
| `wrap_untrusted_web_content` | `5.1034 µs` | — | Pass |

---

## 2. Apples-to-Apples Real-Page Comparison (`./benchmarks/run-real-page-benchmarks.sh`)

Identical 3-page workflow against the exact same ephemeral localhost HTTP fixture (`http://127.0.0.1:<port>/first`, `/second`, `/third`): open/navigate and inspect all 3 pages sequentially on one owned/reused tab (`1` created, `2` reuses), then end cleanly.

**Token measurement methodology:** All MCP and HTTP wire payloads below were measured with **`tiktoken` (`o200k_base` and `cl100k_base`)** over exact serialized JSON-RPC frames (`schema` from `tools/list` + `task` request/response lines for the 3-page workflow; cleanup `tabrele_session_end` executes in `finally` outside the 3-page task counters). Earlier v0.1-dev benchmarks recorded `9` MCP calls because agents called explicit `tabrele_release(close=false)` after each inspect; TabRele now transitions tabs back to `Idle` automatically and adds `inspect=true` on `tabrele_open` / `tabrele_act`, cutting the workflow to **6** (standard) or **3** (compound) MCP calls.

| Metric | Playwright MCP (Isolated Headless Chrome) | Browse v0.4.0 Direct (Real Chrome HTTP) | TabRele MCP Standard (`open` + `inspect` x3) | TabRele MCP Compound (`open(inspect=true)` x3) |
|---|---|---|---|---|
| **Browser mode** | Ephemeral headless Chromium (no user profiles) | Real user Chrome MV3 extension | Real user Chrome MV3 extension | Real user Chrome MV3 extension |
| **Tabs created / reused** | `1` isolated context / `2` reuses | `1` / `2` reuses | `1` / `2` reuses | **`1` / `2` reuses** |
| **Workflow calls executed** | `6` MCP calls | `6` HTTP `/tools/call` | `6` MCP calls | **`3` MCP calls (`-50%`)** |
| **End-to-end wall time / step median** | `614.8 ms` / `50.9 ms` | `659.8 ms` / `232.4 ms` | `704.9 ms` / `240.3 ms` | `723.8 ms` / `240.0 ms` |
| **Tools exposed (`tools/list`)** | `25` tools | `—` *(raw HTTP relay only)* | `12` tools | **`12` tools** |
| **Schema wire bytes / `o200k_base` tokens** | `22,924 B` / `5,581 tok` | `—` *(no MCP schema)* | `9,185 B` / `2,567 tok` | **`9,185 B` / `2,567 tok` (`-54.0%`)** |
| **Schema `cl100k_base` tokens** | `5,548 tok` | `—` | `2,565 tok` | **`2,565 tok`** |
| **Task wire bytes / `o200k_base` tokens** | `3,134 B` / `1,142 tok` | `2,186 B` / `771 tok` | `4,268 B` / `1,388 tok` | **`3,263 B` / `1,049 tok` (`-8.1%`)** |
| **Task `cl100k_base` tokens** | `1,135 tok` | `767 tok` | `1,377 tok` | **`1,044 tok`** |
| **Total session bytes / `o200k_base` tokens** | `26,058 B` / `6,723 tok` | `2,186 B` *(no MCP layer)* | `13,453 B` / `3,955 tok` | **`12,448 B` / `3,616 tok` (`-46.2%`)** |
| **Total `cl100k_base` tokens** | `6,683 tok` | `—` | `3,942 tok` | **`3,609 tok` (`-46.0%`)** |
| **RSS baseline -> peak (tree incl. Chrome)** | `223.1 -> 1,168.1 MiB` (`+945.1 MiB`) | `6,652.8 -> 6,882.0 MiB` *(host Chrome incl.)* | `6,765.2 -> 6,893.5 MiB` *(host Chrome incl.)* | `6,764.9 -> 6,889.5 MiB` (`+124.6 MiB`) |
| **Sampled CPU seconds** | `1.24 s` | `1.50 s` | `1.50 s` | `1.72 s` |
| **Success rate** | `100%` | `100%` | `100%` | **`100%`** |

---

## 3. Live Quad-Profile Real Chrome Stress (`./scripts/stress-live-chrome.py`)

Measured against all **four live connected Chrome profiles** simultaneously across **4 concurrent MCP sessions** (`stress-worker-0..3`) hitting an ephemeral local HTTP fixture (`100` navigations + `100` inspect calls = `200` concurrent MCP calls):

- **Form / Ownership Regression Gate:** `FORM_DIRTY_SPA_AND_OWNED_FORCE_CLOSE_PASSED` (active form close protection, cross-session `force=true` denial, document navigation `form_dirty` reset, and owner `force=true` close against live Chrome + `BrowseAdapter`).
- **Workload:** `100` navigations (`200` total MCP calls) alternating across all `4` real Chrome profiles.
- **Wall-clock time:** `9,076.2 ms` (`~9.1 s`)
- **Tab reuse:** `92` reused out of `100` opens (**`92.0%` reuse**)
- **Failures / Success rate:** `0` failures (**`100.0%` success**)
- **Operation latency (`p50` / `p95`):** `164.61 ms` / `391.22 ms` (full Chrome MV3 extension round-trip across 4 concurrent profiles)
- **Daemon restart recovery (`tabrele service restart`):**
  - Full `4/4` connected Chrome profile restoration verified in **`657.2 ms`** (`DAEMON_RESTART_RECOVERY: recovered_ms=657.2 connected=4`).

---

## 4. Simulated Quad-Profile Stress & Micro-Compare (`MockAdapter`)

- **Control-plane protocol comparison (`./benchmarks/run-comparable-benchmarks.sh`):**
  - TabRele UDS IPC `p50` / `p95`: `2.57 ms` / `32.18 ms` (20 concurrent calls in `34.65 ms`).
  - Simulated 10-request 2-origin reuse: **`80.0%` reuse**, `2` open tabs, `p50=4.26 ms` / `p95=6.09 ms`.
- **100-op quad-profile stress + orphan/stale/abandoned lease regression (`full_orchestration_e2e.rs`):**
  - `100` interleaved concurrent ops across 4 profiles (`work`, `research`, `staging`, `personal`) and 4 concurrent workers with strict `PROFILE_DENIED`, personal tab preservation (`user-personal-1`), stale ghost lease pruning, orphan tab detection/cleanup, and abandoned lease reclamation (`0` failures in `0.69 s`).

---

## 5. Workstation Telemetry Snapshot

Captured via `tabrele status --json` and `ps` on Linux desktop during normal operation:

- **`tabreled` (`systemd --user`):** `8,992–9,232 KiB` RSS (`~9.0 MiB`), `0.0–0.1%` CPU
- **`browse serve` (supervised relay):** `12,280 KiB` RSS (`~12.0 MiB`), `0.3%` CPU
- **`tabrele-mcp` stdio worker:** `~2.2–6.9 MiB` RSS per active session, `0.0%` CPU idle
- **Google Chrome desktop browser processes (host user session):** `~3,600–4,500 MiB` aggregate RSS across 30+ desktop tabs/renderers (`19–31%` CPU)

---

## 6. Transparent Limitations

- **Playwright MCP vs Browse/TabRele conditions:** Playwright MCP spawns an ephemeral headless Chromium instance without access to user Chrome profiles or authenticated cookies, whereas Browse Direct and TabRele orchestrate real desktop Chrome profiles via the MV3 extension over WebSockets + CDP.
- **Local fixture workload:** Live 4-profile stress and apples-to-apples comparisons run against ephemeral loopback HTTP fixtures for reproducibility and safety without automating live production or financial accounts.
