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

Identical 5-step workflow against the exact same ephemeral localhost HTTP fixture (`http://127.0.0.1:<port>/p1` and `/p2`): open page 1 -> inspect -> open page 2 -> inspect -> return to page 1 -> inspect -> close.

| Metric | Playwright MCP (Isolated Headless Chrome) | Browse v0.4.0 Direct (Real Chrome HTTP) | TabRele over Real `BrowseAdapter` (Real Chrome MCP) |
|---|---|---|---|
| **Browser mode** | Ephemeral headless Chromium (no user profiles) | Real user Chrome MV3 extension | Real user Chrome MV3 extension |
| **End-to-end 5-step wall time** | `452.0 ms` | `555.0 ms` | `572.6 ms` |
| **Tabs created / reused** | `1` isolated context / `0` pool reuse | `2` / `0` reused | **`1`** created / **`2` reused** |
| **Calls executed** | `6` MCP calls (`nav` + `snap` x3) | `7` direct HTTP `/tools/call` | `9` MCP calls (incl. explicit `release` + `session_end`) |
| **Tools exposed (`tools/list`)** | `25` tools | `26` tools (OpenCode MCP surface) | **`12` tools** |
| **Session init + schema bytes** | `22,301 bytes` | `53,827 bytes` (OpenCode MCP surface) | **`7,995 bytes`** (**2.8x** vs Playwright, **6.7x** vs Browse) |
| **Task wire payload** | `2,582 bytes` | `2,425 bytes` (HTTP body only, no MCP schema) | `5,671 bytes` (bounded outline + untrusted wrappers) |
| **Total session wire bytes / est. tokens** | `24,883 bytes` (`~6,221` tokens) | — *(raw HTTP only)* | **`13,666 bytes` (`~3,417` tokens, -45.1% vs Playwright)** |
| **MCP / Worker process RSS** | `107,692 KiB` (~105.2 MiB Node + headless Chromium) | `8,440 KiB` relay | `6,896 KiB` MCP + `9,232 KiB` daemon + `12,280 KiB` relay |
| **CPU % (worker during task)** | `35.2%` | — | `~0.1%` daemon + `~0.3%` relay |
| **Success rate** | `100%` | `100%` | **`100%`** |

---

## 3. Live Dual-Profile Real Chrome Stress (`./scripts/stress-live-chrome.py`)

Measured against two live connected Chrome profiles simultaneously across 3 concurrent MCP sessions (`stress-worker-0..2`) hitting a local HTTP fixture:

- **Workload:** `108` non-destructive `open` / `inspect` / `release(pool)` operations alternating across both live Chrome profiles + active form (`fill`) protection + SPA navigation reset + foreign `force=true` denial.
- **Wall-clock time:** `3,986.2 ms` (`~4.0 s`)
- **Tab reuse:** `30` reused out of `36` opens (**`83.3%` reuse**)
- **Failures / Success rate:** `0` failures (**`100.0%` success**)
- **Operation latency (`p50` / `p95`):** `97.21 ms` / `283.43 ms` (full Chrome MV3 extension round-trip)
- **Daemon restart recovery (`tabrele service restart`):**
  - Immediate `connections` check / fast extension reconnect: `~645 ms`
  - Passive `status` polling up to background 15s sync interval: `<= 15.7 s` (`2/2` profiles restored automatically)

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
- **2 of 4 real user Chrome profiles connected so far:** Live real-Chrome runs executed against 2 paired real profiles simultaneously; full 4-profile simultaneous real-Chrome execution mirrors the verified 4-profile `MockAdapter` stress suite once the remaining 2 Chrome profiles are paired via `tabrele setup --pair-only --open-store`.
