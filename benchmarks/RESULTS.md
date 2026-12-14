# TabRele Benchmark Results

All benchmarks below were executed directly on this workstation without synthetic extrapolation.

## Test Environment

- **OS / Kernel:** Linux `7.0.0-44-generic x86_64` (Ubuntu)
- **CPU:** 8 logical cores
- **RAM:** `13,704 MiB` total (`~7,390 MiB` available)
- **Rust Toolchain:** `rustc 1.100.1` (`--release` / `bench` profile)
- **Upstream Target:** `anomalyco/browse v0.4.0` (`@opencode/browse-linux-x64@0.4.0`)

---

## 1. Criterion Microbenchmarks (`crates/core/benches/orchestration_bench.rs`)

Command: `cargo bench -p tabrele-core --bench orchestration_bench -- --noplot`

| Benchmark | Mean Estimate | Target SLO | Status |
|---|---|---|---|
| `domain_router_resolve_50_rules` | `3.0268 µs` | `< 1 ms` | Pass (330x faster than SLO) |
| `profile_nl_resolve_12_profiles` | `24.264 µs` | `< 1 ms` | Pass |
| `tab_pool_plan_acquire/10` | `3.2784 µs` | `< 1 ms` | Pass |
| `tab_pool_plan_acquire/50` | `15.069 µs` | `< 1 ms` | Pass |
| `tab_pool_plan_acquire/200` | `59.894 µs` | `< 1 ms` | Pass |
| `redact_sensitive` | `2.7921 µs` | — | Pass |
| `wrap_untrusted_web_content` | `5.1034 µs` | — | Pass |

---

## 2. Live Process & Protocol Comparison (`./benchmarks/run-benchmarks.sh`)

| Metric | Browse v0.4.0 Direct | TabRele (`tabreled` + `tabrele-mcp` over `MockAdapter`) |
|---|---|---|
| Startup time | `16 ms` | `26 ms` |
| Daemon / Relay RSS memory | `8,336 KiB` (~8.1 MiB) | `8,028 KiB` (~7.8 MiB) + `6,592 KiB` (`tabrele-mcp`) |
| MCP `tools/list` schema size | `53,827 bytes` (26 OpenCode tools) | `7,087 bytes` (12 tools — **7.6x smaller**) |
| Single status / open response size | `3,012 bytes` (`status`) | `397 bytes` (`tabrele_open` composite) |
| Request latency (`p50` / `p95`) | `1.30 ms` / `4.40 ms` | `4.40 ms` / `5.08 ms` (includes SQLite lease persistence) |
| 20 concurrent calls wall time | `24.48 ms` | `8.85 ms` |
| Repetitive 10-call task (2 origins) | Opens new tabs unless caller tracks IDs | **`2` tabs open (`80.0%` tab reuse)**, 1 composite call per step |

---

## 3. Methodology, Scope & Transparent Limitations

- **What was measured directly:** Criterion Rust microbenchmarks, real `anomalyco/browse v0.4.0` HTTP relay latency/RSS/schema size, and real `tabreled` + `tabrele-mcp` stdio IPC latency/RSS/reuse/concurrency against `MockAdapter`.
- **Playwright MCP:** `playwright-mcp` is not installed on this workstation, so it was skipped rather than fabricating comparative figures.
- **Real Chrome GUI rendering:** Tab reuse, latency, and quota enforcement in `run-benchmarks.sh` were measured end-to-end through `tabreled` + `tabrele-mcp` + `MockAdapter`; live browser rendering latency over paired Chrome MV3 profiles depends on external page load times and requires interactive Chrome extension pairing.
