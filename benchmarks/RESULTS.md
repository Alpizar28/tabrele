# TabRele Benchmark Results

All numbers below were measured directly on this workstation under documented conditions. Microbenchmarks, simulated orchestration tests, and live process/protocol benchmarks are separated explicitly.

## Test Environment

- **OS / Kernel:** Linux `7.0.0-44-generic x86_64` (Ubuntu)
- **CPU:** 8 logical cores
- **RAM:** `13,704 MiB` total
- **Rust Toolchain:** `rustc 1.100.1` (`--release` / `bench` profile)
- **Pinned Upstream Relay:** `anomalyco/browse v0.4.0` (`@opencode/browse-linux-x64@0.4.0`)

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

## 2. Live Process & Protocol Comparison (`./benchmarks/run-comparable-benchmarks.sh`)

| Metric | Playwright MCP (Isolated Stdio) | Browse v0.4.0 Direct | TabRele over Real `BrowseAdapter` |
|---|---|---|---|
| Cold startup / init | `390.96 ms` | `15 ms` | `448 ms` (daemon + supervised relay) |
| Process RSS memory | `152,016 KiB` (~148.5 MiB, Node only) | `8,332 KiB` (~8.1 MiB) | `25,224 KiB` total (`8,592` daemon + `9,884` relay + `6,748` MCP) |
| Tools exposed | `25` | `26` (OpenCode plain) | **`12`** |
| MCP `tools/list` schema size | `20,331 bytes` | `53,827 bytes` | **`7,191 bytes`** (**2.8x** vs Playwright, **7.5x** vs Browse) |
| Control/status response size | `454 bytes` (`browser_snapshot`) | `3,022 bytes` (`status`) | **`577 bytes`** (`status`) / `553 bytes` (`tabrele_resolve`) |
| Control-plane latency (`p50` / `p95`) | `1,491.78 ms` nav / `98.05 ms` snap (headless Chrome) | `0.86 ms` / `1.32 ms` (relay HTTP) | `0.30 ms` / `5.41 ms` (UDS IPC) • `2.12 ms` (`tabrele_resolve`) • `2.00 ms` (`tabrele_connections`) |
| 20 concurrent calls wall time | — | `9.91 ms` | **`9.80 ms`** |

---

## 3. Simulated Orchestration Benchmark (`MockAdapter`)

Measured through live `tabreled` Unix socket IPC + SQLite WAL persistence against `MockAdapter`:

- **Workload:** 10 sequential `tabs.open` requests alternating across 2 origins (`svc0.example.com`, `svc1.example.com`).
- **Open tabs at completion:** **`2`**
- **Tab reuse ratio:** **`80.0%`**
- **Latency (`p50` / `p95`):** `3.27 ms` / `5.33 ms` (includes SQLite lease persistence)

---

## 4. Transparent Limitations

- **Playwright MCP vs Browse/TabRele navigation timing:** Playwright MCP ran real headless Chrome navigation against a local static HTTP server (`1,491.78 ms` navigate, `98.05 ms` snapshot), whereas Browse Direct and TabRele over Real `BrowseAdapter` measured live relay/control-plane operations without a live GUI-paired Chrome MV3 extension attached.
- Live dual-profile Chrome MV3 extension navigation benchmarks will be added after interactive Chrome extension pairing in real user profiles.
