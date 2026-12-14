# TabRele Benchmarks

This directory defines reproducible performance targets and benchmark scenarios for TabRele.

## Target Service-Level Objectives (SLOs)

| Metric | Target (M4 Benchmark Suite) | Scope |
|---|---|---|
| Domain & NL profile resolution | `< 1 ms` p99 | `tabrele-core` (`DomainRouter`, `ProfileRegistry`) |
| Tab pool lease acquisition (`100` tracked tabs) | `< 1 ms` p99 | `tabrele-core` (`TabPool::plan_acquire`) |
| SQLite state sync (`10` profiles, `50` rules) | `< 5 ms` p99 | `tabreled` (`StateStore`) |
| Daemon idle RSS memory footprint | `< 30 MB` | `tabreled` |
| Concurrent agent lease isolation (`20` parallel agents) | `0` cross-agent leaks | Integration / Criterion harness |

## Planned Benchmark Harness (M4)

- Criterion microbenchmarks for `DomainRouter::resolve`, `ProfileRegistry::resolve_natural_language`, and `TabPool::plan_acquire` at `N = 10, 50, 200` tabs.
- End-to-end latency and reconnect-recovery benchmarks against `MockAdapter` and pinned `BrowseAdapter`.
