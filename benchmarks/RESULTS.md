# TabRele Benchmark Results

All numbers below were measured directly on this workstation under documented conditions. Microbenchmarks, simulated orchestration tests, host process telemetry, and live process/protocol benchmarks are separated explicitly.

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
| Cold startup / init | `694.34 ms` | `38 ms` | `490 ms` (daemon + supervised relay) |
| Process RSS memory | `151,940 KiB` (~148.4 MiB, Node only) | `8,440 KiB` (~8.2 MiB) | **`23,724 KiB`** total (`8,576` daemon + `8,492` relay + `6,656` MCP) |
| Tools exposed | `25` | `26` (OpenCode plain) | **`12`** |
| MCP `tools/list` schema size | `20,331 bytes` | `53,827 bytes` | **`7,254 bytes`** (**2.8x** vs Playwright, **7.4x** vs Browse) |
| Control/status response size | `454 bytes` (`browser_snapshot`) | `3,022 bytes` (`status`) | **`617 bytes`** (`status`) / `553 bytes` (`tabrele_resolve`) |
| Control-plane latency (`p50` / `p95`) | `2,720.48 ms` nav / `201.22 ms` snap (headless Chrome) | `1.84 ms` / `7.43 ms` (relay HTTP) | `2.57 ms` / `32.18 ms` (UDS IPC) • `3.97 ms` (`tabrele_resolve`) • `8.00 ms` (`tabrele_connections`) |
| 20 concurrent calls wall time | — | `28.69 ms` | `34.65 ms` |

---

## 3. Multi-Step MCP Workflow Token & Call Efficiency (`MockAdapter`)

Measured via real `tabrele-mcp` stdio JSON-RPC against live `tabreled` (`initialize` + 6 calls: `tabrele_open` -> `tabrele_inspect` -> `tabrele_act` -> `tabrele_release(close=false)` -> reused `tabrele_open` -> `tabrele_session_end`):

- **Total MCP tool calls:** `6`
- **Total request bytes:** `1,076 bytes`
- **Total response bytes:** `2,908 bytes`
- **Total wire payload:** `3,984 bytes` (**`~996` estimated tokens** using `ceil(bytes / 4)`)

### Simulated Reuse Benchmark (`MockAdapter`)

- **Workload:** 10 sequential `tabs.open` requests alternating across 2 origins (`svc0.example.com`, `svc1.example.com`).
- **Open tabs at completion:** **`2`**
- **Tab reuse ratio:** **`80.0%`**
- **Latency (`p50` / `p95`):** `4.26 ms` / `6.09 ms` (includes SQLite lease persistence)

---

## 4. Live Workstation Resource Telemetry Snapshot

Measured concurrently via `ps -eo pid,rss,pcpu,comm,args` during normal desktop + `systemd --user` background operation:

| Component Group | Process Count | Total RSS | Total CPU |
|---|---|---|---|
| `tabreled` (`systemd --user` daemon) | `1` | `8,956 KiB` (~8.7 MiB) | `0.0%` |
| `browse serve` (supervised relay) | `1` | `9,716 KiB` (~9.5 MiB) | `0.0%` |
| `tabrele-mcp` stdio sessions (3 active) | `3` | `6,700 KiB` (~6.5 MiB total, ~2.2 MiB each) | `0.0%` |
| Playwright MCP host workers + `npm exec` | `8` | `245,164 KiB` (~239.4 MiB) | `0.40%` |
| Google Chrome desktop processes (user sessions) | `30` | `3,683,408 KiB` (~3,597.1 MiB) | `31.30%` |

---

## 5. Transparent Limitations

- **Playwright MCP vs Browse/TabRele navigation timing:** Playwright MCP ran real headless Chrome navigation against a local static HTTP server (`2,720.48 ms` navigate, `201.22 ms` snapshot), whereas Browse Direct and TabRele over Real `BrowseAdapter` measured live relay/control-plane operations without a GUI-paired Chrome MV3 extension attached.
- Live quad-profile Chrome MV3 extension navigation benchmarks will be added after interactive Chrome extension pairing in real user profiles (`tabrele setup --pair-only`).
